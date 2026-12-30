//! Normalization (`0%..100%` / `0..1`) and baseline removal (`TransformAnalysisSpec::Normalize`,
//! `TransformAnalysisSpec::RemoveBaseline`, `docs/implementation/data-tables-and-transforms.md` §5.2–§5.3).

pub use curvebook_doc::BaselineKind;

use curvebook_doc::{
    BaselineOperation, Cell, CellValue, DataSetColumn, DataSheet, NormalizeAnchor, ResultCell, ResultScalarEntry, SheetId, SubcolumnMode,
    TableArchetype, TableKind,
};
use curvebook_math::sum;

use crate::error::TransformError;
use crate::ops::{
    TransformContext, TransformOutput, WarningAggregator, build_summary_tab, snapshot_calculated_variables, swap_error_bound_cells,
    validate_parts_of_whole_non_negative,
};
use crate::sheet_helpers::remap_swapped_error_coords_batch;

/// Normalize a [`DataSheet`] between `zero_anchor` and `hundred_anchor`.
pub fn execute_normalize(
    source: &DataSheet,
    zero_anchor: &NormalizeAnchor,
    hundred_anchor: &NormalizeAnchor,
    output_percent: bool,
    per_data_set: bool,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    source.archetype.validate()?;
    if matches!(source.archetype, TableArchetype::Survival(_)) {
        return Err(TransformError::IncompatibleTable { operation: "Normalize", kind: TableKind::Survival });
    }
    let col_count = source.archetype.column_count();
    if col_count == 0 {
        return Err(TransformError::InvalidInput { message: String::from("table has no data columns to normalize") });
    }
    let selected = ctx.active_columns(col_count)?;
    let scale = if output_percent { 100.0 } else { 1.0 };

    let mut out = source.clone();
    let (id, title) = ctx.derived_ids(source, "normalize", "Normalized");
    out.id = SheetId::new(id);
    out.title = title;
    out.frozen = false;
    out.linked_regions.clear();

    let mut scalars = Vec::new();
    let mut warnings = WarningAggregator::default();
    let mut all_swapped = Vec::new();

    if per_data_set {
        for &c in &selected {
            let z = resolve_anchor(source, zero_anchor, &[c], ctx)?;
            let h = resolve_anchor(source, hundred_anchor, &[c], ctx)?;
            validate_anchor_span(z, h, Some(c))?;
            let swapped = apply_linear_norm_column(&mut out.archetype, c, z, h, scale, &mut warnings);
            all_swapped.extend(swapped.iter().copied().map(|r| (r, c)));
            scalars.push(ResultScalarEntry { key: String::from("ZeroAnchor"), data_set_index: Some(c), value: z, units: None });
            scalars.push(ResultScalarEntry { key: String::from("HundredAnchor"), data_set_index: Some(c), value: h, units: None });
        }
    } else {
        let z = resolve_anchor(source, zero_anchor, &selected, ctx)?;
        let h = resolve_anchor(source, hundred_anchor, &selected, ctx)?;
        validate_anchor_span(z, h, None)?;
        for &c in &selected {
            let swapped = apply_linear_norm_column(&mut out.archetype, c, z, h, scale, &mut warnings);
            all_swapped.extend(swapped.iter().copied().map(|r| (r, c)));
        }
        scalars.push(ResultScalarEntry { key: String::from("ZeroAnchor"), data_set_index: None, value: z, units: None });
        scalars.push(ResultScalarEntry { key: String::from("HundredAnchor"), data_set_index: None, value: h, units: None });
    }
    remap_swapped_error_coords_batch(&mut out.plate_well_origins, &all_swapped);
    remap_swapped_error_coords_batch(&mut out.exclusion_notes, &all_swapped);
    snapshot_calculated_variables(&mut out.archetype);

    out.prune_stale_cell_metadata();
    if let TableArchetype::Contingency(t) = &out.archetype {
        t.validate_counts()?;
    }
    if let TableArchetype::PartsOfWhole(t) = &out.archetype {
        validate_parts_of_whole_non_negative(t)?;
    }
    out.validate()?;

    let warnings = warnings.into_warnings();
    let summary_tab = build_summary_tab(
        "Normalization summary",
        vec![
            ("Per data set", ResultCell::Boolean(per_data_set)),
            ("Output percent", ResultCell::Boolean(output_percent)),
            ("Columns normalized", ResultCell::Number { value: selected.len() as f64, prefix: None, units: None }),
        ],
        warnings.clone(),
    );

    Ok(TransformOutput { data_sheet: out, summary_tab, scalars, warnings })
}

fn validate_anchor_span(z: f64, h: f64, col: Option<usize>) -> Result<(), TransformError> {
    if !z.is_finite() || !h.is_finite() {
        return Err(TransformError::InvalidSpec { message: format!("normalization anchors must be finite (zero={z}, hundred={h})") });
    }
    if z == h || sum::varies_only_by_rounding(&[z, h]) {
        let scope = col.map_or_else(|| String::from("global"), |c| format!("for column {c}"));
        return Err(TransformError::InvalidSpec { message: format!("normalization span is zero {scope} (zero={z}, hundred={h})") });
    }
    Ok(())
}

/// Remove baseline using `TransformAnalysisSpec::RemoveBaseline` parameters.
pub fn execute_remove_baseline(
    source: &DataSheet,
    baseline_columns: &[usize],
    operation: BaselineOperation,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    if baseline_columns.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("baseline_columns must not be empty") });
    }
    execute_remove_baseline_kind(source, &BaselineKind::ColumnsRowWise(baseline_columns.to_vec()), operation, ctx)
}

