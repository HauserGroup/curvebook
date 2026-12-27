//! Transform, simulation, extraction, and row-statistics specifications (`docs/implementation/data-tables-and-transforms.md` §5).

use crate::TableKind;
use crate::error::{DocError, validate_title};
use crate::ids::{HookSource, SheetId};

#[cfg(doc)]
use super::AnalysisSpec;
use super::regression::default_lowess_robustness_iters;
use super::{default_true, is_default};

/// Scalar mathematical transform preset.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum MathTransformPreset {
    /// Natural logarithm `ln(u)` (maps `u <= 0` to empty).
    #[serde(alias = "ln_y", alias = "ln")]
    Ln,
    /// Base-10 logarithm `log10(u)` (maps `u <= 0` to empty).
    #[serde(alias = "log10_y", alias = "log10")]
    Log10,
    /// Base-2 logarithm `log2(u)` (maps `u <= 0` to empty).
    #[serde(alias = "log2_y", alias = "log2")]
    Log2,
    /// Base-10 antilogarithm `10^u`.
    #[serde(alias = "exp10_y", alias = "exp10", alias = "10_pow_y")]
    Exp10,
    /// Natural exponential `exp(u)`.
    #[serde(alias = "exp_y", alias = "exp", alias = "e_pow_y")]
    Exp,
    /// Multiplicative inverse `1 / u` (maps `u == 0` to empty).
    #[serde(alias = "reciprocal_y", alias = "reciprocal", alias = "1/y")]
    Reciprocal,
    /// Principal square root `sqrt(u)` (maps `u < 0` to empty).
    #[serde(alias = "sqrt")]
    Sqrt,
    /// Quadratic square `u^2`.
    #[serde(alias = "square")]
    Square,
    /// Unit-proportion log-odds `ln(u / (1 - u))` for `u in (0, 1)`.
    #[serde(alias = "logit")]
    Logit,
    /// Finney's +5 probit `5 + Phi^{-1}(u)` (inverse standard normal CDF plus 5) for unit proportions `u in (0, 1)`.
    #[serde(alias = "probit")]
    Probit,
    /// Angular variance-stabilizing Freeman–Tukey / Bliss transform `arcsin(sqrt(u))` in radians for proportions `u in [0, 1]` (Zar 2010).
    #[serde(alias = "arcsin_sqrt")]
    ArcsinSqrt,
    /// Affine rescaling `slope * u + intercept`.
    LinearScale {
        /// Multiplicative scale factor.
        slope: f64,
        /// Additive offset applied after multiplying by `slope`.
        intercept: f64,
    },
    /// Convert molar concentration (scaled by `molar_unit_factor`, e.g. `1e-6` for µM) to `log10[M]` (for example `1 µM -> -6`, matching log dose-response fits).
    ConcentrationToLogM {
        /// Molar conversion multiplier `[M] = u * molar_unit_factor` (`> 0`, for example `1.0` for M, `1e-3` for mM, `1e-6` for µM, `1e-9` for nM, `1e-12` for pM).
        molar_unit_factor: f64,
    },
    /// Convert molar concentration (scaled by `molar_unit_factor`, e.g. `1e-9` for nM) to `-log10[M]` (`pEC50` / `pIC50` scale).
    ConcentrationToNegativeLogM {
        /// Molar conversion multiplier `[M] = u * molar_unit_factor` (`> 0`, for example `1.0` for M, `1e-6` for µM, `1e-9` for nM).
        molar_unit_factor: f64,
    },
}

/// Error-propagation strategy when transforming `Mean + SD/SEM` tables.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ErrorPropagationMode {
    /// Transform `[mean - spread, mean + spread]` endpoints directly through monotone `g` to produce asymmetric `[Lower, Upper]` limits.
    #[default]
    #[serde(alias = "asymmetric", alias = "replicate_endpoints")]
    ReplicateEndpoints,
    /// First-order Taylor delta-method approximation `SD(g(Y)) ~= |g'(mean)| * SD(Y)`.
    #[serde(alias = "delta", alias = "delta_method", alias = "first_order_delta")]
    FirstOrderDeltaMethod,
}

