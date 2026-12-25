use std::collections::{BTreeMap, BTreeSet};

use curvebook_doc::{
    Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, DataSetColumn, GroupedTable, MAX_ROWS, MAX_TITLE_BYTES, MultipleVariablesTable,
    SubcolumnMode, TableArchetype, VariableRole, XColumnMode, XyTable, default_column_label, truncate_utf8_to_bytes, validate_data_sets,
    validate_rows, validate_subcolumns, validate_title,
};

use crate::error::TransformError;
use crate::import::validate_cell_budget;
use crate::mv_pivot::{
    CoordFilter, GroupedSubcolAlign, MvPivotOptions, MvPivotOutput, MvPivotPlan, execute_mv_pivot_filtered, ordered_active_levels,
};
use crate::ops::bounded_suffixed_str;
use crate::sheet_helpers::{
    count_mv_row_occupied, is_occupied, mv_cell_level_token, non_empty_or, parse_numeric_row_spacing, set_dataset_cell, set_mv_cell,
    validate_title_slice,
};

use super::col_grouped_xy::{populate_generated_or_titled_x, warn_grouped_metadata_loss};
use super::helpers::{
    ConversionAcc, DataSetSubcolumnUnpacker, MvPartition, SlottedBucketMap, column_row_count, fill_mv_label_row_titles, has_non_empty_title,
    require_non_empty_datasets, resized_titles, xy_materialized_x_cell, xy_row_count,
};

pub(super) fn convert_grouped_to_mv(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());
    let row_title = non_empty_or(&grp.row_factor_title, "Row Factor");
    let col_title = non_empty_or(&grp.column_factor_title, "Column Factor");

    match grp.subcolumn_mode {
        SubcolumnMode::RawReplicates(n) => convert_grouped_reps_to_mv(grp, rows, n, row_title, col_title, acc),
        _ => convert_grouped_summary_to_mv(grp, rows, row_title, col_title, acc),
    }
}

fn init_grouped_factor_mv(
    out_rows: usize,
    row_title: String,
    col_title: String,
    extra_titles: Vec<String>,
    budget_context: &'static str,
) -> Result<MultipleVariablesTable, TransformError> {
    let var_count = 2 + extra_titles.len();
    validate_rows(out_rows)?;
    validate_cell_budget(out_rows, var_count, 1, 0, budget_context)?;
    let mut mv = MultipleVariablesTable::new(var_count, out_rows)?;
    if let [v0, v1, rest @ ..] = mv.variables.as_mut_slice() {
        v0.title = row_title;
        v0.lock_role(VariableRole::Categorical);
        v1.title = col_title;
        v1.lock_role(VariableRole::Categorical);
        for (var, title) in rest.iter_mut().zip(extra_titles) {
            var.title = title;
        }
    }
    Ok(mv)
}

fn finalize_grouped_mv(mv: &mut MultipleVariablesTable) {
    mv.row_titles_expanded = has_non_empty_title(&mv.row_titles);
    for var in mv.variables.iter_mut().skip(2) {
        var.refresh_inferred_role();
    }
}

fn resolve_stacked_display_decimals(data_sets: &[DataSetColumn], rows: usize, subcols: usize, acc: &mut ConversionAcc) -> Option<u8> {
    let mut populated_decimals = BTreeSet::new();
    for ds in data_sets {
        let populated = (0..rows).any(|r| ds.cells.get(r).is_some_and(|rc| rc.iter().take(subcols).any(is_occupied)));
        if populated {
            populated_decimals.insert(ds.display_decimals);
        }
    }
    let distinct = if populated_decimals.is_empty() {
        data_sets.iter().map(|ds| ds.display_decimals).collect::<BTreeSet<Option<u8>>>()
    } else {
        populated_decimals
    };
    if distinct.len() == 1 {
        distinct.into_iter().next().flatten()
    } else if distinct.len() > 1 {
        acc.warn_lossy("Multiple column display_decimals settings cannot be preserved in a single stacked Value variable");
        None
    } else {
        None
    }
}

fn warn_duplicate_populated_dataset_titles(
    data_sets: &[DataSetColumn],
    labels: &[String],
    rows: usize,
    subcols: usize,
    source_kind: &str,
    target_column: &str,
    acc: &mut ConversionAcc<'_>,
) {
    let mut seen_populated = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for (c, ds) in data_sets.iter().enumerate() {
        let populated = (0..rows).any(|r| ds.cells.get(r).is_some_and(|rc| rc.iter().take(subcols).any(is_occupied)));
        if populated
            && let Some(label) = labels.get(c)
            && !seen_populated.insert(label.as_str())
        {
            duplicates.insert(label.as_str());
        }
    }
    if !duplicates.is_empty() {
        let joined = duplicates.into_iter().collect::<Vec<_>>().join(", ");
        acc.warn_lossy(format!(
            "Multiple {source_kind} columns share the same title ({joined}) and will be pooled into a single {target_column} in MultipleVariables"
        ));
    }
}

