use curvebook_doc::{DataSheet, ResultScalarEntry, ResultSheet, TableArchetype};
use curvebook_math::SafeClamp;

use crate::schema::ArchiveIdIndex;
use curvebook_format_core::error::FormatError;
use curvebook_format_core::zip::ZipIndex;

use super::crosswalk::{CachedBound, CachedResultDiagnostic, CachedScalarDiff, scalar_display_meta};
use super::import::{ResolvedViewTable, load_three_hop_view_table, read_dataset_meta, resolve_data_format_width, resolve_view_x_width};
use super::{MAX_CACHED_SCALARS_PER_ANALYSIS, MAX_RESULT_TAB_COLS, MAX_RESULT_TAB_ROWS};

type JsonMap = serde_json::Map<String, serde_json::Value>;

/// Cached numeric output grid extracted from an external `.prism` transform's 3-hop
/// `result_sheets` view table (`data/sheets/<viewUid>/sheet.json` -> `data/tables/<tableUid>/data.csv`),
/// used for corpus transformed-value verification (§5.2).
#[derive(Debug, Clone, PartialEq)]
pub struct CachedTransformTable {
    /// Cached finite numeric X values by row when the output view carries an explicit X column.
    pub x_values: Option<Vec<Option<f64>>>,
    /// Cached finite numeric Y values indexed by `[output_data_set][row][replicate]`.
    pub y_data_sets: Vec<Vec<Vec<Option<f64>>>>,
}

impl CachedTransformTable {
    /// Count finite numeric values present across cached X and Y cells.
    #[must_use]
    pub fn finite_value_count(&self) -> usize {
        let x_cnt = self.x_values.as_ref().map_or(0, |xs| xs.iter().filter(|v| v.is_some()).count());
        let y_cnt: usize = self.y_data_sets.iter().flat_map(|ds| ds.iter()).flat_map(|row| row.iter()).filter(|v| v.is_some()).count();
        x_cnt.saturating_add(y_cnt)
    }
}

/// Count finite numeric cells stored inside a recomputed transform's [`ResultSheet::analyzable_data`].
#[must_use]
pub fn count_analyzable_finite_cells(recomputed: &ResultSheet) -> usize {
    let Some(ref ds) = recomputed.analyzable_data else {
        return 0;
    };
    let count_cols = |cols: &[curvebook_doc::DataSetColumn]| -> usize {
        cols.iter().flat_map(|c| c.cells.iter()).flat_map(|row| row.iter()).filter(|cell| cell.value.finite_f64().is_some()).count()
    };
    match &ds.archetype {
        TableArchetype::Xy(xy) => {
            let x_cnt = (0..xy.row_count()).filter(|&r| xy.raw_x_value_at(r).is_some()).count();
            x_cnt.saturating_add(count_cols(&xy.data_sets))
        }
        TableArchetype::Column(t) => count_cols(&t.data_sets),
        TableArchetype::Grouped(t) => count_cols(&t.data_sets),
        TableArchetype::Contingency(t) => count_cols(&t.data_sets),
        TableArchetype::PartsOfWhole(t) => count_cols(&t.data_sets),
        TableArchetype::Survival(t) => {
            let t_cnt = t.times.iter().filter(|c| c.value.finite_f64().is_some()).count();
            t_cnt.saturating_add(count_cols(&t.cohorts))
        }
        TableArchetype::MultipleVariables(t) => t.variables.iter().flat_map(|v| v.cells.iter()).filter(|c| c.value.finite_f64().is_some()).count(),
        TableArchetype::Nested(t) => {
            t.groups.iter().flat_map(|g| g.cells.iter()).flat_map(|row| row.iter()).filter(|c| c.value.finite_f64().is_some()).count()
        }
    }
}

fn read_dataset_replicate_width(zip_index: &mut ZipIndex<'_>, id_index: &ArchiveIdIndex, uid: &str, fallback: usize) -> Result<usize, FormatError> {
    Ok(read_dataset_meta(zip_index, id_index, uid)?.map(|ds| ds.replicates.len()).filter(|&n| n > 0).unwrap_or(fallback))
}