/// Remove baseline using a generalized [`BaselineKind`], retaining unselected columns unchanged.
pub fn execute_remove_baseline_kind(
    source: &DataSheet,
    baseline: &BaselineKind,
    operation: BaselineOperation,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    execute_remove_baseline_with_options(source, baseline, operation, true, ctx)
}

/// Remove baseline using a generalized [`BaselineKind`] with explicit control over whether
/// unselected (or paired baseline) columns are retained unchanged or dropped from the output sheet.
pub fn execute_remove_baseline_with_options(
    source: &DataSheet,
    baseline: &BaselineKind,
    operation: BaselineOperation,
    retain_unselected_columns: bool,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    source.archetype.validate()?;
    if matches!(source.archetype, TableArchetype::Survival(_)) {
        return Err(TransformError::IncompatibleTable { operation: "RemoveBaseline", kind: TableKind::Survival });
    }
    let col_count = source.archetype.column_count();
    let row_count = source.archetype.row_count();
    let selected = ctx.active_columns(col_count)?;

    let baselines = compute_baselines(source, baseline, &selected, col_count, row_count)?;

    let mut out = source.clone();
    let (id, title) = ctx.derived_ids(source, "baseline", "Baseline Removed");
    out.id = SheetId::new(id);
    out.title = title;
    out.frozen = false;
    out.linked_regions.clear();

    let mut warnings = WarningAggregator::default();
    let mut all_swapped = Vec::new();
    let is_paired = matches!(baseline, BaselineKind::PairedEveryOtherColumn);
    let explicit_baseline_cols: &[usize] = match baseline {
        BaselineKind::ColumnsRowWise(cols) | BaselineKind::ColumnsMean(cols) if selected.iter().any(|c| !cols.contains(c)) => cols.as_slice(),
        _ => &[],
    };
    let mut processed_cols = Vec::with_capacity(selected.len());
    for (sel_idx, &col) in selected.iter().enumerate() {
        if (is_paired && col.is_multiple_of(2)) || explicit_baseline_cols.contains(&col) {
            continue;
        }
        processed_cols.push(col);
        let col_base = baselines.for_selected(sel_idx);
        let swapped = apply_baseline_to_column(&mut out.archetype, col, col_base, operation, &mut warnings);
        all_swapped.extend(swapped.iter().copied().map(|r| (r, col)));
    }
    remap_swapped_error_coords_batch(&mut out.plate_well_origins, &all_swapped);
    remap_swapped_error_coords_batch(&mut out.exclusion_notes, &all_swapped);
    snapshot_calculated_variables(&mut out.archetype);

    if !retain_unselected_columns {
        let kept_cols: Option<Vec<usize>> = if is_paired || !explicit_baseline_cols.is_empty() {
            Some(processed_cols.clone())
        } else if !ctx.selected_data_sets.is_empty() {
            Some(selected.clone())
        } else {
            None
        };
        if let Some(cols_to_keep) = kept_cols
            && (cols_to_keep.len() != col_count || cols_to_keep.iter().enumerate().any(|(i, &c)| i != c))
        {
            crate::ops::select::retain_sheet_columns_in_place(&mut out, &cols_to_keep)?;
        }
    }

    out.prune_stale_cell_metadata();
    if let TableArchetype::Contingency(t) = &out.archetype {
        t.validate_counts()?;
    }
    if let TableArchetype::PartsOfWhole(t) = &out.archetype {
        validate_parts_of_whole_non_negative(t)?;
    }
    out.validate()?;

    let warnings = warnings.into_warnings();
    let summary_tab = build_summary_tab(
        "Baseline removal summary",
        vec![
            ("Operation", ResultCell::Text(format!("{operation:?}"))),
            ("Columns processed", ResultCell::Number { value: processed_cols.len() as f64, prefix: None, units: None }),
            ("Retain unselected columns", ResultCell::Boolean(retain_unselected_columns)),
            ("Warnings", ResultCell::Number { value: warnings.len() as f64, prefix: None, units: None }),
        ],
        warnings.clone(),
    );

    Ok(TransformOutput { data_sheet: out, summary_tab, scalars: Vec::new(), warnings })
}

fn resolve_anchor(source: &DataSheet, anchor: &NormalizeAnchor, cols: &[usize], ctx: &TransformContext<'_>) -> Result<f64, TransformError> {
    match anchor {
        NormalizeAnchor::FixedValue(v) => {
            if !v.is_finite() {
                return Err(TransformError::InvalidSpec { message: format!("FixedValue anchor must be finite, got {v}") });
            }
            Ok(*v)
        }
        NormalizeAnchor::Hooked(hook) => ctx.resolve_hook(hook, source),
        NormalizeAnchor::ControlColumnMean { column } => {
            if *column >= source.archetype.column_count() {
                return Err(TransformError::InvalidSpec { message: format!("control column {column} out of bounds") });
            }
            let vals = collect_active_primary_values(&source.archetype, &[*column]);
            sum::mean(&vals).map_err(|_| TransformError::InvalidInput { message: format!("control column {column} has no active numeric values") })
        }
        NormalizeAnchor::ColumnMin => {
            let vals = collect_active_primary_values(&source.archetype, cols);
            vals.into_iter()
                .reduce(f64::min)
                .ok_or_else(|| TransformError::InvalidInput { message: String::from("no active numeric values to compute ColumnMin anchor") })
        }
        NormalizeAnchor::ColumnMax => {
            let vals = collect_active_primary_values(&source.archetype, cols);
            vals.into_iter()
                .reduce(f64::max)
                .ok_or_else(|| TransformError::InvalidInput { message: String::from("no active numeric values to compute ColumnMax anchor") })
        }
        NormalizeAnchor::ColumnSum => {
            let vals = collect_active_primary_values(&source.archetype, cols);
            if vals.is_empty() {
                return Err(TransformError::InvalidInput { message: String::from("no active numeric values to compute ColumnSum anchor") });
            }
            Ok(sum::sum(&vals))
        }
        NormalizeAnchor::FirstRow => row_anchor_mean(&source.archetype, cols, true),
        NormalizeAnchor::LastRow => row_anchor_mean(&source.archetype, cols, false),
    }
}