fn convert_grouped_reps_to_mv(
    grp: &GroupedTable,
    rows: usize,
    n: usize,
    row_title: String,
    col_title: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let mut out_rows = 0_usize;
    for r in 0..rows {
        for ds in &grp.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                let add = if n == 1 { usize::from(row_cells.first().is_some_and(is_occupied)) } else { n };
                out_rows = out_rows
                    .checked_add(add)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Grouped-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
    }

    let extra_titles = if n > 1 { vec![String::from("Replicate"), String::from("Value")] } else { vec![String::from("Value")] };
    let val_col_idx = 1 + extra_titles.len();
    let mut mv = init_grouped_factor_mv(out_rows, row_title, col_title, extra_titles, "Grouped-to-MultipleVariables replicate reshape")?;
    if let Some(val_var) = mv.variables.get_mut(val_col_idx) {
        val_var.display_decimals = resolve_stacked_display_decimals(&grp.data_sets, rows, n, acc);
    }
    let col_labels: Vec<String> = grp.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();
    warn_duplicate_populated_dataset_titles(&grp.data_sets, &col_labels, rows, n, "Grouped", "factor level", acc);

    let mut out_r = 0_usize;
    for r in 0..rows {
        let row_cell = grouped_row_factor_cell(grp, r);
        for (c, ds) in grp.data_sets.iter().enumerate() {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                let col_cell = Cell::text(col_labels.get(c).cloned().unwrap_or_default());
                for s in 0..n {
                    let val = row_cells.get(s).cloned().unwrap_or_default();
                    if n == 1 && !is_occupied(&val) {
                        continue;
                    }
                    if let (Some(title), Some(dst)) = (grp.row_titles.get(r), mv.row_titles.get_mut(out_r)) {
                        dst.clone_from(title);
                    }
                    set_mv_cell(&mut mv, 0, out_r, row_cell.clone());
                    set_mv_cell(&mut mv, 1, out_r, col_cell.clone());
                    if n > 1 {
                        #[allow(clippy::cast_precision_loss)]
                        set_mv_cell(&mut mv, 2, out_r, Cell::number((s + 1) as f64));
                    }
                    acc.record_preserved(&val);
                    set_mv_cell(&mut mv, val_col_idx, out_r, val);
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, val_col_idx, 0));
                    out_r += 1;
                }
            }
        }
    }
    finalize_grouped_mv(&mut mv);
    warn_grouped_metadata_loss(grp, false, "MultipleVariables", acc);
    Ok(TableArchetype::MultipleVariables(mv))
}

fn convert_grouped_summary_to_mv(
    grp: &GroupedTable,
    rows: usize,
    row_title: String,
    col_title: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let sub_labels = grp.subcolumn_mode.subcolumn_labels();
    let sub_count = sub_labels.len();
    let mut out_rows = 0_usize;
    for r in 0..rows {
        for ds in &grp.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(sub_count).any(is_occupied)
            {
                out_rows = out_rows
                    .checked_add(1)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Grouped-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
    }

    let mut mv = init_grouped_factor_mv(out_rows, row_title, col_title, sub_labels, "Grouped-to-MultipleVariables summary reshape")?;
    let col_labels: Vec<String> = grp.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();
    warn_duplicate_populated_dataset_titles(&grp.data_sets, &col_labels, rows, sub_count, "Grouped", "factor level", acc);

    let mut out_r = 0_usize;
    for r in 0..rows {
        let row_cell = grouped_row_factor_cell(grp, r);
        for (c, ds) in grp.data_sets.iter().enumerate() {
            let Some(row_cells) = ds.cells.get(r) else { continue };
            if row_cells.iter().take(sub_count).any(is_occupied) {
                if let (Some(title), Some(dst)) = (grp.row_titles.get(r), mv.row_titles.get_mut(out_r)) {
                    dst.clone_from(title);
                }
                set_mv_cell(&mut mv, 0, out_r, row_cell.clone());
                set_mv_cell(&mut mv, 1, out_r, Cell::text(col_labels.get(c).cloned().unwrap_or_default()));
                for s in 0..sub_count {
                    let val = row_cells.get(s).cloned().unwrap_or_default();
                    acc.record_preserved(&val);
                    set_mv_cell(&mut mv, 2 + s, out_r, val);
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, 2 + s, 0));
                }
                out_r += 1;
            }
        }
    }
    finalize_grouped_mv(&mut mv);

    if grp.subcolumn_mode.is_pre_summarized() {
        acc.warn_lossy(format!(
            "Pre-summarized {:?} subcolumns flattened into independent Continuous variables; summary moment semantics lost",
            grp.subcolumn_mode
        ));
    }
    warn_grouped_metadata_loss(grp, false, "MultipleVariables", acc);
    Ok(TableArchetype::MultipleVariables(mv))
}

fn grouped_row_factor_cell(grp: &GroupedTable, r: usize) -> Cell {
    if let Some(Some(num)) = grp.row_numeric_spacing.as_ref().and_then(|v| v.get(r))
        && num.is_finite()
    {
        return Cell::number(*num);
    }
    match grp.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()) {
        Some(s) => Cell::text(s.to_owned()),
        None => Cell::text(format!("Row {}", r + 1)),
    }
}

pub(super) fn convert_mv_to_grouped(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    let archetype = if part.cat_cols.len() >= 2 && !part.num_cols.is_empty() {
        pivot_mv_two_way_to_grouped(mv, &part, acc)?
    } else if part.cat_cols.len() == 1 && !part.num_cols.is_empty() {
        pivot_mv_one_factor_to_grouped(mv, &part, acc)?
    } else {
        // No categorical grouping columns (or only categorical/label columns): direct column projection.
        let mut grouped = GroupedTable::new(SubcolumnMode::RawReplicates(1), mv.variables.len(), part.rows)?;
        grouped.row_titles = resized_titles(&mv.row_titles, part.rows);
        let all_cols: Vec<usize> = (0..mv.variables.len()).collect();
        DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &all_cols, &mut grouped.data_sets);
        return Ok(TableArchetype::Grouped(grouped));
    };
    warn_if_row_factor_coerced_to_text(mv, &part, &archetype, acc);
    Ok(archetype)
}