/// Anchor value for `[0%, 100%]` normalization.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum NormalizeAnchor {
    /// Minimum active value observed in the series (or across the whole table when `per_data_set == false`).
    #[serde(alias = "smallest", alias = "min", alias = "column_min", alias = "columnmin")]
    ColumnMin,
    /// Maximum active value observed in the series (or across the whole table when `per_data_set == false`).
    #[serde(alias = "largest", alias = "max", alias = "column_max", alias = "columnmax")]
    ColumnMax,
    /// Sum of active values in the series (for fraction-of-total scaling when paired with `FixedValue(0.0)`).
    #[serde(alias = "sum", alias = "column_sum", alias = "columnsum")]
    ColumnSum,
    /// Active value (or replicate mean) in the first non-empty row (`row == 0`).
    #[serde(alias = "first", alias = "first_row", alias = "firstrow")]
    FirstRow,
    /// Active value (or replicate mean) in the last non-empty row.
    #[serde(alias = "last", alias = "last_row", alias = "lastrow")]
    LastRow,
    /// Explicit user-entered constant anchor in data units.
    FixedValue(f64),
    /// Arithmetic mean of all active observations in a designated control column.
    ControlColumnMean {
        /// Zero-based data-set column index providing the reference mean.
        column: usize,
    },
    /// Dynamic scalar resolved via [`HookSource`] from an `InfoSheet` constant or upstream `ResultSheet` (for example fitted `Bottom` or `Top` plateau).
    Hooked(HookSource),
}

/// Baseline calculation method for `Remove Baseline and Column Math`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum BaselineOperation {
    /// Additive subtraction `Y - Baseline`.
    #[serde(alias = "difference", alias = "subtract")]
    Difference,
    /// Multiplicative fold ratio `Y / Baseline` (maps `Baseline == 0` to empty).
    #[serde(alias = "ratio", alias = "divide")]
    Ratio,
    /// Percentage change `100 * (Y - Baseline) / Baseline`.
    #[serde(alias = "percent", alias = "percent_change", alias = "pct_change", alias = "pctchange", alias = "percentchange")]
    PercentChange,
    /// Unitless fractional change `(Y - Baseline) / Baseline`.
    #[serde(alias = "fraction", alias = "fractional_change", alias = "fractionalchange")]
    FractionalChange,
    /// Additive combination `Y + Baseline`.
    #[serde(alias = "add", alias = "sum")]
    Add,
    /// Multiplicative scaling `Y * Baseline`.
    #[serde(alias = "multiply", alias = "product")]
    Multiply,
}

/// Generalized baseline source for [`TransformAnalysisSpec::RemoveBaseline`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum BaselineKind {
    /// Row-by-row mean across `columns`.
    ColumnsRowWise(Vec<usize>),
    /// Single grand mean across `columns` and all rows.
    ColumnsMean(Vec<usize>),
    /// Constant scalar baseline.
    Constant(f64),
    /// Per-column mean over inclusive row slice `start_row..=end_row`.
    RowRangeMean {
        /// Zero-based inclusive starting row index of the baseline window.
        start_row: usize,
        /// Zero-based inclusive ending row index of the baseline window (`end_row >= start_row`).
        end_row: usize,
    },
    /// Per-column linear baseline interpolated between active-observation centroids `(x_start, y_start)`
    /// across rows `0..first_k` and `(x_end, y_end)` across rows `(row_count - last_k)..row_count`.
    FirstAndLastLinear {
        /// Number of leading rows (`>= 1`) whose active observations define `(x_start, y_start)`.
        first_k: usize,
        /// Number of trailing rows (`>= 1`) whose active observations define `(x_end, y_end)`.
        last_k: usize,
    },
    /// Paired every-other-column baseline matching adjacent column pairs `(2k, 2k + 1)`.
    PairedEveryOtherColumn,
    /// Per-column ordinary least-squares linear baseline fitted against *X* over the first
    /// `first_k` and last `last_k` rows.
    OlsLinearWithX {
        /// Number of leading rows (`>= 1`) included in the OLS baseline fit.
        first_k: usize,
        /// Number of trailing rows (`>= 1`) included in the OLS baseline fit.
        last_k: usize,
    },
}

