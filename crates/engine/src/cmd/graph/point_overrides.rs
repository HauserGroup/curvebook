//! Graph point-style override bounds validation, pruning, shifting, and row-permutation remapping.

use std::collections::HashMap;

use curvebook_doc::{DataSheet, ErrorCode, GraphKind, GraphSpec, ProjectDocument, ResultSheet, SheetId, TableArchetype};

use crate::EngineError;
use crate::cmd::helpers::column_subcolumn_count;

enum DirectBacking<'a> {
    DataSheet(&'a DataSheet),
    TerminalResult(&'a ResultSheet),
    Failed { sheet_id: SheetId, code: ErrorCode, message: String },
    NotFound,
}

fn resolve_direct_backing<'a>(data_sheets: &'a [DataSheet], result_sheets: &'a [ResultSheet], id: &SheetId) -> DirectBacking<'a> {
    if let Some(ds) = data_sheets.iter().find(|d| &d.id == id) {
        return DirectBacking::DataSheet(ds);
    }
    let Some(res) = result_sheets.iter().find(|r| &r.id == id) else {
        return DirectBacking::NotFound;
    };
    if let curvebook_doc::ResultStatus::Failed { code, message } = &res.status {
        return DirectBacking::Failed { sheet_id: res.id.clone(), code: *code, message: message.clone() };
    }
    if let Some(ref analyzable) = res.analyzable_data {
        return DirectBacking::DataSheet(analyzable);
    }
    let Some(mut cursor) = res.analysis.source_sheet_id.as_ref() else {
        return DirectBacking::TerminalResult(res);
    };
    let mut visited = std::collections::HashSet::new();
    visited.insert(&res.id);
    while visited.insert(cursor) {
        if data_sheets.iter().any(|d| &d.id == cursor) {
            break;
        }
        let Some(up) = result_sheets.iter().find(|r| &r.id == cursor) else {
            break;
        };
        if let curvebook_doc::ResultStatus::Failed { code, message } = &up.status {
            return DirectBacking::Failed { sheet_id: up.id.clone(), code: *code, message: message.clone() };
        }
        if up.analyzable_data.is_some() {
            break;
        }
        let Some(next) = up.analysis.source_sheet_id.as_ref() else {
            break;
        };
        cursor = next;
    }
    DirectBacking::TerminalResult(res)
}

fn failed_result_bounds_error(sheet_id: &SheetId, code: ErrorCode, message: &str) -> EngineError {
    EngineError::with_code(
        ErrorCode::Conflict,
        format!("cannot validate point override against failed result sheet `{sheet_id}` ({code}): {message}"),
    )
    .with_remediation("Fix or recalculate the failed analysis before editing point overrides on this graph.")
}

#[derive(Clone, Copy)]
struct PointOverrideSpecView<'a> {
    kind: GraphKind,
    primary_source_sheet_id: &'a SheetId,
    series: &'a [curvebook_doc::SeriesSpec],
}

fn point_override_bounds_parts(
    data_sheets: &[DataSheet],
    result_sheets: &[ResultSheet],
    spec: PointOverrideSpecView<'_>,
    series_index: usize,
) -> Result<(usize, usize), EngineError> {
    let result_row_upper = |res: &ResultSheet| -> usize {
        let origin_rows = res
            .analysis
            .source_sheet_id
            .as_ref()
            .and_then(|src| super::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
            .map_or(0, |ds| ds.archetype.row_count());
        let tab_rows = res.tabs.iter().map(|t| t.rows.len()).max().unwrap_or(0);
        origin_rows.max(res.pairwise_comparisons.len()).max(tab_rows)
    };

    let result_col_and_subcols = |res: &ResultSheet, col: usize| -> (usize, usize) {
        res.analysis
            .source_sheet_id
            .as_ref()
            .and_then(|src| super::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
            .map_or((1, 1), |ds| (ds.archetype.column_count().max(1), column_subcolumn_count(&ds.archetype, col)))
    };

    if !spec.series.is_empty() {
        let Some(series) = spec.series.get(series_index) else {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                format!("`series_index` {series_index} is out of bounds for this graph's plotted series (series_count={})", spec.series.len()),
            ));
        };
        return match resolve_direct_backing(data_sheets, result_sheets, &series.source_sheet_id) {
            DirectBacking::DataSheet(ds) => Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series.data_set_index))),
            DirectBacking::TerminalResult(res) => {
                let (_cols, subcols) = result_col_and_subcols(res, series.data_set_index);
                Ok((result_row_upper(res), subcols))
            }
            DirectBacking::Failed { sheet_id, code, message } => Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => Err(EngineError::with_code(
                ErrorCode::NotFound,
                format!("source sheet `{}` for series `{series_index}` was not found", series.source_sheet_id),
            )),
        };
    }

    match spec.kind {
        GraphKind::MultipleVariables => match resolve_direct_backing(data_sheets, result_sheets, spec.primary_source_sheet_id) {
            DirectBacking::DataSheet(ds) => {
                if series_index >= ds.archetype.column_count() {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                    ));
                }
                return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
            }
            DirectBacking::TerminalResult(res) => {
                if let Some(ds) =
                    res.analysis.source_sheet_id.as_ref().and_then(|src| super::resolve_source_data_sheet_slices(data_sheets, result_sheets, src))
                {
                    if series_index >= ds.archetype.column_count() {
                        return Err(EngineError::with_code(
                            ErrorCode::BadInput,
                            format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                        ));
                    }
                    return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
                }
            }
            DirectBacking::Failed { sheet_id, code, message } => return Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => {}
        },
        GraphKind::Diagnostic(_) => match resolve_direct_backing(data_sheets, result_sheets, spec.primary_source_sheet_id) {
            DirectBacking::DataSheet(ds) => {
                if series_index >= ds.archetype.column_count().max(1) {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds column count {}", ds.archetype.column_count()),
                    ));
                }
                return Ok((ds.archetype.row_count(), column_subcolumn_count(&ds.archetype, series_index)));
            }
            DirectBacking::TerminalResult(res) => {
                let (cols, subcols) = result_col_and_subcols(res, series_index);
                if series_index >= cols {
                    return Err(EngineError::with_code(
                        ErrorCode::BadInput,
                        format!("`series_index` {series_index} exceeds diagnostic source column count {cols}"),
                    ));
                }
                return Ok((result_row_upper(res), subcols));
            }
            DirectBacking::Failed { sheet_id, code, message } => return Err(failed_result_bounds_error(&sheet_id, code, &message)),
            DirectBacking::NotFound => {}
        },
        _ => {}
    }

    Err(EngineError::with_code(ErrorCode::BadInput, format!("`series_index` {series_index} is out of bounds: graph has no matching plotted series")))
}