fn warn_if_row_factor_coerced_to_text(mv: &MultipleVariablesTable, part: &MvPartition, archetype: &TableArchetype, acc: &mut ConversionAcc<'_>) {
    let TableArchetype::Grouped(grouped) = archetype else {
        return;
    };
    if grouped.row_numeric_spacing.is_some() {
        return;
    }
    let Some(row_fac_var) = part.cat_cols.first().and_then(|&c| mv.variables.get(c)) else {
        return;
    };
    let numeric_count = row_fac_var.cells.iter().take(part.rows).filter(|c| c.active_number().is_some()).count();
    if numeric_count > 0 {
        acc.warn_lossy(format!(
            "Factor `{}` mixes numeric and text levels; its {numeric_count} numeric value(s) become text row titles",
            row_fac_var.title
        ));
    }
}

fn build_grouped_shell(
    mode: SubcolumnMode,
    row_levels: Vec<String>,
    col_titles: &[String],
    factor_titles: (&str, Option<&str>),
    budget_context: &'static str,
) -> Result<GroupedTable, TransformError> {
    let n_rows = row_levels.len();
    let n_cols = col_titles.len();
    validate_data_sets(n_cols)?;
    validate_rows(n_rows)?;
    validate_subcolumns(mode.subcolumn_count())?;
    validate_title_slice(&row_levels)?;
    validate_title_slice(col_titles)?;
    validate_cell_budget(n_rows, n_cols, mode.subcolumn_count(), 0, budget_context)?;

    let mut grouped = GroupedTable::new(mode, n_cols, n_rows)?;
    grouped.row_factor_title = factor_titles.0.to_owned();
    if let Some(cf) = factor_titles.1 {
        grouped.column_factor_title = cf.to_owned();
    }
    grouped.row_numeric_spacing = parse_numeric_row_spacing(&row_levels);
    grouped.row_titles = row_levels;
    for (ds, title) in grouped.data_sets.iter_mut().zip(col_titles.iter()) {
        ds.title = title.clone();
    }
    Ok(grouped)
}