/// Classical linearizing pharmacology and enzyme-kinetics XY transforms.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum PharmacologyTransformPreset {
    /// Lineweaver–Burk double-reciprocal transform `(1/X, 1/Y)`.
    #[serde(alias = "lineweaver_burk")]
    LineweaverBurk,
    /// Eadie–Hofstee linearizing transform `(Y/X, Y)`.
    #[serde(alias = "eadie_hofstee")]
    EadieHofstee,
    /// Hanes–Woolf linearizing transform `(X, X/Y)`.
    #[serde(alias = "hanes_woolf")]
    HanesWoolf,
    /// Scatchard binding transform `(Y, Y/X)` (`Bound` vs `Bound/Free`).
    #[serde(alias = "scatchard")]
    Scatchard,
    /// Hill linearizing transform `(log10(X), log10(Y / (Y_max - Y)))`.
    Hill {
        /// Optional upper asymptote `Y_max`; `None` uses the observed series maximum.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        y_max: Option<f64>,
    },
}

/// Policy controlling how pre-summarized confidence-interval error bars propagate under nonlinear transforms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum AsymmetricCiTransformPolicy {
    /// Delegate to `error_propagation` (`ReplicateEndpoints` or `FirstOrderDeltaMethod`).
    #[default]
    #[serde(alias = "default")]
    Default,
    /// Preserve exact asymmetric confidence limits `[g(lower), g(upper)]`, reversing order on monotone decreasing transforms.
    #[serde(alias = "asymmetric_endpoints", alias = "exact_endpoints")]
    AsymmetricEndpoints,
    /// Omit transformed confidence-interval limits when nonlinear scaling invalidates symmetric spread.
    #[serde(alias = "omit")]
    Omit,
}

/// Sampling constraint design for `2 × 2` contingency-table Monte Carlo simulation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ContingencySimDesign {
    /// Multinomial sampling with fixed grand total `N` and cell probabilities `[p00, p01, p10, p11]`.
    #[default]
    #[serde(alias = "fixed_grand_total")]
    FixedGrandTotal,
    /// Independent binomial sampling per row with fixed row totals `[n_row0, n_row1]`.
    #[serde(alias = "fixed_row_totals")]
    FixedRowTotals,
    /// Independent binomial sampling per column with fixed column totals `[n_col0, n_col1]`.
    #[serde(alias = "fixed_column_totals")]
    FixedColumnTotals,
    /// Independent Poisson draws for each cell given expected counts `[lambda00, lambda01, lambda10, lambda11]`.
    #[serde(alias = "poisson_counts", alias = "poisson")]
    PoissonCounts,
}

/// Parameters for deterministic Monte Carlo simulation of a `2 × 2` contingency table.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ContingencySimulationSpec {
    /// Sampling design constraint (`FixedGrandTotal`, `FixedRowTotals`, `FixedColumnTotals`, or `PoissonCounts`).
    #[serde(default)]
    pub design: ContingencySimDesign,
    /// Row-major cell probabilities or expected Poisson rates `[a, b, c, d]`.
    #[serde(default)]
    pub cell_params: [f64; 4],
    /// Fixed grand total `[N]` or marginal totals `[m0, m1]` (unused by `PoissonCounts`).
    #[serde(default)]
    pub fixed_totals: Vec<usize>,
}

/// Parameters for deterministic Monte Carlo simulation of a multi-group [`TableKind::Column`] table
/// with optional random subject effects and outlier contamination.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct ColumnSimulationSpec {
    /// True population means `mu_g` for each simulated column.
    #[serde(default)]
    pub column_means: Vec<f64>,
    /// Optional dynamic [`HookSource`] mean overrides aligned with `column_means`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hooked_means: Vec<Option<HookSource>>,
    /// Within-group residual standard deviation (`>= 0`).
    #[serde(default)]
    pub within_sd: f64,
    /// Optional subject/row random-effect standard deviation (`>= 0`) inducing matched-row correlation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub random_effect_sd: Option<f64>,
    /// Fraction of simulated cells in `[0, 1]` contaminated as outliers.
    #[serde(default)]
    pub outlier_fraction: f64,
    /// Additive outlier shift expressed in multiples of `within_sd`.
    #[serde(default)]
    pub outlier_shift_sd: f64,
}

/// Target table archetype and generative model for [`TransformAnalysisSpec::Simulate`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum SimulationMode {
    /// Classic XY parametric curve simulation (default).
    #[default]
    XyCurve,
    /// Simulated `2 × 2` contingency count table.
    Contingency2x2(ContingencySimulationSpec),
    /// Simulated multi-group [`TableKind::Column`] table with optional random effects and outliers.
    Column(ColumnSimulationSpec),
}