fn row_anchor_mean(arch: &TableArchetype, cols: &[usize], first: bool) -> Result<f64, TransformError> {
    let row_count = arch.row_count();
    if row_count == 0 {
        return Err(TransformError::InvalidInput { message: String::from("table has 0 rows") });
    }
    let mut vals = Vec::new();
    for step in 0..row_count {
        let row = if first { step } else { row_count - 1 - step };
        vals.clear();
        for &c in cols {
            collect_row_active_numbers(arch, c, row, &mut vals);
        }
        if !vals.is_empty() {
            return sum::mean(&vals).map_err(|_| TransformError::InvalidInput {
                message: format!("{} row has no active numeric values", if first { "first" } else { "last" }),
            });
        }
    }
    Err(TransformError::InvalidInput { message: format!("{} row has no active numeric values", if first { "first" } else { "last" }) })
}

fn collect_active_primary_values(arch: &TableArchetype, cols: &[usize]) -> Vec<f64> {
    let mut out = Vec::new();
    let rows = arch.row_count();
    for &c in cols {
        for r in 0..rows {
            collect_row_active_numbers(arch, c, r, &mut out);
        }
    }
    out
}

fn collect_row_active_numbers(arch: &TableArchetype, col: usize, row: usize, out: &mut Vec<f64>) {
    match arch {
        TableArchetype::Xy(t) => collect_subcells(&t.data_sets, col, row, t.y_subcolumn_mode, out),
        TableArchetype::Column(t) => collect_subcells(&t.data_sets, col, row, t.subcolumn_mode, out),
        TableArchetype::Grouped(t) => collect_subcells(&t.data_sets, col, row, t.subcolumn_mode, out),
        TableArchetype::Contingency(t) => collect_subcells(&t.data_sets, col, row, SubcolumnMode::Single, out),
        TableArchetype::Survival(t) => collect_subcells(&t.cohorts, col, row, SubcolumnMode::Single, out),
        TableArchetype::PartsOfWhole(t) => collect_subcells(&t.data_sets, col, row, SubcolumnMode::Single, out),
        TableArchetype::MultipleVariables(mv) => {
            if let Some(v) = mv.variables.get(col).and_then(|v| v.cells.get(row)).and_then(Cell::active_number) {
                out.push(v);
            }
        }
        TableArchetype::Nested(t) => {
            if let Some(row_cells) = t.groups.get(col).and_then(|g| g.cells.get(row)) {
                for cell in row_cells {
                    if let Some(v) = cell.active_number() {
                        out.push(v);
                    }
                }
            }
        }
    }
}

fn collect_subcells(data_sets: &[DataSetColumn], col: usize, row: usize, mode: SubcolumnMode, out: &mut Vec<f64>) {
    let Some(row_cells) = data_sets.get(col).and_then(|ds| ds.cells.get(row)) else {
        return;
    };
    if mode.is_pre_summarized() {
        if let Some(v) = row_cells.first().and_then(Cell::active_number) {
            out.push(v);
        }
    } else {
        for cell in row_cells {
            if let Some(v) = cell.active_number() {
                out.push(v);
            }
        }
    }
}

fn assign_norm_cell(cell: &mut Cell, out: f64, row: usize, col_title: &str, label: &str, warnings: &mut WarningAggregator) {
    if out.is_finite() {
        cell.value = CellValue::Number(out);
    } else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "normalized value overflowed finite f64 range; blanked", || {
                format!("normalized {label} overflowed finite f64 range; cell blanked")
            });
        }
    }
}

