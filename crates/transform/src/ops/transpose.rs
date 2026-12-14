//! Data-table transposition across CurveBook archetypes.

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, CellValue, ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, GroupedTable,
    MultipleVariablesTable, PartsOfWholeTable, PlateCellOrigin, ReplicateStacking, ResultCell, SubcolumnMode, SummaryModeRefusalReason,
    TableArchetype, TableKind, VariableColumn, XyTable, default_column_label, transpose_cell_grid, validate_data_sets, validate_rows,
};

use super::{TransformContext, TransformOutput, build_summary_tab};
use crate::error::TransformError;
use crate::import::validate_cell_budget;

/// Transpose rows and data-set columns using [`curvebook_doc::transpose_cell_grid`].
pub fn execute_transpose(source: &DataSheet, swap_titles: bool, ctx: &TransformContext<'_>) -> Result<TransformOutput, TransformError> {
    let (id, title) = ctx.derived_ids(source, "transpose", "Transposed");
    let (archetype, warnings) = transpose_archetype(&source.archetype, swap_titles)?;
    let mut out = DataSheet::new(id, title, archetype)?;
    out.exclusion_notes = remap_transposed_exclusion_notes(source);
    out.prune_stale_exclusion_notes();
    out.plate_well_origins = remap_transposed_plate_well_origins(source);
    out.prune_stale_plate_well_origins();
    out.archetype.validate()?;

    let summary_tab = build_summary_tab(
        "Transpose summary",
        vec![
            ("Output rows", ResultCell::Number { value: out.archetype.row_count() as f64, prefix: None, units: None }),
            ("Output columns", ResultCell::Number { value: out.archetype.column_count() as f64, prefix: None, units: None }),
            ("Swapped titles", ResultCell::Boolean(swap_titles)),
        ],
        warnings.clone(),
    );
    Ok(TransformOutput { data_sheet: out, summary_tab, scalars: Vec::new(), warnings })
}

fn remap_transposed_exclusion_notes(source: &DataSheet) -> Vec<CellExclusionNote> {
    if source.exclusion_notes.is_empty() {
        return Vec::new();
    }
    let src_rows = source.archetype.row_count();
    let src_cols = source.archetype.column_count();
    let xy_rep_stride = match &source.archetype {
        TableArchetype::Xy(t) => match t.y_subcolumn_mode {
            SubcolumnMode::RawReplicates(n) if n >= 2 => Some(n),
            _ => None,
        },
        _ => None,
    };
    let mut out: Vec<CellExclusionNote> = source
        .exclusion_notes
        .iter()
        .filter_map(|note| {
            if note.coord.col >= src_cols || note.coord.row >= src_rows {
                return None;
            }
            let new_coord = if let Some(stride) = xy_rep_stride {
                if note.coord.subcol >= stride {
                    return None;
                }
                let new_row = note.coord.col.checked_mul(stride)?.checked_add(note.coord.subcol)?;
                CellCoord::new(new_row, note.coord.row, 0)
            } else {
                CellCoord::new(note.coord.col, note.coord.row, note.coord.subcol)
            };
            Some(CellExclusionNote {
                coord: new_coord,
                reason_tag: note.reason_tag.clone(),
                note: note.note.clone(),
                timestamp_utc: note.timestamp_utc.clone(),
            })
        })
        .collect();
    out.sort_by_key(|n| n.coord);
    out
}

fn remap_transposed_plate_well_origins(source: &DataSheet) -> Vec<PlateCellOrigin> {
    if source.plate_well_origins.is_empty() {
        return Vec::new();
    }
    let src_rows = source.archetype.row_count();
    let src_cols = source.archetype.column_count();
    let xy_rep_stride = match &source.archetype {
        TableArchetype::Xy(t) => match t.y_subcolumn_mode {
            SubcolumnMode::RawReplicates(n) if n >= 2 => Some(n),
            _ => None,
        },
        _ => None,
    };

    let mut out: Vec<PlateCellOrigin> = source
        .plate_well_origins
        .iter()
        .filter_map(|origin| {
            if origin.coord.col >= src_cols || origin.coord.row >= src_rows {
                return None;
            }
            let new_coord = if let Some(stride) = xy_rep_stride {
                if origin.coord.subcol >= stride {
                    return None;
                }
                let new_row = origin.coord.col.checked_mul(stride)?.checked_add(origin.coord.subcol)?;
                CellCoord::new(new_row, origin.coord.row, 0)
            } else {
                CellCoord::new(origin.coord.col, origin.coord.row, origin.coord.subcol)
            };
            Some(PlateCellOrigin { coord: new_coord, well: origin.well.clone() })
        })
        .collect();
    out.sort_by_key(|o| o.coord);
    out.dedup_by_key(|o| o.coord);
    out
}

