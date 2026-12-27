use curvebook_doc::{
    Cell, CellCoord, CellValue, ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, GroupedTable, MAX_DATA_SETS, MAX_TITLE_BYTES,
    MultipleVariablesTable, SubcolumnMode, TableArchetype, VariableRole, XColumnMode, XyTable, validate_data_sets, validate_title,
};

use crate::error::TransformError;
use crate::mv_pivot::{CoordFilter, MvPivotOptions, MvPivotPlan, execute_mv_pivot_filtered};
use crate::ops::bounded_suffixed_str;
use crate::sheet_helpers::{is_occupied, non_empty_or, set_dataset_cell, set_x_cell};

use super::helpers::{
    ConversionAcc, DataSetSubcolumnUnpacker, MvPartition, build_xy_row_titles, column_row_count, count_excluded_generated_x,
    fill_mv_label_row_titles, has_non_empty_title, require_non_empty_datasets, resized_titles, xy_materialized_x_cell, xy_row_count,
};
use super::to_mv::{bounded_joined_title, merge_mv_pivot_into_built};

pub(super) fn convert_column_to_grouped(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let target_mode = if col.subcolumn_mode == SubcolumnMode::Single { SubcolumnMode::RawReplicates(1) } else { col.subcolumn_mode };
    let mut grouped = GroupedTable::new(target_mode, col.data_sets.len(), rows)?;
    grouped.row_titles = resized_titles(&col.row_titles, rows);

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&col.data_sets, &mut grouped.data_sets, 0, 0, target_mode.subcolumn_count());
    if col.design_hint == ColumnDesignHint::UnpairedReplicates {
        acc.warn("Unpaired Column rows mapped 1:1 to Grouped row levels");
    }
    Ok(TableArchetype::Grouped(grouped))
}

pub(super) fn warn_grouped_metadata_loss(grp: &GroupedTable, include_row_spacing: bool, target_label: &str, acc: &mut ConversionAcc) {
    let loses_three_way = grp.three_way_grouping.is_some();
    let loses_spacing = include_row_spacing && grp.row_numeric_spacing.is_some();
    match (loses_three_way, loses_spacing) {
        (true, true) => acc.warn_lossy(format!(
            "Grouped three-way column grouping and numeric row spacing cannot be represented in {target_label} tables and will be discarded"
        )),
        (true, false) => {
            acc.warn_lossy(format!("Grouped three-way column grouping cannot be represented in {target_label} tables and will be discarded"))
        }
        (false, true) => acc.warn_lossy(format!("Grouped numeric row spacing cannot be represented in {target_label} tables and will be discarded")),
        (false, false) => {}
    }
}

pub(super) fn convert_grouped_to_column(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let cols = grp.data_sets.len();
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());

    match grp.subcolumn_mode {
        SubcolumnMode::Single | SubcolumnMode::RawReplicates(1) => {
            let hint =
                if has_non_empty_title(&grp.row_titles) { ColumnDesignHint::PairedRepeatedMeasures } else { ColumnDesignHint::UnpairedReplicates };
            let out = copy_grouped_direct_to_column(grp, hint, SubcolumnMode::Single, rows, acc)?;
            warn_grouped_metadata_loss(grp, true, "Column", acc);
            Ok(TableArchetype::Column(out))
        }
        SubcolumnMode::RawReplicates(n) => convert_grouped_multi_rep_to_column(grp, cols, rows, n, acc),
        SubcolumnMode::MeanSdN
        | SubcolumnMode::MeanSemN
        | SubcolumnMode::MeanCvN
        | SubcolumnMode::MeanSd
        | SubcolumnMode::MeanSem
        | SubcolumnMode::MeanLowHigh
        | SubcolumnMode::UpperLowerLimits
        | SubcolumnMode::MedianIqr => {
            let out = copy_grouped_direct_to_column(grp, ColumnDesignHint::PrecomputedError, grp.subcolumn_mode, rows, acc)?;
            warn_grouped_metadata_loss(grp, true, "Column", acc);
            Ok(TableArchetype::Column(out))
        }
    }
}