fn apply_linear_norm_column(
    arch: &mut TableArchetype,
    col: usize,
    zero: f64,
    hundred: f64,
    scale: f64,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let col_title = crate::ops::column_display_title(arch, col);
    let span = hundred - zero;
    let factor_opt = span.is_finite().then(|| scale / span).filter(|f| f.is_finite());
    let half_span = 0.5 * hundred - 0.5 * zero;
    let reverses = hundred < zero;
    let map_val = |v: f64| -> f64 {
        if let Some(factor) = factor_opt
            && (v - zero).is_finite()
        {
            return (v - zero) * factor;
        }
        if span.is_finite() && (v - zero).is_finite() {
            return ((v - zero) / span) * scale;
        }
        ((0.5 * v - 0.5 * zero) / half_span) * scale
    };
    let map_spread = |s: f64| -> f64 {
        if let Some(factor) = factor_opt {
            return s * factor.abs();
        }
        if span.is_finite() {
            return (s / span.abs()) * scale;
        }
        ((0.5 * s) / half_span.abs()) * scale
    };

    match arch {
        TableArchetype::Xy(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.y_subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Column(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Grouped(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, t.subcolumn_mode, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Contingency(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::Survival(t) => {
            normalize_dataset_col(t.cohorts.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::PartsOfWhole(t) => {
            normalize_dataset_col(t.data_sets.get_mut(col), &col_title, SubcolumnMode::Single, reverses, map_val, map_spread, warnings)
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get_mut(col) {
                for (r, cell) in var.cells.iter_mut().enumerate() {
                    if let Some(v) = cell.value.finite_f64() {
                        assign_norm_cell(cell, map_val(v), r, &col_title, "cell", warnings);
                    }
                }
            }
            Vec::new()
        }
        TableArchetype::Nested(t) => {
            if let Some(grp) = t.groups.get_mut(col) {
                for (r, row_cells) in grp.cells.iter_mut().enumerate() {
                    for cell in row_cells {
                        if let Some(v) = cell.value.finite_f64() {
                            assign_norm_cell(cell, map_val(v), r, &col_title, "cell", warnings);
                        }
                    }
                }
            }
            Vec::new()
        }
    }
}

fn normalize_mean_cv_row(
    row_cells: &mut [Cell],
    r: usize,
    col_title: &str,
    map_val: &impl Fn(f64) -> f64,
    map_spread: &impl Fn(f64) -> f64,
    warnings: &mut WarningAggregator,
) {
    let Some((first, rest)) = row_cells.split_first_mut() else {
        return;
    };
    let Some(m) = first.value.finite_f64() else {
        return;
    };
    let m_out = map_val(m);
    assign_norm_cell(first, m_out, r, col_title, "mean", warnings);
    let Some(cv_cell) = rest.first_mut() else {
        return;
    };
    let Some(cv) = cv_cell.value.finite_f64() else {
        return;
    };
    if m == 0.0 {
        cv_cell.value = CellValue::Empty;
        if !cv_cell.excluded {
            warnings.push_cell(r, col_title, "input mean is zero; CV% spread is undefined and blanked", || {
                String::from("input mean is zero; CV% spread is undefined and blanked")
            });
        }
        return;
    }
    if m_out.is_finite() && m_out != 0.0 {
        let sd_in = (cv / 100.0) * m.abs();
        let sd_out = map_spread(sd_in);
        let cv_out = (sd_out / m_out.abs()) * 100.0;
        if cv_out.is_finite() {
            cv_cell.value = CellValue::Number(cv_out);
        } else {
            cv_cell.value = CellValue::Empty;
            if !cv_cell.excluded {
                warnings.push_cell(r, col_title, "normalized CV% overflowed; spread blanked", || {
                    String::from("normalized CV% overflowed; spread blanked")
                });
            }
        }
    } else {
        cv_cell.value = CellValue::Empty;
        if !cv_cell.excluded {
            let reason = if m_out == 0.0 { "normalized mean is zero; CV% spread blanked" } else { "normalized mean overflowed; CV% spread blanked" };
            warnings.push_cell(r, col_title, reason, || String::from(reason));
        }
    }
}

fn normalize_dataset_col(
    ds: Option<&mut DataSetColumn>,
    col_title: &str,
    mode: SubcolumnMode,
    reverses: bool,
    map_val: impl Fn(f64) -> f64,
    map_spread: impl Fn(f64) -> f64,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let Some(ds) = ds else {
        return Vec::new();
    };
    let mut swapped_rows = Vec::new();
    for (r, row_cells) in ds.cells.iter_mut().enumerate() {
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row_cells {
                    if let Some(v) = cell.value.finite_f64() {
                        assign_norm_cell(cell, map_val(v), r, col_title, "cell", warnings);
                    }
                }
            }
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "mean", warnings);
                }
                if let Some(cell) = row_cells.get_mut(1)
                    && let Some(s) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_spread(s), r, col_title, "spread", warnings);
                }
            }
            SubcolumnMode::MeanCvN => {
                normalize_mean_cv_row(row_cells, r, col_title, &map_val, &map_spread, warnings);
            }
            SubcolumnMode::MeanLowHigh => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "mean", warnings);
                }
                if let [_, lo_cell, hi_cell, ..] = row_cells.as_mut_slice() {
                    if let Some(lo) = lo_cell.value.finite_f64() {
                        assign_norm_cell(lo_cell, map_spread(lo), r, col_title, "lower bound", warnings);
                    }
                    if let Some(hi) = hi_cell.value.finite_f64() {
                        assign_norm_cell(hi_cell, map_spread(hi), r, col_title, "upper bound", warnings);
                    }
                    // Decreasing linear normalization (zero > hundred) reverses -Error and +Error.
                    if reverses && swap_error_bound_cells(row_cells) {
                        swapped_rows.push(r);
                    }
                }
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                if let Some(cell) = row_cells.first_mut()
                    && let Some(m) = cell.value.finite_f64()
                {
                    assign_norm_cell(cell, map_val(m), r, col_title, "center", warnings);
                }
                if let [_, lo_cell, hi_cell, ..] = row_cells.as_mut_slice() {
                    if let Some(v1) = lo_cell.value.finite_f64() {
                        assign_norm_cell(lo_cell, map_val(v1), r, col_title, "lower limit", warnings);
                    }
                    if let Some(v2) = hi_cell.value.finite_f64() {
                        assign_norm_cell(hi_cell, map_val(v2), r, col_title, "upper limit", warnings);
                    }
                    let should_swap = match (lo_cell.value.finite_f64(), hi_cell.value.finite_f64()) {
                        (Some(a), Some(b)) => a > b || (a == b && reverses),
                        _ => reverses,
                    };
                    if should_swap && swap_error_bound_cells(row_cells) {
                        swapped_rows.push(r);
                    }
                }
            }
        }
    }
    swapped_rows
}