/// Load the cached numeric output grid for an external `.prism` transform analysis by following its
/// 3-hop `preferredResultSheet` / `resultSheets[0]` -> `dataSheet` -> `data/tables/<uid>/data.csv`
/// chain. Returns `Ok(None)` when no readable tabular output exists.
pub fn load_cached_transform_table(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    sheet_obj: &JsonMap,
) -> Result<Option<CachedTransformTable>, FormatError> {
    let rs_uid = sheet_obj.get("preferredResultSheet").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()).or_else(|| {
        sheet_obj
            .get("resultSheets")
            .and_then(serde_json::Value::as_array)?
            .iter()
            .find_map(|item| item.as_str().or_else(|| item.get("uid").and_then(serde_json::Value::as_str)).filter(|s| !s.trim().is_empty()))
    });
    let Some(rs_uid) = rs_uid else {
        return Ok(None);
    };
    let Some(ResolvedViewTable { view_sheet, records, .. }) = load_three_hop_view_table(zip_index, id_index, analysis_uid, rs_uid, None)? else {
        return Ok(None);
    };

    let has_row_titles = view_sheet.table.row_titles_data_set.is_some();
    let x_width = if let Some(x_uid) = view_sheet.table.x_data_set.as_deref() {
        let x_meta = read_dataset_meta(zip_index, id_index, x_uid)?;
        resolve_view_x_width(view_sheet.table.x_data_set_format.as_deref(), x_meta.as_ref())
    } else {
        0
    };
    let data_fmt_width = resolve_data_format_width(view_sheet.table.data_format.as_deref(), view_sheet.table.replicates_count);
    let mut ds_widths = Vec::with_capacity(view_sheet.table.data_sets.len().min(MAX_RESULT_TAB_COLS));
    for ds_uid in view_sheet.table.data_sets.iter().take(MAX_RESULT_TAB_COLS) {
        let w = read_dataset_replicate_width(zip_index, id_index, ds_uid, data_fmt_width)?.clamp_or_lo(1, MAX_RESULT_TAB_COLS);
        ds_widths.push(w);
    }

    let x_col_idx = usize::from(has_row_titles);
    let y_col_start = x_col_idx.saturating_add(x_width);
    let row_limit = records.len().min(MAX_RESULT_TAB_ROWS);

    const MAX_CACHED_TRANSFORM_CELLS: usize = 1_000_000;
    let total_y_width = ds_widths.iter().copied().fold(0_usize, usize::saturating_add);
    let total_cells = total_y_width.saturating_add(usize::from(x_width > 0)).saturating_mul(row_limit);
    if total_cells > MAX_CACHED_TRANSFORM_CELLS {
        return Err(FormatError::ZipBomb {
            reason: format!("cached transform table cell count ({total_cells}) exceeds limit {MAX_CACHED_TRANSFORM_CELLS}"),
        });
    }
    let parse_opt_f64 = |rec: &[String], col: usize| -> Option<f64> {
        let token = rec.get(col)?.trim();
        if token.is_empty() {
            return None;
        }
        token.parse::<f64>().ok().filter(|&v| v.is_finite() && !crate::schema_richtext::is_nonzero_underflow_token(token, v))
    };

    let x_values = if x_width > 0 {
        let mut xs = Vec::with_capacity(row_limit);
        for rec in records.iter().take(row_limit) {
            xs.push(parse_opt_f64(rec, x_col_idx));
        }
        Some(xs)
    } else {
        None
    };

    let mut y_data_sets = Vec::with_capacity(ds_widths.len());
    let mut cur_col = y_col_start;
    for width in ds_widths {
        let mut ds_rows = Vec::with_capacity(row_limit);
        for rec in records.iter().take(row_limit) {
            let mut reps = Vec::with_capacity(width);
            for s in 0..width {
                reps.push(parse_opt_f64(rec, cur_col.saturating_add(s)));
            }
            ds_rows.push(reps);
        }
        y_data_sets.push(ds_rows);
        cur_col = cur_col.saturating_add(width);
    }

    Ok(Some(CachedTransformTable { x_values, y_data_sets }))
}

fn recomputed_x_value_at(ds: &DataSheet, row: usize) -> Option<f64> {
    match &ds.archetype {
        TableArchetype::Xy(xy) => xy.raw_x_value_at(row),
        TableArchetype::Survival(srv) => srv.times.get(row).and_then(|c| c.value.finite_f64()),
        _ => None,
    }
}

fn recomputed_y_value_at(ds: &DataSheet, ds_idx: usize, row: usize, rep: usize) -> Option<f64> {
    match &ds.archetype {
        TableArchetype::Xy(t) => t.data_sets.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::Column(t) => t.data_sets.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::Grouped(t) => t.data_sets.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::Contingency(t) => t.data_sets.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::PartsOfWhole(t) => t.data_sets.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::Survival(t) => t.cohorts.get(ds_idx)?.cell(row, rep)?.value.finite_f64(),
        TableArchetype::MultipleVariables(t) => {
            if rep == 0 {
                t.variables.get(ds_idx)?.cells.get(row)?.value.finite_f64()
            } else {
                None
            }
        }
        TableArchetype::Nested(t) => t.groups.get(ds_idx)?.cells.get(row)?.get(rep)?.value.finite_f64(),
    }
}

