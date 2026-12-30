//! Mathematical transforms on X and/or Y series with analytical and endpoint error
//! propagation (`TransformAnalysisSpec::Math`, `docs/implementation/data-tables-and-transforms.md` §5.1).
//!
//! ## Subcolumn Error Propagation Contract
//! - `MeanSdN`, `MeanSemN`, and `MeanCvN` preserve their `[Mean, Spread, N]` 3-subcolumn schema:
//!   `FirstOrderDeltaMethod` scales spread by `|g'(mean)|` (converting `MeanCvN` via
//!   `SD = (CV / 100) * |mean|` before and `100 * SD_out / |mean_out|` after); `ReplicateEndpoints`
//!   evaluates `[mean - SD, mean + SD]` and stores the symmetric half-width
//!   `0.5 * |g(mean + SD) - g(mean - SD)|` (complementing the endpoint-interval description on
//!   [`ErrorPropagationMode::ReplicateEndpoints`]).
//! - `MeanLowHigh` retains `[Mean, -Error, +Error]` (`ReplicateEndpoints` maps `[mean - (-Err),
//!   mean + (+Err)]` to sorted `[lo_end, hi_end]` offsets; `FirstOrderDeltaMethod` scales each
//!   offset by `|g'(mean)|` and swaps `-Error <-> +Error` when `g'(mean) < 0`).
//! - `UpperLowerLimits` and `MedianIqr` transform center and bounds independently and reorder (or
//!   swap when `g' < 0`) lower/upper limits.
//! - Whenever an endpoint, derivative, zero CV denominator (`mean_out == 0`), or explicit bound
//!   falls outside the transform domain and blanks an active spread/error cell, a non-fatal warning
//!   is emitted.
//!
//! References:
//! - Joint Committee for Guides in Metrology (2008). *Evaluation of measurement data — Guide to
//!   the expression of uncertainty in measurement* (JCGM 100:2008 / GUM §5.1.2).
//!   `doi:10.59161/JCGM100-2008E`.
//! - Lineweaver, H., & Burk, D. (1934). The determination of enzyme dissociation constants.
//!   *Journal of the American Chemical Society*, 56(3), 658–666. `doi:10.1021/ja01318a036`.
//! - Cornish-Bowden, A. (2012). *Fundamentals of Enzyme Kinetics* (4th ed.). Wiley-Blackwell.
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Prentice Hall (logit, probit, and
//!   angular arcsine square-root transformations).

use std::collections::HashMap;

use curvebook_doc::{
    AsymmetricCiTransformPolicy, Cell, CellValue, DataSetColumn, DataSheet, DocError, ErrorPropagationMode, InfoSheet, MathTransformPreset,
    PharmacologyTransformPreset, ResultCell, SubcolumnMode, TableArchetype, TableFormatMetadata, TableKind, XColumnMode, default_column_label,
};
use curvebook_math::{dist, sum};

use crate::error::TransformError;
use crate::formula::{Expr, FormulaEvalBudget, eval_column_expr_with_rng, expr_uses_column_or_window_ops};
use crate::ops::{
    TransformContext, TransformOutput, WarningAggregator, build_summary_tab, snapshot_calculated_variables, swap_error_bound_cells,
    validate_parts_of_whole_non_negative,
};
use crate::sheet_helpers::remap_swapped_error_coords_batch;

/// Extended mathematical transform operation supporting presets, constant arithmetic, arbitrary
/// antilogs, and custom user expressions.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MathTransformOp {
    /// Delegate to a document-layer [`MathTransformPreset`].
    Preset(MathTransformPreset),
    /// Base-10 logarithm `log10(u)` (`u > 0`).
    Log10,
    /// Natural logarithm `ln(u)` (`u > 0`).
    Ln,
    /// Base-2 logarithm `log2(u)` (`u > 0`).
    Log2,
    /// Base-10 exponential `10^u`.
    Exp10,
    /// Natural exponential `exp(u)`.
    ExpE,
    /// Multiplicative inverse `1 / u` (`u != 0`).
    Reciprocal,
    /// Quadratic square `u^2`.
    Square,
    /// Principal square root `sqrt(u)` (`u >= 0`).
    Sqrt,
    /// Scale by constant factor `u * k`.
    MultiplyByConstant(f64),
    /// Divide by non-zero constant `u / k` (`k != 0`).
    DivideByConstant(f64),
    /// Add constant offset `u + c`.
    AddConstant(f64),
    /// Subtract constant offset `u - c`.
    SubtractConstant(f64),
    /// Unit-proportion log-odds `ln(u / (1 - u))` (`u in (0, 1)`).
    Logit,
    /// Arbitrary-base exponential `base^u` (`base > 0`, `base != 1`).
    Antilog {
        /// Positive exponential base (`> 0`, `!= 1`).
        base: f64,
    },
    /// Finney's probit transform `5 + Phi^{-1}(u)` (`u in (0, 1)`, Finney 1971; Zar 2010).
    Probit,
    /// Angular arcsine square-root transform `arcsin(sqrt(u))` in radians (`u in [0, 1]`).
    ArcsinSqrt,
    /// Custom scalar formula expression evaluated with bindings `x`, `y`, and paired `InfoSheet` constants.
    UserExpression(String),
}

/// Extended options for [`execute_math_transform_with_options`] corresponding to the additive
/// fields of [`curvebook_doc::TransformAnalysisSpec::Math`].
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct MathTransformOptions {
    /// Optional biochemical/pharmacology linearizing transform preset (`LineweaverBurk`, `EadieHofstee`, `HanesWoolf`, `Scatchard`, `Hill`).
    pub pharmacology_preset: Option<PharmacologyTransformPreset>,
    /// When `true`, swaps *X* and *Y* columns on a single-dataset `XyTable`.
    pub interchange_xy: bool,
    /// Optional finite value substituted for `X == 0.0` before applying *X* or pharmacology transforms.
    pub zero_x_substitute: Option<f64>,
    /// Policy governing confidence-interval / spread propagation on pre-summarized subcolumns.
    pub asymmetric_ci_policy: AsymmetricCiTransformPolicy,
}

#[path = "math_presets.rs"]
mod presets;

/// Value that a transform with `preset` stores for `v`, or `None` outside its domain
/// (Zar 2010 for the logit, probit and angular transformations).
#[must_use]
pub fn math_preset_value(preset: MathTransformPreset, v: f64) -> Option<f64> {
    presets::eval_preset(preset, v)
}
use self::presets::{CompiledOp, IntervalImage, MathColumnEnv, UserExprDomainProbe, transformed_axis_title};

/// Apply a single [`MathTransformOp`] to Y (and optionally X) columns.
pub fn execute_math_op(
    source: &DataSheet,
    y_op: &MathTransformOp,
    error_propagation: ErrorPropagationMode,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    execute_math_transform(source, None, Some(y_op), error_propagation, ctx)
}

/// Apply optional mathematical transforms on X and/or Y columns with error propagation.
pub fn execute_math_transform(
    source: &DataSheet,
    x_op: Option<&MathTransformOp>,
    y_op: Option<&MathTransformOp>,
    error_propagation: ErrorPropagationMode,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    execute_math_transform_with_options(source, x_op, y_op, error_propagation, &MathTransformOptions::default(), ctx)
}

/// Apply optional mathematical transforms on X and/or Y columns together with pharmacology
/// linearizing presets, `X == 0` substitution, X/Y interchange, and asymmetric CI error policies.
pub fn execute_math_transform_with_options(
    source: &DataSheet,
    x_op: Option<&MathTransformOp>,
    y_op: Option<&MathTransformOp>,
    error_propagation: ErrorPropagationMode,
    options: &MathTransformOptions,
    ctx: &TransformContext<'_>,
) -> Result<TransformOutput, TransformError> {
    execute_math_transform_with_options_alpha(source, x_op, y_op, error_propagation, options, ctx, 0.05)
}