/// Monte Carlo scatter model for `Simulate Data`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SimulationNoise {
    /// Deterministic noise-free curve evaluation `Y = f(X)`.
    None,
    /// Additive homoscedastic normal error `Y = f(X) + Normal(0, sd^2)`.
    Gaussian {
        /// Standard deviation `sd >= 0` in response *Y* units.
        sd: f64,
    },
    /// Multiplicative proportional normal error `Y = f(X) * (1 + Normal(0, (cv_percent / 100)^2))`.
    RelativePercent {
        /// Coefficient of variation `%CV >= 0` expressed in percentage points (for example `10.0` for 10% CV).
        cv_percent: f64,
    },
    /// Discrete Poisson count draw `Y ~ Poisson(max(0, f(X)))`.
    Poisson,
}

/// Derived column definition evaluated by [`TransformAnalysisSpec::SelectAndTransform`].
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct DerivedColumnFormula {
    /// Output column header name on the transformed table.
    #[serde(alias = "name")]
    pub title: String,
    /// Row-wise formula expression evaluated via `curvebook-transform::formula`.
    #[serde(alias = "expr")]
    pub formula: String,
}

impl DerivedColumnFormula {
    /// Construct a named derived column formula.
    #[must_use]
    pub fn new(title: impl Into<String>, formula: impl Into<String>) -> Self {
        Self { title: title.into(), formula: formula.into() }
    }
}

/// Stable or positional column reference used in [`ExtractRoleBindings`].
///
/// Serializes untagged as either a zero-based integer index or a variable title string.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(untagged)]
pub enum ExtractColumnRef {
    /// Zero-based column index on the working table (including derived columns).
    Index(usize),
    /// Exact or trimmed variable/column title.
    Name(String),
}

impl ExtractColumnRef {
    /// Validate that a column-name reference is non-empty after trimming and bounded by [`crate::MAX_TITLE_BYTES`].
    pub fn validate(&self) -> Result<(), DocError> {
        match self {
            Self::Index(_) => Ok(()),
            Self::Name(name) => {
                if name.trim().is_empty() {
                    return Err(DocError::EmptyIdentifier);
                }
                validate_title(name)?;
                Ok(())
            }
        }
    }
}

/// Explicit variable-role bindings for long-format Extract & Rearrange
/// ([`TransformAnalysisSpec::SelectAndTransform`]).
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ExtractRoleBindings {
    /// Independent *X* variable (used when targeting [`TableKind::Xy`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<ExtractColumnRef>,
    /// Numeric response, measurement, or count variable (`Xy`, `Column`, `Grouped`, or optional count in `Contingency`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub response: Option<ExtractColumnRef>,
    /// Optional grouping variable creating output data sets (`Xy` data sets, `Column` groups).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group: Option<ExtractColumnRef>,
    /// Row factor variable (`Grouped`, `Contingency`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_factor: Option<ExtractColumnRef>,
    /// Column factor variable (`Grouped`, `Contingency`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub column_factor: Option<ExtractColumnRef>,
    /// Optional replicate identifier variable (`Xy`, `Grouped`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replicate: Option<ExtractColumnRef>,
    /// Optional subject/block identifier variable (`Column` matched rows, `Grouped` replicate subcolumns).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subject: Option<ExtractColumnRef>,
}

impl ExtractRoleBindings {
    /// Returns `true` when all seven role bindings are `None`.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.x.is_none()
            && self.response.is_none()
            && self.group.is_none()
            && self.row_factor.is_none()
            && self.column_factor.is_none()
            && self.replicate.is_none()
            && self.subject.is_none()
    }

    /// Validate all populated column references.
    pub fn validate(&self) -> Result<(), DocError> {
        for (_, col_ref) in self.iter_refs() {
            col_ref.validate()?;
        }
        Ok(())
    }

    /// Iterate over all populated `(role_name, &ExtractColumnRef)` bindings in canonical field order.
    pub fn iter_refs(&self) -> impl Iterator<Item = (&'static str, &ExtractColumnRef)> {
        [
            ("x", self.x.as_ref()),
            ("response", self.response.as_ref()),
            ("group", self.group.as_ref()),
            ("row_factor", self.row_factor.as_ref()),
            ("column_factor", self.column_factor.as_ref()),
            ("replicate", self.replicate.as_ref()),
            ("subject", self.subject.as_ref()),
        ]
        .into_iter()
        .filter_map(|(role, opt)| opt.map(|r| (role, r)))
    }

    /// Mutably iterate over all populated `(role_name, &mut ExtractColumnRef)` bindings in canonical field order.
    pub fn iter_refs_mut(&mut self) -> impl Iterator<Item = (&'static str, &mut ExtractColumnRef)> {
        [
            ("x", self.x.as_mut()),
            ("response", self.response.as_mut()),
            ("group", self.group.as_mut()),
            ("row_factor", self.row_factor.as_mut()),
            ("column_factor", self.column_factor.as_mut()),
            ("replicate", self.replicate.as_mut()),
            ("subject", self.subject.as_mut()),
        ]
        .into_iter()
        .filter_map(|(role, opt)| opt.map(|r| (role, r)))
    }
}