/// Compact representation of per-column / shared / constant baselines (`CB-1230`),
/// avoiding `selected.len() * row_count` replication when a baseline is constant or shared.
enum Baselines {
    Constant(Option<f64>),
    PerColumnConstant(Vec<Option<f64>>),
    Shared(Vec<Option<f64>>),
    PerColumn(Vec<Vec<Option<f64>>>),
}

#[derive(Clone, Copy)]
enum ColumnBaseline<'a> {
    Constant(Option<f64>),
    Rows(&'a [Option<f64>]),
}

impl ColumnBaseline<'_> {
    #[inline]
    fn at(self, row: usize) -> Option<f64> {
        match self {
            Self::Constant(v) => v,
            Self::Rows(rows) => rows.get(row).copied().flatten(),
        }
    }
}

impl Baselines {
    fn for_selected(&self, sel_idx: usize) -> ColumnBaseline<'_> {
        match self {
            Self::Constant(v) => ColumnBaseline::Constant(*v),
            Self::PerColumnConstant(vals) => ColumnBaseline::Constant(vals.get(sel_idx).copied().flatten()),
            Self::Shared(rows) => ColumnBaseline::Rows(rows.as_slice()),
            Self::PerColumn(cols) => ColumnBaseline::Rows(cols.get(sel_idx).map_or(&[][..], Vec::as_slice)),
        }
    }
}

fn compute_baselines(
    source: &DataSheet,
    baseline: &BaselineKind,
    selected: &[usize],
    col_count: usize,
    row_count: usize,
) -> Result<Baselines, TransformError> {
    match baseline {
        BaselineKind::ColumnsRowWise(cols) => {
            validate_baseline_cols(cols, col_count)?;
            let mut row_bases = Vec::with_capacity(row_count);
            let mut vals = Vec::new();
            for r in 0..row_count {
                vals.clear();
                for &c in cols {
                    collect_row_active_numbers(&source.archetype, c, r, &mut vals);
                }
                row_bases.push(sum::mean(&vals).ok());
            }
            Ok(Baselines::Shared(row_bases))
        }
        BaselineKind::ColumnsMean(cols) => {
            validate_baseline_cols(cols, col_count)?;
            let vals = collect_active_primary_values(&source.archetype, cols);
            let grand = sum::mean(&vals)
                .map_err(|_| TransformError::InvalidInput { message: String::from("baseline columns contain no active numeric values") })?;
            Ok(Baselines::Constant(Some(grand)))
        }
        BaselineKind::Constant(v) => {
            if !v.is_finite() {
                return Err(TransformError::InvalidSpec { message: format!("baseline constant must be finite, got {v}") });
            }
            Ok(Baselines::Constant(Some(*v)))
        }
        BaselineKind::RowRangeMean { start_row, end_row } => {
            if row_count == 0 || *start_row > *end_row || *end_row >= row_count {
                return Err(TransformError::InvalidSpec {
                    message: format!("invalid baseline row range {start_row}..={end_row} for row_count={row_count}"),
                });
            }
            let mut out = Vec::with_capacity(selected.len());
            let mut vals = Vec::new();
            for &c in selected {
                vals.clear();
                for r in *start_row..=*end_row {
                    collect_row_active_numbers(&source.archetype, c, r, &mut vals);
                }
                out.push(sum::mean(&vals).ok());
            }
            Ok(Baselines::PerColumnConstant(out))
        }
        BaselineKind::FirstAndLastLinear { first_k, last_k } => {
            if *first_k == 0 || *last_k == 0 || *first_k > row_count || *last_k > row_count {
                return Err(TransformError::InvalidSpec {
                    message: format!("invalid FirstAndLastLinear window counts ({first_k}, {last_k}) for row_count={row_count}"),
                });
            }
            let mut out = Vec::with_capacity(selected.len());
            for &c in selected {
                out.push(linear_baseline_for_col(&source.archetype, c, row_count, *first_k, *last_k));
            }
            Ok(Baselines::PerColumn(out))
        }
        BaselineKind::PairedEveryOtherColumn => {
            if col_count < 2 {
                return Err(TransformError::InvalidSpec {
                    message: format!("PairedEveryOtherColumn requires at least 2 columns, found {col_count}"),
                });
            }
            if !selected.iter().any(|&c| !c.is_multiple_of(2)) {
                return Err(TransformError::InvalidSpec {
                    message: String::from("PairedEveryOtherColumn requires at least one odd-indexed sample column"),
                });
            }
            let mut out = Vec::with_capacity(selected.len());
            let mut vals = Vec::new();
            for &c in selected {
                if c.is_multiple_of(2) {
                    out.push(Vec::new());
                } else {
                    let base_col = c - 1;
                    let mut row_bases = Vec::with_capacity(row_count);
                    for r in 0..row_count {
                        vals.clear();
                        collect_row_active_numbers(&source.archetype, base_col, r, &mut vals);
                        row_bases.push(sum::mean(&vals).ok());
                    }
                    out.push(row_bases);
                }
            }
            Ok(Baselines::PerColumn(out))
        }
        BaselineKind::OlsLinearWithX { first_k, last_k } => {
            if *first_k == 0 || *last_k == 0 || *first_k > row_count || *last_k > row_count {
                return Err(TransformError::InvalidSpec {
                    message: format!("invalid OlsLinearWithX window counts ({first_k}, {last_k}) for row_count={row_count}"),
                });
            }
            let mut out = Vec::with_capacity(selected.len());
            for &c in selected {
                out.push(ols_linear_baseline_for_col(&source.archetype, c, row_count, *first_k, *last_k));
            }
            Ok(Baselines::PerColumn(out))
        }
    }
}