pub(crate) fn execute_math_transform_with_options_alpha(
    source: &DataSheet,
    x_op: Option<&MathTransformOp>,
    y_op: Option<&MathTransformOp>,
    error_propagation: ErrorPropagationMode,
    options: &MathTransformOptions,
    ctx: &TransformContext<'_>,
    ci_alpha: f64,
) -> Result<TransformOutput, TransformError> {
    if !ci_alpha.is_finite() || !(0.0 < ci_alpha && ci_alpha < 1.0) {
        return Err(TransformError::InvalidSpec { message: format!("confidence alpha must be in (0, 1), got {ci_alpha}") });
    }
    source.archetype.validate()?;
    if matches!(source.archetype, TableArchetype::Survival(_)) && y_op.is_some() {
        return Err(TransformError::IncompatibleTable { operation: "math_transform_y", kind: TableKind::Survival });
    }
    if let Some(sub) = options.zero_x_substitute
        && !sub.is_finite()
    {
        return Err(TransformError::InvalidSpec { message: format!("zero_x_substitute must be finite, got {sub}") });
    }
    if let Some(preset) = options.pharmacology_preset {
        if !matches!(source.archetype, TableArchetype::Xy(_)) {
            return Err(TransformError::IncompatibleTable { operation: "pharmacology transform preset", kind: source.kind() });
        }
        if let PharmacologyTransformPreset::Hill { y_max: Some(ym) } = preset
            && !ym.is_finite()
        {
            return Err(TransformError::InvalidSpec { message: format!("Hill y_max must be finite, got {ym}") });
        }
    }
    if options.interchange_xy && !matches!(source.archetype, TableArchetype::Xy(_)) {
        return Err(TransformError::IncompatibleTable { operation: "interchange X and Y", kind: source.kind() });
    }

    let compiled_x = x_op.map(CompiledOp::compile).transpose()?;
    let compiled_y = y_op.map(CompiledOp::compile).transpose()?;

    let mut out = source.clone();
    let (id, title) = ctx.derived_ids(source, "math", "Transform");
    out.id = curvebook_doc::SheetId::new(id);
    out.title = title;
    out.frozen = false;
    out.linked_regions.clear();

    let mut state = MathTransformState {
        err_mode: error_propagation,
        ci_policy: options.asymmetric_ci_policy,
        ci_alpha,
        info: ctx.primary_info_sheet(),
        count: 0,
        warnings: WarningAggregator::default(),
        t_cache: HashMap::new(),
        rng_counter: 0,
    };

    if let Some(sub) = options.zero_x_substitute {
        apply_zero_x_substitution(&mut out.archetype, sub, &mut state.count)?;
    }

    let mut active_ctx = std::borrow::Cow::Borrowed(ctx);
    if let Some(preset) = options.pharmacology_preset {
        let col_count = out.archetype.column_count();
        let selected = active_ctx.active_columns(col_count)?;
        if state.apply_pharmacology_preset(&mut out, preset, &selected)? {
            let mut remapped = ctx.clone();
            remapped.selected_data_sets = vec![0];
            active_ctx = std::borrow::Cow::Owned(remapped);
        }
    }

    let (x_values_before, x_raw_before): (Vec<Option<f64>>, Vec<Option<f64>>) = match &out.archetype {
        TableArchetype::Xy(xy) => (
            (0..xy.row_count()).map(|r| xy.x_summary_at(r).ok().flatten()).collect(),
            (0..xy.row_count()).map(|r| xy.x_summary_at(r).ok().flatten().or_else(|| xy.raw_x_value_at(r))).collect(),
        ),
        _ => (Vec::new(), Vec::new()),
    };

    if let Some(ref cx) = compiled_x {
        match &mut out.archetype {
            TableArchetype::Xy(xy) => {
                state.transform_xy_x_axis(xy, cx)?;
            }
            TableArchetype::Survival(srv) => {
                let time_title = if srv.time_title.trim().is_empty() { "Time" } else { srv.time_title.trim() }.to_owned();
                for (r, time_cell) in srv.times.iter_mut().enumerate() {
                    let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &time_title };
                    state.transform_single_cell(time_cell, cx, loc);
                    if let Some(t_val) = time_cell.active_number()
                        && t_val < 0.0
                    {
                        return Err(TransformError::Doc(DocError::InvalidCellValue {
                            archetype: TableKind::Survival,
                            row: r,
                            col: 0,
                            reason: "elapsed survival time must be >= 0",
                        }));
                    }
                }
                retitle_axis(&mut srv.time_title, cx);
            }
            _ => {}
        }
        out.update_format_metadata(TableFormatMetadata::clear_x_values);
    }

    if let Some(ref cy) = compiled_y {
        let col_count = out.archetype.column_count();
        let selected = active_ctx.active_columns(col_count)?;
        let swapped = state.transform_archetype_y(&mut out.archetype, &selected, cy, &x_values_before, &x_raw_before)?;
        remap_sheet_swapped_coords(&mut out, &swapped);
    }

    if options.interchange_xy {
        let col_count = out.archetype.column_count();
        let selected = active_ctx.active_columns(col_count)?;
        apply_interchange_xy(&mut out, &selected)?;
    }

    out.prune_stale_cell_metadata();
    out.validate()?;
    let warnings = state.warnings.into_warnings();
    let summary_tab = build_summary_tab(
        "Math transform summary",
        vec![
            ("Transformed cells", ResultCell::Number { value: state.count as f64, prefix: None, units: None }),
            ("Warnings", ResultCell::Number { value: warnings.len() as f64, prefix: None, units: None }),
        ],
        warnings.clone(),
    );

    Ok(TransformOutput { data_sheet: out, summary_tab, scalars: Vec::new(), warnings })
}

fn materialize_xy_x_cells(xy: &mut curvebook_doc::XyTable) -> SubcolumnMode {
    match xy.x_mode {
        XColumnMode::Numbers { subcolumn_mode } => subcolumn_mode,
        XColumnMode::DateOrElapsedTime { .. } | XColumnMode::GeneratedSequence { .. } => {
            let rows = xy.row_count();
            let mut materialized = Vec::with_capacity(rows);
            for r in 0..rows {
                materialized.push(vec![xy.materialized_x_cell_at(r)]);
            }
            xy.x_cells = materialized.into();
            xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
            xy.x_subcolumn_titles.clear();
            SubcolumnMode::Single
        }
    }
}

/// Rename an axis after a built-in transform. A user formula keeps the title, because its result has no known name.
fn retitle_axis(title: &mut String, op: &CompiledOp) {
    if let CompiledOp::Preset(preset) = op {
        *title = crate::ops::bounded_suffixed_str("", &transformed_axis_title(title, *preset), curvebook_doc::MAX_TITLE_BYTES);
    }
}