fn transpose_archetype(arch: &TableArchetype, swap_titles: bool) -> Result<(TableArchetype, Vec<String>), TransformError> {
    arch.validate()?;
    if arch.row_count() == 0 || arch.column_count() == 0 {
        return Err(TransformError::InvalidInput { message: String::from("cannot transpose a table with 0 rows or 0 columns") });
    }
    match arch {
        TableArchetype::Column(t) => {
            if t.subcolumn_mode != SubcolumnMode::Single {
                return Err(TransformError::UnsupportedSubcolumnMode {
                    operation: "Transform: Transpose (Column)",
                    table_kind: TableKind::Column,
                    mode: t.subcolumn_mode,
                    reason: SummaryModeRefusalReason::UnsupportedSummaryMode.message(),
                });
            }
            let tc = transpose_single_columns(&t.data_sets, &t.row_titles, swap_titles)?;
            let row_titles_expanded = !tc.row_titles.iter().all(String::is_empty);
            let out = ColumnTable {
                design_hint: t.design_hint,
                subcolumn_mode: SubcolumnMode::Single,
                row_titles: tc.row_titles,
                row_titles_expanded,
                data_sets: tc.data_sets,
            };
            out.validate()?;
            Ok((TableArchetype::Column(out), Vec::new()))
        }
        TableArchetype::Contingency(t) => {
            let tc = transpose_single_columns(&t.data_sets, &t.row_titles, swap_titles)?;
            let out = ContingencyTable {
                row_factor_title: t.column_factor_title.clone(),
                column_factor_title: t.row_factor_title.clone(),
                row_titles: tc.row_titles,
                data_sets: tc.data_sets,
            };
            out.validate()?;
            Ok((TableArchetype::Contingency(out), Vec::new()))
        }
        TableArchetype::PartsOfWhole(t) => {
            let tc = transpose_single_columns(&t.data_sets, &t.slice_labels, swap_titles)?;
            let out = PartsOfWholeTable { slice_labels: tc.row_titles, data_sets: tc.data_sets };
            out.validate()?;
            Ok((TableArchetype::PartsOfWhole(out), Vec::new()))
        }
        TableArchetype::MultipleVariables(mv) => Ok((transpose_multivariate(mv, swap_titles)?, Vec::new())),
        TableArchetype::Grouped(t) => Ok((transpose_grouped(t, swap_titles)?, Vec::new())),
        TableArchetype::Xy(t) => transpose_xy(t, swap_titles),
        TableArchetype::Survival(_) | TableArchetype::Nested(_) => {
            Err(TransformError::IncompatibleTable { operation: "Transpose", kind: arch.kind() })
        }
    }
}

struct TransposedColumns {
    data_sets: Vec<DataSetColumn>,
    row_titles: Vec<String>,
}

fn transpose_subcolumn_datasets(
    data_sets: &[DataSetColumn],
    row_titles: &[String],
    subs: usize,
    swap_titles: bool,
) -> Result<TransposedColumns, TransformError> {
    let rows = data_sets.first().map_or(row_titles.len(), DataSetColumn::row_count);
    let cols = data_sets.len();
    let new_rows = cols;
    let new_cols = rows;
    validate_rows(new_rows)?;
    validate_data_sets(new_cols)?;
    validate_cell_budget(new_rows, new_cols, subs, 0, "transpose")?;

    let mut sub_grids = Vec::with_capacity(subs);
    for s in 0..subs {
        let mut grid = vec![vec![Cell::empty(); cols]; rows];
        for (c, ds) in data_sets.iter().enumerate() {
            for (r, row_cells) in ds.cells.iter().enumerate() {
                if let Some(cell) = row_cells.get(s)
                    && let Some(slot) = grid.get_mut(r).and_then(|gr| gr.get_mut(c))
                {
                    *slot = cell.clone();
                }
            }
        }
        sub_grids.push(transpose_cell_grid(&grid));
    }

    let new_col_titles: Vec<String> = if swap_titles {
        (0..new_cols).map(|c| row_titles.get(c).cloned().unwrap_or_else(|| default_column_label(c))).collect()
    } else {
        (0..new_cols).map(default_column_label).collect()
    };
    let new_row_titles: Vec<String> = if new_cols == 0 {
        Vec::new()
    } else if swap_titles {
        data_sets.iter().map(|ds| ds.title.clone()).collect()
    } else {
        vec![String::new(); new_rows]
    };

    let mut out_sets = Vec::with_capacity(new_cols);
    for c in 0..new_cols {
        let title = new_col_titles.get(c).cloned().unwrap_or_else(|| default_column_label(c));
        let mut ds = DataSetColumn::new(title, new_rows, subs)?;
        for (r, row_cells) in ds.cells.iter_mut().enumerate().take(new_rows) {
            for (s, sub_grid) in sub_grids.iter().enumerate().take(subs) {
                if let Some(slot) = row_cells.get_mut(s) {
                    *slot = sub_grid.get(r).and_then(|gr| gr.get(c)).cloned().unwrap_or_default();
                }
            }
        }
        out_sets.push(ds);
    }

    Ok(TransposedColumns { data_sets: out_sets, row_titles: new_row_titles })
}