fn copy_grouped_direct_to_column(
    grp: &GroupedTable,
    hint: ColumnDesignHint,
    mode: SubcolumnMode,
    rows: usize,
    acc: &mut ConversionAcc,
) -> Result<ColumnTable, TransformError> {
    let mut out = ColumnTable::new_with_subcolumns(hint, mode, grp.data_sets.len(), rows)?;
    out.row_titles = resized_titles(&grp.row_titles, rows);
    out.row_titles_expanded = has_non_empty_title(&out.row_titles);
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&grp.data_sets, &mut out.data_sets, 0, 0, mode.subcolumn_count());
    Ok(out)
}

fn build_grouped_truncated_column(
    grp: &GroupedTable,
    rows: usize,
    warning: String,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, grp.data_sets.len(), rows)?;
    out.row_titles = resized_titles(&grp.row_titles, rows);
    DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(&grp.data_sets, &mut out.data_sets, 0);
    acc.warn_lossy(warning);
    warn_grouped_metadata_loss(grp, true, "Column", acc);
    Ok(TableArchetype::Column(out))
}

fn convert_grouped_multi_rep_to_column(
    grp: &GroupedTable,
    cols: usize,
    rows: usize,
    n: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    if rows <= 1 {
        let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, cols, n)?;
        for (c, src_ds) in grp.data_sets.iter().enumerate() {
            if let Some(dst_ds) = out.data_sets.get_mut(c) {
                dst_ds.title = src_ds.title.clone();
                dst_ds.display_decimals = src_ds.display_decimals;
            }
            if let Some(row_cells) = src_ds.cells.first() {
                stack_replicates_into_column(&mut out.data_sets, row_cells, c, (0, c), n, acc);
            }
        }
        acc.warn("Grouped replicate subcolumns stacked vertically down Column rows");
        warn_grouped_metadata_loss(grp, true, "Column", acc);
        return Ok(TableArchetype::Column(out));
    }

    if let Some(total_cols) = cols.checked_mul(rows)
        && total_cols <= MAX_DATA_SETS
    {
        let mut expanded_titles = Vec::with_capacity(total_cols);
        for src_ds in &grp.data_sets {
            for r in 0..rows {
                let row_lbl = grp.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty());
                let title = match row_lbl {
                    Some(lbl) => bounded_joined_title(&src_ds.title, " - ", lbl),
                    None => bounded_suffixed_str(&src_ds.title, &format!(" - Row {}", r + 1), MAX_TITLE_BYTES),
                };
                validate_title(&title)?;
                expanded_titles.push(title);
            }
        }
        let mut out = ColumnTable::new_with_subcolumns(ColumnDesignHint::UnpairedReplicates, SubcolumnMode::Single, total_cols, n)?;
        for (c, src_ds) in grp.data_sets.iter().enumerate() {
            for r in 0..rows {
                let dst_col = c * rows + r;
                if let Some(dst_ds) = out.data_sets.get_mut(dst_col) {
                    if let Some(title) = expanded_titles.get(dst_col) {
                        dst_ds.title = title.clone();
                    }
                    dst_ds.display_decimals = src_ds.display_decimals;
                }
                if let Some(row_cells) = src_ds.cells.get(r) {
                    stack_replicates_into_column(&mut out.data_sets, row_cells, dst_col, (r, c), n, acc);
                }
            }
        }
        acc.warn("Grouped (Row x Column) cells expanded into Column groups with stacked replicates");
        warn_grouped_metadata_loss(grp, true, "Column", acc);
        return Ok(TableArchetype::Column(out));
    }

    // Exceeds MAX_DATA_SETS if expanded; fall back to keeping subcolumn 0 only (lossy).
    build_grouped_truncated_column(grp, rows, format!("Expanded column count exceeds {MAX_DATA_SETS}; truncated replicate subcolumns beyond Y1"), acc)
}

fn stack_replicates_into_column(
    dst: &mut [DataSetColumn],
    row_cells: &[Cell],
    dst_col: usize,
    src_rc: (usize, usize),
    n: usize,
    acc: &mut ConversionAcc,
) {
    let (src_r, src_c) = src_rc;
    for s in 0..n {
        if let Some(cell) = row_cells.get(s) {
            set_dataset_cell(dst, dst_col, s, 0, cell.clone());
            acc.map_coord(CellCoord::new(src_r, src_c, s), CellCoord::new(s, dst_col, 0));
            acc.record_preserved(cell);
        }
    }
}