fn apply_zero_x_substitution(arch: &mut TableArchetype, substitute: f64, count: &mut usize) -> Result<(), TransformError> {
    match arch {
        TableArchetype::Xy(xy) => {
            let sub_mode = materialize_xy_x_cells(xy);
            if sub_mode.is_pre_summarized() {
                for row_cells in &mut xy.x_cells {
                    if let Some(center) = row_cells.first_mut()
                        && center.value.finite_f64() == Some(0.0)
                    {
                        center.value = CellValue::Number(substitute);
                        *count += 1;
                    }
                }
            } else {
                for row_cells in &mut xy.x_cells {
                    for cell in row_cells {
                        if cell.value.finite_f64() == Some(0.0) {
                            cell.value = CellValue::Number(substitute);
                            *count += 1;
                        }
                    }
                }
            }
            Ok(())
        }
        TableArchetype::Survival(srv) => {
            for (r, cell) in srv.times.iter_mut().enumerate() {
                if cell.value.finite_f64() == Some(0.0) {
                    if substitute < 0.0 {
                        return Err(TransformError::Doc(DocError::InvalidCellValue {
                            archetype: TableKind::Survival,
                            row: r,
                            col: 0,
                            reason: "elapsed survival time must be >= 0",
                        }));
                    }
                    cell.value = CellValue::Number(substitute);
                    *count += 1;
                }
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

fn xy_primary_y_per_row(xy: &curvebook_doc::XyTable, col: usize) -> Vec<Option<f64>> {
    let Some(ds) = xy.data_sets.get(col) else {
        return Vec::new();
    };
    (0..xy.row_count())
        .map(|r| {
            let subs = ds.cells.get(r)?;
            if xy.y_subcolumn_mode.is_pre_summarized() || xy.y_subcolumn_mode == SubcolumnMode::Single {
                subs.first().and_then(Cell::active_number)
            } else {
                let active: Vec<f64> = subs.iter().filter_map(Cell::active_number).collect();
                if active.is_empty() { None } else { sum::mean(&active).ok() }
            }
        })
        .collect()
}

fn retain_single_xy_dataset(out: &mut DataSheet, keep_col: usize) {
    if let TableArchetype::Xy(xy) = &mut out.archetype
        && xy.data_sets.len() > 1
        && let Some(chosen) = xy.data_sets.try_remove(keep_col)
    {
        xy.data_sets = vec![chosen];
        out.exclusion_notes.retain_mut(|note| {
            if note.coord.col == keep_col {
                note.coord.col = 0;
                true
            } else {
                false
            }
        });
        out.plate_well_origins.retain_mut(|origin| {
            if origin.coord.col == keep_col {
                origin.coord.col = 0;
                true
            } else {
                false
            }
        });
        out.update_format_metadata(|fmt| fmt.map_columns(|c| (c == keep_col).then_some(0)));
    }
}

struct MathTransformState<'a> {
    err_mode: ErrorPropagationMode,
    ci_policy: AsymmetricCiTransformPolicy,
    ci_alpha: f64,
    info: Option<&'a InfoSheet>,
    count: usize,
    warnings: WarningAggregator,
    t_cache: HashMap<u64, Option<f64>>,
    rng_counter: u64,
}

#[derive(Clone, Copy)]
struct RowTransformLoc<'a> {
    x_val: Option<f64>,
    is_x_axis: bool,
    row_idx: usize,
    col_title: &'a str,
}

impl MathTransformState<'_> {
    fn apply_pharmacology_preset(
        &mut self,
        out: &mut DataSheet,
        preset: PharmacologyTransformPreset,
        selected: &[usize],
    ) -> Result<bool, TransformError> {
        let TableArchetype::Xy(xy) = &mut out.archetype else {
            return Err(TransformError::IncompatibleTable { operation: "pharmacology transform preset", kind: out.kind() });
        };
        let _ = materialize_xy_x_cells(xy);
        let x_before: Vec<Option<f64>> = (0..xy.row_count()).map(|r| xy.x_summary_at(r).ok().flatten()).collect();
        let x_row_excl: Vec<bool> = (0..xy.row_count()).map(|r| xy_row_x_excluded(xy, r)).collect();

        match preset {
            PharmacologyTransformPreset::LineweaverBurk => {
                let recip = CompiledOp::Preset(MathTransformPreset::Reciprocal);
                self.transform_xy_x_axis(xy, &recip)?;
                let swapped = self.transform_archetype_y(&mut out.archetype, selected, &recip, &x_before, &[])?;
                remap_sheet_swapped_coords(out, &swapped);
                Ok(false)
            }
            PharmacologyTransformPreset::HanesWoolf => {
                let op = CompiledOp::HanesWoolfY;
                let swapped = self.transform_archetype_y(&mut out.archetype, selected, &op, &x_before, &[])?;
                remap_sheet_swapped_coords(out, &swapped);
                Ok(false)
            }
            PharmacologyTransformPreset::Hill { y_max } => {
                let mut col_ops = Vec::with_capacity(selected.len());
                for &c in selected {
                    let ym = match y_max {
                        Some(v) => v,
                        None => {
                            let vals: Vec<f64> = xy_primary_y_per_row(xy, c).into_iter().flatten().collect();
                            vals.into_iter().reduce(f64::max).ok_or_else(|| TransformError::InvalidInput {
                                message: format!("Hill transform column {c} has no active numeric values to infer Y_max"),
                            })?
                        }
                    };
                    col_ops.push((c, CompiledOp::HillY { y_max: ym }));
                }
                let log10 = CompiledOp::Preset(MathTransformPreset::Log10);
                self.transform_xy_x_axis(xy, &log10)?;
                let swapped = self.transform_datasets_with_ci_ops(&mut xy.data_sets, &mut xy.y_subcolumn_mode, &col_ops, &x_before)?;
                remap_sheet_swapped_coords(out, &swapped);
                Ok(false)
            }
            PharmacologyTransformPreset::EadieHofstee => {
                let [c] = selected else {
                    return Err(TransformError::InvalidSpec {
                        message: format!("Eadie-Hofstee transform requires a single selected dataset (got {})", selected.len()),
                    });
                };
                let c = *c;
                let y_primary = xy_primary_y_per_row(xy, c);
                let x_title = if xy.x_title.trim().is_empty() { "X" } else { xy.x_title.trim() }.to_owned();
                xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
                xy.x_subcolumn_titles.clear();
                xy.x_title = String::from("Y / X");
                xy.x_cells = (0..xy.row_count())
                    .map(|r| {
                        let excluded = x_row_excl.get(r).copied().unwrap_or(false);
                        let value = match (x_before.get(r).copied().flatten(), y_primary.get(r).copied().flatten()) {
                            (Some(x), Some(y)) if x != 0.0 && (y / x).is_finite() => {
                                self.count += 1;
                                CellValue::Number(y / x)
                            }
                            (Some(_), Some(_)) => {
                                self.warnings.push_cell(r, &x_title, "Eadie-Hofstee X = Y / X undefined for X = 0; cell blanked", || {
                                    String::from("Eadie-Hofstee X = Y / X undefined for X = 0; cell blanked")
                                });
                                CellValue::Empty
                            }
                            _ => CellValue::Empty,
                        };
                        vec![Cell { value, excluded }]
                    })
                    .collect();
                retain_single_xy_dataset(out, c);
                Ok(true)
            }
            PharmacologyTransformPreset::Scatchard => {
                let [c] = selected else {
                    return Err(TransformError::InvalidSpec {
                        message: format!("Scatchard transform requires a single selected dataset (got {})", selected.len()),
                    });
                };
                let c = *c;
                let y_primary = xy_primary_y_per_row(xy, c);
                xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single };
                xy.x_subcolumn_titles.clear();
                xy.x_title = String::from("Bound (Y)");
                xy.x_cells = (0..xy.row_count())
                    .map(|r| {
                        let excluded = x_row_excl.get(r).copied().unwrap_or(false);
                        let value = match y_primary.get(r).copied().flatten() {
                            Some(y) if y.is_finite() => {
                                self.count += 1;
                                CellValue::Number(y)
                            }
                            _ => CellValue::Empty,
                        };
                        vec![Cell { value, excluded }]
                    })
                    .collect();
                let div_x = CompiledOp::DivideByX;
                let swapped = self.transform_archetype_y(&mut out.archetype, &[c], &div_x, &x_before, &[])?;
                remap_sheet_swapped_coords(out, &swapped);
                retain_single_xy_dataset(out, c);
                Ok(true)
            }
        }
    }

    fn t_crit_for_df(&mut self, df: f64) -> Option<f64> {
        let key = df.to_bits();
        if let Some(&cached) = self.t_cache.get(&key) {
            return cached;
        }
        let val = dist::student_t_two_sided_isf(self.ci_alpha, df).ok();
        self.t_cache.insert(key, val);
        val
    }

    fn eval_user_expr_column(
        &mut self,
        expr: &Expr,
        vals: &[Option<f64>],
        x_vals: Option<&[Option<f64>]>,
        is_x_axis: bool,
    ) -> Result<Vec<Option<f64>>, TransformError> {
        if vals.is_empty() {
            return Ok(Vec::new());
        }
        let env = MathColumnEnv { vals, x_vals, is_x_axis, info: self.info };
        let mut budget = FormulaEvalBudget::default();
        let out = eval_column_expr_with_rng(expr, &env, None, &mut budget, &mut self.rng_counter)?;
        Ok(out.into_iter().map(|v| v.as_finite_f64()).collect())
    }

    fn apply_eval_result_to_cell(&mut self, cell: &mut Cell, res: Option<f64>, row_idx: usize, col_title: &str) {
        let Some(v) = cell.value.finite_f64() else {
            return;
        };
        if let Some(out) = res {
            cell.value = CellValue::Number(out);
            self.count += 1;
        } else {
            cell.value = CellValue::Empty;
            if !cell.excluded {
                self.warnings.push_cell(row_idx, col_title, "outside transform domain; blanked", || format!("value {v} outside transform domain"));
            }
        }
    }

    /// Transform the X values and rename the axis after the quantity it now holds.
    fn transform_xy_x_axis(&mut self, xy: &mut curvebook_doc::XyTable, op: &CompiledOp) -> Result<(), TransformError> {
        self.transform_xy_x_values(xy, op)?;
        retitle_axis(&mut xy.x_title, op);
        Ok(())
    }

    fn transform_xy_x_values(&mut self, xy: &mut curvebook_doc::XyTable, op: &CompiledOp) -> Result<(), TransformError> {
        let sub_mode = materialize_xy_x_cells(xy);
        let x_title = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.trim().to_owned() };
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints && sub_mode.supports_parametric_moments() {
            for (r, row_cells) in xy.x_cells.iter_mut().enumerate() {
                let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &x_title };
                let _ = self.convert_parametric_row_to_asymmetric_ci(row_cells, sub_mode, op, loc);
            }
            xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::UpperLowerLimits };
            xy.x_subcolumn_titles.clear();
            return Ok(());
        }

        if sub_mode == SubcolumnMode::Single
            && let CompiledOp::UserExpr(expr) = op
        {
            let vals: Vec<Option<f64>> = xy.x_cells.iter().map(|row| row.first().and_then(Cell::active_number)).collect();
            let results = self.eval_user_expr_column(expr, &vals, None, true)?;
            let elementwise = !expr_uses_column_or_window_ops(expr);
            for (r, (row_cells, res)) in xy.x_cells.iter_mut().zip(results).enumerate() {
                if let Some(cell) = row_cells.first_mut() {
                    if cell.excluded && elementwise {
                        let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &x_title };
                        self.transform_single_cell(cell, op, loc);
                    } else {
                        self.apply_eval_result_to_cell(cell, res, r, &x_title);
                    }
                }
            }
            return Ok(());
        }

        for (r, row_cells) in xy.x_cells.iter_mut().enumerate() {
            let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &x_title };
            self.transform_row_slice(row_cells, sub_mode, op, loc);
        }
        Ok(())
    }

    fn transform_datasets_with_ci(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: &mut SubcolumnMode,
        selected: &[usize],
        op: &CompiledOp,
        x_ctx: &[Option<f64>],
        x_raw: &[Option<f64>],
    ) -> Result<Vec<(usize, usize)>, TransformError> {
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints && mode.supports_parametric_moments() {
            if selected.len() != data_sets.len() {
                return Err(TransformError::InvalidSpec {
                    message: format!(
                        "AsymmetricEndpoints requires selecting all {} data sets on pre-summarized {:?} tables (got {} selected) because SubcolumnMode applies table-wide",
                        data_sets.len(),
                        *mode,
                        selected.len()
                    ),
                });
            }
            let col_ops: Vec<(usize, &CompiledOp)> = selected.iter().map(|&c| (c, op)).collect();
            return Ok(self.convert_parametric_datasets_to_asymmetric_ci(data_sets, mode, &col_ops, x_ctx));
        }
        self.transform_dataset_vec(data_sets, *mode, selected, op, x_ctx, x_raw)
    }

    fn transform_datasets_with_ci_ops(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: &mut SubcolumnMode,
        col_ops: &[(usize, CompiledOp)],
        x_ctx: &[Option<f64>],
    ) -> Result<Vec<(usize, usize)>, TransformError> {
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints && mode.supports_parametric_moments() {
            if col_ops.len() != data_sets.len() {
                return Err(TransformError::InvalidSpec {
                    message: format!(
                        "AsymmetricEndpoints requires selecting all {} data sets on pre-summarized {:?} tables (got {} selected) because SubcolumnMode applies table-wide",
                        data_sets.len(),
                        *mode,
                        col_ops.len()
                    ),
                });
            }
            let refs: Vec<(usize, &CompiledOp)> = col_ops.iter().map(|(c, op)| (*c, op)).collect();
            return Ok(self.convert_parametric_datasets_to_asymmetric_ci(data_sets, mode, &refs, x_ctx));
        }
        let mut all_swapped = Vec::new();
        for (c, op) in col_ops {
            all_swapped.extend(self.transform_dataset_vec(data_sets, *mode, &[*c], op, x_ctx, &[])?);
        }
        Ok(all_swapped)
    }

    fn convert_parametric_datasets_to_asymmetric_ci(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: &mut SubcolumnMode,
        col_ops: &[(usize, &CompiledOp)],
        x_ctx: &[Option<f64>],
    ) -> Vec<(usize, usize)> {
        let old_mode = *mode;
        let mut swapped_cells = Vec::new();
        for &(c, op) in col_ops {
            if let Some(ds) = data_sets.get_mut(c) {
                ds.subcolumn_titles.clear();
                let col_title = dataset_display_title(ds, c);
                for (r, row_cells) in ds.cells.iter_mut().enumerate() {
                    let loc = RowTransformLoc { x_val: x_ctx.get(r).copied().flatten(), is_x_axis: false, row_idx: r, col_title: &col_title };
                    if self.convert_parametric_row_to_asymmetric_ci(row_cells, old_mode, op, loc) {
                        swapped_cells.push((r, c));
                    }
                }
            }
        }
        *mode = SubcolumnMode::UpperLowerLimits;
        swapped_cells
    }

    fn transform_archetype_y(
        &mut self,
        arch: &mut TableArchetype,
        selected: &[usize],
        op: &CompiledOp,
        x_ctx: &[Option<f64>],
        x_raw: &[Option<f64>],
    ) -> Result<Vec<(usize, usize)>, TransformError> {
        let swapped = match arch {
            TableArchetype::Xy(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.y_subcolumn_mode, selected, op, x_ctx, x_raw)?,
            TableArchetype::Column(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.subcolumn_mode, selected, op, x_ctx, x_raw)?,
            TableArchetype::Grouped(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.subcolumn_mode, selected, op, x_ctx, x_raw)?,
            TableArchetype::Contingency(t) => {
                let swapped = self.transform_dataset_vec(&mut t.data_sets, SubcolumnMode::Single, selected, op, x_ctx, x_raw)?;
                t.validate_counts()?;
                swapped
            }
            TableArchetype::Survival(_) => {
                return Err(TransformError::IncompatibleTable { operation: "math_transform_y", kind: TableKind::Survival });
            }
            TableArchetype::PartsOfWhole(t) => {
                let swapped = self.transform_dataset_vec(&mut t.data_sets, SubcolumnMode::Single, selected, op, x_ctx, x_raw)?;
                validate_parts_of_whole_non_negative(t)?;
                swapped
            }
            TableArchetype::Nested(t) => {
                for &c in selected {
                    if let Some(grp) = t.groups.get_mut(c) {
                        let mode = SubcolumnMode::RawReplicates(grp.biological_unit_count().max(1));
                        let col_title = if grp.title.trim().is_empty() { default_column_label(c) } else { grp.title.trim().to_owned() };
                        for (r, row_cells) in grp.cells.iter_mut().enumerate() {
                            let loc = RowTransformLoc { x_val: None, is_x_axis: false, row_idx: r, col_title: &col_title };
                            self.transform_row_slice(row_cells, mode, op, loc);
                        }
                    }
                }
                Vec::new()
            }
            TableArchetype::MultipleVariables(_) => {
                if let TableArchetype::MultipleVariables(mv) = arch {
                    for &c in selected {
                        if let Some(var) = mv.variables.get_mut(c) {
                            let col_title = if var.title.trim().is_empty() { default_column_label(c) } else { var.title.trim().to_owned() };
                            if let CompiledOp::UserExpr(expr) = op {
                                let vals: Vec<Option<f64>> = var.cells.iter().map(Cell::active_number).collect();
                                let results = self.eval_user_expr_column(expr, &vals, None, false)?;
                                let elementwise = !expr_uses_column_or_window_ops(expr);
                                for (r, (cell, res)) in var.cells.iter_mut().zip(results).enumerate() {
                                    if cell.excluded && elementwise {
                                        self.transform_single_cell(
                                            cell,
                                            op,
                                            RowTransformLoc { x_val: None, is_x_axis: false, row_idx: r, col_title: &col_title },
                                        );
                                    } else {
                                        self.apply_eval_result_to_cell(cell, res, r, &col_title);
                                    }
                                }
                            } else {
                                for (r, cell) in var.cells.iter_mut().enumerate() {
                                    let loc = RowTransformLoc { x_val: None, is_x_axis: false, row_idx: r, col_title: &col_title };
                                    self.transform_row_slice(std::slice::from_mut(cell), SubcolumnMode::Single, op, loc);
                                }
                            }
                        }
                    }
                }
                snapshot_calculated_variables(arch);
                Vec::new()
            }
        };
        Ok(swapped)
    }

    fn convert_parametric_row_to_asymmetric_ci(
        &mut self,
        row_cells: &mut [Cell],
        mode: SubcolumnMode,
        op: &CompiledOp,
        loc: RowTransformLoc<'_>,
    ) -> bool {
        let [c0, c1, c2, ..] = row_cells else {
            return false;
        };
        let mean_excl = c0.excluded;
        let spread_excl = c1.excluded;
        let n_excl = c2.excluded;
        let Some(mean_in) = c0.value.finite_f64() else {
            c1.value = CellValue::Empty;
            c2.value = CellValue::Empty;
            return false;
        };
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter) else {
            c0.value = CellValue::Empty;
            c1.value = CellValue::Empty;
            c2.value = CellValue::Empty;
            if !mean_excl {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "mean outside transform domain; blanked", || {
                    format!("mean {mean_in} outside transform domain")
                });
            }
            return false;
        };
        *c0 = Cell { value: CellValue::Number(mean_out), excluded: mean_excl };
        self.count += 1;

        let spread_in = c1.active_number();
        let n_in = c2.active_number();
        let sem_in = match (mode, spread_in, n_in) {
            (SubcolumnMode::MeanSemN, Some(sem), Some(n)) if n >= 2.0 && sem >= 0.0 => Some((sem, n)),
            (SubcolumnMode::MeanSdN, Some(sd), Some(n)) if n >= 2.0 && sd >= 0.0 => Some((sd / n.sqrt(), n)),
            (SubcolumnMode::MeanCvN, Some(cv), Some(n)) if n >= 2.0 && cv >= 0.0 && mean_in != 0.0 => {
                Some((((cv / 100.0) * mean_in.abs()) / n.sqrt(), n))
            }
            _ => None,
        };

        let Some((sem, n)) = sem_in else {
            *c1 = Cell { value: CellValue::Empty, excluded: spread_excl };
            *c2 = Cell { value: CellValue::Empty, excluded: n_excl };
            return false;
        };
        if sem == 0.0 {
            *c1 = Cell { value: CellValue::Empty, excluded: spread_excl };
            *c2 = Cell { value: CellValue::Empty, excluded: n_excl };
            if !spread_excl {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "input spread is zero; degenerate asymmetric CI blanked", || {
                    String::from("input spread is zero; degenerate asymmetric CI blanked")
                });
            }
            return false;
        }
        let Some(t_crit) = self.t_crit_for_df(n - 1.0) else {
            *c1 = Cell { value: CellValue::Empty, excluded: spread_excl };
            *c2 = Cell { value: CellValue::Empty, excluded: n_excl };
            return false;
        };
        let ci_lo_in = mean_in - t_crit * sem;
        let ci_hi_in = mean_in + t_crit * sem;
        let t_lo = op.eval(ci_lo_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter);
        let t_hi = op.eval(ci_hi_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter);
        let (lo_out, hi_out, swapped) = if t_lo.is_some() && t_hi.is_some() {
            match op.transform_interval(ci_lo_in, ci_hi_in, Some(mean_in), loc, self.info, &mut self.rng_counter) {
                IntervalImage::Bounded { lo, hi, reversed, crossed_turning_point } => {
                    if crossed_turning_point {
                        let ci_alpha = self.ci_alpha;
                        self.warnings.push_cell(
                            loc.row_idx,
                            loc.col_title,
                            "asymmetric CI interval crosses a transform turning point; extremum included in bounds",
                            || {
                                let pct = format_confidence_pct(ci_alpha);
                                format!("asymmetric {pct} CI interval crosses a transform turning point; extremum included in bounds")
                            },
                        );
                    }
                    (Some(lo), Some(hi), reversed && !crossed_turning_point)
                }
                IntervalImage::Discontinuous => {
                    let ci_alpha = self.ci_alpha;
                    self.warnings.push_cell(
                        loc.row_idx,
                        loc.col_title,
                        "asymmetric CI interval crosses a transform discontinuity or undefined point; bounds blanked",
                        || {
                            let pct = format_confidence_pct(ci_alpha);
                            format!("asymmetric {pct} CI interval crosses a transform discontinuity or undefined point; bounds blanked")
                        },
                    );
                    (None, None, false)
                }
            }
        } else {
            let reverses = op.derivative(mean_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter).is_some_and(|d| d < 0.0);
            let res = match (t_lo, t_hi) {
                (Some(a), None) if reverses => (None, Some(a), true),
                (None, Some(b)) if reverses => (Some(b), None, true),
                (lo, hi) => (lo, hi, false),
            };
            let ci_alpha = self.ci_alpha;
            self.warnings.push_cell(loc.row_idx, loc.col_title, "asymmetric CI endpoint outside transform domain; bound blanked", || {
                let pct = format_confidence_pct(ci_alpha);
                format!("asymmetric {pct} CI endpoint outside transform domain; bound blanked")
            });
            res
        };
        let (lo_excl, hi_excl) = if swapped { (n_excl, spread_excl) } else { (spread_excl, n_excl) };
        *c1 = Cell { value: lo_out.map_or(CellValue::Empty, CellValue::Number), excluded: lo_excl };
        *c2 = Cell { value: hi_out.map_or(CellValue::Empty, CellValue::Number), excluded: hi_excl };
        swapped
    }

    fn transform_dataset_vec(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: SubcolumnMode,
        selected: &[usize],
        op: &CompiledOp,
        x_ctx: &[Option<f64>],
        x_raw: &[Option<f64>],
    ) -> Result<Vec<(usize, usize)>, TransformError> {
        if matches!(mode, SubcolumnMode::Single | SubcolumnMode::RawReplicates(_))
            && let CompiledOp::UserExpr(expr) = op
        {
            let x_slice = (!x_ctx.is_empty()).then_some(x_ctx);
            let elementwise = !expr_uses_column_or_window_ops(expr);
            let subcols = mode.subcolumn_count().max(1);
            for &c in selected {
                let Some(ds) = data_sets.get_mut(c) else { continue };
                let col_title = dataset_display_title(ds, c);
                let mut vals = Vec::with_capacity(ds.cells.len());
                for s in 0..subcols {
                    vals.clear();
                    for row_cells in ds.cells.iter() {
                        vals.push(row_cells.get(s).and_then(Cell::active_number));
                    }
                    let results = self.eval_user_expr_column(expr, &vals, x_slice, false)?;
                    for (r, (row_cells, res)) in ds.cells.iter_mut().zip(results).enumerate() {
                        if let Some(cell) = row_cells.get_mut(s) {
                            if cell.excluded && elementwise {
                                let xv = x_raw.get(r).copied().flatten().or_else(|| x_ctx.get(r).copied().flatten());
                                self.transform_single_cell(
                                    cell,
                                    op,
                                    RowTransformLoc { x_val: xv, is_x_axis: false, row_idx: r, col_title: &col_title },
                                );
                            } else {
                                self.apply_eval_result_to_cell(cell, res, r, &col_title);
                            }
                        }
                    }
                }
            }
            return Ok(Vec::new());
        }
        let mut swapped = Vec::new();
        for &c in selected {
            let Some(ds) = data_sets.get_mut(c) else { continue };
            let col_title = dataset_display_title(ds, c);
            for (r, row_cells) in ds.cells.iter_mut().enumerate() {
                let loc = RowTransformLoc { x_val: x_ctx.get(r).copied().flatten(), is_x_axis: false, row_idx: r, col_title: &col_title };
                if self.transform_row_slice(row_cells, mode, op, loc) {
                    swapped.push((r, c));
                }
            }
        }
        Ok(swapped)
    }

    fn transform_row_slice(&mut self, row_cells: &mut [Cell], mode: SubcolumnMode, op: &CompiledOp, loc: RowTransformLoc<'_>) -> bool {
        if self.ci_policy == AsymmetricCiTransformPolicy::Omit && mode.is_pre_summarized() {
            if let Some(first) = row_cells.first_mut() {
                self.transform_single_cell(first, op, loc);
            }
            let mut omitted = false;
            if let Some(c1) = row_cells.get_mut(1)
                && !c1.is_empty()
            {
                c1.value = CellValue::Empty;
                omitted = true;
            }
            if !mode.supports_parametric_moments()
                && let Some(c2) = row_cells.get_mut(2)
                && !c2.is_empty()
            {
                c2.value = CellValue::Empty;
                omitted = true;
            }
            if omitted {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "error/CI subcolumns omitted under AsymmetricCiTransformPolicy::Omit", || {
                    String::from("error/CI subcolumns omitted under AsymmetricCiTransformPolicy::Omit")
                });
            }
            return false;
        }

        let eff_err_mode =
            if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints { ErrorPropagationMode::ReplicateEndpoints } else { self.err_mode };
        match mode {
            SubcolumnMode::Single | SubcolumnMode::RawReplicates(_) => {
                for cell in row_cells.iter_mut() {
                    self.transform_single_cell(cell, op, loc);
                }
                false
            }
            SubcolumnMode::MeanSdN | SubcolumnMode::MeanSemN | SubcolumnMode::MeanCvN | SubcolumnMode::MeanSd | SubcolumnMode::MeanSem => {
                self.transform_parametric_summary(row_cells, mode, op, eff_err_mode, loc);
                false
            }
            SubcolumnMode::MeanLowHigh => self.transform_mean_low_high(row_cells, op, eff_err_mode, loc),
            SubcolumnMode::UpperLowerLimits | SubcolumnMode::MedianIqr => self.transform_explicit_limits(row_cells, op, loc),
        }
    }

    fn transform_single_cell(&mut self, cell: &mut Cell, op: &CompiledOp, loc: RowTransformLoc<'_>) {
        let Some(v) = cell.value.finite_f64() else {
            return;
        };
        let res = op.eval(v, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter);
        self.apply_eval_result_to_cell(cell, res, loc.row_idx, loc.col_title);
    }

    /// Slope `g'(mean)` for scaling the spread from `lo` to `hi` around `mean`, or the reason why a
    /// first-order approximation says nothing about that interval (Casella & Berger 2002, §5.5.4).
    fn delta_method_slope(&mut self, op: &CompiledOp, (lo, mean, hi): (f64, f64, f64), loc: RowTransformLoc<'_>) -> DeltaSlope {
        let Some(slope) = op.derivative(mean, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter) else {
            return DeltaSlope::OutsideDomain;
        };
        if hi <= lo {
            return DeltaSlope::Usable(slope);
        }
        if slope == 0.0 {
            return match op.transform_interval(lo, hi, Some(mean), loc, self.info, &mut self.rng_counter) {
                IntervalImage::Bounded { lo, hi, .. } if hi == lo => DeltaSlope::Usable(0.0),
                _ => DeltaSlope::Invalid("first-order delta method is degenerate at a stationary turning point; spread blanked"),
            };
        }
        if matches!(op, CompiledOp::Preset(MathTransformPreset::Reciprocal) | CompiledOp::HanesWoolfY) && lo <= 0.0 && hi >= 0.0 {
            return DeltaSlope::Invalid("spread interval crosses a transform discontinuity; spread blanked");
        }
        let span = hi - lo;
        if matches!(op, CompiledOp::Preset(MathTransformPreset::Square))
            && ((lo < 0.0 && hi > 0.0) || (span.is_finite() && mean.abs() <= 1e-6 * span))
        {
            return DeltaSlope::Invalid("first-order delta method is degenerate at a stationary turning point; spread blanked");
        }
        if matches!(op, CompiledOp::UserExpr(_)) {
            let (def_lo, def_hi) = match op.probe_user_expr_domain((lo, mean, hi), loc, self.info, &mut self.rng_counter) {
                UserExprDomainProbe::Discontinuous => {
                    return DeltaSlope::Invalid("spread interval crosses a transform discontinuity; spread blanked");
                }
                UserExprDomainProbe::DefinedSpan { lo: d_lo, hi: d_hi } => (d_lo, d_hi),
            };
            if def_hi > def_lo
                && let IntervalImage::Bounded { lo: img_lo, hi: img_hi, crossed_turning_point, .. } =
                    op.transform_interval(def_lo, def_hi, Some(mean), loc, self.info, &mut self.rng_counter)
            {
                if crossed_turning_point {
                    return DeltaSlope::Invalid("first-order delta method is degenerate at a stationary turning point; spread blanked");
                }
                let def_span = def_hi - def_lo;
                let img_span = img_hi - img_lo;
                if def_span.is_finite() && img_span.is_finite() && img_span > 0.0 && slope.abs() * def_span <= 1e-6 * img_span {
                    let d_lo = op.derivative(def_lo, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter).map_or(0.0, f64::abs);
                    let d_hi = op.derivative(def_hi, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter).map_or(0.0, f64::abs);
                    if slope.abs() <= 1e-6 * d_lo.max(d_hi) {
                        return DeltaSlope::Invalid("first-order delta method is degenerate at a stationary turning point; spread blanked");
                    }
                }
            }
        }
        DeltaSlope::Usable(slope)
    }

    fn transform_parametric_summary(
        &mut self,
        row_cells: &mut [Cell],
        mode: SubcolumnMode,
        op: &CompiledOp,
        err_mode: ErrorPropagationMode,
        loc: RowTransformLoc<'_>,
    ) {
        let [c0, c1, ..] = row_cells else {
            return;
        };
        let mean_excluded = c0.excluded;
        let Some(mean_in) = c0.value.finite_f64() else {
            return;
        };
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter) else {
            c0.value = CellValue::Empty;
            c1.value = CellValue::Empty;
            if !mean_excluded {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "mean outside transform domain; blanked", || {
                    format!("mean {mean_in} outside transform domain")
                });
            }
            return;
        };
        *c0 = Cell { value: CellValue::Number(mean_out), excluded: mean_excluded };
        self.count += 1;

        let spread_excluded = c1.excluded;
        let Some(spread_in) = c1.value.finite_f64() else {
            return;
        };
        if mode == SubcolumnMode::MeanCvN && mean_in == 0.0 {
            *c1 = Cell { value: CellValue::Empty, excluded: spread_excluded };
            if !spread_excluded {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "input mean is zero; CV% spread is undefined and blanked", || {
                    String::from("input mean is zero; CV% spread is undefined and blanked")
                });
            }
            return;
        }
        let abs_spread_in = match mode {
            SubcolumnMode::MeanCvN => (spread_in / 100.0) * mean_in.abs(),
            _ => spread_in,
        };

        let mut spread_warned = false;
        let abs_spread_out = match err_mode {
            ErrorPropagationMode::FirstOrderDeltaMethod => {
                match self.delta_method_slope(op, (mean_in - abs_spread_in, mean_in, mean_in + abs_spread_in), loc) {
                    DeltaSlope::Usable(d) => Some(d.abs() * abs_spread_in),
                    DeltaSlope::OutsideDomain => None,
                    DeltaSlope::Invalid(reason) => {
                        if !spread_excluded {
                            self.warnings.push_cell(loc.row_idx, loc.col_title, reason, || String::from(reason));
                            spread_warned = true;
                        }
                        None
                    }
                }
            }
            ErrorPropagationMode::ReplicateEndpoints => {
                match op.transform_interval(mean_in - abs_spread_in, mean_in + abs_spread_in, Some(mean_in), loc, self.info, &mut self.rng_counter) {
                    IntervalImage::Bounded { lo, hi, crossed_turning_point, .. } => {
                        if crossed_turning_point && !spread_excluded {
                            self.warnings.push_cell(
                                loc.row_idx,
                                loc.col_title,
                                "spread interval crosses a transform turning point; half-range includes extremum",
                                || String::from("spread interval crosses a transform turning point; half-range includes extremum"),
                            );
                        }
                        let diff = hi - lo;
                        Some(if diff.is_finite() { 0.5 * diff } else { (0.5 * hi - 0.5 * lo).abs() })
                    }
                    IntervalImage::Discontinuous => None,
                }
            }
        };

        let final_spread = match (mode, abs_spread_out) {
            (SubcolumnMode::MeanCvN, Some(sd_out)) => {
                if mean_out != 0.0 {
                    let cv = (sd_out / mean_out.abs()) * 100.0;
                    if cv.is_finite() {
                        Some(cv)
                    } else {
                        if !spread_excluded {
                            self.warnings.push_cell(loc.row_idx, loc.col_title, "transformed CV% overflowed; spread blanked", || {
                                String::from("transformed CV% overflowed; spread blanked")
                            });
                        }
                        None
                    }
                } else {
                    if !spread_excluded {
                        self.warnings.push_cell(loc.row_idx, loc.col_title, "transformed mean is zero; CV% spread blanked", || {
                            String::from("transformed mean is zero; CV% spread blanked")
                        });
                    }
                    None
                }
            }
            (_, Some(s)) if s.is_finite() => Some(s),
            (_, _) => {
                if !spread_excluded && !spread_warned {
                    self.warnings.push_cell(
                        loc.row_idx,
                        loc.col_title,
                        "spread endpoint or derivative outside transform domain; spread blanked",
                        || String::from("spread endpoint or derivative outside transform domain; spread blanked"),
                    );
                }
                None
            }
        };

        *c1 = match final_spread {
            Some(s) => Cell { value: CellValue::Number(s), excluded: spread_excluded },
            None => Cell { value: CellValue::Empty, excluded: spread_excluded },
        };
    }

    fn transform_mean_low_high(&mut self, row_cells: &mut [Cell], op: &CompiledOp, err_mode: ErrorPropagationMode, loc: RowTransformLoc<'_>) -> bool {
        let [c0, c1, c2, ..] = row_cells else {
            return false;
        };
        let Some(mean_in) = c0.value.finite_f64() else {
            return false;
        };
        let mean_excluded = c0.excluded;
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter) else {
            c0.value = CellValue::Empty;
            c1.value = CellValue::Empty;
            c2.value = CellValue::Empty;
            if !mean_excluded {
                self.warnings.push_cell(loc.row_idx, loc.col_title, "mean outside transform domain; blanked", || {
                    format!("mean {mean_in} outside transform domain")
                });
            }
            return false;
        };
        *c0 = Cell { value: CellValue::Number(mean_out), excluded: mean_excluded };
        self.count += 1;

        let low_in = c1.value.finite_f64();
        let high_in = c2.value.finite_f64();
        let low_excluded = c1.excluded;
        let high_excluded = c2.excluded;
        match err_mode {
            ErrorPropagationMode::FirstOrderDeltaMethod => {
                let lo_in = low_in.map_or(mean_in, |d| mean_in - d);
                let hi_in = high_in.map_or(mean_in, |u| mean_in + u);
                let deriv = match self.delta_method_slope(op, (lo_in, mean_in, hi_in), loc) {
                    DeltaSlope::Usable(d) => Some(d),
                    DeltaSlope::OutsideDomain => None,
                    DeltaSlope::Invalid(reason) => {
                        c1.value = CellValue::Empty;
                        c2.value = CellValue::Empty;
                        if (!low_excluded && low_in.is_some()) || (!high_excluded && high_in.is_some()) {
                            self.warnings.push_cell(loc.row_idx, loc.col_title, reason, || String::from(reason));
                        }
                        return false;
                    }
                };
                let reverses = deriv.is_some_and(|d| d < 0.0);
                let slope = deriv.map(f64::abs);
                let out_lo = match (low_in, slope) {
                    (Some(d), Some(s)) => {
                        let v = d * s;
                        v.is_finite().then_some(v)
                    }
                    _ => None,
                };
                let out_hi = match (high_in, slope) {
                    (Some(u), Some(s)) => {
                        let v = u * s;
                        v.is_finite().then_some(v)
                    }
                    _ => None,
                };
                if (!low_excluded && low_in.is_some() && out_lo.is_none()) || (!high_excluded && high_in.is_some() && out_hi.is_none()) {
                    self.warnings.push_cell(loc.row_idx, loc.col_title, "derivative outside transform domain; error bounds blanked", || {
                        String::from("derivative outside transform domain; error bounds blanked")
                    });
                }
                c1.value = out_lo.map_or(CellValue::Empty, CellValue::Number);
                c2.value = out_hi.map_or(CellValue::Empty, CellValue::Number);
                reverses && swap_error_bound_cells(row_cells)
            }
            ErrorPropagationMode::ReplicateEndpoints => {
                let t_lo = low_in.and_then(|d| op.eval(mean_in - d, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter));
                let t_hi = high_in.and_then(|u| op.eval(mean_in + u, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter));
                let lo_failed = low_in.is_some() && t_lo.is_none();
                let hi_failed = high_in.is_some() && t_hi.is_none();
                if lo_failed || hi_failed {
                    c1.value = CellValue::Empty;
                    c2.value = CellValue::Empty;
                    if (!low_excluded && lo_failed) || (!high_excluded && hi_failed) {
                        self.warnings.push_cell(loc.row_idx, loc.col_title, "error endpoint outside transform domain; error bounds blanked", || {
                            String::from("error endpoint outside transform domain; error bounds blanked")
                        });
                    }
                    return false;
                }
                match (t_lo, t_hi) {
                    (Some(_), Some(_)) => {
                        let lo_in = low_in.map_or(mean_in, |d| mean_in - d);
                        let hi_in = high_in.map_or(mean_in, |u| mean_in + u);
                        match op.transform_interval(lo_in, hi_in, Some(mean_in), loc, self.info, &mut self.rng_counter) {
                            IntervalImage::Discontinuous => {
                                c1.value = CellValue::Empty;
                                c2.value = CellValue::Empty;
                                if !low_excluded || !high_excluded {
                                    self.warnings.push_cell(
                                        loc.row_idx,
                                        loc.col_title,
                                        "error interval crosses a transform discontinuity or undefined point; error bounds blanked",
                                        || String::from("error interval crosses a transform discontinuity or undefined point; error bounds blanked"),
                                    );
                                }
                                false
                            }
                            IntervalImage::Bounded { lo: lo_end, hi: hi_end, reversed, crossed_turning_point } => {
                                if crossed_turning_point && (!low_excluded || !high_excluded) {
                                    self.warnings.push_cell(
                                        loc.row_idx,
                                        loc.col_title,
                                        "error interval crosses a transform turning point; extremum included in bounds",
                                        || String::from("error interval crosses a transform turning point; extremum included in bounds"),
                                    );
                                }
                                let swapped = reversed && !crossed_turning_point;
                                if swapped {
                                    std::mem::swap(&mut c1.excluded, &mut c2.excluded);
                                }
                                let lo_off = (mean_out - lo_end).max(0.0);
                                let hi_off = (hi_end - mean_out).max(0.0);
                                let lo_overflow = !lo_off.is_finite();
                                let hi_overflow = !hi_off.is_finite();
                                c1.value = CellValue::from_finite_or_empty(lo_off);
                                c2.value = CellValue::from_finite_or_empty(hi_off);
                                if (!c1.excluded && lo_overflow) || (!c2.excluded && hi_overflow) {
                                    self.warnings.push_cell(
                                        loc.row_idx,
                                        loc.col_title,
                                        "transformed error offset overflowed finite f64 range; error bound blanked",
                                        || String::from("transformed error offset overflowed finite f64 range; error bound blanked"),
                                    );
                                }
                                swapped
                            }
                        }
                    }
                    (Some(a), None) => {
                        let off = (mean_out - a).abs();
                        if !off.is_finite() && !c1.excluded {
                            self.warnings.push_cell(
                                loc.row_idx,
                                loc.col_title,
                                "transformed error offset overflowed finite f64 range; error bound blanked",
                                || String::from("transformed error offset overflowed finite f64 range; error bound blanked"),
                            );
                        }
                        c1.value = CellValue::from_finite_or_empty(off);
                        c2.value = CellValue::Empty;
                        if a > mean_out { swap_error_bound_cells(row_cells) } else { false }
                    }
                    (None, Some(b)) => {
                        let off = (b - mean_out).abs();
                        if !off.is_finite() && !c2.excluded {
                            self.warnings.push_cell(
                                loc.row_idx,
                                loc.col_title,
                                "transformed error offset overflowed finite f64 range; error bound blanked",
                                || String::from("transformed error offset overflowed finite f64 range; error bound blanked"),
                            );
                        }
                        c1.value = CellValue::Empty;
                        c2.value = CellValue::from_finite_or_empty(off);
                        if b < mean_out { swap_error_bound_cells(row_cells) } else { false }
                    }
                    (None, None) => false,
                }
            }
        }
    }

    fn transform_explicit_limits(&mut self, row_cells: &mut [Cell], op: &CompiledOp, loc: RowTransformLoc<'_>) -> bool {
        if row_cells.len() < 3 {
            return false;
        }
        let reverses = row_cells
            .iter()
            .take(3)
            .find_map(|c| {
                c.value.finite_f64().and_then(|v| op.derivative(v, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter))
            })
            .is_some_and(|d| d < 0.0);
        let [c0, c1, c2, ..] = row_cells else {
            return false;
        };
        let center_in = c0.value.finite_f64();
        self.transform_single_cell(c0, op, loc);
        let v1 = c1.value.finite_f64();
        let v2 = c2.value.finite_f64();
        let t1 = v1.and_then(|v| op.eval(v, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter));
        let t2 = v2.and_then(|v| op.eval(v, loc.x_val, loc.is_x_axis, loc.row_idx, self.info, &mut self.rng_counter));
        if let (Some(in1), Some(in2), Some(_), Some(_)) = (v1, v2, t1, t2) {
            match op.transform_interval(in1.min(in2), in1.max(in2), center_in, loc, self.info, &mut self.rng_counter) {
                IntervalImage::Discontinuous => {
                    c1.value = CellValue::Empty;
                    c2.value = CellValue::Empty;
                    if !c1.excluded || !c2.excluded {
                        self.warnings.push_cell(
                            loc.row_idx,
                            loc.col_title,
                            "explicit limit interval crosses a transform discontinuity or undefined point; bounds blanked",
                            || String::from("explicit limit interval crosses a transform discontinuity or undefined point; bounds blanked"),
                        );
                    }
                    return false;
                }
                IntervalImage::Bounded { lo, hi, reversed, crossed_turning_point } => {
                    if crossed_turning_point && (!c1.excluded || !c2.excluded) {
                        self.warnings.push_cell(
                            loc.row_idx,
                            loc.col_title,
                            "explicit limit interval crosses a transform turning point; extremum included in bounds",
                            || String::from("explicit limit interval crosses a transform turning point; extremum included in bounds"),
                        );
                    }
                    c1.value = CellValue::from_finite_or_empty(lo);
                    c2.value = CellValue::from_finite_or_empty(hi);
                    let swapped = reversed && !crossed_turning_point;
                    if swapped {
                        std::mem::swap(&mut c1.excluded, &mut c2.excluded);
                    }
                    return swapped;
                }
            }
        }
        if let Some(in1) = v1
            && t1.is_none()
            && !c1.excluded
        {
            self.warnings.push_cell(loc.row_idx, loc.col_title, "lower bound outside transform domain; bound blanked", || {
                format!("lower bound {in1} outside transform domain; bound blanked")
            });
        }
        if let Some(in2) = v2
            && t2.is_none()
            && !c2.excluded
        {
            self.warnings.push_cell(loc.row_idx, loc.col_title, "upper bound outside transform domain; bound blanked", || {
                format!("upper bound {in2} outside transform domain; bound blanked")
            });
        }
        c1.value = t1.map_or(CellValue::Empty, CellValue::from_finite_or_empty);
        c2.value = t2.map_or(CellValue::Empty, CellValue::from_finite_or_empty);
        let should_swap = match (t1, t2) {
            (Some(a), Some(b)) => a > b || (a == b && reverses),
            _ => reverses,
        };
        should_swap && swap_error_bound_cells(row_cells)
    }
}