/// Validate `(series_index, point_index, subcol)` against the target graph's plotted series and table bounds.
pub(crate) fn validate_point_override_in_bounds(
    doc: &ProjectDocument,
    spec: &GraphSpec,
    series_index: usize,
    point_index: usize,
    subcol: Option<usize>,
) -> Result<(), EngineError> {
    let view = PointOverrideSpecView { kind: spec.kind, primary_source_sheet_id: &spec.primary_source_sheet_id, series: &spec.series };
    let (row_count, subcol_count) = point_override_bounds_parts(&doc.data_sheets, &doc.result_sheets, view, series_index)?;
    if point_index >= row_count {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`point_index` {point_index} is out of bounds for series `{series_index}` (row_count={row_count})"),
        ));
    }
    if let Some(sc) = subcol
        && sc >= subcol_count
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`subcol` {sc} is out of bounds for series `{series_index}` (subcol_count={subcol_count})"),
        ));
    }
    Ok(())
}

/// Remove any `PointStyleOverride` entries whose `(series_index, point_index, subcol)` is now out of bounds.
pub(crate) fn prune_out_of_bounds_point_overrides(doc: &mut ProjectDocument) {
    let ProjectDocument { data_sheets, result_sheets, graph_sheets, .. } = doc;
    for gs in graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let GraphSpec { kind, primary_source_sheet_id, series, point_overrides, .. } = &mut gs.spec;
        let view = PointOverrideSpecView { kind: *kind, primary_source_sheet_id, series };
        point_overrides.retain(|ov| match point_override_bounds_parts(data_sheets, result_sheets, view, ov.series_index) {
            Ok((row_count, subcol_count)) => ov.point_index < row_count && ov.subcol.is_none_or(|sc| sc < subcol_count),
            // Preserve overrides while a backing ResultSheet is temporarily `Failed`.
            Err(err) if err.code == ErrorCode::Conflict => true,
            Err(_) => false,
        });
    }
}

fn active_series_row_len(ds: &DataSheet, col: usize) -> usize {
    let rows = ds.archetype.row_count();
    let subcols = column_subcolumn_count(&ds.archetype, col);
    for r in (0..rows).rev() {
        let has_y = (0..subcols).any(|s| ds.archetype.data_cell(curvebook_doc::CellCoord::new(r, col, s)).is_some_and(|c| !c.is_empty()));
        let has_x = match &ds.archetype {
            TableArchetype::Xy(xy) => match &xy.x_mode {
                curvebook_doc::XColumnMode::GeneratedSequence { .. } => true,
                _ => xy.x_cells.get(r).is_some_and(|row| row.iter().any(|c| !c.is_empty())),
            },
            TableArchetype::Survival(sv) => sv.times.get(r).is_some_and(|c| !c.is_empty()),
            _ => true,
        };
        if has_y && has_x {
            return r + 1;
        }
    }
    0
}

/// Collect sorted, deduplicated data-column indices on `sheet_id` referenced by any graph sheet's
/// non-empty `point_overrides`.
fn referenced_override_columns(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<usize> {
    let mut cols: Vec<usize> = Vec::new();
    for gs in &doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        for ov in &gs.spec.point_overrides {
            let data_col = if !gs.spec.series.is_empty() {
                let Some(series) = gs.spec.series.get(ov.series_index) else {
                    continue;
                };
                if series.source_sheet_id != *sheet_id {
                    continue;
                }
                series.data_set_index
            } else if primary_is_sheet {
                ov.series_index
            } else {
                continue;
            };
            cols.push(data_col);
        }
    }
    cols.sort_unstable();
    cols.dedup();
    cols
}

