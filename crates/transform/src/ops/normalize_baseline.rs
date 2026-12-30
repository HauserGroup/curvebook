//! Normalization (`0%..100%` / `0..1`) and baseline removal (`TransformAnalysisSpec::Normalize`,
//! `TransformAnalysisSpec::RemoveBaseline`, `docs/implementation/data-tables-and-transforms.md` §5.2–§5.3).
//!
//! # References
//!
//! - Motulsky, H. (2018). *Intuitive Biostatistics: A Nonmathematical Guide to Statistical Thinking*
//!   (4th ed.). Oxford University Press (linear normalization and baseline-subtraction scaling).
//! - Draper, N. R., & Smith, H. (1998). *Applied Regression Analysis* (3rd ed.). Wiley
//!   (ordinary least-squares linear baseline estimation).

pub use curvebook_doc::BaselineKind;

use curvebook_doc::{BaselineOperation, DataSheet, NormalizeAnchor, ResultCell, ResultScalarEntry, SheetId, TableArchetype, TableKind};
use curvebook_math::sum;

use crate::error::TransformError;
pub(crate) use crate::ops::normalize_baseline_helpers::apply_baseline_op;
use crate::ops::normalize_baseline_helpers::{
    Baselines, LinearBaselineOutcome, any_excluded_in_rows, any_excluded_non_empty_in_row, apply_baseline_to_column, apply_linear_norm_column,
    collect_active_primary_values, collect_row_active_numbers, column_display_name, is_empty_baseline_exempt, linear_baseline_for_col,
    ols_linear_baseline_for_col, row_display_name,
};
use crate::ops::{
    TransformContext, TransformOutput, WarningAggregator, build_summary_tab, snapshot_calculated_variables, validate_parts_of_whole_non_negative,
};
use crate::sheet_helpers::remap_swapped_error_coords_batch;