fn pivot_mv_two_way_to_grouped(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let [row_fac_col, col_fac_col, ..] = part.cat_cols.as_slice() else {
        return Err(TransformError::InvalidSpec { message: String::from("two-way Grouped pivot requires at least 2 categorical columns") });
    };
    let (row_fac_col, col_fac_col) = (*row_fac_col, *col_fac_col);

    if let Some((mode, summary_cols)) = detect_mv_summary_triple(mv, &part.num_cols) {
        return pivot_mv_summary_to_grouped(mv, (row_fac_col, col_fac_col), &summary_cols, mode, part, acc);
    }

    let (rep_col, val_col, extra_num_cols) = split_replicate_and_value(mv, &part.num_cols);
    let mut extra_warnings = Vec::new();
    let extra_cols = part.cat_cols.iter().skip(2).chain(part.label_cols.iter()).chain(extra_num_cols.iter()).copied();
    if acc.drop_mv_columns(mv, extra_cols, part.rows) {
        extra_warnings.push(String::from(
            "MultipleVariables contains more than two factor columns or extra response columns that cannot fit in a 2-way Grouped table",
        ));
    }

    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Grouped {
            row_factor_col: row_fac_col,
            col_factor_col: col_fac_col,
            response_col: val_col,
            subcol_align: rep_col.map(GroupedSubcolAlign::Replicate),
        },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

pub(super) fn merge_mv_pivot_into_built(acc: &mut ConversionAcc<'_>, extra_warnings: Vec<String>, mut out: MvPivotOutput) -> TableArchetype {
    acc.preserved += out.preserved_cells;
    acc.dropped += out.dropped_cells;
    acc.schema_lossy |= out.schema_lossy;
    if acc.coord_map.is_empty() {
        acc.coord_map = out.coord_map;
    } else {
        acc.coord_map.append(&mut out.coord_map);
    }
    acc.warnings.extend(extra_warnings);
    acc.warnings.extend(out.warnings);
    out.archetype
}

fn pivot_mv_summary_to_grouped(
    mv: &MultipleVariablesTable,
    factors: (usize, usize),
    summary_cols: &[usize; 3],
    mode: SubcolumnMode,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let (row_fac_col, col_fac_col) = factors;
    let extra_cols =
        part.cat_cols.iter().skip(2).chain(part.label_cols.iter()).chain(part.num_cols.iter().filter(|c| !summary_cols.contains(c))).copied();
    acc.drop_mv_columns(mv, extra_cols, part.rows);

    let mut active_rows: BTreeSet<String> = BTreeSet::new();
    let mut active_cols: BTreeSet<String> = BTreeSet::new();
    let mut raw_entries: Vec<(String, String, usize, [Cell; 3])> = Vec::new();
    let mut seen_pairs: BTreeSet<(String, String)> = BTreeSet::new();

    let row_fac_var = mv.variables.get(row_fac_col);
    let col_fac_var = mv.variables.get(col_fac_col);
    for r in 0..part.rows {
        let r_tok = mv_cell_level_token(row_fac_var.and_then(|v| v.cells.get(r)));
        let c_tok = mv_cell_level_token(col_fac_var.and_then(|v| v.cells.get(r)));
        let triplet = [
            mv.variables.get(summary_cols[0]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
            mv.variables.get(summary_cols[1]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
            mv.variables.get(summary_cols[2]).and_then(|v| v.cells.get(r)).cloned().unwrap_or_default(),
        ];
        let (Some(rk), Some(ck)) = (r_tok, c_tok) else {
            let skipped = count_mv_row_occupied(mv, [row_fac_col, col_fac_col], r) + triplet.iter().filter(|c| is_occupied(c)).count();
            acc.drop_cells(skipped);
            continue;
        };
        if !seen_pairs.insert((rk.clone(), ck.clone())) {
            acc.drop_cells(2 + triplet.iter().filter(|c| is_occupied(c)).count());
            continue;
        }
        active_rows.insert(rk.clone());
        active_cols.insert(ck.clone());
        raw_entries.push((rk, ck, r, triplet));
    }

    if active_cols.is_empty() || active_rows.is_empty() {
        return Err(TransformError::InvalidInput {
            message: String::from("MultipleVariables summary Grouped pivot requires at least one row factor level and one column factor level"),
        });
    }
    let ordered_rows = row_fac_var.map_or_else(|| active_rows.iter().cloned().collect(), |v| ordered_active_levels(v, &active_rows));
    let ordered_cols = col_fac_var.map_or_else(|| active_cols.iter().cloned().collect(), |v| ordered_active_levels(v, &active_cols));
    let row_idx_map: BTreeMap<&str, usize> = ordered_rows.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let col_idx_map: BTreeMap<&str, usize> = ordered_cols.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let col_titles: Vec<String> = ordered_cols.iter().map(|s| truncate_utf8_to_bytes(s, MAX_TITLE_BYTES).to_owned()).collect();
    let bounded_rows: Vec<String> = ordered_rows.iter().map(|s| truncate_utf8_to_bytes(s, MAX_TITLE_BYTES).to_owned()).collect();
    let row_fac_title = row_fac_var.map_or("", |v| v.title.as_str());
    let col_fac_title = col_fac_var.map_or("", |v| v.title.as_str());
    let mut grouped =
        build_grouped_shell(mode, bounded_rows, &col_titles, (row_fac_title, Some(col_fac_title)), "MultipleVariables summary Grouped pivot")?;

    acc.preserved += raw_entries.len() * 2;
    for (rk, ck, old_r, triplet) in &raw_entries {
        let (Some(&ri), Some(&ci)) = (row_idx_map.get(rk.as_str()), col_idx_map.get(ck.as_str())) else {
            continue;
        };
        for (s, (cell, &src_col)) in triplet.iter().zip(summary_cols.iter()).enumerate() {
            acc.record_preserved(cell);
            set_dataset_cell(&mut grouped.data_sets, ci, ri, s, cell.clone());
            acc.map_coord(CellCoord::new(*old_r, src_col, 0), CellCoord::new(ri, ci, s));
        }
    }
    if acc.schema_lossy {
        acc.warn("Extra columns or duplicate factor pairs were dropped during Grouped summary pivot");
    }
    Ok(TableArchetype::Grouped(grouped))
}

fn pivot_mv_one_factor_to_grouped(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let Some(&row_fac_col) = part.cat_cols.first() else {
        return Err(TransformError::InvalidSpec { message: String::from("one-factor Grouped pivot requires at least 1 categorical column") });
    };
    let row_fac_var = mv.variables.get(row_fac_col);
    acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows);

    let mut active_rows: BTreeSet<String> = BTreeSet::new();
    let mut row_slot_count: BTreeMap<String, usize> = BTreeMap::new();
    let mut buckets: SlottedBucketMap<Cell> = BTreeMap::new();

    for r in 0..part.rows {
        let Some(rk) = mv_cell_level_token(row_fac_var.and_then(|v| v.cells.get(r))) else {
            let skipped = count_mv_row_occupied(mv, std::iter::once(row_fac_col).chain(part.num_cols.iter().copied()), r);
            acc.drop_cells(skipped);
            continue;
        };
        acc.preserved += 1;
        active_rows.insert(rk.clone());
        if part.num_cols.iter().any(|&nc| mv.variables.get(nc).and_then(|v| v.cells.get(r)).is_some_and(is_occupied)) {
            let slot_entry = row_slot_count.entry(rk.clone()).or_insert(0);
            let slot = *slot_entry;
            *slot_entry += 1;
            for (ci, &nc) in part.num_cols.iter().enumerate() {
                if let Some(cell) = mv.variables.get(nc).and_then(|v| v.cells.get(r))
                    && is_occupied(cell)
                {
                    buckets.entry((rk.clone(), ci)).or_default().push((slot, r, cell.clone()));
                }
            }
        }
    }

    if active_rows.is_empty() {
        return Err(TransformError::InvalidInput {
            message: String::from("MultipleVariables one-factor Grouped pivot requires at least one row factor level"),
        });
    }
    let ordered_rows = row_fac_var.map_or_else(|| active_rows.iter().cloned().collect(), |v| ordered_active_levels(v, &active_rows));
    let row_idx_map: BTreeMap<&str, usize> = ordered_rows.iter().enumerate().map(|(i, s)| (s.as_str(), i)).collect();
    let max_reps = row_slot_count.values().copied().max().unwrap_or(1).max(1);
    let col_titles: Vec<String> = part.num_cols.iter().filter_map(|&nc| mv.variables.get(nc).map(|v| v.title.clone())).collect();
    let bounded_rows: Vec<String> = ordered_rows.iter().map(|s| truncate_utf8_to_bytes(s, MAX_TITLE_BYTES).to_owned()).collect();
    let row_fac_title = row_fac_var.map_or("", |v| v.title.as_str());
    let mut grouped = build_grouped_shell(
        SubcolumnMode::RawReplicates(max_reps),
        bounded_rows,
        &col_titles,
        (row_fac_title, None),
        "MultipleVariables one-factor Grouped pivot",
    )?;

    for ((rk, ci), entries) in &buckets {
        let (Some(&ri), Some(&old_col)) = (row_idx_map.get(rk.as_str()), part.num_cols.get(*ci)) else {
            continue;
        };
        for (s, old_r, cell) in entries {
            set_dataset_cell(&mut grouped.data_sets, *ci, ri, *s, cell.clone());
            acc.map_coord(CellCoord::new(*old_r, old_col, 0), CellCoord::new(ri, *ci, *s));
            acc.preserved += 1;
        }
    }
    if acc.schema_lossy {
        acc.warn("Unmatched label/missing-factor cells were dropped during Grouped pivot");
    }
    Ok(TableArchetype::Grouped(grouped))
}

fn detect_mv_summary_triple(mv: &MultipleVariablesTable, num_cols: &[usize]) -> Option<(SubcolumnMode, [usize; 3])> {
    let &[c0, c1, c2] = num_cols else {
        return None;
    };
    let candidates = [
        SubcolumnMode::MeanSdN,
        SubcolumnMode::MeanSemN,
        SubcolumnMode::MeanCvN,
        SubcolumnMode::MeanLowHigh,
        SubcolumnMode::UpperLowerLimits,
        SubcolumnMode::MedianIqr,
    ];
    let cols = [c0, c1, c2];
    for mode in candidates {
        let labels = mode.subcolumn_labels();
        if labels.len() >= 3
            && cols.iter().zip(labels.iter()).all(|(&c, lbl)| mv.variables.get(c).is_some_and(|v| v.title.trim().eq_ignore_ascii_case(lbl)))
        {
            return Some((mode, cols));
        }
    }
    None
}

fn split_replicate_and_value(mv: &MultipleVariablesTable, num_cols: &[usize]) -> (Option<usize>, usize, Vec<usize>) {
    if num_cols.len() >= 2
        && let Some(&rep_col) = num_cols.iter().find(|&&c| {
            mv.variables.get(c).is_some_and(|v| {
                let t = v.title.trim().to_ascii_lowercase();
                t == "replicate" || t == "rep"
            })
        })
    {
        let others: Vec<usize> = num_cols.iter().copied().filter(|&c| c != rep_col).collect();
        if let Some((&val_col, rest)) = others.split_first() {
            return (Some(rep_col), val_col, rest.to_vec());
        }
    }
    match num_cols.split_first() {
        Some((&first, rest)) => (None, first, rest.to_vec()),
        None => (None, 0, Vec::new()),
    }
}

// ============================================================================
// XY <-> MultipleVariables
// ============================================================================

pub(super) fn convert_xy_to_mv(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let x_subs = xy.x_mode.subcolumn_count();

    if xy.y_subcolumn_mode == SubcolumnMode::Single && x_subs <= 1 {
        return convert_xy_single_to_mv(xy, rows, acc);
    }
    if let SubcolumnMode::RawReplicates(n) = xy.y_subcolumn_mode
        && n >= 2
        && x_subs <= 1
    {
        return convert_xy_reps_to_mv(xy, rows, n, acc);
    }
    convert_xy_wide_to_mv(xy, rows, x_subs, acc)
}

fn convert_xy_single_to_mv(xy: &XyTable, rows: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let var_count = 1 + xy.data_sets.len();
    validate_cell_budget(rows, var_count, 1, 0, "XY-to-MultipleVariables reshape")?;
    let mut mv = MultipleVariablesTable::new(var_count, rows)?;
    mv.row_titles = resized_titles(&xy.row_titles, rows);
    mv.row_titles_expanded = xy.row_titles_expanded;
    if let Some((v0, rest)) = mv.variables.split_first_mut() {
        v0.title = non_empty_or(&xy.x_title, "X");
        v0.display_decimals = xy.x_display_decimals;
        for (var, src_ds) in rest.iter_mut().zip(xy.data_sets.iter()) {
            var.title = src_ds.title.clone();
        }
    }

    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        acc.warn("Generated X sequence materialized into Continuous variable column");
    }
    acc.preserved += populate_xy_mv_x_cells(xy, &mut mv, rows, 1);
    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&xy.data_sets, &mut mv, 1, 1);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

fn xy_row_has_unpaired_x_only(xy: &XyTable, row: usize) -> bool {
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { .. } => xy.x_cells.get(row).and_then(|s| s.first()).is_some_and(|c| c.excluded),
        XColumnMode::Numbers { .. } | XColumnMode::DateOrElapsedTime { .. } => xy.x_cells.get(row).and_then(|s| s.first()).is_some_and(is_occupied),
    }
}

