//! Contingency cross-tabulation pivot for [`MultipleVariablesTable`].

use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    Cell, CellCoord, CellValue, ContingencyTable, DocError, MultipleVariablesTable, TableArchetype, TableKind, validate_data_sets, validate_rows,
};

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::sheet_helpers::{mv_cell_level_token, mv_row_count, non_empty_or, set_dataset_cell, validate_title_slice};

use super::{CoordFilter, MvPivotOptions, MvPivotOutput, PivotAccounting, format_level_label, mv_cell_at, mv_var, ordered_active_levels};

const MAX_EXACT_F64_COUNT: u64 = 1_u64 << 53;

pub(super) struct PreparedContingencyPivot {
    row_factor_title: String,
    col_factor_title: String,
    pub(super) row_titles: Vec<String>,
    pub(super) col_titles: Vec<String>,
    counts: BTreeMap<(usize, usize), u64>,
    source_coords: BTreeMap<(usize, usize), usize>,
    preserved_cells: usize,
    dropped_cells: usize,
    schema_lossy: bool,
    pub(super) warnings: Vec<String>,
}

enum ParsedCountCell {
    Count(u64),
    MissingOrExcluded,
    NonNumericOrNonFinite,
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
fn parse_contingency_count_cell(cell: &Cell, row: usize, col: usize) -> Result<ParsedCountCell, TransformError> {
    if cell.excluded || cell.is_empty() {
        return Ok(ParsedCountCell::MissingOrExcluded);
    }
    match &cell.value {
        CellValue::Empty => Ok(ParsedCountCell::MissingOrExcluded),
        CellValue::Number(v) if !v.is_finite() => Ok(ParsedCountCell::NonNumericOrNonFinite),
        CellValue::Number(v) if *v >= 0.0 && v.fract() == 0.0 && *v <= (MAX_EXACT_F64_COUNT as f64) => Ok(ParsedCountCell::Count(*v as u64)),
        CellValue::Number(_) => Err(TransformError::Doc(DocError::InvalidCellValue {
            archetype: TableKind::Contingency,
            row,
            col,
            reason: "contingency table cells must be exact non-negative integer counts <= 2^53",
        })),
        CellValue::Text(s) => {
            if s.trim().is_empty() {
                Ok(ParsedCountCell::MissingOrExcluded)
            } else {
                Ok(ParsedCountCell::NonNumericOrNonFinite)
            }
        }
    }
}

pub(super) fn prepare_contingency_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    count_col: Option<usize>,
    options: &MvPivotOptions,
) -> Result<PreparedContingencyPivot, TransformError> {
    let rows = mv_row_count(mv);
    let bound_cols: Vec<usize> = [Some(row_factor_col), Some(col_factor_col), count_col].into_iter().flatten().collect();

    struct RawContObs {
        old_r: usize,
        row_tok: String,
        col_tok: String,
        count: u64,
    }

    let mut active_rows = BTreeSet::new();
    let mut active_cols = BTreeSet::new();
    let mut raw_obs = Vec::new();
    let mut acct = PivotAccounting::default();
    let mut skipped_missing = 0_usize;
    let mut skipped_non_numeric = 0_usize;

    let row_var = mv_var(mv, row_factor_col, "row_factor_col")?;
    let col_var = mv_var(mv, col_factor_col, "col_factor_col")?;

    for r in 0..rows {
        let row_active = mv_cell_level_token(row_var.cells.get(r));
        let col_active = mv_cell_level_token(col_var.cells.get(r));
        let parsed_cnt = match count_col {
            Some(vc) => parse_contingency_count_cell(&mv_cell_at(mv, vc, r), r, vc)?,
            None => ParsedCountCell::Count(1),
        };
        match (row_active, col_active, parsed_cnt) {
            (Some(rk), Some(ck), ParsedCountCell::Count(cnt)) => {
                active_rows.insert(rk.clone());
                active_cols.insert(ck.clone());
                raw_obs.push(RawContObs { old_r: r, row_tok: rk, col_tok: ck, count: cnt });
            }
            (_, _, ParsedCountCell::NonNumericOrNonFinite) => {
                let _ = acct.drop_row_occupied(mv, &bound_cols, r, 1);
                skipped_non_numeric += 1;
            }
            _ => {
                skipped_missing += acct.drop_row_occupied(mv, &bound_cols, r, 0);
            }
        }
    }

    if skipped_missing > 0 {
        acct.warnings.push(format!("Dropped {skipped_missing} cell(s) from rows with missing or excluded factor/count values"));
    }
    if skipped_non_numeric > 0 {
        acct.warnings.push(format!("Skipped {skipped_non_numeric} row(s) with non-numeric or non-finite (NaN/Inf) count values"));
    }
    if active_rows.is_empty() || active_cols.is_empty() {
        return Err(TransformError::InvalidInput {
            message: String::from("no complete (Row Factor, Column Factor) pairs found to cross-tabulate into Contingency"),
        });
    }

    let ordered_rows = ordered_active_levels(row_var, &active_rows);
    let ordered_cols = ordered_active_levels(col_var, &active_cols);
    let row_idx_by_tok: BTreeMap<&str, usize> = ordered_rows.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let col_idx_by_tok: BTreeMap<&str, usize> = ordered_cols.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();

    let mut counts: BTreeMap<(usize, usize), u64> = BTreeMap::new();
    let mut source_coords: BTreeMap<(usize, usize), usize> = BTreeMap::new();
    for obs in raw_obs {
        let (Some(&ri), Some(&ci)) = (row_idx_by_tok.get(obs.row_tok.as_str()), col_idx_by_tok.get(obs.col_tok.as_str())) else {
            continue;
        };
        let entry = counts.entry((ri, ci)).or_insert(0);
        let next = entry.checked_add(obs.count).filter(|&sum| sum <= MAX_EXACT_F64_COUNT).ok_or_else(|| TransformError::InvalidInput {
            message: format!("cross-tabulated contingency count exceeds exact IEEE-754 integer limit ({MAX_EXACT_F64_COUNT})"),
        })?;
        *entry = next;
        source_coords.entry((ri, ci)).or_insert(obs.old_r);
    }

    let row_titles: Vec<String> =
        ordered_rows.iter().map(|lvl| format_level_label(&row_var.title, lvl, options.include_variable_name_prefixes)).collect();
    let col_titles: Vec<String> =
        ordered_cols.iter().map(|lvl| format_level_label(&col_var.title, lvl, options.include_variable_name_prefixes)).collect();

    validate_rows(row_titles.len())?;
    validate_data_sets(col_titles.len())?;
    validate_title_slice(&row_titles)?;
    validate_title_slice(&col_titles)?;
    validate_cell_budget(row_titles.len(), col_titles.len(), 1, 0, "MultipleVariables Contingency crosstab")?;

    let preserved_cells = row_titles.len().saturating_mul(col_titles.len());
    acct.warnings.push(String::from("Cross-tabulated categorical MultipleVariables factors into Contingency counts"));

    Ok(PreparedContingencyPivot {
        row_factor_title: non_empty_or(&row_var.title, "Outcome / Exposure"),
        col_factor_title: non_empty_or(&col_var.title, "Group"),
        row_titles,
        col_titles,
        counts,
        source_coords,
        preserved_cells,
        dropped_cells: acct.dropped_cells,
        schema_lossy: acct.schema_lossy,
        warnings: acct.warnings,
    })
}