fn transpose_single_columns(data_sets: &[DataSetColumn], row_titles: &[String], swap_titles: bool) -> Result<TransposedColumns, TransformError> {
    transpose_subcolumn_datasets(data_sets, row_titles, 1, swap_titles)
}

fn transpose_multivariate(mv: &MultipleVariablesTable, swap_titles: bool) -> Result<TableArchetype, TransformError> {
    let rows = mv.row_count();
    let cols = mv.variables.len();
    let new_rows = cols;
    let new_cols = rows;
    validate_rows(new_rows)?;
    validate_data_sets(new_cols)?;
    validate_cell_budget(new_rows, new_cols, 1, 0, "transpose")?;
    let mut grid = vec![vec![Cell::empty(); cols]; rows];
    for (c, var) in mv.variables.iter().enumerate() {
        for (r, cell) in var.cells.iter().enumerate() {
            if let Some(slot) = grid.get_mut(r).and_then(|row| row.get_mut(c)) {
                *slot = cell.clone();
            }
        }
    }
    let transposed = transpose_cell_grid(&grid);
    let mut variables = Vec::with_capacity(new_cols);
    for c in 0..new_cols {
        let title = if swap_titles {
            mv.row_titles.get(c).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Variable {}", default_column_label(c)))
        } else {
            format!("Variable {}", default_column_label(c))
        };
        let mut var = VariableColumn::new(title, new_rows)?;
        for r in 0..new_rows {
            if let Some(slot) = var.cells.get_mut(r) {
                *slot = transposed.get(r).and_then(|row| row.get(c)).cloned().unwrap_or_default();
            }
        }
        var.refresh_inferred_role();
        variables.push(var);
    }
    let row_titles = if swap_titles { mv.variables.iter().map(|v| v.title.clone()).collect() } else { vec![String::new(); new_rows] };
    let row_titles_expanded = !row_titles.iter().all(String::is_empty);
    let out = MultipleVariablesTable { row_titles, row_titles_expanded, variables };
    out.validate()?;
    Ok(TableArchetype::MultipleVariables(out))
}

fn transpose_grouped(t: &GroupedTable, swap_titles: bool) -> Result<TableArchetype, TransformError> {
    let subs = t.subcolumn_mode.subcolumn_count();
    let tc = transpose_subcolumn_datasets(&t.data_sets, &t.row_titles, subs, swap_titles)?;
    let out = GroupedTable {
        row_factor_title: t.column_factor_title.clone(),
        column_factor_title: t.row_factor_title.clone(),
        row_titles: tc.row_titles,
        row_numeric_spacing: None,
        subcolumn_mode: t.subcolumn_mode,
        replicate_stacking: ReplicateStacking::SideBySide,
        three_way_grouping: None,
        data_sets: tc.data_sets,
    };
    out.validate()?;
    Ok(TableArchetype::Grouped(out))
}