// ============================================================================
// Column <-> XY
// ============================================================================

pub(super) fn convert_column_to_xy(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    let cols = col.data_sets.len();
    let rows = column_row_count(&col.data_sets, col.row_titles.len());
    let subs = col.subcolumn_mode.subcolumn_count();

    if cols == 1 {
        let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, col.subcolumn_mode, 1, rows)?;
        xy.row_titles = resized_titles(&col.row_titles, rows);
        xy.row_titles_expanded = col.row_titles_expanded;
        populate_generated_or_titled_x(&mut xy, &col.row_titles, rows);
        DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(col.data_sets.get(..1).unwrap_or_default(), &mut xy.data_sets, 0, 0, subs);
        acc.warn("Single Column series mapped to Y with sequential/parsed X coordinates");
        return Ok(TableArchetype::Xy(xy));
    }

    let Some((first_ds, rest_ds)) = col.data_sets.split_first() else {
        return Err(TransformError::InvalidSpec { message: String::from("Column table has no data columns") });
    };
    let x_mode = XColumnMode::Numbers { subcolumn_mode: col.subcolumn_mode };
    let mut xy = XyTable::new_with_x_mode(x_mode, col.subcolumn_mode, cols - 1, rows)?;
    xy.x_title = first_ds.title.clone();
    xy.x_display_decimals = first_ds.display_decimals;
    xy.row_titles = resized_titles(&col.row_titles, rows);
    xy.row_titles_expanded = col.row_titles_expanded;

    let mut text_in_x = 0_usize;
    for (r, row_cells) in first_ds.cells.iter().enumerate().take(rows) {
        for s in 0..subs {
            if let Some(cell) = row_cells.get(s) {
                match &cell.value {
                    CellValue::Text(txt) if !txt.trim().is_empty() => {
                        text_in_x += 1;
                        acc.dropped += 1;
                        set_x_cell(&mut xy, r, s, Cell { value: CellValue::Empty, excluded: cell.excluded });
                    }
                    _ => {
                        set_x_cell(&mut xy, r, s, cell.clone());
                        acc.record_preserved(cell);
                    }
                }
            }
        }
    }
    if text_in_x > 0 {
        acc.warn_lossy(format!("Column 0 contains {text_in_x} non-numeric text cell(s) incompatible with numeric XY X coordinates"));
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(rest_ds, &mut xy.data_sets, 1, 0, subs);
    Ok(TableArchetype::Xy(xy))
}

pub(super) fn populate_generated_or_titled_x(xy: &mut XyTable, row_titles: &[String], rows: usize) {
    let parsed: Vec<Option<f64>> =
        (0..rows).map(|r| row_titles.get(r).and_then(|s| s.trim().parse::<f64>().ok()).filter(|v| v.is_finite())).collect();
    let all_numeric = has_non_empty_title(row_titles)
        && row_titles.iter().enumerate().all(|(r, s)| s.trim().is_empty() || parsed.get(r).copied().flatten().is_some());
    for (r, row_x) in xy.x_cells.iter_mut().enumerate().take(rows) {
        if let Some(slot) = row_x.first_mut() {
            if all_numeric {
                *slot = parsed.get(r).copied().flatten().map_or_else(Cell::empty, Cell::number);
            } else {
                #[allow(clippy::cast_precision_loss)]
                {
                    *slot = Cell::number((r + 1) as f64);
                }
            }
        }
    }
}

pub(super) fn convert_xy_to_column(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let y_cols = xy.data_sets.len();

    if let SubcolumnMode::RawReplicates(n) = xy.y_subcolumn_mode
        && n >= 2
    {
        return convert_xy_replicates_to_column(xy, rows, y_cols, n, acc);
    }
    if xy.y_subcolumn_mode.is_pre_summarized() {
        return convert_xy_parametric_to_column(xy, rows, y_cols, acc);
    }

    acc.schema_lossy |= xy.x_mode.subcolumn_count() > 1;
    let mut col = init_xy_to_column_table(xy, 1 + y_cols, rows, acc)?;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 1, 1);
    Ok(TableArchetype::Column(col))
}