/// Derived data-table transformation (`crates/transform`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum TransformAnalysisSpec {
    /// Element-wise nonlinear or affine mathematical transform of *X* and/or *Y* values.
    Math {
        /// Optional scalar transform applied to independent *X* coordinates; `None` leaves *X* unchanged.
        x_transform: Option<MathTransformPreset>,
        /// Optional scalar transform applied to response *Y* cells; `None` leaves *Y* unchanged.
        y_transform: Option<MathTransformPreset>,
        /// Strategy for transforming pre-summarized `Mean + SD/SEM` spread subcolumns.
        error_propagation: ErrorPropagationMode,
        /// Optional biochemical/pharmacology linearizing transform preset applied to `(X, Y)` pairs.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pharmacology_preset: Option<PharmacologyTransformPreset>,
        /// When `true`, exchanges *X* and *Y* coordinates during the transform.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        interchange_xy: bool,
        /// Optional finite substitute replacing `X == 0` prior to logarithmic *X* transforms (for example `1e-12`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        zero_x_substitute: Option<f64>,
        /// Policy governing asymmetric confidence-interval propagation under nonlinear transforms.
        #[serde(default, skip_serializing_if = "is_default")]
        asymmetric_ci_policy: AsymmetricCiTransformPolicy,
    },
    /// Linear rescaling mapping `[zero_anchor, hundred_anchor]` onto `[0, 100]` (when `output_percent == true`) or `[0, 1]` (unit fraction).
    Normalize {
        /// Value mapped to `0.0` (`0%`).
        zero_anchor: NormalizeAnchor,
        /// Value mapped to `100.0` (`100%`) or `1.0` (unit fraction).
        hundred_anchor: NormalizeAnchor,
        /// When `true`, multiplies normalized fractions by `100.0` (percentage scale); when `false`, outputs unit fractions `[0, 1]`.
        output_percent: bool,
        /// When `true`, computes anchors (`ColumnMin`, `ColumnMax`, etc.) independently within each data-set column; when `false`, pools across all selected columns.
        per_data_set: bool,
    },
    /// Row-matched baseline subtraction, ratio, or percent/fractional change relative to one or more baseline columns.
    RemoveBaseline {
        /// Zero-based indices of designated baseline columns (averaged row-by-row when multiple baseline columns are supplied).
        baseline_columns: Vec<usize>,
        /// Algebraic baseline combination rule (`Difference`, `Ratio`, `PercentChange`, `FractionalChange`, `Add`, or `Multiply`).
        operation: BaselineOperation,
        /// Optional generalized baseline definition overriding `baseline_columns` (`None` uses `BaselineKind::ColumnsRowWise(baseline_columns)`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        baseline_kind: Option<BaselineKind>,
        /// When `true`, preserves unselected columns unchanged in the output table instead of dropping them.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        retain_unselected_columns: bool,
    },
    /// Matrix transposition swapping rows and data-set columns.
    Transpose {
        /// When `true`, exchanges upstream `row_titles` with data-set column headers on the transposed output sheet.
        swap_row_and_column_titles: bool,
    },
    /// Row decimation or non-overlapping block averaging across every `k` consecutive rows.
    PruneRows {
        /// Positive block stride `k >= 1`.
        every_k_rows: usize,
        /// When `true`, averages active *X* and *Y* observations within each `k`-row window; when `false`, samples every `k`-th row directly.
        average_window: bool,
    },
    /// Row-predicate filtering, archetype conversion, and derived-column projection.
    SelectAndTransform {
        /// Optional boolean row-filter expression (for example `"[Age] >= 18 && [Dose] > 0"`); `None` retains all rows.
        filter_formula: Option<String>,
        /// Output [`TableKind`] archetype produced by the projection.
        target_archetype: TableKind,
        /// Additional calculated columns appended during projection.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        derived_columns: Vec<DerivedColumnFormula>,
        /// When `true`, drops rows with any missing/excluded value across selected variables during extraction.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        complete_rows_only: bool,
        /// Optional zero-based subject/block identifier column aligning matched subjects across groups.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        subject_column: Option<usize>,
        /// Optional zero-based column supplying custom row titles on the rearranged output table.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        row_title_column: Option<usize>,
        /// Optional zero-based frequency/count column when extracting a [`TableKind::Contingency`] table.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        contingency_count_column: Option<usize>,
        /// When `true`, prefixes rearranged column/row labels with source variable names.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        include_variable_name_prefixes: bool,
        /// Explicit variable-role bindings for long-format Extract & Rearrange (`None` uses legacy column inference).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        roles: Option<ExtractRoleBindings>,
    },
    /// Deterministic Monte Carlo XY curve, `2 × 2` contingency, or column simulation using `curvebook-math::DeterministicRng`.
    Simulate {
        /// 64-bit SplitMix64/Xoshiro256** PRNG seed ensuring bit-reproducible simulated replicates across platforms.
        seed: u64,
        /// Number of *X* grid rows (`>= 1`) spaced linearly across `[x_min, x_max]` (or rows per column in `Column` mode).
        row_count: usize,
        /// Number of raw replicate *Y* subcolumns simulated per row (`1..=MAX_SUBCOLUMNS`).
        replicates: usize,
        /// Inclusive lower *X* coordinate in data units.
        x_min: f64,
        /// Inclusive upper *X* coordinate in data units.
        x_max: f64,
        /// Built-in curve equation ID (for example `"log_agonist_vs_response_4pl"`) or custom formula expression.
        equation_id: String,
        /// Named `(parameter_name, true_value)` bindings evaluated across `[x_min, x_max]`.
        parameters: Vec<(String, f64)>,
        /// Random error distribution superimposed on the true curve `f(X)`.
        noise: SimulationNoise,
        /// Optional simulation target mode (`None` or `Some(SimulationMode::XyCurve)` uses XY curve simulation).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        simulation_mode: Option<SimulationMode>,
    },
    /// Deterministic simple or stratified without-replacement random row sub-sampling.
    RandomSample {
        /// 64-bit deterministic PRNG seed.
        seed: u64,
        /// Target total number of rows to draw without replacement (`>= 1`).
        sample_size: usize,
        /// Optional zero-based categorical column index used for stratified sampling; `None` performs simple random sampling across all rows.
        #[serde(default)]
        stratify_column: Option<usize>,
        /// When `true` and `stratify_column` is `Some(_)`, allocates stratum draws proportionally to stratum sizes (largest-remainder Hamilton rounding); when `false`, splits draws equally across strata.
        #[serde(default = "default_true")]
        proportional_allocation: bool,
    },
}