fn count_xy_reps_mv_rows(xy: &XyTable, rows: usize, n: usize) -> Result<usize, TransformError> {
    let mut out_rows = 0_usize;
    for r in 0..rows {
        let mut any_y = false;
        for ds in &xy.data_sets {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                any_y = true;
                out_rows = out_rows
                    .checked_add(n)
                    .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables row count overflows") })?;
                if out_rows > MAX_ROWS {
                    validate_rows(out_rows)?;
                }
            }
        }
        if !any_y && xy_row_has_unpaired_x_only(xy, r) {
            out_rows = out_rows
                .checked_add(1)
                .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables row count overflows") })?;
            if out_rows > MAX_ROWS {
                validate_rows(out_rows)?;
            }
        }
    }
    Ok(out_rows)
}

fn convert_xy_reps_to_mv(xy: &XyTable, rows: usize, n: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let out_rows = count_xy_reps_mv_rows(xy, rows, n)?;
    validate_rows(out_rows)?;
    validate_cell_budget(out_rows, 4, 1, 0, "XY-to-MultipleVariables replicate reshape")?;
    let mut mv = MultipleVariablesTable::new(4, out_rows)?;
    if let [v0, v1, v2, v3] = mv.variables.as_mut_slice() {
        v0.title = non_empty_or(&xy.x_title, "X");
        v0.display_decimals = xy.x_display_decimals;
        v1.title = String::from("Group");
        v1.lock_role(VariableRole::Categorical);
        v2.title = String::from("Replicate");
        v3.title = String::from("Value");
    }

    if let Some(val_var) = mv.variables.get_mut(3) {
        val_var.display_decimals = resolve_stacked_display_decimals(&xy.data_sets, rows, n, acc);
    }
    let mut paired_y_rows = BTreeSet::new();
    let mut counted_x_rows = BTreeSet::new();
    let grp_labels: Vec<String> = xy.data_sets.iter().enumerate().map(|(c, ds)| non_empty_or(&ds.title, &default_column_label(c))).collect();
    warn_duplicate_populated_dataset_titles(&xy.data_sets, &grp_labels, rows, n, "XY series", "Group", acc);
    let mut out_r = 0_usize;

    for r in 0..rows {
        let x_cell = xy_materialized_x_cell(xy, r);
        for (c, ds) in xy.data_sets.iter().enumerate() {
            if let Some(row_cells) = ds.cells.get(r)
                && row_cells.iter().take(n).any(is_occupied)
            {
                paired_y_rows.insert(r);
                let grp_cell = Cell::text(grp_labels.get(c).cloned().unwrap_or_default());
                for s in 0..n {
                    let yc = row_cells.get(s).cloned().unwrap_or_default();
                    if is_occupied(&x_cell) && counted_x_rows.insert(r) {
                        acc.preserved += 1;
                    }
                    if let Some(title) = xy.row_titles.get(r)
                        && let Some(dst) = mv.row_titles.get_mut(out_r)
                    {
                        dst.clone_from(title);
                    }
                    set_mv_cell(&mut mv, 0, out_r, x_cell.clone());
                    set_mv_cell(&mut mv, 1, out_r, grp_cell.clone());
                    #[allow(clippy::cast_precision_loss)]
                    set_mv_cell(&mut mv, 2, out_r, Cell::number((s + 1) as f64));
                    if is_occupied(&yc) {
                        acc.preserved += 1;
                        acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(out_r, 3, 0));
                    }
                    set_mv_cell(&mut mv, 3, out_r, yc);
                    out_r += 1;
                }
            }
        }
    }

    // Preserve any occupied X-only row (including excluded GeneratedSequence X) not paired with Y.
    for r in 0..rows {
        if !paired_y_rows.contains(&r) && xy_row_has_unpaired_x_only(xy, r) {
            let x_cell = xy_materialized_x_cell(xy, r);
            acc.preserved += 1;
            if let Some(title) = xy.row_titles.get(r)
                && let Some(dst) = mv.row_titles.get_mut(out_r)
            {
                dst.clone_from(title);
            }
            set_mv_cell(&mut mv, 0, out_r, x_cell);
            out_r += 1;
        }
    }

    mv.row_titles_expanded = xy.row_titles_expanded || has_non_empty_title(&mv.row_titles);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }
    acc.warn("XY replicate subcolumns reshaped to tidy long (X, Group, Replicate, Value) variables");
    Ok(TableArchetype::MultipleVariables(mv))
}

