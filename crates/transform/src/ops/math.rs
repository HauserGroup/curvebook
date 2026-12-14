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
    PharmacologyTransformPreset, ResultCell, SubcolumnMode, TableArchetype, TableKind, XColumnMode, default_column_label,
};
use curvebook_math::{dist, sum};

use crate::error::TransformError;
use crate::formula::{
    Expr, FormulaContext, FormulaEvalBudget, FormulaValue, ScalarEnv, eval_column_expr_with_rng, eval_scalar_expr_with_rng, parse_formula,
};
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

enum CompiledOp {
    Preset(MathTransformPreset),
    Multiply(f64),
    Divide(f64),
    Add(f64),
    Subtract(f64),
    Antilog(f64),
    UserExpr(Expr),
    HanesWoolfY,
    HillY { y_max: f64 },
    DivideByX,
}

impl CompiledOp {
    fn compile(op: &MathTransformOp) -> Result<Self, TransformError> {
        let compiled = match op {
            MathTransformOp::Preset(p) => {
                validate_preset(*p)?;
                Self::Preset(*p)
            }
            MathTransformOp::Log10 => Self::Preset(MathTransformPreset::Log10),
            MathTransformOp::Ln => Self::Preset(MathTransformPreset::Ln),
            MathTransformOp::Log2 => Self::Preset(MathTransformPreset::Log2),
            MathTransformOp::Exp10 => Self::Preset(MathTransformPreset::Exp10),
            MathTransformOp::ExpE => Self::Preset(MathTransformPreset::Exp),
            MathTransformOp::Reciprocal => Self::Preset(MathTransformPreset::Reciprocal),
            MathTransformOp::Square => Self::Preset(MathTransformPreset::Square),
            MathTransformOp::Sqrt => Self::Preset(MathTransformPreset::Sqrt),
            MathTransformOp::Logit => Self::Preset(MathTransformPreset::Logit),
            MathTransformOp::Probit => Self::Preset(MathTransformPreset::Probit),
            MathTransformOp::ArcsinSqrt => Self::Preset(MathTransformPreset::ArcsinSqrt),
            MathTransformOp::MultiplyByConstant(c) => {
                check_finite(*c, "MultiplyByConstant")?;
                Self::Multiply(*c)
            }
            MathTransformOp::DivideByConstant(c) => {
                check_finite(*c, "DivideByConstant")?;
                if *c == 0.0 {
                    return Err(TransformError::InvalidSpec { message: String::from("DivideByConstant divisor cannot be zero") });
                }
                Self::Divide(*c)
            }
            MathTransformOp::AddConstant(c) => {
                check_finite(*c, "AddConstant")?;
                Self::Add(*c)
            }
            MathTransformOp::SubtractConstant(c) => {
                check_finite(*c, "SubtractConstant")?;
                Self::Subtract(*c)
            }
            MathTransformOp::Antilog { base } => {
                check_finite(*base, "Antilog base")?;
                if *base <= 0.0 || *base == 1.0 {
                    return Err(TransformError::InvalidSpec { message: format!("Antilog base must be > 0 and != 1, got {base}") });
                }
                Self::Antilog(*base)
            }
            MathTransformOp::UserExpression(s) => Self::UserExpr(parse_formula(s)?),
        };
        Ok(compiled)
    }

    fn eval(&self, v: f64, x_ctx: Option<f64>, is_x_axis: bool, info: Option<&InfoSheet>, rng_counter: &mut u64) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let out = match self {
            Self::Preset(p) => eval_preset(*p, v)?,
            Self::Multiply(c) => v * c,
            Self::Divide(c) => v / c,
            Self::Add(c) => v + c,
            Self::Subtract(c) => v - c,
            Self::Antilog(base) => base.powf(v),
            Self::UserExpr(expr) => eval_user_expr(expr, v, x_ctx, is_x_axis, info, rng_counter)?,
            Self::HanesWoolfY => {
                let x = x_ctx?;
                (x.is_finite() && v != 0.0).then(|| x / v)?
            }
            Self::HillY { y_max } => {
                let denom = y_max - v;
                (v > 0.0 && denom > 0.0).then(|| (v / denom).log10())?
            }
            Self::DivideByX => {
                let x = x_ctx?;
                (x.is_finite() && x != 0.0).then(|| v / x)?
            }
        };
        out.is_finite().then_some(out)
    }

    fn derivative(&self, v: f64, x_ctx: Option<f64>, is_x_axis: bool, info: Option<&InfoSheet>, rng_counter: &mut u64) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let d = match self {
            Self::Preset(p) => eval_preset_derivative(*p, v)?,
            Self::Multiply(c) => *c,
            Self::Divide(c) => 1.0 / *c,
            Self::Add(_) | Self::Subtract(_) => 1.0,
            Self::Antilog(base) => base.powf(v) * base.ln(),
            Self::HanesWoolfY => {
                let x = x_ctx?;
                (x.is_finite() && v != 0.0).then(|| -x / (v * v))?
            }
            Self::HillY { y_max } => {
                let denom = y_max - v;
                (v > 0.0 && denom > 0.0).then(|| y_max / (v * denom * std::f64::consts::LN_10))?
            }
            Self::DivideByX => {
                let x = x_ctx?;
                (x.is_finite() && x != 0.0).then(|| 1.0 / x)?
            }
            Self::UserExpr(expr) => {
                let h = if v != 0.0 { 1e-6 * v.abs() } else { 1e-6 };
                if h == 0.0 || !h.is_finite() {
                    return None;
                }
                let mut c_hi = *rng_counter;
                let mut c_lo = *rng_counter;
                let f_hi = eval_user_expr(expr, v + h, x_ctx, is_x_axis, info, &mut c_hi);
                let f_lo = eval_user_expr(expr, v - h, x_ctx, is_x_axis, info, &mut c_lo);
                match (f_hi, f_lo) {
                    (Some(hi), Some(lo)) => (hi - lo) / (2.0 * h),
                    (Some(hi), None) => {
                        let mut c_mid = *rng_counter;
                        let f_mid = eval_user_expr(expr, v, x_ctx, is_x_axis, info, &mut c_mid)?;
                        (hi - f_mid) / h
                    }
                    (None, Some(lo)) => {
                        let mut c_mid = *rng_counter;
                        let f_mid = eval_user_expr(expr, v, x_ctx, is_x_axis, info, &mut c_mid)?;
                        (f_mid - lo) / h
                    }
                    (None, None) => return None,
                }
            }
        };
        d.is_finite().then_some(d)
    }
}