/// Normalize a [`DataSheet`] between `zero_anchor` and `hundred_anchor`
/// (Motulsky, 2018, *Intuitive Biostatistics*, 4th ed.).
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
            validate_anchor_span(z, h, &source.archetype, Some(c))?;
            let swapped = apply_linear_norm_column(&mut out.archetype, c, z, h, scale, &mut warnings);
            all_swapped.extend(swapped.iter().copied().map(|r| (r, c)));
            scalars.push(ResultScalarEntry { key: String::from("ZeroAnchor"), data_set_index: Some(c), value: z, units: None });
            scalars.push(ResultScalarEntry { key: String::from("HundredAnchor"), data_set_index: Some(c), value: h, units: None });
        }
    } else {
        let z = resolve_anchor(source, zero_anchor, &selected, ctx)?;
        let h = resolve_anchor(source, hundred_anchor, &selected, ctx)?;
        validate_anchor_span(z, h, &source.archetype, None)?;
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

fn validate_anchor_span(z: f64, h: f64, arch: &TableArchetype, col: Option<usize>) -> Result<(), TransformError> {
    if !z.is_finite() || !h.is_finite() {
        return Err(TransformError::InvalidSpec { message: format!("normalization anchors must be finite (zero={z}, hundred={h})") });
    }
    if z == h || sum::varies_only_by_rounding(&[z, h]) {
        let scope = col.map_or_else(|| String::from("global"), |c| format!("for {}", column_display_name(arch, c)));
        return Err(TransformError::InvalidSpec { message: format!("normalization span is zero {scope} (zero={z}, hundred={h})") });
    }
    Ok(())
}

/// Remove baseline using `TransformAnalysisSpec::RemoveBaseline` parameters
/// (Motulsky, 2018; Draper & Smith, 1998).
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

/// Remove baseline using a generalized [`BaselineKind`], retaining unselected columns unchanged
/// (Motulsky, 2018; Draper & Smith, 1998).
pub fn execute_remove_baseline_kind(
    source: &DataSheet,
    baseline: &BaselineKind,
    operation: BaselineOperation,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    execute_remove_baseline_with_options(source, baseline, operation, true, ctx)
}

/// Remove baseline using a generalized [`BaselineKind`] with explicit control over whether
/// unselected (or paired baseline) columns are retained unchanged or dropped from the output sheet
/// (Motulsky, 2018; Draper & Smith, 1998).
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
        NormalizeAnchor::Hooked(hook) => {
            let poisoned = matches!(
                hook,
                curvebook_doc::HookSource::ColumnTitleValue { data_set_index, .. } if *data_set_index > curvebook_doc::MAX_DATA_SETS
            ) || matches!(
                hook,
                curvebook_doc::HookSource::ResultScalar { data_set_index: Some(idx), .. } if *idx > curvebook_doc::MAX_DATA_SETS
            );
            if poisoned {
                return Err(TransformError::InvalidSpec {
                    message: String::from("hooked anchor column was deleted or invalidated by an earlier table edit or conversion"),
                });
            }
            ctx.resolve_hook(hook, source)
        }
        NormalizeAnchor::ControlColumnMean { column } => {
            if *column > curvebook_doc::MAX_DATA_SETS {
                return Err(TransformError::InvalidSpec {
                    message: String::from("control column was deleted or invalidated by an earlier table edit or conversion"),
                });
            }
            let col_count = source.archetype.column_count();
            if *column >= col_count {
                return Err(TransformError::InvalidSpec {
                    message: format!("control column {} is out of bounds for table with {col_count} column(s)", column + 1),
                });
            }
            let vals = collect_active_primary_values(&source.archetype, &[*column]);
            sum::mean(&vals).map_err(|_| TransformError::InvalidInput {
                message: format!("control column {} has no active numeric values", column_display_name(&source.archetype, *column)),
            })
        }
        NormalizeAnchor::ColumnMin => collect_active_primary_values(&source.archetype, cols)
            .into_iter()
            .reduce(f64::min)
            .ok_or_else(|| TransformError::InvalidInput { message: String::from("no active numeric values to compute ColumnMin anchor") }),
        NormalizeAnchor::ColumnMax => collect_active_primary_values(&source.archetype, cols)
            .into_iter()
            .reduce(f64::max)
            .ok_or_else(|| TransformError::InvalidInput { message: String::from("no active numeric values to compute ColumnMax anchor") }),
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
    let pos = if first { "first" } else { "last" };
    let boundary = if first { 0 } else { row_count - 1 };
    let mut vals = Vec::new();
    for step in 0..row_count {
        let row = if first { step } else { row_count - 1 - step };
        vals.clear();
        for &c in cols {
            collect_row_active_numbers(arch, c, row, &mut vals);
        }
        if !vals.is_empty() {
            return sum::mean(&vals)
                .map_err(|_| TransformError::InvalidInput { message: format!("{} has no active numeric values", row_display_name(arch, row, pos)) });
        }
        let excl_cols: Vec<String> =
            cols.iter().copied().filter(|&c| any_excluded_non_empty_in_row(arch, c, row)).map(|c| column_display_name(arch, c)).collect();
        if !excl_cols.is_empty() {
            return Err(TransformError::InvalidInput {
                message: format!(
                    "{} for {} has all values excluded (no active numeric values)",
                    row_display_name(arch, row, pos),
                    excl_cols.join(", ")
                ),
            });
        }
    }
    let col_names: Vec<String> = cols.iter().map(|&c| column_display_name(arch, c)).collect();
    Err(TransformError::InvalidInput {
        message: format!("{} for {} has no active numeric values", row_display_name(arch, boundary, pos), col_names.join(", ")),
    })
}