pub(super) fn bounded_joined_title(left: &str, sep: &str, right: &str) -> String {
    if left.len().saturating_add(sep.len()).saturating_add(right.len()) <= MAX_TITLE_BYTES {
        return format!("{left}{sep}{right}");
    }
    let min_right = right.len().min(MAX_TITLE_BYTES / 2);
    let max_left = MAX_TITLE_BYTES.saturating_sub(sep.len()).saturating_sub(min_right);
    let l_cap = truncate_utf8_to_bytes(left, max_left);
    let rem_right = MAX_TITLE_BYTES.saturating_sub(l_cap.len()).saturating_sub(sep.len());
    let r_cap = truncate_utf8_to_bytes(right, rem_right);
    if l_cap.is_empty() { truncate_utf8_to_bytes(right, MAX_TITLE_BYTES).to_owned() } else { format!("{l_cap}{sep}{r_cap}") }
}

fn push_dataset_subcolumn_titles(data_sets: &[DataSetColumn], mode: SubcolumnMode, out: &mut Vec<String>) -> Result<(), TransformError> {
    let subs = mode.subcolumn_count();
    let labels = mode.subcolumn_labels();
    for src_ds in data_sets {
        for lbl in labels.iter().take(subs) {
            let t = if subs == 1 { src_ds.title.clone() } else { bounded_suffixed_str(&src_ds.title, &format!(" ({lbl})"), MAX_TITLE_BYTES) };
            validate_title(&t)?;
            out.push(t);
        }
    }
    Ok(())
}