fn check_finite(v: f64, label: &str) -> Result<(), TransformError> {
    if !v.is_finite() {
        return Err(TransformError::InvalidSpec { message: format!("{label} requires a finite constant, got {v}") });
    }
    Ok(())
}

fn validate_preset(preset: MathTransformPreset) -> Result<(), TransformError> {
    match preset {
        MathTransformPreset::LinearScale { slope, intercept } => {
            check_finite(slope, "LinearScale slope")?;
            check_finite(intercept, "LinearScale intercept")?;
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            check_finite(molar_unit_factor, "molar_unit_factor")?;
            if molar_unit_factor <= 0.0 {
                return Err(TransformError::InvalidSpec { message: format!("molar_unit_factor must be > 0, got {molar_unit_factor}") });
            }
        }
        _ => {}
    }
    Ok(())
}

fn eval_preset(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then(|| v.ln()),
        MathTransformPreset::Log10 => (v > 0.0).then(|| v.log10()),
        MathTransformPreset::Log2 => (v > 0.0).then(|| v.log2()),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v)),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then(|| 1.0 / v),
        MathTransformPreset::Sqrt => (v >= 0.0).then(|| v.sqrt()),
        MathTransformPreset::Square => Some(v * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then(|| v.ln() - (-v).ln_1p()),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                dist::norm_ppf(v).ok().map(|z| 5.0 + z)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (0.0..=1.0).contains(&v).then(|| v.sqrt().asin()),
        MathTransformPreset::LinearScale { slope, intercept } => Some(slope * v + intercept),
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| -(v.log10() + molar_unit_factor.log10()))
        }
    }
}

fn eval_preset_derivative(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then(|| 1.0 / v),
        MathTransformPreset::Log10 => (v > 0.0).then(|| 1.0 / (v * std::f64::consts::LN_10)),
        MathTransformPreset::Log2 => (v > 0.0).then(|| 1.0 / (v * std::f64::consts::LN_2)),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v) * std::f64::consts::LN_10),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then(|| -1.0 / (v * v)),
        MathTransformPreset::Sqrt => (v > 0.0).then(|| 0.5 / v.sqrt()),
        MathTransformPreset::Square => Some(2.0 * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then(|| 1.0 / (v * (1.0 - v))),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                let z = dist::norm_ppf(v).ok()?;
                let pdf = dist::norm_pdf(z);
                (pdf > 0.0).then(|| 1.0 / pdf)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (v > 0.0 && v < 1.0).then(|| 0.5 / (v * (1.0 - v)).sqrt()),
        MathTransformPreset::LinearScale { slope, .. } => Some(slope),
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| -1.0 / (v * std::f64::consts::LN_10))
        }
    }
}

fn eval_user_expr(expr: &Expr, v: f64, x_ctx: Option<f64>, is_x_axis: bool, info: Option<&InfoSheet>, rng_counter: &mut u64) -> Option<f64> {
    let mut bindings = Vec::with_capacity(4);
    if is_x_axis {
        bindings.push(("x", v));
        bindings.push(("val", v));
        bindings.push(("v", v));
    } else {
        bindings.push(("y", v));
        bindings.push(("val", v));
        bindings.push(("v", v));
        if let Some(xv) = x_ctx {
            bindings.push(("x", xv));
        }
    }
    let env = ScalarEnv::new(bindings, info);
    eval_scalar_expr_with_rng(expr, &env, rng_counter).ok()?.as_finite_f64()
}

struct MathColumnEnv<'a> {
    vals: &'a [Option<f64>],
    x_vals: Option<&'a [Option<f64>]>,
    is_x_axis: bool,
    info: Option<&'a InfoSheet>,
}