fn init_xy_to_column_table(xy: &XyTable, total_cols: usize, rows: usize, acc: &mut ConversionAcc) -> Result<ColumnTable, TransformError> {
    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PairedRepeatedMeasures, SubcolumnMode::Single, total_cols, rows)?;
    col.row_titles = resized_titles(&xy.row_titles, rows);
    col.row_titles_expanded = xy.row_titles_expanded;
    if let Some(first_ds) = col.data_sets.first_mut() {
        first_ds.title = xy.x_title.clone();
        first_ds.display_decimals = xy.x_display_decimals;
    }
    copy_xy_x_into_column0(xy, &mut col, rows, acc);
    Ok(col)
}

fn convert_xy_replicates_to_column(
    xy: &XyTable,
    rows: usize,
    y_cols: usize,
    n: usize,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let needed = y_cols.checked_mul(n).and_then(|v| v.checked_add(1));
    if needed.is_none_or(|tot| tot > MAX_DATA_SETS) {
        return convert_xy_lossy_single_column(xy, rows, y_cols, acc);
    }
    let mut expanded_titles = Vec::with_capacity(y_cols * n);
    for src_ds in &xy.data_sets {
        for s in 0..n {
            let title = bounded_suffixed_str(&src_ds.title, &format!(" (Y{})", s + 1), MAX_TITLE_BYTES);
            validate_title(&title)?;
            expanded_titles.push(title);
        }
    }

    acc.schema_lossy |= xy.x_mode.subcolumn_count() > 1;
    acc.warn("XY replicate subcolumns expanded into individual Column columns");
    let mut col = init_xy_to_column_table(xy, 1 + y_cols * n, rows, acc)?;

    for (c, src_ds) in xy.data_sets.iter().enumerate() {
        for s in 0..n {
            let title_idx = c * n + s;
            let dst_c = 1 + title_idx;
            if let Some(title) = expanded_titles.get(title_idx)
                && let Some(dst_ds) = col.data_sets.get_mut(dst_c)
            {
                dst_ds.title = title.clone();
            }
            for (r, row_cells) in src_ds.cells.iter().enumerate().take(rows) {
                if let Some(cell) = row_cells.get(s) {
                    set_dataset_cell(&mut col.data_sets, dst_c, r, 0, cell.clone());
                    acc.map_coord(CellCoord::new(r, c, s), CellCoord::new(r, dst_c, 0));
                    acc.record_preserved(cell);
                }
            }
        }
    }

    Ok(TableArchetype::Column(col))
}

fn convert_xy_parametric_to_column(xy: &XyTable, rows: usize, y_cols: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let y_subs = xy.y_subcolumn_mode.subcolumn_count();

    if let XColumnMode::Numbers { subcolumn_mode } = &xy.x_mode
        && *subcolumn_mode == xy.y_subcolumn_mode
    {
        let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, xy.y_subcolumn_mode, 1 + y_cols, rows)?;
        col.row_titles = resized_titles(&xy.row_titles, rows);
        col.row_titles_expanded = xy.row_titles_expanded;
        if let Some(first_ds) = col.data_sets.first_mut() {
            first_ds.title = xy.x_title.clone();
            first_ds.display_decimals = xy.x_display_decimals;
        }

        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            for s in 0..y_subs {
                if let Some(cell) = x_row.get(s) {
                    set_dataset_cell(&mut col.data_sets, 0, r, s, cell.clone());
                    acc.record_preserved(cell);
                }
            }
        }
        DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 1, y_subs);
        return Ok(TableArchetype::Column(col));
    }

    // X does not carry matching (Mean, Spread, N) subcolumns: place only Y arms in PrecomputedError
    // columns and promote active X coordinates into row_titles so column analyses never fail with
    // MissingSpread on a half-populated X column.
    let xy_rows = build_xy_row_titles(xy, rows)?;
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Column row titles"));
        }
    } else {
        for (r, x_val) in xy_rows.spacing.iter().enumerate() {
            let has_explicit = xy.row_titles.get(r).is_some_and(|s| !s.trim().is_empty());
            let skip_first = !has_explicit && x_val.is_some();
            if let Some(row) = xy.x_cells.get(r) {
                acc.dropped += row.iter().skip(usize::from(skip_first)).filter(|c| is_occupied(c)).count();
            }
        }
    }

    let mut col = ColumnTable::new_with_subcolumns(ColumnDesignHint::PrecomputedError, xy.y_subcolumn_mode, y_cols, rows)?;
    col.row_titles_expanded = has_non_empty_title(&xy_rows.titles);
    col.row_titles = xy_rows.titles;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut col.data_sets, 0, 0, y_subs);
    acc.warn_lossy("XY X values moved to Column row titles (numeric X spacing dropped to preserve valid PrecomputedError Y columns)");
    Ok(TableArchetype::Column(col))
}