/// Compare a recomputed transform [`ResultSheet`] (`analyzable_data`) against a cached external
/// `.prism` output table loaded via [`load_cached_transform_table`] within
/// `max(abs_tol, rel_tol * max(|recomputed|, |cached|))` (§5.2).
///
/// `output_data_set_indices` maps each dataset position `0..cached.y_data_sets.len()` back to the
/// corresponding dataset index in `recomputed.analyzable_data`. CurveBook never adjusts its own
/// transform outputs to match cached values.
#[must_use]
pub fn compare_recomputed_transform_against_cached_table(
    recomputed: &ResultSheet,
    cached: &CachedTransformTable,
    output_data_set_indices: &[usize],
    abs_tol: f64,
    rel_tol: f64,
) -> CachedResultDiagnostic {
    let Some(ref ds) = recomputed.analyzable_data else {
        return CachedResultDiagnostic::default();
    };
    let mut diag = CachedResultDiagnostic::default();
    let abs_t = if abs_tol.is_finite() && abs_tol >= 0.0 { abs_tol } else { 0.0 };
    let rel_t = if rel_tol.is_finite() && rel_tol >= 0.0 { rel_tol } else { 0.0 };

    let mut compare_pair = |key: &str, data_set_index: Option<usize>, rec_val: f64, cached_val: f64| {
        diag.compared_count += 1;
        *diag.compared_by_key.entry(key.to_owned()).or_insert(0) += 1;
        let abs_diff = (rec_val - cached_val).abs();
        let scale = rec_val.abs().max(cached_val.abs());
        let rel_diff = if scale > 0.0 { abs_diff / scale } else { 0.0 };
        if abs_diff > abs_t.max(rel_t * scale) {
            let (symbol, quantity_label) = scalar_display_meta(key, data_set_index);
            diag.disagreements.push(CachedScalarDiff {
                key: key.to_owned(),
                symbol,
                quantity_label,
                data_set_index,
                recomputed: rec_val,
                cached: cached_val,
                bound: CachedBound::Equal,
                abs_diff,
                rel_diff,
            });
        }
    };

    if let Some(ref cached_xs) = cached.x_values {
        for (r, maybe_cached_x) in cached_xs.iter().enumerate() {
            if let (Some(rec_x), Some(cached_x)) = (recomputed_x_value_at(ds, r), *maybe_cached_x) {
                compare_pair("TransformedX", None, rec_x, cached_x);
            }
        }
    }

    for (out_pos, &ds_idx) in output_data_set_indices.iter().enumerate() {
        let Some(cached_rows) = cached.y_data_sets.get(out_pos) else {
            break;
        };
        for (r, cached_reps) in cached_rows.iter().enumerate() {
            for (s, maybe_cached_y) in cached_reps.iter().enumerate() {
                if let (Some(rec_y), Some(cached_y)) = (recomputed_y_value_at(ds, ds_idx, r, s), *maybe_cached_y) {
                    compare_pair("TransformedY", Some(ds_idx), rec_y, cached_y);
                }
            }
        }
    }

    diag
}

/// Extract bounded finite numeric scalar entries from `analyses/<uid>/results.json` for read-only
/// inspection and future cached-vs-recomputed comparison.
pub(super) fn extract_cached_scalars(results_val: &serde_json::Value) -> Vec<ResultScalarEntry> {
    let mut out = Vec::new();
    let root = results_val.get("content").unwrap_or(results_val);
    collect_scalars_recursive(root, "", 0, &mut out);
    out
}

fn collect_scalars_recursive(val: &serde_json::Value, prefix: &str, depth: usize, out: &mut Vec<ResultScalarEntry>) {
    if depth > 6 || out.len() >= MAX_CACHED_SCALARS_PER_ANALYSIS {
        return;
    }
    match val {
        serde_json::Value::Number(n) => {
            if !prefix.is_empty()
                && let Some(v) = n.as_f64()
                && v.is_finite()
            {
                out.push(ResultScalarEntry { key: prefix.to_owned(), data_set_index: None, value: v, units: None });
            }
        }
        serde_json::Value::Object(map) => {
            for (k, v) in map {
                if out.len() >= MAX_CACHED_SCALARS_PER_ANALYSIS {
                    break;
                }
                if matches!(k.as_str(), "$id" | "@class" | "version" | "status" | "id" | "warning" | "error") {
                    continue;
                }
                let next_key = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                collect_scalars_recursive(v, &next_key, depth + 1, out);
            }
        }
        _ => {}
    }
}