impl FormulaContext for MathColumnEnv<'_> {
    fn row_count(&self) -> usize {
        self.vals.len()
    }

    fn resolve_column_index(&self, name: &str) -> Option<usize> {
        let needle = name.trim();
        if self.is_x_axis {
            (needle.eq_ignore_ascii_case("x") || needle.eq_ignore_ascii_case("val") || needle.eq_ignore_ascii_case("v")).then_some(0)
        } else if needle.eq_ignore_ascii_case("y") || needle.eq_ignore_ascii_case("val") || needle.eq_ignore_ascii_case("v") {
            Some(0)
        } else if needle.eq_ignore_ascii_case("x") && self.x_vals.is_some() {
            Some(1)
        } else {
            None
        }
    }

    fn column_count(&self) -> usize {
        if !self.is_x_axis && self.x_vals.is_some() { 2 } else { 1 }
    }

    fn column_values(&self, col_idx: usize) -> Option<Vec<FormulaValue>> {
        match col_idx {
            0 => Some(self.vals.iter().map(|v| v.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect()),
            1 if !self.is_x_axis => {
                self.x_vals.map(|xs| xs.iter().map(|v| v.map_or(FormulaValue::Missing, FormulaValue::from_f64)).collect())
            }
            _ => None,
        }
    }

    fn resolve_x_column(&self) -> Option<Vec<FormulaValue>> {
        if self.is_x_axis { self.column_values(0) } else { self.column_values(1) }
    }

    fn resolve_info_constant(&self, name: &str) -> Option<FormulaValue> {
        ScalarEnv::new(Vec::new(), self.info).resolve_info_constant(name)
    }
}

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

    let x_values_before: Vec<Option<f64>> = match &out.archetype {
        TableArchetype::Xy(xy) => (0..xy.row_count()).map(|r| xy.raw_x_value_at(r)).collect(),
        _ => Vec::new(),
    };

    if let Some(ref cx) = compiled_x {
        match &mut out.archetype {
            TableArchetype::Xy(xy) => {
                state.transform_xy_x_axis(xy, cx);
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
            }
            _ => {}
        }
    }

    if let Some(ref cy) = compiled_y {
        let col_count = out.archetype.column_count();
        let selected = active_ctx.active_columns(col_count)?;
        let swapped = state.transform_archetype_y(&mut out.archetype, &selected, cy, &x_values_before)?;
        remap_swapped_error_coords_batch(&mut out.exclusion_notes, &swapped);
        remap_swapped_error_coords_batch(&mut out.plate_well_origins, &swapped);
    }

    if options.interchange_xy {
        let col_count = out.archetype.column_count();
        let selected = active_ctx.active_columns(col_count)?;
        apply_interchange_xy(&mut out, &selected)?;
    }

    out.prune_stale_plate_well_origins();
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
        && keep_col < xy.data_sets.len()
        && xy.data_sets.len() > 1
    {
        let chosen = xy.data_sets.swap_remove(keep_col);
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
        let x_before: Vec<Option<f64>> = (0..xy.row_count()).map(|r| xy.raw_x_value_at(r)).collect();

        match preset {
            PharmacologyTransformPreset::LineweaverBurk => {
                let recip = CompiledOp::Preset(MathTransformPreset::Reciprocal);
                self.transform_xy_x_axis(xy, &recip);
                let orig_x = xy.x_title.trim();
                let recip_x = if orig_x.is_empty() { String::from("1 / X") } else { format!("1 / {orig_x}") };
                xy.x_title = crate::ops::bounded_suffixed_str("", &recip_x, curvebook_doc::MAX_TITLE_BYTES);
                let swapped = self.transform_archetype_y(&mut out.archetype, selected, &recip, &x_before)?;
                remap_swapped_error_coords_batch(&mut out.exclusion_notes, &swapped);
                remap_swapped_error_coords_batch(&mut out.plate_well_origins, &swapped);
                Ok(false)
            }
            PharmacologyTransformPreset::HanesWoolf => {
                let op = CompiledOp::HanesWoolfY;
                let swapped = self.transform_archetype_y(&mut out.archetype, selected, &op, &x_before)?;
                remap_swapped_error_coords_batch(&mut out.exclusion_notes, &swapped);
                remap_swapped_error_coords_batch(&mut out.plate_well_origins, &swapped);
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
                self.transform_xy_x_axis(xy, &log10);
                let swapped = self.transform_datasets_with_ci_ops(&mut xy.data_sets, &mut xy.y_subcolumn_mode, &col_ops, &x_before);
                remap_swapped_error_coords_batch(&mut out.exclusion_notes, &swapped);
                remap_swapped_error_coords_batch(&mut out.plate_well_origins, &swapped);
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
                    .map(|r| match (x_before.get(r).copied().flatten(), y_primary.get(r).copied().flatten()) {
                        (Some(x), Some(y)) if x != 0.0 && (y / x).is_finite() => {
                            self.count += 1;
                            vec![Cell::number(y / x)]
                        }
                        (Some(_), Some(_)) => {
                            self.warnings.push_cell(r, &x_title, "Eadie-Hofstee X = Y / X undefined for X = 0; cell blanked", || {
                                String::from("Eadie-Hofstee X = Y / X undefined for X = 0; cell blanked")
                            });
                            vec![Cell::empty()]
                        }
                        _ => vec![Cell::empty()],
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
                    .map(|r| match y_primary.get(r).copied().flatten() {
                        Some(y) if y.is_finite() => {
                            self.count += 1;
                            vec![Cell::number(y)]
                        }
                        _ => vec![Cell::empty()],
                    })
                    .collect();
                let div_x = CompiledOp::DivideByX;
                let swapped = self.transform_archetype_y(&mut out.archetype, &[c], &div_x, &x_before)?;
                remap_swapped_error_coords_batch(&mut out.exclusion_notes, &swapped);
                remap_swapped_error_coords_batch(&mut out.plate_well_origins, &swapped);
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

    fn eval_user_expr_column(&mut self, expr: &Expr, vals: &[Option<f64>], x_vals: Option<&[Option<f64>]>, is_x_axis: bool) -> Vec<Option<f64>> {
        if vals.is_empty() {
            return Vec::new();
        }
        let env = MathColumnEnv { vals, x_vals, is_x_axis, info: self.info };
        let mut budget = FormulaEvalBudget::default();
        match eval_column_expr_with_rng(expr, &env, None, &mut budget, &mut self.rng_counter) {
            Ok(out) => out.into_iter().map(|v| v.as_finite_f64()).collect(),
            Err(_) => vec![None; vals.len()],
        }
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

    fn transform_xy_x_axis(&mut self, xy: &mut curvebook_doc::XyTable, op: &CompiledOp) {
        let sub_mode = materialize_xy_x_cells(xy);
        let x_title = if xy.x_title.trim().is_empty() { String::from("X") } else { xy.x_title.trim().to_owned() };
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints && sub_mode.supports_parametric_moments() {
            for (r, row_cells) in xy.x_cells.iter_mut().enumerate() {
                let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &x_title };
                let _ = self.convert_parametric_row_to_asymmetric_ci(row_cells, sub_mode, op, loc);
            }
            xy.x_mode = XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::UpperLowerLimits };
            xy.x_subcolumn_titles.clear();
            return;
        }

        if sub_mode == SubcolumnMode::Single
            && let CompiledOp::UserExpr(expr) = op
        {
            let vals: Vec<Option<f64>> = xy.x_cells.iter().map(|row| row.first().and_then(|c| c.value.finite_f64())).collect();
            let results = self.eval_user_expr_column(expr, &vals, None, true);
            for (r, (row_cells, res)) in xy.x_cells.iter_mut().zip(results).enumerate() {
                if let Some(cell) = row_cells.first_mut() {
                    self.apply_eval_result_to_cell(cell, res, r, &x_title);
                }
            }
            return;
        }

        for (r, row_cells) in xy.x_cells.iter_mut().enumerate() {
            let loc = RowTransformLoc { x_val: None, is_x_axis: true, row_idx: r, col_title: &x_title };
            self.transform_row_slice(row_cells, sub_mode, op, loc);
        }
    }

    fn transform_datasets_with_ci(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: &mut SubcolumnMode,
        selected: &[usize],
        op: &CompiledOp,
        x_ctx: &[Option<f64>],
    ) -> Vec<(usize, usize)> {
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints
            && mode.supports_parametric_moments()
            && selected.len() == data_sets.len()
        {
            let old_mode = *mode;
            let mut swapped_cells = Vec::new();
            for &c in selected {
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
        } else {
            self.transform_dataset_vec(data_sets, *mode, selected, op, x_ctx)
        }
    }

    fn transform_datasets_with_ci_ops(
        &mut self,
        data_sets: &mut [DataSetColumn],
        mode: &mut SubcolumnMode,
        col_ops: &[(usize, CompiledOp)],
        x_ctx: &[Option<f64>],
    ) -> Vec<(usize, usize)> {
        if self.ci_policy == AsymmetricCiTransformPolicy::AsymmetricEndpoints
            && mode.supports_parametric_moments()
            && col_ops.len() == data_sets.len()
        {
            let old_mode = *mode;
            let mut swapped_cells = Vec::new();
            for (c, op) in col_ops {
                if let Some(ds) = data_sets.get_mut(*c) {
                    ds.subcolumn_titles.clear();
                    let col_title = dataset_display_title(ds, *c);
                    for (r, row_cells) in ds.cells.iter_mut().enumerate() {
                        let loc = RowTransformLoc { x_val: x_ctx.get(r).copied().flatten(), is_x_axis: false, row_idx: r, col_title: &col_title };
                        if self.convert_parametric_row_to_asymmetric_ci(row_cells, old_mode, op, loc) {
                            swapped_cells.push((r, *c));
                        }
                    }
                }
            }
            *mode = SubcolumnMode::UpperLowerLimits;
            swapped_cells
        } else {
            let mut all_swapped = Vec::new();
            for (c, op) in col_ops {
                all_swapped.extend(self.transform_dataset_vec(data_sets, *mode, &[*c], op, x_ctx));
            }
            all_swapped
        }
    }

    fn transform_archetype_y(
        &mut self,
        arch: &mut TableArchetype,
        selected: &[usize],
        op: &CompiledOp,
        x_ctx: &[Option<f64>],
    ) -> Result<Vec<(usize, usize)>, TransformError> {
        let swapped = match arch {
            TableArchetype::Xy(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.y_subcolumn_mode, selected, op, x_ctx),
            TableArchetype::Column(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.subcolumn_mode, selected, op, x_ctx),
            TableArchetype::Grouped(t) => self.transform_datasets_with_ci(&mut t.data_sets, &mut t.subcolumn_mode, selected, op, x_ctx),
            TableArchetype::Contingency(t) => {
                let swapped = self.transform_dataset_vec(&mut t.data_sets, SubcolumnMode::Single, selected, op, x_ctx);
                t.validate_counts()?;
                swapped
            }
            TableArchetype::Survival(_) => {
                return Err(TransformError::IncompatibleTable { operation: "math_transform_y", kind: TableKind::Survival });
            }
            TableArchetype::PartsOfWhole(t) => {
                let swapped = self.transform_dataset_vec(&mut t.data_sets, SubcolumnMode::Single, selected, op, x_ctx);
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
                                let vals: Vec<Option<f64>> = var.cells.iter().map(|cell| cell.value.finite_f64()).collect();
                                let results = self.eval_user_expr_column(expr, &vals, None, false);
                                for (r, (cell, res)) in var.cells.iter_mut().zip(results).enumerate() {
                                    self.apply_eval_result_to_cell(cell, res, r, &col_title);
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
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter) else {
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
        let Some(t_crit) = self.t_crit_for_df(n - 1.0) else {
            *c1 = Cell { value: CellValue::Empty, excluded: spread_excl };
            *c2 = Cell { value: CellValue::Empty, excluded: n_excl };
            return false;
        };
        let ci_lo_in = mean_in - t_crit * sem;
        let ci_hi_in = mean_in + t_crit * sem;
        let t_lo = op.eval(ci_lo_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
        let t_hi = op.eval(ci_hi_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
        let reverses = op.derivative(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter).is_some_and(|d| d < 0.0);
        let (lo_out, hi_out, swapped) = match (t_lo, t_hi) {
            (Some(a), Some(b)) if a > b => (Some(b), Some(a), true),
            (Some(a), Some(b)) => (Some(a), Some(b), false),
            (Some(a), None) if reverses => (None, Some(a), true),
            (None, Some(b)) if reverses => (Some(b), None, true),
            (lo, hi) => (lo, hi, false),
        };
        if lo_out.is_none() || hi_out.is_none() {
            let ci_alpha = self.ci_alpha;
            self.warnings.push_cell(loc.row_idx, loc.col_title, "asymmetric CI endpoint outside transform domain; bound blanked", || {
                let pct = format_confidence_pct(ci_alpha);
                format!("asymmetric {pct} CI endpoint outside transform domain; bound blanked")
            });
        }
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
    ) -> Vec<(usize, usize)> {
        if matches!(mode, SubcolumnMode::Single | SubcolumnMode::RawReplicates(_))
            && let CompiledOp::UserExpr(expr) = op
        {
            let x_slice = (!x_ctx.is_empty()).then_some(x_ctx);
            let subcols = mode.subcolumn_count().max(1);
            for &c in selected {
                let Some(ds) = data_sets.get_mut(c) else {
                    continue;
                };
                let col_title = dataset_display_title(ds, c);
                let row_count = ds.cells.len();
                let mut vals = Vec::with_capacity(row_count);
                for s in 0..subcols {
                    vals.clear();
                    for row_cells in ds.cells.iter() {
                        vals.push(row_cells.get(s).and_then(|cell| cell.value.finite_f64()));
                    }
                    let results = self.eval_user_expr_column(expr, &vals, x_slice, false);
                    for (r, (row_cells, res)) in ds.cells.iter_mut().zip(results).enumerate() {
                        if let Some(cell) = row_cells.get_mut(s) {
                            self.apply_eval_result_to_cell(cell, res, r, &col_title);
                        }
                    }
                }
            }
            return Vec::new();
        }
        let mut swapped = Vec::new();
        for &c in selected {
            let Some(ds) = data_sets.get_mut(c) else {
                continue;
            };
            let col_title = dataset_display_title(ds, c);
            for (r, row_cells) in ds.cells.iter_mut().enumerate() {
                let loc = RowTransformLoc { x_val: x_ctx.get(r).copied().flatten(), is_x_axis: false, row_idx: r, col_title: &col_title };
                if self.transform_row_slice(row_cells, mode, op, loc) {
                    swapped.push((r, c));
                }
            }
        }
        swapped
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
                self.warnings.push_cell(
                    loc.row_idx,
                    loc.col_title,
                    "error/CI subcolumns omitted under AsymmetricCiTransformPolicy::Omit",
                    || String::from("error/CI subcolumns omitted under AsymmetricCiTransformPolicy::Omit"),
                );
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
        let res = op.eval(v, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
        self.apply_eval_result_to_cell(cell, res, loc.row_idx, loc.col_title);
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
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter) else {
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

        let abs_spread_out = match err_mode {
            ErrorPropagationMode::FirstOrderDeltaMethod => {
                op.derivative(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter).map(|d| d.abs() * abs_spread_in)
            }
            ErrorPropagationMode::ReplicateEndpoints => {
                let lo = op.eval(mean_in - abs_spread_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
                let hi = op.eval(mean_in + abs_spread_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
                match (lo, hi) {
                    (Some(a), Some(b)) => {
                        let diff = b - a;
                        let half = if diff.is_finite() { 0.5 * diff.abs() } else { (0.5 * b - 0.5 * a).abs() };
                        Some(half)
                    }
                    _ => None,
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
                if !spread_excluded {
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
        let Some(mean_out) = op.eval(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter) else {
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
                let deriv = op.derivative(mean_in, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter);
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
                    self.warnings.push_cell(
                        loc.row_idx,
                        loc.col_title,
                        "derivative outside transform domain; error bounds blanked",
                        || String::from("derivative outside transform domain; error bounds blanked"),
                    );
                }
                c1.value = out_lo.map_or(CellValue::Empty, CellValue::Number);
                c2.value = out_hi.map_or(CellValue::Empty, CellValue::Number);
                reverses && swap_error_bound_cells(row_cells)
            }
            ErrorPropagationMode::ReplicateEndpoints => {
                let t_lo = low_in.and_then(|d| op.eval(mean_in - d, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter));
                let t_hi = high_in.and_then(|u| op.eval(mean_in + u, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter));
                let lo_failed = low_in.is_some() && t_lo.is_none();
                let hi_failed = high_in.is_some() && t_hi.is_none();
                if lo_failed || hi_failed {
                    c1.value = CellValue::Empty;
                    c2.value = CellValue::Empty;
                    if (!low_excluded && lo_failed) || (!high_excluded && hi_failed) {
                        self.warnings.push_cell(
                            loc.row_idx,
                            loc.col_title,
                            "error endpoint outside transform domain; error bounds blanked",
                            || String::from("error endpoint outside transform domain; error bounds blanked"),
                        );
                    }
                    return false;
                }
                match (t_lo, t_hi) {
                    (Some(a), Some(b)) => {
                        let swapped = a > b;
                        let (lo_end, hi_end) = if swapped { (b, a) } else { (a, b) };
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
            .find_map(|c| c.value.finite_f64().and_then(|v| op.derivative(v, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter)))
            .is_some_and(|d| d < 0.0);
        let [c0, c1, c2, ..] = row_cells else {
            return false;
        };
        self.transform_single_cell(c0, op, loc);
        let v1 = c1.value.finite_f64();
        let v2 = c2.value.finite_f64();
        let t1 = v1.and_then(|v| op.eval(v, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter));
        let t2 = v2.and_then(|v| op.eval(v, loc.x_val, loc.is_x_axis, self.info, &mut self.rng_counter));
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
    Ok(())
}

fn dataset_display_title(ds: &DataSetColumn, col_idx: usize) -> String {
    let trimmed = ds.title.trim();
    if trimmed.is_empty() { default_column_label(col_idx) } else { trimmed.to_owned() }
}

fn format_confidence_pct(ci_alpha: f64) -> String {
    let pct = (1.0 - ci_alpha) * 100.0;
    if (pct - pct.round()).abs() < 1e-9 {
        #[allow(clippy::cast_possible_truncation)]
        let whole = pct.round() as i64;
        format!("{whole}%")
    } else {
        format!("{pct:.1}%")
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        Cell, CellCoord, CellValue, DataSheet, DocError, ErrorPropagationMode as Epm, MAX_TITLE_BYTES, MathTransformPreset, MultipleVariablesTable,
        PartsOfWholeTable, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, VariableRole, VariableSource, XyTable,
    };

    use super::{MathTransformOp as Op, execute_math_op, execute_math_transform};
    use crate::error::TransformError;
    use crate::formula::evaluate_calculated_variables;
    use crate::ops::{TransformContext, TransformOutput};
    use crate::test_helpers as th;

    fn run(s: &DataSheet, op: Op, mode: Epm) -> Result<TransformOutput, TransformError> {
        execute_math_op(s, &op, mode, &TransformContext::default())
    }

    fn delta(s: &DataSheet, op: Op) -> Result<TransformOutput, TransformError> {
        run(s, op, Epm::FirstOrderDeltaMethod)
    }

    #[test]
    fn aud04_09_math_rejects_survival_y_allows_nonneg_survival_time_and_rejects_negative_pow() {
        let ctx = TransformContext::default();
        let mut srv = SurvivalTable::new(1, 3).unwrap();
        srv.times = th::nums(&[10.0, 20.0, 30.0]).into();
        srv.cohorts[0].cells = vec![vec![Cell::number(1.0)], vec![Cell::number(0.0)], vec![Cell::number(1.0)]].into();
        let srv_s = DataSheet::new("srv-1", "Survival", TableArchetype::Survival(srv)).unwrap();

        assert!(matches!(
            delta(&srv_s, Op::Log10),
            Err(TransformError::IncompatibleTable { operation: "math_transform_y", kind: TableKind::Survival })
        ));
        let ok_x = execute_math_transform(&srv_s, Some(&Op::MultiplyByConstant(24.0)), None, Epm::FirstOrderDeltaMethod, &ctx).unwrap();
        let TableArchetype::Survival(out_srv) = &ok_x.data_sheet.archetype else { panic!("expected Survival") };
        assert_eq!(
            (th::num(&out_srv.times[0]), th::num(&out_srv.cohorts[0].cells[0][0]), th::num(&out_srv.cohorts[0].cells[1][0])),
            (240.0, 1.0, 0.0)
        );
        let bad_x = execute_math_transform(&srv_s, Some(&Op::AddConstant(-15.0)), None, Epm::FirstOrderDeltaMethod, &ctx);
        assert!(matches!(bad_x, Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::Survival, row: 0, .. }))));

        let mut pow = PartsOfWholeTable::new(1, 2).unwrap();
        pow.data_sets[0].cells = vec![vec![Cell::number(5.0)], vec![Cell::number(15.0)]].into();
        let pow_s = DataSheet::new("pow-1", "Slices", TableArchetype::PartsOfWhole(pow)).unwrap();
        assert!(matches!(
            delta(&pow_s, Op::SubtractConstant(10.0)),
            Err(TransformError::Doc(DocError::InvalidCellValue { archetype: TableKind::PartsOfWhole, row: 0, .. }))
        ));
        let ok_pow = delta(&pow_s, Op::MultiplyByConstant(2.0)).unwrap();
        let TableArchetype::PartsOfWhole(out_pow) = &ok_pow.data_sheet.archetype else { panic!("expected PartsOfWhole") };
        assert_eq!(out_pow.data_sets[0].cells[0][0].active_number(), Some(10.0));
    }

    #[test]
    fn aud04_10_math_mean_cv_zero_input_mean_blanks_cv_with_warning() {
        let rows = vec![th::nums(&[0.0, 25.0, 5.0]), vec![Cell::number(0.0), Cell::excluded_number(25.0), Cell::number(5.0)]];
        let sheet = th::xy_sheet("cv-zero-in", SubcolumnMode::MeanCvN, &[1.0, 2.0], &[rows]);
        for mode in [Epm::FirstOrderDeltaMethod, Epm::ReplicateEndpoints] {
            let out = run(&sheet, Op::AddConstant(10.0), mode).unwrap();
            let cells = &th::as_xy(&out.data_sheet).data_sets[0].cells;
            assert_eq!((cells[0][0].active_number(), &cells[0][1].value, cells[0][2].active_number()), (Some(10.0), &CellValue::Empty, Some(5.0)));
            assert!(cells[1][1].value == CellValue::Empty && cells[1][1].excluded);
            assert!(out.warnings.len() == 1 && out.warnings[0].contains("input mean is zero"), "{:?}", out.warnings);
        }
    }

    #[test]
    fn aud04_14_math_snapshots_all_calculated_mv_variables() {
        let mut mv = MultipleVariablesTable::new(3, 2).unwrap();
        for (i, t) in ["A", "B", "Tag"].into_iter().enumerate() {
            mv.variables[i].title = String::from(t);
        }
        mv.variables[0].cells = th::nums(&[10.0, 100.0]).into();
        mv.variables[1].set_calculated_formula("=A * 2");
        mv.variables[2].set_calculated_formula("=if(A > 50, \"Hi\", \"Lo\")");
        evaluate_calculated_variables(&mut mv, None).unwrap();
        let sheet = DataSheet::new("mv-math", "MV Math", TableArchetype::MultipleVariables(mv)).unwrap();
        let ctx = TransformContext { selected_data_sets: vec![0], ..TransformContext::default() };
        let mut out_mv = th::into_mv(execute_math_op(&sheet, &Op::Log10, Epm::FirstOrderDeltaMethod, &ctx).unwrap().data_sheet);
        assert_eq!((out_mv.variables[1].source.clone(), out_mv.variables[1].role), (VariableSource::Entered, VariableRole::Continuous));
        assert_eq!((out_mv.variables[2].source.clone(), out_mv.variables[2].role), (VariableSource::Entered, VariableRole::Categorical));
        assert!(evaluate_calculated_variables(&mut out_mv, None).unwrap().is_empty());
        assert_eq!((out_mv.variables[1].cells[0].active_number(), out_mv.variables[2].cells[1].active_text()), (Some(20.0), Some("Hi")));
    }

    #[test]
    fn aud04_38_math_batched_swapped_error_notes_exact() {
        let row = vec![Cell::number(10.0), Cell::excluded_number(1.0), Cell::number(2.0)];
        let mut sheet = th::xy_sheet("mlh-swap", SubcolumnMode::MeanLowHigh, &[1.0, 2.0, 3.0, 4.0], &[vec![row; 4]]);
        sheet.exclusion_notes.extend((0..4).map(|r| th::excl_note(r, 0, 1, "qc", &format!("r{r}"))));
        let out = delta(&sheet, Op::Preset(MathTransformPreset::LinearScale { slope: -1.0, intercept: 0.0 })).unwrap();
        let coords: Vec<_> = out.data_sheet.exclusion_notes.iter().map(|n| n.coord).collect();
        assert_eq!(coords, (0..4).map(|r| CellCoord::new(r, 0, 2)).collect::<Vec<_>>());
    }

    #[test]
    fn aud04_45_math_validates_output_sheet_and_bounds_long_titles() {
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 1).unwrap();
        xy.set_x_cell(0, Cell::number(1.0)).unwrap();
        xy.data_sets[0].cells[0][0] = Cell::number(10.0);
        let sheet = DataSheet::new("s-long", "T".repeat(MAX_TITLE_BYTES), TableArchetype::Xy(xy)).unwrap();
        let ok = delta(&sheet, Op::Log10).unwrap();
        assert!(ok.data_sheet.validate().is_ok() && ok.data_sheet.title.len() <= MAX_TITLE_BYTES);
        let bad_ctx = TransformContext { output_id: Some(String::from("bad\0id")), ..TransformContext::default() };
        assert!(matches!(
            execute_math_op(&sheet, &Op::Log10, Epm::FirstOrderDeltaMethod, &bad_ctx),
            Err(TransformError::Doc(DocError::InvalidIdentifier { .. }))
        ));
    }

    #[test]
    fn aud04_48_math_concentration_log_and_cv_avoid_premature_underflow_overflow() {
        let col = vec![vec![Cell::number(1e-305)], vec![Cell::number(1e-316)], vec![Cell::number(1e305)]];
        let sheet = th::xy_sheet("conc-ext", SubcolumnMode::Single, &[1.0, 2.0, 3.0], &[col]);
        for (factor, row, expected, tol) in [(1e-25, 0, 330.0, 1e-12), (1e-9, 1, 325.0, 1e-7), (1e9, 2, -314.0, 1e-12)] {
            let op = Op::Preset(MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor: factor });
            th::assert_close(th::num(&th::into_xy(delta(&sheet, op).unwrap().data_sheet).data_sets[0].cells[row][0]), expected, tol);
        }
        let cv_s = th::xy_sheet("cv-big", SubcolumnMode::MeanCvN, &[1.0], &[vec![th::nums(&[1e308, 5.0, 3.0])]]);
        th::assert_close(th::num(&th::into_xy(delta(&cv_s, Op::MultiplyByConstant(1.0)).unwrap().data_sheet).data_sets[0].cells[0][1]), 5.0, 1e-12);
    }

    #[test]
    fn aud04_50_user_expr_relative_derivative_and_mean_low_high_overflow_warning() {
        let nano_s = th::xy_sheet("nano", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[1e-9, 1e-10, 3.0])]]);
        let nano = delta(&nano_s, Op::UserExpression(String::from("-log10(y)"))).unwrap();
        assert!(nano.warnings.is_empty(), "unexpected warnings: {:?}", nano.warnings);
        let r0 = &th::as_xy(&nano.data_sheet).data_sets[0].cells[0];
        th::assert_close(th::num(&r0[0]), 9.0, 1e-12);
        th::assert_close(th::num(&r0[1]), 0.1 / std::f64::consts::LN_10, 1e-8);

        let bnd_s = th::xy_sheet("bnd", SubcolumnMode::MeanSdN, &[1.0], &[vec![th::nums(&[0.0, 0.01, 3.0])]]);
        let bnd = delta(&bnd_s, Op::UserExpression(String::from("if(y >= 0, 2 * y, nan)"))).unwrap();
        assert!(bnd.warnings.is_empty(), "{:?}", bnd.warnings);
        th::assert_close(th::num(&th::as_xy(&bnd.data_sheet).data_sets[0].cells[0][1]), 0.02, 1e-9);

        let lh_s = th::xy_sheet("lh-ovf", SubcolumnMode::MeanLowHigh, &[1.0], &[vec![th::nums(&[1e307, 2e307, 1e306])]]);
        let lh = run(&lh_s, Op::MultiplyByConstant(10.0), Epm::ReplicateEndpoints).unwrap();
        assert_eq!(th::as_xy(&lh.data_sheet).data_sets[0].cells[0][1].value, CellValue::Empty);
        assert!(lh.warnings.iter().any(|w| w.contains("overflowed")), "{:?}", lh.warnings);
    }

    #[test]
    fn interchange_xy_swaps_display_decimals() {
        // CB-381: x_display_decimals must swap with target_ds.display_decimals.
        let mut sheet = th::xy_sheet("swap-dec", SubcolumnMode::Single, &[1.0, 2.0], &[vec![th::nums(&[10.0]), th::nums(&[20.0])]]);
        if let TableArchetype::Xy(xy) = &mut sheet.archetype {
            xy.x_display_decimals = Some(4);
            xy.data_sets[0].display_decimals = Some(1);
        }
        let opts = super::MathTransformOptions { interchange_xy: true, ..super::MathTransformOptions::default() };
        let out =
            super::execute_math_transform_with_options(&sheet, None, None, Epm::ReplicateEndpoints, &opts, &crate::ops::TransformContext::default())
                .unwrap();
        let xy = th::as_xy(&out.data_sheet);
        assert_eq!(xy.x_display_decimals, Some(1));
        assert_eq!(xy.data_sets[0].display_decimals, Some(4));
    }

    #[test]
    fn user_expression_gauss_and_rnd_draw_independent_values_per_row() {
        let xs: Vec<f64> = (1..=100).map(|i| i as f64).collect();
        let ys: Vec<Vec<Cell>> = (1..=100).map(|i| vec![Cell::number(i as f64 * 10.0)]).collect();
        let sheet = th::xy_sheet("gauss-rng", SubcolumnMode::Single, &xs, &[ys]);

        let out = delta(&sheet, Op::UserExpression(String::from("y + gauss(0, 1)"))).unwrap();
        let out_xy = th::as_xy(&out.data_sheet);
        let diffs: Vec<f64> = (0..100).map(|r| th::num(&out_xy.data_sets[0].cells[r][0]) - ((r + 1) as f64 * 10.0)).collect();
        let first = diffs[0];
        let distinct = diffs.iter().filter(|&&d| (d - first).abs() > 1e-12).count();
        assert!(distinct >= 90, "expected independent gauss() draws across 100 rows, got only {distinct} distinct differences");
    }

    #[test]
    fn large_out_of_domain_burst_aggregates_warnings_per_column_and_caps_footnotes() {
        let xs: Vec<f64> = (1..=200).map(|i| i as f64).collect();
        let col_a: Vec<Vec<Cell>> = (0..200).map(|_| vec![Cell::number(-1.0)]).collect();
        let col_b: Vec<Vec<Cell>> = (0..200).map(|_| vec![Cell::number(0.0)]).collect();
        let sheet = th::xy_sheet("ood-burst", SubcolumnMode::Single, &xs, &[col_a, col_b]);

        let out = delta(&sheet, Op::Log10).unwrap();
        assert_eq!(out.warnings.len(), 2, "expected 1 aggregated warning per column, got {:?}", out.warnings);
        assert!(out.warnings[0].contains("200 cells"), "{:?}", out.warnings);
        assert!(out.warnings[1].contains("200 cells"), "{:?}", out.warnings);
        assert!(out.summary_tab.footnotes.len() <= crate::ops::MAX_SUMMARY_FOOTNOTES);
    }
}