fn validate_baseline_cols(cols: &[usize], col_count: usize) -> Result<(), TransformError> {
    if cols.is_empty() {
        return Err(TransformError::InvalidSpec { message: String::from("baseline column list must not be empty") });
    }
    for &c in cols {
        if c >= col_count {
            return Err(TransformError::InvalidSpec { message: format!("baseline column {c} exceeds column count {col_count}") });
        }
    }
    Ok(())
}

#[allow(clippy::cast_precision_loss)]
fn window_centroid_rows(arch: &TableArchetype, col: usize, rows: &[usize]) -> Option<(f64, f64)> {
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut row_vals = Vec::new();
    for &r in rows {
        row_vals.clear();
        collect_row_active_numbers(arch, col, r, &mut row_vals);
        for &v in &row_vals {
            xs.push(r as f64);
            ys.push(v);
        }
    }
    match (sum::mean(&xs), sum::mean(&ys)) {
        (Ok(x), Ok(y)) => Some((x, y)),
        _ => None,
    }
}

fn table_row_is_blank(arch: &TableArchetype, r: usize) -> bool {
    let ds_row_blank = |ds: &curvebook_doc::DataSetColumn| ds.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty));
    match arch {
        TableArchetype::Xy(t) => {
            t.x_cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty)) && t.data_sets.iter().all(ds_row_blank)
        }
        TableArchetype::Column(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Grouped(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Contingency(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::MultipleVariables(t) => t.variables.iter().all(|v| v.cells.get(r).is_none_or(curvebook_doc::Cell::is_empty)),
        TableArchetype::Survival(t) => t.times.get(r).is_none_or(curvebook_doc::Cell::is_empty) && t.cohorts.iter().all(ds_row_blank),
        TableArchetype::PartsOfWhole(t) => t.data_sets.iter().all(ds_row_blank),
        TableArchetype::Nested(t) => t.groups.iter().all(|g| g.cells.get(r).is_none_or(|row| row.iter().all(curvebook_doc::Cell::is_empty))),
    }
}

fn non_blank_table_rows(arch: &TableArchetype, row_count: usize) -> Vec<usize> {
    (0..row_count).filter(|&r| !table_row_is_blank(arch, r)).collect()
}

#[allow(clippy::cast_precision_loss)]
fn linear_baseline_for_col(arch: &TableArchetype, col: usize, row_count: usize, first_k: usize, last_k: usize) -> Vec<Option<f64>> {
    let active = non_blank_table_rows(arch, row_count);
    if active.is_empty() {
        return vec![None; row_count];
    }
    let first_rows = active.get(..first_k.min(active.len())).unwrap_or(&[]);
    let last_rows = active.get(active.len().saturating_sub(last_k)..).unwrap_or(&[]);
    let Some((x_start, y_start)) = window_centroid_rows(arch, col, first_rows) else {
        return vec![None; row_count];
    };
    let Some((x_end, y_end)) = window_centroid_rows(arch, col, last_rows) else {
        return vec![None; row_count];
    };
    let span = x_end - x_start;
    (0..row_count)
        .map(|r| {
            let val = if span == 0.0 {
                0.5 * y_start + 0.5 * y_end
            } else {
                let t = ((r as f64) - x_start) / span;
                if t == 0.0 {
                    y_start
                } else if t == 1.0 {
                    y_end
                } else {
                    let convex = (1.0 - t) * y_start + t * y_end;
                    if convex.is_finite() { convex } else { y_start + t * (y_end - y_start) }
                }
            };
            val.is_finite().then_some(val)
        })
        .collect()
}

#[allow(clippy::cast_precision_loss)]
fn row_x_coord(arch: &TableArchetype, row: usize) -> Option<f64> {
    match arch {
        TableArchetype::Xy(xy) => xy.x_summary_at(row).ok().flatten().filter(|x| x.is_finite()),
        _ => Some(row as f64),
    }
}

fn ols_linear_baseline_for_col(arch: &TableArchetype, col: usize, row_count: usize, first_k: usize, last_k: usize) -> Vec<Option<f64>> {
    let active = non_blank_table_rows(arch, row_count);
    let mut xs = Vec::new();
    let mut ys = Vec::new();
    let mut row_vals = Vec::new();
    let tail_start = active.len().saturating_sub(last_k);
    for (pos, &r) in active.iter().enumerate() {
        if pos >= first_k && pos < tail_start {
            continue;
        }
        let Some(xr) = row_x_coord(arch, r) else {
            continue;
        };
        row_vals.clear();
        collect_row_active_numbers(arch, col, r, &mut row_vals);
        for &yv in &row_vals {
            xs.push(xr);
            ys.push(yv);
        }
    }
    if xs.is_empty() {
        return vec![None; row_count];
    }
    #[allow(clippy::cast_precision_loss)]
    let nf = xs.len() as f64;
    let mx_scale = xs.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let my_scale = ys.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let x_mean = if mx_scale == 0.0 { 0.0 } else { mx_scale * (sum::sum_iter(xs.iter().map(|&x| x / mx_scale)) / nf) };
    let y_mean = if my_scale == 0.0 { 0.0 } else { my_scale * (sum::sum_iter(ys.iter().map(|&y| y / my_scale)) / nf) };
    if !x_mean.is_finite() || !y_mean.is_finite() {
        return vec![None; row_count];
    }
    let x_scale = xs.iter().map(|&x| (x - x_mean).abs()).fold(0.0_f64, f64::max);
    let y_scale = ys.iter().map(|&y| (y - y_mean).abs()).fold(0.0_f64, f64::max);
    if !x_scale.is_finite() || !y_scale.is_finite() {
        return vec![None; row_count];
    }
    let slope = if x_scale == 0.0 || y_scale == 0.0 {
        0.0
    } else {
        let mut sxx = sum::NeumaierSum::new();
        let mut sxy = sum::NeumaierSum::new();
        for (&x, &y) in xs.iter().zip(ys.iter()) {
            let u = (x - x_mean) / x_scale;
            let v = (y - y_mean) / y_scale;
            sxx.add(u * u);
            sxy.add(u * v);
        }
        let sxx_tot = sxx.total();
        if sxx_tot > 0.0 && sxx_tot.is_finite() { (sxy.total() / sxx_tot) * (y_scale / x_scale) } else { 0.0 }
    };
    if !slope.is_finite() {
        return vec![None; row_count];
    }
    (0..row_count)
        .map(|r| {
            let xr = row_x_coord(arch, r)?;
            let val = y_mean + slope * (xr - x_mean);
            val.is_finite().then_some(val)
        })
        .collect()
}

fn apply_baseline_to_column(
    arch: &mut TableArchetype,
    col: usize,
    baselines: ColumnBaseline<'_>,
    operation: BaselineOperation,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let col_title = crate::ops::column_display_title(arch, col);
    match arch {
        TableArchetype::Xy(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.y_subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Column(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Grouped(t) => apply_baseline_datasets(&mut t.data_sets, col, &col_title, t.subcolumn_mode, baselines, operation, warnings),
        TableArchetype::Contingency(t) => {
            apply_baseline_datasets(&mut t.data_sets, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::Survival(t) => {
            apply_baseline_datasets(&mut t.cohorts, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::PartsOfWhole(t) => {
            apply_baseline_datasets(&mut t.data_sets, col, &col_title, SubcolumnMode::Single, baselines, operation, warnings)
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(var) = mv.variables.get_mut(col) {
                for (r, cell) in var.cells.iter_mut().enumerate() {
                    apply_baseline_cell(cell, baselines.at(r), operation, r, &col_title, warnings);
                }
            }
            Vec::new()
        }
        TableArchetype::Nested(t) => {
            if let Some(grp) = t.groups.get_mut(col) {
                for (r, row_cells) in grp.cells.iter_mut().enumerate() {
                    let b = baselines.at(r);
                    for cell in row_cells {
                        apply_baseline_cell(cell, b, operation, r, &col_title, warnings);
                    }
                }
            }
            Vec::new()
        }
    }
}

fn apply_baseline_datasets(
    data_sets: &mut [DataSetColumn],
    col: usize,
    col_title: &str,
    mode: SubcolumnMode,
    baselines: ColumnBaseline<'_>,
    operation: BaselineOperation,
    warnings: &mut WarningAggregator,
) -> Vec<usize> {
    let Some(ds) = data_sets.get_mut(col) else {
        return Vec::new();
    };
    let mut swapped_rows = Vec::new();
    for (r, row_cells) in ds.cells.iter_mut().enumerate() {
        let b_opt = baselines.at(r);
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row_cells {
                    apply_baseline_cell(cell, b_opt, operation, r, col_title, warnings);
                }
            }
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => {
                for cell in row_cells.iter_mut() {
                    apply_baseline_cell(cell, b_opt, operation, r, col_title, warnings);
                }
                let reverses = b_opt.is_some_and(|b| b < 0.0)
                    && matches!(
                        operation,
                        BaselineOperation::Ratio
                            | BaselineOperation::PercentChange
                            | BaselineOperation::FractionalChange
                            | BaselineOperation::Multiply
                    );
                let should_swap = match (row_cells.get(1).and_then(|c| c.value.finite_f64()), row_cells.get(2).and_then(|c| c.value.finite_f64())) {
                    (Some(lo), Some(hi)) => lo > hi || (lo == hi && reverses),
                    _ => reverses,
                };
                if should_swap && swap_error_bound_cells(row_cells) {
                    swapped_rows.push(r);
                }
            }
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => {
                if let Some(mean_cell) = row_cells.first_mut() {
                    apply_baseline_cell(mean_cell, b_opt, operation, r, col_title, warnings);
                }
                if let Some(spread_cell) = row_cells.get_mut(1) {
                    apply_baseline_spread_cell(spread_cell, b_opt, operation, r, col_title, warnings);
                }
            }
            SubcolumnMode::MeanCvN => {
                apply_baseline_mean_cv_row(row_cells, b_opt, operation, r, col_title, warnings);
            }
            SubcolumnMode::MeanLowHigh => {
                if let Some(mean_cell) = row_cells.first_mut() {
                    apply_baseline_cell(mean_cell, b_opt, operation, r, col_title, warnings);
                }
                for idx in 1..3 {
                    if let Some(spread_cell) = row_cells.get_mut(idx) {
                        apply_baseline_spread_cell(spread_cell, b_opt, operation, r, col_title, warnings);
                    }
                }
                if b_opt.is_some_and(|b| b < 0.0)
                    && matches!(
                        operation,
                        BaselineOperation::Ratio
                            | BaselineOperation::PercentChange
                            | BaselineOperation::FractionalChange
                            | BaselineOperation::Multiply
                    )
                    && swap_error_bound_cells(row_cells)
                {
                    swapped_rows.push(r);
                }
            }
        }
    }
    swapped_rows
}

fn apply_baseline_mean_cv_row(
    row_cells: &mut [Cell],
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    let m_opt = row_cells.first().and_then(|c| c.value.finite_f64());
    let Some(b) = b_opt else {
        if let Some(mean_cell) = row_cells.first_mut() {
            apply_baseline_cell(mean_cell, None, operation, row, col_title, warnings);
        }
        if let Some(cv_cell) = row_cells.get_mut(1) {
            apply_baseline_spread_cell(cv_cell, None, operation, row, col_title, warnings);
        }
        return;
    };

    let m_out = if let Some(mean_cell) = row_cells.first_mut() {
        apply_baseline_cell(mean_cell, Some(b), operation, row, col_title, warnings);
        mean_cell.value.finite_f64()
    } else {
        None
    };

    if let Some(cv_cell) = row_cells.get_mut(1)
        && let Some(cv) = cv_cell.value.finite_f64()
    {
        let cv_new = match (m_opt, m_out, baseline_spread_scale(b, operation)) {
            (Some(m), Some(mo), Some(sc)) if m != 0.0 && mo != 0.0 => {
                let sd_in = (cv / 100.0) * m.abs();
                let sd_out = sd_in * sc;
                let cv_val = if sd_out.is_finite() { (sd_out / mo.abs()) * 100.0 } else { ((sd_in / mo.abs()) * sc) * 100.0 };
                cv_val.is_finite().then_some(cv_val)
            }
            _ => None,
        };
        if let Some(v) = cv_new {
            cv_cell.value = CellValue::Number(v);
        } else {
            cv_cell.value = CellValue::Empty;
            if !cv_cell.excluded {
                if m_opt == Some(0.0) {
                    warnings.push_cell(row, col_title, "input mean is zero; baseline %CV is undefined and blanked", || {
                        String::from("input mean is zero; baseline %CV is undefined and blanked")
                    });
                } else {
                    warnings.push_cell(row, col_title, "baseline %CV undefined; blanked", || format!("baseline %CV undefined for baseline={b}"));
                }
            }
        }
    }
}

fn apply_baseline_transform<F>(cell: &mut Cell, b_opt: Option<f64>, row: usize, col_title: &str, label: &str, warnings: &mut WarningAggregator, op: F)
where
    F: FnOnce(f64, f64) -> Option<f64>,
{
    let Some(v) = cell.value.finite_f64() else {
        return;
    };
    let Some(b) = b_opt else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "missing baseline; blanked", || format!("missing baseline; {label} blanked"));
        }
        return;
    };
    if let Some(out) = op(v, b).filter(|x| x.is_finite()) {
        cell.value = CellValue::Number(out);
    } else {
        cell.value = CellValue::Empty;
        if !cell.excluded {
            warnings.push_cell(row, col_title, "baseline operation undefined; blanked", || format!("baseline {label} undefined for baseline={b}"));
        }
    }
}

fn apply_baseline_cell(
    cell: &mut Cell,
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    apply_baseline_transform(cell, b_opt, row, col_title, "cell", warnings, |v, b| apply_baseline_op(v, b, operation));
}

fn apply_baseline_spread_cell(
    cell: &mut Cell,
    b_opt: Option<f64>,
    operation: BaselineOperation,
    row: usize,
    col_title: &str,
    warnings: &mut WarningAggregator,
) {
    apply_baseline_transform(cell, b_opt, row, col_title, "spread", warnings, |s, b| baseline_spread_scale(b, operation).map(|sc| s * sc));
}

pub(crate) fn apply_baseline_op(v: f64, b: f64, op: BaselineOperation) -> Option<f64> {
    if !v.is_finite() || !b.is_finite() {
        return None;
    }
    let out = match op {
        BaselineOperation::Difference => v - b,
        BaselineOperation::Add => v + b,
        BaselineOperation::Multiply => v * b,
        BaselineOperation::Ratio => (b != 0.0).then(|| v / b)?,
        BaselineOperation::PercentChange => {
            if b == 0.0 {
                return None;
            }
            let diff = v - b;
            let frac = if diff.is_finite() { diff / b } else { v / b - 1.0 };
            frac * 100.0
        }
        BaselineOperation::FractionalChange => {
            if b == 0.0 {
                return None;
            }
            let diff = v - b;
            if diff.is_finite() { diff / b } else { v / b - 1.0 }
        }
    };
    out.is_finite().then_some(out)
}

fn baseline_spread_scale(b: f64, op: BaselineOperation) -> Option<f64> {
    if !b.is_finite() {
        return None;
    }
    let sc = match op {
        BaselineOperation::Difference | BaselineOperation::Add => 1.0,
        BaselineOperation::Multiply => b.abs(),
        BaselineOperation::Ratio | BaselineOperation::FractionalChange => (b != 0.0).then(|| 1.0 / b.abs())?,
        BaselineOperation::PercentChange => (b != 0.0).then(|| 100.0 / b.abs())?,
    };
    sc.is_finite().then_some(sc)
}

#[cfg(test)]
#[path = "normalize_baseline_tests.rs"]
mod tests;