fn validate_each_baseline_column_has_data(arch: &TableArchetype, cols: &[usize], row_count: usize) -> Result<(), TransformError> {
    for &c in cols {
        let col_vals = collect_active_primary_values(arch, &[c]);
        if col_vals.is_empty() {
            let excluded = row_count > 0 && any_excluded_in_rows(arch, &[c], 0..=(row_count - 1));
            if excluded || !is_empty_baseline_exempt(arch, &[c]) {
                return Err(TransformError::InvalidInput {
                    message: format!("baseline column {} contains no active numeric values", column_display_name(arch, c)),
                });
            }
        }
    }
    Ok(())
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
            validate_each_baseline_column_has_data(&source.archetype, cols, row_count)?;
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
            validate_each_baseline_column_has_data(&source.archetype, cols, row_count)?;
            let vals = collect_active_primary_values(&source.archetype, cols);
            let names: Vec<String> = cols.iter().map(|&c| column_display_name(&source.archetype, c)).collect();
            let grand = sum::mean(&vals).map_err(|_| TransformError::InvalidInput {
                message: format!("baseline column(s) {} contain no active numeric values", names.join(", ")),
            })?;
            Ok(Baselines::Constant(Some(grand)))
        }
        BaselineKind::Constant(v) => {
            if !v.is_finite() {
                return Err(TransformError::InvalidSpec { message: format!("baseline constant must be finite, got {v}") });
            }
            Ok(Baselines::Constant(Some(*v)))
        }
        BaselineKind::RowRangeMean { start_row, end_row } => {
            if *start_row > curvebook_doc::MAX_ROWS || *end_row > curvebook_doc::MAX_ROWS {
                return Err(TransformError::InvalidSpec {
                    message: String::from("baseline row range references row(s) deleted or invalidated by an earlier table edit"),
                });
            }
            if row_count == 0 || *start_row > *end_row || *end_row >= row_count {
                return Err(TransformError::InvalidSpec {
                    message: format!("invalid baseline row range {}..={} for table with {row_count} row(s)", start_row + 1, end_row + 1),
                });
            }
            let mut out = Vec::with_capacity(selected.len());
            let mut vals = Vec::new();
            for &c in selected {
                vals.clear();
                for r in *start_row..=*end_row {
                    collect_row_active_numbers(&source.archetype, c, r, &mut vals);
                }
                let mean_opt = sum::mean(&vals).ok();
                if mean_opt.is_none() {
                    let excluded = any_excluded_in_rows(&source.archetype, &[c], *start_row..=*end_row);
                    if excluded || !is_empty_baseline_exempt(&source.archetype, &[c]) {
                        let col_name = column_display_name(&source.archetype, c);
                        let reason = if excluded { " has all values excluded (no active numeric values)" } else { " has no active numeric values" };
                        return Err(TransformError::InvalidInput {
                            message: format!("baseline row range {}..={} for {col_name}{reason}", start_row + 1, end_row + 1),
                        });
                    }
                }
                out.push(mean_opt);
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
            let mut first_soft_err: Option<TransformError> = None;
            let mut any_valid = false;
            for &c in selected {
                match linear_baseline_for_col(&source.archetype, c, row_count, *first_k, *last_k) {
                    LinearBaselineOutcome::Valid(col_base) => {
                        if col_base.iter().any(Option::is_some) {
                            any_valid = true;
                        }
                        out.push(col_base);
                    }
                    LinearBaselineOutcome::HardMissing(err) => return Err(err),
                    LinearBaselineOutcome::SoftMissing(err) => {
                        if first_soft_err.is_none() {
                            first_soft_err = Some(err);
                        }
                        out.push(vec![None; row_count]);
                    }
                }
            }
            if !any_valid && let Some(err) = first_soft_err {
                return Err(err);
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
                    if row_bases.iter().all(Option::is_none) {
                        let excluded = row_count > 0 && any_excluded_in_rows(&source.archetype, &[base_col], 0..=(row_count - 1));
                        if excluded || !is_empty_baseline_exempt(&source.archetype, &[base_col]) {
                            return Err(TransformError::InvalidInput {
                                message: format!(
                                    "paired baseline column {} for {} contains no active numeric values",
                                    column_display_name(&source.archetype, base_col),
                                    column_display_name(&source.archetype, c)
                                ),
                            });
                        }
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
                out.push(ols_linear_baseline_for_col(&source.archetype, c, row_count, *first_k, *last_k)?);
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
        if c > curvebook_doc::MAX_DATA_SETS {
            return Err(TransformError::InvalidSpec {
                message: String::from("baseline column was deleted or invalidated by an earlier table edit or conversion"),
            });
        }
        if c >= col_count {
            return Err(TransformError::InvalidSpec { message: format!("baseline column {} exceeds table column count ({col_count})", c + 1) });
        }
    }
    Ok(())
}

#[cfg(test)]
#[path = "normalize_baseline_tests.rs"]
mod tests;