fn collect_xy_wide_mv_titles(xy: &XyTable, x_subs: usize, total_vars: usize) -> Result<Vec<String>, TransformError> {
    let mut var_titles = Vec::with_capacity(total_vars);
    let x_base = non_empty_or(&xy.x_title, "X");
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        validate_title(&x_base)?;
        var_titles.push(x_base);
    } else {
        let x_labels = match &xy.x_mode {
            XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode.subcolumn_labels(),
            _ => vec![String::from("X")],
        };
        for x_lbl in x_labels.iter().take(x_subs) {
            let t = if x_subs == 1 { x_base.clone() } else { bounded_suffixed_str(&x_base, &format!(" ({x_lbl})"), MAX_TITLE_BYTES) };
            validate_title(&t)?;
            var_titles.push(t);
        }
    }
    push_dataset_subcolumn_titles(&xy.data_sets, xy.y_subcolumn_mode, &mut var_titles)?;
    Ok(var_titles)
}

fn populate_xy_mv_x_cells(xy: &XyTable, mv: &mut MultipleVariablesTable, rows: usize, x_subs: usize) -> usize {
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        for r in 0..rows {
            set_mv_cell(mv, 0, r, xy_materialized_x_cell(xy, r));
        }
        return 0;
    }
    let mut preserved = 0_usize;
    for s in 0..x_subs {
        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            if let Some(cell) = x_row.get(s) {
                set_mv_cell(mv, s, r, cell.clone());
                if is_occupied(cell) {
                    preserved += 1;
                }
            }
        }
    }
    preserved
}

fn convert_xy_wide_to_mv(xy: &XyTable, rows: usize, x_subs: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let x_var_count = if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) { 1 } else { x_subs };
    let y_subs = xy.y_subcolumn_mode.subcolumn_count();
    let total_vars = xy
        .data_sets
        .len()
        .checked_mul(y_subs)
        .and_then(|y_vars| x_var_count.checked_add(y_vars))
        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("XY-to-MultipleVariables column count overflows") })?;
    validate_data_sets(total_vars)?;
    validate_cell_budget(rows, total_vars, 1, 0, "XY-to-MultipleVariables wide reshape")?;

    let var_titles = collect_xy_wide_mv_titles(xy, x_subs, total_vars)?;
    let mut mv = MultipleVariablesTable::new(total_vars, rows)?;
    mv.row_titles = resized_titles(&xy.row_titles, rows);
    mv.row_titles_expanded = xy.row_titles_expanded;
    for (idx, t) in var_titles.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = t;
        }
    }

    acc.preserved += populate_xy_mv_x_cells(xy, &mut mv, rows, x_subs);
    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&xy.data_sets, &mut mv, x_var_count, y_subs);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }

    let x_sub_lossy = matches!(&xy.x_mode, XColumnMode::Numbers { subcolumn_mode } if *subcolumn_mode != SubcolumnMode::Single);
    let y_sub_lossy = xy.y_subcolumn_mode.is_pre_summarized() || matches!(xy.y_subcolumn_mode, SubcolumnMode::RawReplicates(n) if n >= 2);
    if x_sub_lossy || y_sub_lossy {
        acc.warn_lossy(format!(
            "XY subcolumn structure ({:?}) flattened into independent Continuous variables; summary/replicate semantics lost",
            xy.y_subcolumn_mode
        ));
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

pub(super) fn convert_mv_to_xy(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if part.cat_cols.len() == 1 && part.num_cols.len() >= 2 {
        return pivot_mv_grouped_xy(mv, &part, acc);
    }

    acc.drop_mv_columns(mv, part.cat_cols.iter().copied(), part.rows);

    let mut row_titles = resized_titles(&mv.row_titles, part.rows);
    if let [label_col] = part.label_cols.as_slice()
        && !has_non_empty_title(&row_titles)
    {
        fill_mv_label_row_titles(mv, *label_col, &mut row_titles, acc)?;
    } else {
        acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows);
    }

    if part.num_cols.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("MultipleVariables table has no numeric variables to map to XY") });
    }
    if acc.schema_lossy {
        acc.warn("Categorical/text variables cannot be represented directly in XY columns and will be dropped");
    }

    let y_count = if part.num_cols.len() == 1 { 1 } else { part.num_cols.len() - 1 };
    let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, SubcolumnMode::Single, y_count, part.rows)?;
    xy.row_titles = row_titles;
    xy.row_titles_expanded = has_non_empty_title(&xy.row_titles);

    match part.num_cols.as_slice() {
        &[yc] => {
            if let Some(y_var) = mv.variables.get(yc) {
                if let Some(dst_ds) = xy.data_sets.first_mut() {
                    dst_ds.title = y_var.title.clone();
                    dst_ds.display_decimals = y_var.display_decimals;
                }
                let row_titles_copy = xy.row_titles.clone();
                populate_generated_or_titled_x(&mut xy, &row_titles_copy, part.rows);
                for (r, cell) in y_var.cells.iter().enumerate().take(part.rows) {
                    if let Some(slot) = xy.data_sets.first_mut().and_then(|d| d.cells.get_mut(r)).and_then(|row| row.first_mut()) {
                        *slot = cell.clone();
                        acc.record_preserved(cell);
                    }
                    acc.map_coord(CellCoord::new(r, yc, 0), CellCoord::new(r, 0, 0));
                }
            }
            acc.warn("Single numeric variable mapped to Y with sequential X coordinates");
        }
        &[xc, ref y_cols @ ..] => {
            if let Some(x_var) = mv.variables.get(xc) {
                xy.x_title = x_var.title.clone();
                xy.x_display_decimals = x_var.display_decimals;
                let mut text_in_x = 0_usize;
                for (r, cell) in x_var.cells.iter().enumerate().take(part.rows) {
                    if let Some(slot) = xy.x_cells.get_mut(r).and_then(|row| row.first_mut())
                        && copy_mv_cell_to_xy_numeric(slot, cell, acc)
                    {
                        text_in_x += 1;
                    }
                }
                if text_in_x > 0 {
                    acc.warn_lossy(format!(
                        "X variable `{}` contains {text_in_x} non-numeric text cell(s) incompatible with numeric XY X coordinates",
                        x_var.title
                    ));
                }
            }
            for (yi, &yc) in y_cols.iter().enumerate() {
                if let Some(y_var) = mv.variables.get(yc) {
                    if let Some(dst_ds) = xy.data_sets.get_mut(yi) {
                        dst_ds.title = y_var.title.clone();
                        dst_ds.display_decimals = y_var.display_decimals;
                    }
                    for (r, cell) in y_var.cells.iter().enumerate().take(part.rows) {
                        if let Some(slot) = xy.data_sets.get_mut(yi).and_then(|d| d.cells.get_mut(r)).and_then(|row| row.first_mut()) {
                            *slot = cell.clone();
                            acc.record_preserved(cell);
                        }
                        acc.map_coord(CellCoord::new(r, yc, 0), CellCoord::new(r, yi, 0));
                    }
                }
            }
        }
        [] => {}
    }

    Ok(TableArchetype::Xy(xy))
}