fn convert_xy_lossy_single_column(xy: &XyTable, rows: usize, y_cols: usize, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    acc.warn_lossy(format!(
        "Expanded column count for {:?} exceeds {MAX_DATA_SETS}; subcolumns beyond subcolumn 0 will be dropped",
        xy.y_subcolumn_mode
    ));
    let mut col = init_xy_to_column_table(xy, 1 + y_cols, rows, acc)?;
    DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(&xy.data_sets, &mut col.data_sets, 1);
    Ok(TableArchetype::Column(col))
}

fn copy_xy_x_into_column0(xy: &XyTable, col: &mut ColumnTable, rows: usize, acc: &mut ConversionAcc) {
    match &xy.x_mode {
        XColumnMode::GeneratedSequence { .. } => {
            for r in 0..rows {
                set_dataset_cell(&mut col.data_sets, 0, r, 0, xy_materialized_x_cell(xy, r));
            }
            acc.warn("Generated X sequence materialized into static Column 0 values");
        }
        XColumnMode::DateOrElapsedTime { .. } | XColumnMode::Numbers { .. } => {
            let mut dropped_x_subs = 0_usize;
            for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
                for (s, cell) in x_row.iter().enumerate() {
                    if s == 0 {
                        set_dataset_cell(&mut col.data_sets, 0, r, 0, cell.clone());
                        acc.record_preserved(cell);
                    } else if is_occupied(cell) {
                        acc.dropped += 1;
                        dropped_x_subs += 1;
                    }
                }
            }
            if dropped_x_subs > 0 {
                acc.warn(format!("Dropped {dropped_x_subs} X error subcolumn cell(s) unsupported by Column tables"));
            }
        }
    }
}

// ============================================================================
// Grouped <-> MultipleVariables
// ============================================================================

pub(super) fn convert_grouped_to_xy(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let rows = column_row_count(&grp.data_sets, grp.row_titles.len());
    let mut xy =
        XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single }, grp.subcolumn_mode, grp.data_sets.len(), rows)?;
    xy.x_title = non_empty_or(&grp.row_factor_title, "X");
    xy.row_titles = resized_titles(&grp.row_titles, rows);
    xy.row_titles_expanded = has_non_empty_title(&xy.row_titles);

    if let Some(spacing) = &grp.row_numeric_spacing {
        for r in 0..rows {
            set_x_cell(&mut xy, r, 0, spacing.get(r).and_then(|&v| v).filter(|v| v.is_finite()).map_or_else(Cell::empty, Cell::number));
        }
    } else {
        populate_generated_or_titled_x(&mut xy, &grp.row_titles, rows);
        acc.warn("Grouped row factor mapped to parsed or sequential X coordinates");
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&grp.data_sets, &mut xy.data_sets, 0, 0, grp.subcolumn_mode.subcolumn_count());
    warn_grouped_metadata_loss(grp, false, "XY", acc);
    Ok(TableArchetype::Xy(xy))
}