/// Whether any graph sheet with non-empty `point_overrides` sources `sheet_id`.
pub(crate) fn doc_has_point_overrides_for_sheet(doc: &ProjectDocument, sheet_id: &SheetId) -> bool {
    !referenced_override_columns(doc, sheet_id).is_empty()
}

/// Record the active non-empty trailing length of each dataset column in `ds` referenced by
/// per-point style overrides prior to a cell edit.
pub(crate) fn snapshot_active_series_lengths(doc: &ProjectDocument, sheet_id: &SheetId) -> Vec<(usize, usize)> {
    let cols = referenced_override_columns(doc, sheet_id);
    if cols.is_empty() {
        return Vec::new();
    }
    let Some(ds) = doc.data_sheet(sheet_id) else {
        return Vec::new();
    };
    let col_count = ds.archetype.column_count();
    cols.into_iter().filter(|&col| col < col_count).map(|col| (col, active_series_row_len(ds, col))).collect()
}

/// Prune point overrides targeting trailing rows of `sheet_id` when an edit shortened active data.
pub(crate) fn prune_shortened_series_overrides(doc: &mut ProjectDocument, sheet_id: &SheetId, before_active: &[(usize, usize)]) {
    if before_active.is_empty() {
        return;
    }
    let Some(ds) = doc.data_sheet(sheet_id) else {
        return;
    };
    let col_count = ds.archetype.column_count();
    let mut shortened_limits: HashMap<usize, usize> = HashMap::new();
    for &(col, before_len) in before_active {
        let after_len = if col < col_count { active_series_row_len(ds, col) } else { 0 };
        if after_len < before_len {
            shortened_limits.insert(col, after_len);
        }
    }
    if shortened_limits.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let GraphSpec { primary_source_sheet_id, series, point_overrides, .. } = &mut gs.spec;
        let primary_is_sheet = primary_source_sheet_id == sheet_id;
        point_overrides.retain(|ov| {
            let data_col = if !series.is_empty() {
                let Some(s) = series.get(ov.series_index) else {
                    return true;
                };
                if s.source_sheet_id != *sheet_id {
                    return true;
                }
                s.data_set_index
            } else if primary_is_sheet {
                ov.series_index
            } else {
                return true;
            };
            shortened_limits.get(&data_col).is_none_or(|&limit| ov.point_index < limit)
        });
    }
}

/// Shift `PointStyleOverride::point_index` downward on all graphs targeting `sheet_id`
/// after `InsertRows` moves existing rows `start_row..` down by `inserted_rows`.
pub(crate) fn shift_point_overrides_on_insert_rows(doc: &mut ProjectDocument, sheet_id: &SheetId, start_row: usize, inserted_rows: usize) {
    if inserted_rows == 0 {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        for ov in &mut gs.spec.point_overrides {
            let targets_sheet = if !series_list.is_empty() {
                series_list.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                primary_is_sheet
            };
            if targets_sheet && ov.point_index >= start_row {
                ov.point_index = ov.point_index.saturating_add(inserted_rows);
            }
        }
    }
}

/// Remap `PointStyleOverride::point_index` on all graphs targeting `sheet_id`
/// after permuting rows via `inv_perm[old_row] = new_row`.
pub(crate) fn remap_point_overrides_on_permute_rows(doc: &mut ProjectDocument, sheet_id: &SheetId, inv_perm: &[usize]) {
    if inv_perm.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        for ov in &mut gs.spec.point_overrides {
            let targets_sheet = if !series_list.is_empty() {
                series_list.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                primary_is_sheet
            };
            if targets_sheet && let Some(&new_row) = inv_perm.get(ov.point_index) {
                ov.point_index = new_row;
            }
        }
    }
}

/// Remap `PointStyleOverride::point_index` on all graphs targeting `sheet_id` after deleting the
/// strictly ascending row indices in `deleted_rows_sorted`, dropping overrides on deleted rows and
/// shifting surviving overrides upward.
pub(crate) fn remap_point_overrides_on_delete_rows(doc: &mut ProjectDocument, sheet_id: &SheetId, deleted_rows_sorted: &[usize]) {
    if deleted_rows_sorted.is_empty() {
        return;
    }
    for gs in &mut doc.graph_sheets {
        if gs.spec.point_overrides.is_empty() {
            continue;
        }
        let series_list = gs.spec.series.clone();
        let primary_is_sheet = &gs.spec.primary_source_sheet_id == sheet_id;
        gs.spec.point_overrides.retain_mut(|ov| {
            let targets_sheet = if !series_list.is_empty() {
                series_list.get(ov.series_index).is_some_and(|s| s.source_sheet_id == *sheet_id)
            } else {
                primary_is_sheet
            };
            if !targets_sheet {
                return true;
            }
            match deleted_rows_sorted.binary_search(&ov.point_index) {
                Ok(_) => false,
                Err(before) => {
                    ov.point_index = ov.point_index.saturating_sub(before);
                    true
                }
            }
        });
    }
}