fn transpose_xy(t: &XyTable, swap_titles: bool) -> Result<(TableArchetype, Vec<String>), TransformError> {
    let mut has_x_data = false;
    let row_labels: Vec<String> = (0..t.row_count())
        .map(|r| {
            let x_cell = t.materialized_x_cell_at(r);
            let x_label = match &x_cell.value {
                CellValue::Number(x) if x.is_finite() => {
                    has_x_data = true;
                    let norm = if *x == 0.0 { 0.0 } else { *x };
                    Some(format!("{norm}"))
                }
                CellValue::Text(s) if !s.trim().is_empty() => {
                    has_x_data = true;
                    Some(s.trim().to_owned())
                }
                _ => None,
            };
            let rt = t.row_titles.get(r).map(String::as_str).unwrap_or("");
            if !rt.is_empty() {
                rt.to_owned()
            } else if let Some(lbl) = x_label {
                lbl
            } else {
                default_column_label(r)
            }
        })
        .collect();
    let mut warnings = Vec::new();
    if !swap_titles && has_x_data {
        warnings.push(String::from("transposing XY table with swap_row_and_column_titles=false discarded source X values"));
    }
    if t.x_mode.subcolumn_count() > 1 {
        warnings.push(String::from("Column tables do not support X error subcolumns; transpose omitted X error values"));
    }
    match t.y_subcolumn_mode {
        SubcolumnMode::Single | SubcolumnMode::RawReplicates(1) => {
            let tc = transpose_single_columns(&t.data_sets, &row_labels, swap_titles)?;
            let row_titles_expanded = !tc.row_titles.iter().all(String::is_empty);
            let out = ColumnTable {
                design_hint: ColumnDesignHint::UnpairedReplicates,
                subcolumn_mode: SubcolumnMode::Single,
                row_titles: tc.row_titles,
                row_titles_expanded,
                data_sets: tc.data_sets,
            };
            out.validate()?;
            Ok((TableArchetype::Column(out), warnings))
        }
        SubcolumnMode::MeanSdN
        | SubcolumnMode::MeanSemN
        | SubcolumnMode::MeanCvN
        | SubcolumnMode::MeanSd
        | SubcolumnMode::MeanSem
        | SubcolumnMode::MeanLowHigh
        | SubcolumnMode::UpperLowerLimits
        | SubcolumnMode::MedianIqr => {
            let tc = transpose_subcolumn_datasets(&t.data_sets, &row_labels, t.y_subcolumn_mode.subcolumn_count(), swap_titles)?;
            let row_titles_expanded = !tc.row_titles.iter().all(String::is_empty);
            let out = ColumnTable {
                design_hint: ColumnDesignHint::PrecomputedError,
                subcolumn_mode: t.y_subcolumn_mode,
                row_titles: tc.row_titles,
                row_titles_expanded,
                data_sets: tc.data_sets,
            };
            out.validate()?;
            Ok((TableArchetype::Column(out), warnings))
        }
        SubcolumnMode::RawReplicates(n) => {
            let rows = t.row_count();
            let cols = t.data_sets.len();
            let new_rows = cols
                .checked_mul(n)
                .ok_or_else(|| TransformError::InvalidSpec { message: String::from("transposed replicate row count overflow") })?;
            validate_rows(new_rows)?;
            validate_data_sets(rows)?;
            validate_cell_budget(new_rows, rows, 1, 0, "transpose")?;
            let mut out = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, rows.max(1), new_rows)?;
            if rows == 0 {
                out.data_sets.clear();
            } else {
                for (r, ds_out) in out.data_sets.iter_mut().enumerate().take(rows) {
                    ds_out.title =
                        if swap_titles { row_labels.get(r).cloned().unwrap_or_else(|| default_column_label(r)) } else { default_column_label(r) };
                    for (c, ds_in) in t.data_sets.iter().enumerate() {
                        for s in 0..n {
                            if let Some(cell) = ds_in.cell(r, s)
                                && let Some(slot) = ds_out.cell_mut(c * n + s, 0)
                            {
                                *slot = cell.clone();
                            }
                        }
                    }
                }
            }
            out.row_titles = if swap_titles {
                let mut rtitles = Vec::with_capacity(new_rows);
                for ds_in in &t.data_sets {
                    for s in 0..n {
                        rtitles.push(format!("{} (Y{})", ds_in.title, s + 1));
                    }
                }
                rtitles
            } else {
                vec![String::new(); new_rows]
            };
            out.row_titles_expanded = !out.row_titles.iter().all(String::is_empty);
            warnings.push(format!("transposed XY RawReplicates({n}) into {new_rows} stacked Column rows to preserve all replicate observations"));
            Ok((TableArchetype::Column(out), warnings))
        }
    }
}