pub(super) fn convert_xy_to_grouped(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let target_mode = if xy.y_subcolumn_mode == SubcolumnMode::Single { SubcolumnMode::RawReplicates(1) } else { xy.y_subcolumn_mode };
    let xy_rows = build_xy_row_titles(xy, rows)?;

    let mut grouped = GroupedTable::new(target_mode, xy.data_sets.len(), rows)?;
    grouped.row_factor_title = non_empty_or(&xy.x_title, "Row Factor");
    grouped.row_titles = xy_rows.titles;
    grouped.row_numeric_spacing = Some(xy_rows.spacing);

    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Grouped row spacing"));
        }
    } else {
        let mut dropped_x_primary = 0_usize;
        let mut dropped_x_subs = 0_usize;
        for x_row in xy.x_cells.iter().take(rows) {
            for (s, cell) in x_row.iter().enumerate() {
                if !is_occupied(cell) {
                    continue;
                }
                if s == 0 && cell.active_number().is_some() {
                    acc.preserved += 1;
                } else {
                    acc.drop_cells(1);
                    if s > 0 {
                        dropped_x_subs += 1;
                    } else {
                        dropped_x_primary += 1;
                    }
                }
            }
        }
        if dropped_x_primary > 0 {
            acc.warn(format!("Dropped {dropped_x_primary} excluded or non-numeric X cell(s) unsupported by Grouped row spacing"));
        }
        if dropped_x_subs > 0 {
            acc.warn(format!("Dropped {dropped_x_subs} X error subcolumn cell(s) unsupported by Grouped row spacing"));
        }
    }

    DataSetSubcolumnUnpacker::new(acc, rows).copy_direct(&xy.data_sets, &mut grouped.data_sets, 0, 0, target_mode.subcolumn_count());
    Ok(TableArchetype::Grouped(grouped))
}

// ============================================================================
// * -> Contingency
// ============================================================================

pub(super) fn convert_column_to_contingency(col: &ColumnTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&col.data_sets, "Column table has no data columns")?;
    build_contingency_from_datasets(&col.data_sets, &col.row_titles, None, None, acc)
}

pub(super) fn convert_grouped_to_contingency(grp: &GroupedTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&grp.data_sets, "Grouped table has no data columns")?;
    let archetype = build_contingency_from_datasets(
        &grp.data_sets,
        &grp.row_titles,
        Some(grp.row_factor_title.as_str()),
        Some(grp.column_factor_title.as_str()),
        acc,
    )?;
    warn_grouped_metadata_loss(grp, true, "Contingency", acc);
    Ok(archetype)
}

fn build_contingency_from_datasets(
    data_sets: &[DataSetColumn],
    row_titles: &[String],
    row_factor: Option<&str>,
    col_factor: Option<&str>,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let rows = column_row_count(data_sets, row_titles.len());
    let mut cont = ContingencyTable::new(data_sets.len(), rows)?;
    cont.row_titles = resized_titles(row_titles, rows);
    if let Some(rf) = row_factor {
        cont.row_factor_title = non_empty_or(rf, "Outcome / Exposure");
    }
    if let Some(cf) = col_factor {
        cont.column_factor_title = non_empty_or(cf, "Group");
    }

    if DataSetSubcolumnUnpacker::new(acc, rows).copy_primary_only(data_sets, &mut cont.data_sets, 0) {
        acc.warn_lossy("Extra subcolumns beyond primary value column cannot be stored in Contingency count cells and were dropped");
    }
    cont.validate_counts()?;
    Ok(TableArchetype::Contingency(cont))
}

pub(super) fn convert_xy_to_contingency(xy: &XyTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    require_non_empty_datasets(&xy.data_sets, "XY table has no Y data columns")?;
    let rows = xy_row_count(xy);
    let xy_rows = build_xy_row_titles(xy, rows)?;

    let archetype = build_contingency_from_datasets(&xy.data_sets, &xy_rows.titles, Some(xy.x_title.as_str()), None, acc)?;
    if xy_rows.x_used_as_label {
        acc.warn_lossy("XY X values converted to Contingency row labels (numeric X spacing dropped)");
    } else if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) && rows > 0 {
        acc.warn_lossy("XY generated X sequence cannot be represented in Contingency tables and will be discarded");
    }
    if matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. }) {
        let excluded_gen_x = count_excluded_generated_x(xy, rows);
        if excluded_gen_x > 0 {
            acc.drop_cells(excluded_gen_x);
            acc.warn_lossy(format!("Dropped {excluded_gen_x} excluded generated X value(s) unsupported by Contingency row labels"));
        }
    } else {
        let mut x_primary_dropped = 0_usize;
        let mut x_extra = 0_usize;
        for (r, x_row) in xy.x_cells.iter().enumerate().take(rows) {
            for (s, cell) in x_row.iter().enumerate() {
                if !is_occupied(cell) {
                    continue;
                }
                let mapped_to_label = s == 0 && xy.row_titles.get(r).is_none_or(|t| t.trim().is_empty()) && cell.active_number().is_some();
                if !mapped_to_label {
                    acc.drop_cells(1);
                    if s > 0 {
                        x_extra += 1;
                    } else {
                        x_primary_dropped += 1;
                    }
                }
            }
        }
        if x_primary_dropped > 0 {
            acc.warn(format!(
                "Dropped {x_primary_dropped} X cell(s) (excluded, non-numeric, or overridden by row titles) unsupported by Contingency row labels"
            ));
        }
        if x_extra > 0 {
            acc.warn(format!("Dropped {x_extra} X subcolumn cell(s) unsupported by Contingency row labels"));
        }
    }

    Ok(archetype)
}