/// Per-row summary statistic family emitted by [`RowStatisticsSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum RowSummaryKind {
    /// Row arithmetic mean and sample SD (with active replicate count `N`).
    #[default]
    #[serde(alias = "mean_sd")]
    MeanSd,
    /// Row arithmetic mean and SEM (with active replicate count `N`).
    #[serde(alias = "mean_sem")]
    MeanSem,
    /// Row arithmetic mean and coefficient of variation `%CV` (with active replicate count `N`).
    #[serde(alias = "mean_cv")]
    MeanCv,
    /// Row arithmetic mean and two-sided Student-*t* confidence interval at [`AnalysisSpec::confidence_level`].
    #[serde(alias = "mean_ci")]
    MeanCi,
    /// Row arithmetic mean with minimum and maximum bounds.
    #[serde(alias = "mean_min_max")]
    MeanMinMax,
    /// Row sum (total) across active replicates.
    #[serde(alias = "total", alias = "sum")]
    Total,
    /// Row median with Q1/Q3 quartiles and IQR.
    #[serde(alias = "median_quartiles")]
    MedianQuartiles,
    /// Row median with minimum and maximum bounds.
    #[serde(alias = "median_min_max")]
    MedianMinMax,
    /// Row median with symmetric custom percentiles (`100 - upper_percentile` and `upper_percentile`).
    #[serde(alias = "median_percentiles")]
    MedianPercentiles,
    /// Row geometric mean and geometric SD factor over strictly positive replicates.
    #[serde(alias = "geometric_mean_sd", alias = "geomean_sd")]
    GeometricMeanSd,
    /// Row geometric mean and back-transformed confidence interval over strictly positive replicates.
    #[serde(alias = "geometric_mean_ci", alias = "geomean_ci")]
    GeometricMeanCi,
}