pub(super) fn execute_contingency_pivot(
    mv: &MultipleVariablesTable,
    row_factor_col: usize,
    col_factor_col: usize,
    count_col: Option<usize>,
    options: &MvPivotOptions,
    coord_filter: CoordFilter<'_>,
) -> Result<MvPivotOutput, TransformError> {
    let prep = prepare_contingency_pivot(mv, row_factor_col, col_factor_col, count_col, options)?;
    let mut cont = ContingencyTable::new(prep.col_titles.len(), prep.row_titles.len())?;
    cont.row_factor_title = prep.row_factor_title;
    cont.column_factor_title = prep.col_factor_title;
    cont.row_titles = prep.row_titles;

    let mut coord_map = BTreeMap::new();
    for (ci, col_lbl) in prep.col_titles.into_iter().enumerate() {
        if let Some(ds) = cont.data_sets.get_mut(ci) {
            ds.title = col_lbl;
        }
        for ri in 0..cont.row_count() {
            let val = prep.counts.get(&(ri, ci)).copied().unwrap_or(0);
            #[allow(clippy::cast_precision_loss)]
            {
                set_dataset_cell(&mut cont.data_sets, ci, ri, 0, Cell::number(val as f64));
            }
            if let (Some(cc), Some(&old_r)) = (count_col, prep.source_coords.get(&(ri, ci))) {
                let src = CellCoord::new(old_r, cc, 0);
                if coord_filter.tracks(src) {
                    coord_map.insert(src, CellCoord::new(ri, ci, 0));
                }
            }
        }
    }
    cont.validate_counts()?;

    Ok(MvPivotOutput {
        archetype: TableArchetype::Contingency(cont),
        coord_map,
        preserved_cells: prep.preserved_cells,
        dropped_cells: prep.dropped_cells,
        preserved_exclusions: 0,
        schema_lossy: prep.schema_lossy,
        warnings: prep.warnings,
    })
}