pub(super) fn convert_mv_to_contingency(mv: &MultipleVariablesTable, acc: &mut ConversionAcc<'_>) -> Result<TableArchetype, TransformError> {
    let part = MvPartition::from_table(mv)?;
    if let &[cat0, cat1] = part.cat_cols.as_slice()
        && mv.variables.get(cat0).is_some_and(|v| v.role == VariableRole::Categorical)
        && mv.variables.get(cat1).is_some_and(|v| v.role == VariableRole::Categorical)
    {
        if part.num_cols.is_empty() {
            return crosstab_mv_to_contingency(mv, &part, None, acc);
        }
        if let &[count_col] = part.num_cols.as_slice()
            && mv.variables.len() == 3 + part.label_cols.len()
        {
            return crosstab_mv_to_contingency(mv, &part, Some(count_col), acc);
        }
    }

    let label_col =
        part.label_cols.first().copied().filter(|_| part.label_cols.len() == 1 && !part.num_cols.is_empty() && !has_non_empty_title(&mv.row_titles));
    let data_indices: Vec<usize> = (0..mv.variables.len()).filter(|&i| Some(i) != label_col).collect();
    if data_indices.is_empty() {
        return Err(TransformError::InvalidSpec {
            message: String::from("MultipleVariables table has no count variables to convert to Contingency"),
        });
    }
    validate_data_sets(data_indices.len())?;

    let mut cont = ContingencyTable::new(data_indices.len(), part.rows)?;
    if let Some(lc) = label_col {
        let label_title = mv.variables.get(lc).map_or("", |v| v.title.as_str());
        cont.row_factor_title = non_empty_or(label_title, "Outcome / Exposure");
        fill_mv_label_row_titles(mv, lc, &mut cont.row_titles, acc)?;
    } else {
        cont.row_titles = resized_titles(&mv.row_titles, part.rows);
    }

    DataSetSubcolumnUnpacker::new(acc, part.rows).copy_mv_vars_to_datasets(mv, &data_indices, &mut cont.data_sets);
    cont.validate_counts()?;
    Ok(TableArchetype::Contingency(cont))
}

fn crosstab_mv_to_contingency(
    mv: &MultipleVariablesTable,
    part: &MvPartition,
    count_col: Option<usize>,
    acc: &mut ConversionAcc<'_>,
) -> Result<TableArchetype, TransformError> {
    let [row_fac_col, col_fac_col, ..] = part.cat_cols.as_slice() else {
        return Err(TransformError::InvalidSpec { message: String::from("Contingency cross-tabulation requires 2 categorical columns") });
    };
    let (row_fac_col, col_fac_col) = (*row_fac_col, *col_fac_col);
    let mut extra_warnings = Vec::new();
    if acc.drop_mv_columns(mv, part.label_cols.iter().copied(), part.rows) {
        extra_warnings.push(String::from("Label variable(s) cannot be represented in Contingency cross-tabulation and will be dropped"));
    }
    let pivot_out = execute_mv_pivot_filtered(
        mv,
        MvPivotPlan::Contingency { row_factor_col: row_fac_col, col_factor_col: col_fac_col, count_col },
        &MvPivotOptions::default(),
        CoordFilter::Only(acc.tracked),
    )?;
    Ok(merge_mv_pivot_into_built(acc, extra_warnings, pivot_out))
}

// ============================================================================
// Shared cell/title/X helpers
// ============================================================================