/// Row-wise replicate summary statistics specification (`crates/transform`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct RowStatisticsSpec {
    /// Summary statistic family computed across each row's active replicates.
    pub summary: RowSummaryKind,
    /// Optional upper percentile in `(50.0, 100.0)` used by [`RowSummaryKind::MedianPercentiles`] (defaults to `90.0` when `None`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper_percentile: Option<f64>,
}

impl Default for RowStatisticsSpec {
    fn default() -> Self {
        Self { summary: RowSummaryKind::MeanSd, upper_percentile: None }
    }
}

/// Denominator basis for [`FractionOfTotalSpec`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FractionDenominator {
    /// Divide each cell by its column total.
    #[default]
    #[serde(alias = "column", alias = "column_total")]
    ColumnTotal,
    /// Divide each cell by its row total.
    #[serde(alias = "row", alias = "row_total")]
    RowTotal,
    /// Divide each cell by the table grand total.
    #[serde(alias = "grand", alias = "grand_total", alias = "total")]
    GrandTotal,
    /// Compute column, row, and grand-total fractions in separate output tabs.
    #[serde(alias = "all", alias = "all_three")]
    AllThree,
}

/// Binomial confidence-interval method for integer-count [`FractionOfTotalSpec`] outputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ProportionCiMethod {
    /// Omit binomial proportion confidence intervals.
    #[default]
    #[serde(alias = "none")]
    None,
    /// Wilson (1927) score interval for binomial proportions.
    #[serde(alias = "wilson")]
    Wilson,
    /// Exact Clopper–Pearson (1934) beta-quantile binomial confidence interval.
    #[serde(alias = "clopper_pearson", alias = "exact")]
    ClopperPearson,
}

/// Fraction-of-total reduction specification (`crates/transform`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct FractionOfTotalSpec {
    /// Normalization denominator (`ColumnTotal`, `RowTotal`, `GrandTotal`, or `AllThree`).
    pub denominator: FractionDenominator,
    /// When `true`, outputs percentages (`0..=100`); when `false`, outputs unit fractions (`0..=1`).
    pub output_percent: bool,
    /// Optional binomial proportion confidence-interval method for non-negative integer count tables.
    pub ci_method: ProportionCiMethod,
}

impl Default for FractionOfTotalSpec {
    fn default() -> Self {
        Self { denominator: FractionDenominator::ColumnTotal, output_percent: true, ci_method: ProportionCiMethod::None }
    }
}

/// Numerical differentiation, cumulative integration, or smoothing operator on XY curves.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum CurveCalculusOp {
    /// First numerical derivative `dY/dX` along ordered *X*.
    #[default]
    #[serde(alias = "first_derivative", alias = "derivative")]
    FirstDerivative,
    /// Second numerical derivative `d^2Y/dX^2` along ordered *X*.
    #[serde(alias = "second_derivative")]
    SecondDerivative,
    /// Cumulative trapezoidal integral `int_{x_0}^x (Y(t) - baseline) dt`.
    CumulativeIntegral {
        /// Horizontal reference baseline subtracted prior to integration (default `0.0`).
        #[serde(default)]
        baseline: f64,
    },
    /// Savitzky–Golay polynomial local smoothing filter (Savitzky & Golay 1964).
    SmoothSavitzkyGolay {
        /// Odd smoothing neighborhood width (`>= 3`).
        window: usize,
        /// Polynomial degree (`< window`, commonly `2` or `3`).
        order: usize,
    },
    /// Centered unweighted moving-average smoothing over `window` adjacent points.
    SmoothMovingAverage {
        /// Positive smoothing window width (`>= 1`).
        window: usize,
    },
    /// Cleveland (1979) locally weighted scatterplot smoothing (LOWESS).
    SmoothLowess {
        /// Neighborhood span fraction in `(0, 1]`.
        span: f64,
        /// Number of Tukey bisquare robustness iterations (default `3`).
        #[serde(default = "default_lowess_robustness_iters")]
        robustness_iters: usize,
    },
}

/// XY curve differentiation, cumulative integration, and smoothing specification (`crates/transform::curve`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct CurveCalculusSpec {
    /// Numerical differentiation, integration, or smoothing operator applied to each selected XY series.
    pub operation: CurveCalculusOp,
}