/// Outcome of [`MathTransformState::delta_method_slope`].
enum DeltaSlope {
    Usable(f64),
    /// The mean lies where the transform has no derivative.
    OutsideDomain,
    /// The slope exists but does not describe the spread; holds the warning to show.
    Invalid(&'static str),
}

fn apply_interchange_xy(out: &mut DataSheet, selected: &[usize]) -> Result<(), TransformError> {
    let [col] = selected else {
        return Err(TransformError::InvalidSpec {
            message: format!("Interchange X and Y requires a single selected Y dataset (got {})", selected.len()),
        });
    };
    let col = *col;
    let TableArchetype::Xy(xy) = &mut out.archetype else {
        return Err(TransformError::IncompatibleTable { operation: "interchange X and Y", kind: out.kind() });
    };
    let old_x_sub_mode = materialize_xy_x_cells(xy);
    let old_y_sub_mode = xy.y_subcolumn_mode;
    let Some(mut target_ds) = xy.data_sets.get(col).cloned() else {
        return Err(TransformError::InvalidSpec { message: format!("selected dataset index {col} out of bounds") });
    };
    std::mem::swap(&mut xy.x_title, &mut target_ds.title);
    std::mem::swap(&mut xy.x_cells, &mut target_ds.cells);
    std::mem::swap(&mut xy.x_subcolumn_titles, &mut target_ds.subcolumn_titles);
    std::mem::swap(&mut xy.x_display_decimals, &mut target_ds.display_decimals);
    xy.x_mode = XColumnMode::Numbers { subcolumn_mode: old_y_sub_mode };
    xy.y_subcolumn_mode = old_x_sub_mode;
    xy.data_sets = vec![target_ds];
    out.exclusion_notes.clear();
    out.plate_well_origins.clear();
    out.format_metadata = None;
    Ok(())
}

fn remap_sheet_swapped_coords(out: &mut DataSheet, swapped: &[(usize, usize)]) {
    remap_swapped_error_coords_batch(&mut out.exclusion_notes, swapped);
    remap_swapped_error_coords_batch(&mut out.plate_well_origins, swapped);
}

fn xy_row_x_excluded(xy: &curvebook_doc::XyTable, row: usize) -> bool {
    xy.x_cells.get(row).is_some_and(|cells| match xy.x_mode {
        XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.subcolumn_count() > 1 && !subcolumn_mode.is_pre_summarized() => {
            cells.iter().any(|c| c.excluded) && cells.iter().all(|c| c.excluded || c.is_empty())
        }
        _ => cells.first().is_some_and(|c| c.excluded),
    })
}

fn dataset_display_title(ds: &DataSetColumn, col_idx: usize) -> String {
    let trimmed = ds.title.trim();
    if trimmed.is_empty() { default_column_label(col_idx) } else { trimmed.to_owned() }
}

fn format_confidence_pct(ci_alpha: f64) -> String {
    let pct = (1.0 - ci_alpha) * 100.0;
    if !pct.is_finite() {
        return format!("{pct}%");
    }
    if (pct - pct.round()).abs() < 1e-9 {
        #[allow(clippy::cast_possible_truncation)]
        let whole = pct.round() as i64;
        format!("{whole}%")
    } else {
        let rounded = (pct * 10_000.0).round() / 10_000.0;
        let s = format!("{rounded:.4}");
        format!("{}%", s.trim_end_matches('0').trim_end_matches('.'))
    }
}

#[cfg(test)]
#[path = "math_tests.rs"]
mod tests;