fn copy_mv_cell_to_xy_numeric(dst: &mut Cell, src: &Cell, acc: &mut ConversionAcc) -> bool {
    match &src.value {
        CellValue::Text(s) if !s.trim().is_empty() => {
            acc.drop_cells(1);
            *dst = Cell { value: CellValue::Empty, excluded: src.excluded };
            true
        }
        _ => {
            *dst = src.clone();
            acc.record_preserved(src);
            false
        }
    }
}

fn pivot_mv_grouped_xy(mv: &MultipleVariablesTable, part: &MvPartition, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let Some(&group_col) = part.cat_cols.first() else {
        return Err(TransformError::InvalidSpec { message: String::from("grouped XY pivot requires a categorical grouping column") });
    };
    let Some((&x_col, rest_nums)) = part.num_cols.split_first() else {
        return Err(TransformError::InvalidSpec { message: String::from("grouped XY pivot requires numeric X and Y columns") });
    };
    let (rep_col, y_col, extra_nums) = split_replicate_and_value(mv, rest_nums);

    let mut extra_warnings = Vec::new();
    if acc.drop_mv_columns(mv, part.label_cols.iter().chain(extra_nums.iter()).copied(), part.rows) {
        extra_warnings.push(String::from("Extra numeric/label variables cannot fit in a single grouped XY pivot and will be dropped"));
    }

    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Xy { x_col, response_col: y_col, group_col: Some(group_col), replicate_col: rep_col },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

// ============================================================================
// Column <-> MultipleVariables
// ============================================================================

pub(super) fn convert_column_to_mv(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let subs = col.subcolumn_mode.subcolumn_count();
    let total_vars = col
        .data_sets
        .len()
        .checked_mul(subs)
        .ok_or_else(|| TransformError::InvalidSpec { message: String::from("Column-to-MultipleVariables column count overflows") })?;
    validate_data_sets(total_vars)?;
    validate_cell_budget(rows, total_vars, 1, 0, "Column-to-MultipleVariables reshape")?;

    let mut var_titles = Vec::with_capacity(total_vars);
    push_dataset_subcolumn_titles(&col.data_sets, col.subcolumn_mode, &mut var_titles)?;

    let mut mv = MultipleVariablesTable::new(total_vars, rows)?;
    mv.row_titles = resized_titles(&col.row_titles, rows);
    mv.row_titles_expanded = col.row_titles_expanded;
    for (idx, t) in var_titles.into_iter().enumerate() {
        if let Some(var) = mv.variables.get_mut(idx) {
            var.title = t;
        }
    }

    DataSetSubcolumnUnpacker::new(acc, rows).unpack_to_mv(&col.data_sets, &mut mv, 0, subs);
    for var in &mut mv.variables {
        var.refresh_inferred_role();
    }

    if col.subcolumn_mode.is_pre_summarized() {
        acc.warn_lossy(format!(
            "Pre-summarized {:?} subcolumns flattened into independent Continuous variables; summary moment semantics lost",
            col.subcolumn_mode
        ));
    }
    Ok(TableArchetype::MultipleVariables(mv))
}

pub(super) fn convert_mv_to_column(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if let (&[cat_col], &[num_col]) = (part.cat_cols.as_slice(), part.num_cols.as_slice())
        && mv.variables.len() == 2
    {
        return unstack_mv_to_column(mv, cat_col, num_col, part.rows, acc);
    }

    let mut col_tbl = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, mv.variables.len(), part.rows)?;
    col_tbl.row_titles = resized_titles(&mv.row_titles, part.rows);
    col_tbl.row_titles_expanded = mv.row_titles_expanded;
    let all_cols: Vec<usize> = (0..mv.variables.len()).collect();
    DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &all_cols, &mut col_tbl.data_sets);
    Ok(TableArchetype::Column(col_tbl))
}

fn unstack_mv_to_column(
    mv: &MultipleVariablesTable,
    grp_col: usize,
    val_col: usize,
    _rows: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Column { group_col: grp_col, response_col: val_col, subject_col: None, row_title_col: None },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, vec![String::from("Unstacked tidy (Group, Value) pairs into Column data sets")], pivot_out))
}

// ============================================================================
// Grouped <-> XY
// ============================================================================