/// Comparison predicate applied to a tracked scalar in [`MonteCarloHitRule`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum MonteCarloHitOp {
    /// Strictly less than `threshold` (`value < threshold`).
    #[default]
    #[serde(alias = "lt", alias = "less_than")]
    LessThan,
    /// Less than or equal to `threshold` (`value <= threshold`).
    #[serde(alias = "le", alias = "less_or_equal")]
    LessOrEqual,
    /// Strictly greater than `threshold` (`value > threshold`).
    #[serde(alias = "gt", alias = "greater_than")]
    GreaterThan,
    /// Greater than or equal to `threshold` (`value >= threshold`).
    #[serde(alias = "ge", alias = "greater_or_equal")]
    GreaterOrEqual,
    /// Inclusive interval predicate (`threshold <= value <= upper_threshold`).
    #[serde(alias = "between")]
    Between,
}

/// Downstream result scalar recorded on every iteration of a [`MonteCarloSpec`] run.
#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct MonteCarloTrackedScalar {
    /// Output column label for the tracked scalar in the Monte Carlo summary tabs.
    pub label: String,
    /// Downstream `ResultSheet` supplying this scalar (`None` uses [`MonteCarloSpec::downstream_result_sheet_id`]).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_sheet_id: Option<SheetId>,
    /// Scalar key looked up via [`crate::ResultSheet::lookup_scalar`].
    pub parameter_key: String,
    /// Optional zero-based dataset index within the downstream result sheet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_set_index: Option<usize>,
}

/// Hit classification predicate evaluated against one entry in [`MonteCarloSpec::tracked_scalars`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MonteCarloHitRule {
    /// Zero-based index into [`MonteCarloSpec::tracked_scalars`].
    pub scalar_index: usize,
    /// Comparison operator (`LessThan`, `LessOrEqual`, `GreaterThan`, `GreaterOrEqual`, or `Between`).
    pub op: MonteCarloHitOp,
    /// Primary cutoff (or lower bound for [`MonteCarloHitOp::Between`]).
    pub threshold: f64,
    /// Inclusive upper bound when `op == MonteCarloHitOp::Between`; `None` for single-sided operators.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upper_threshold: Option<f64>,
}

const fn default_mc_iterations() -> usize {
    1_000
}

/// Chained Monte Carlo simulation specification orchestrated by `curvebook-engine` (`L5`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct MonteCarloSpec {
    /// Deterministic 64-bit master PRNG seed deriving reproducible per-iteration seeds.
    pub seed: u64,
    /// Number of Monte Carlo iterations (`1..=Self::MAX_ITERATIONS`, default `1_000`).
    #[serde(default = "default_mc_iterations")]
    pub iterations: usize,
    /// Downstream `ResultSheet` re-evaluated on each simulated dataset; `None` summarizes simulated data only.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub downstream_result_sheet_id: Option<SheetId>,
    /// Ordered downstream scalars recorded on every iteration.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tracked_scalars: Vec<MonteCarloTrackedScalar>,
    /// Conjunction of predicates partitioning simulated iterations into `Hits`, `Not Hits`, and `All`.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub hit_rules: Vec<MonteCarloHitRule>,
    /// When `true`, skips iterations whose downstream nonlinear fit was labeled `"Flagged"`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub exclude_flagged_fits: bool,
}

impl MonteCarloSpec {
    /// Hard upper safety limit on iterations per Monte Carlo execution (`100_000`).
    pub const MAX_ITERATIONS: usize = 100_000;
    /// Hard upper safety limit on tracked scalars per Monte Carlo execution (`64`).
    pub const MAX_TRACKED_SCALARS: usize = 64;
    /// Hard upper safety limit on hit rules per Monte Carlo execution (`64`).
    pub const MAX_HIT_RULES: usize = 64;
    /// Hard upper safety limit on total retained scalar samples (`iterations * tracked_scalars`, `2_000_000`).
    pub const MAX_TOTAL_SAMPLES: usize = 2_000_000;
}

impl Default for MonteCarloSpec {
    fn default() -> Self {
        Self {
            seed: 42,
            iterations: default_mc_iterations(),
            downstream_result_sheet_id: None,
            tracked_scalars: Vec::new(),
            hit_rules: Vec::new(),
            exclude_flagged_fits: false,
        }
    }
}
