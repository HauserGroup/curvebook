//! Structured error and diagnostic status types for `curvebook-fit`.

use std::fmt;

use curvebook_doc::{DocError, SubcolumnMode, SummaryModeRefusalReason, SummaryModeViolation, TableKind};
use curvebook_math::MathError;

/// Convergence or validity outcome of a linear or nonlinear regression fit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum FitStatus {
    /// Solver satisfied both objective and step convergence tolerances.
    Converged,
    /// Solver reached the configured maximum iteration count before full convergence.
    HitMaxIters,
    /// Fit converged or stopped at a rank-deficient / collinear point (`Dependency > 0.9999`).
    Ambiguous,
    /// Starting parameter estimates produced non-finite values and simplex warm-start failed.
    BadInitialValues,
    /// Selected weighting scheme encountered invalid zero/negative domain values (e.g. `1/Y^2` with `Y = 0`).
    ImpossibleWeights,
    /// Objective diverged, stalled away from a stationary point, or could not evaluate finite residuals.
    Diverged,
    /// Dataset contained fewer active observations than required to fit the model.
    InsufficientData,
    /// Curve was evaluated directly from entered or initial parameters without running a regression fit.
    NotFitted,
}

impl FitStatus {
    /// Return `true` when the solver reached a usable fitted curve (`Converged` or `Ambiguous`).
    #[must_use]
    pub const fn is_converged_or_ambiguous(self) -> bool {
        matches!(self, Self::Converged | Self::Ambiguous)
    }
}

/// Identifiability assessment for a nonlinear fit.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum FitIdentifiability {
    /// The assessment was disabled or was unavailable for this fit mode.
    #[default]
    NotAssessed,
    /// The fit passed the configured identifiability checks.
    Identifiable,
    /// At least one check found evidence of unstable parameter estimation.
    Ambiguous {
        /// Human-readable diagnostic reasons explaining why parameter estimation is unstable.
        reasons: Vec<String>,
    },
}

impl FitIdentifiability {
    /// Whether the assessment detected instability.
    #[must_use]
    pub const fn is_ambiguous(&self) -> bool {
        matches!(self, Self::Ambiguous { .. })
    }
}

/// Diagnostic note attached to an individual fitted parameter estimate.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ParameterNote {
    /// Parameter is fixed to a literal constant.
    Constant,
    /// Parameter is hooked to an upstream Info constant, Result scalar, or column title.
    Hooked,
    /// Parameter is shared globally across all datasets.
    SharedGlobal,
    /// Parameter converged onto its configured lower box bound.
    HitLowerBound,
    /// Parameter converged onto its configured upper box bound.
    HitUpperBound,
    /// Parameter is unidentifiable or severely collinear (`Dependency > 0.9999`).
    Ambiguous,
    /// Parameter flagged by the opt-in identifiability assessment.
    Unstable,
    /// Profile-likelihood confidence interval is unbounded on at least one side.
    UnboundedCi,
}

/// Half-open byte range `[start, end)` within a custom-equation DSL source string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub struct DslSpan {
    /// Zero-based inclusive start byte offset.
    pub start: usize,
    /// Zero-based exclusive end byte offset.
    pub end: usize,
}

impl DslSpan {
    /// Construct a byte-range span `[start, end)`.
    #[must_use]
    pub const fn new(start: usize, end: usize) -> Self {
        Self { start, end }
    }

    /// Construct an empty point span at byte offset `offset`.
    #[must_use]
    pub const fn point(offset: usize) -> Self {
        Self { start: offset, end: offset }
    }

    /// Length of the span in bytes (`0` when `end <= start`).
    #[must_use]
    pub const fn len(&self) -> usize {
        self.end.saturating_sub(self.start)
    }

    /// Return `true` when the span covers zero bytes.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.end <= self.start
    }

    /// Shift both bounds forward by `byte_offset` using saturating arithmetic.
    #[must_use]
    pub const fn offset_by(self, byte_offset: usize) -> Self {
        Self { start: self.start.saturating_add(byte_offset), end: self.end.saturating_add(byte_offset) }
    }
}

/// Structured compiler diagnostic for the custom equation DSL with primary/secondary byte spans
/// and actionable user-facing hints.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct DslDiagnostic {
    /// Primary byte span in source pointing at the offending token or position.
    pub primary_span: DslSpan,
    /// Optional secondary byte span with a contextual label (for example an unmatched opening
    /// delimiter or prior parameter/variable definition).
    pub secondary_span: Option<(DslSpan, String)>,
    /// Primary human-readable error message.
    pub message: String,
    /// Zero or more actionable hints suggesting how to fix the error.
    pub hints: Vec<String>,
}

impl DslDiagnostic {
    /// Construct a diagnostic with a primary byte span and message.
    #[must_use]
    pub fn new(primary_span: DslSpan, message: impl Into<String>) -> Self {
        Self { primary_span, secondary_span: None, message: message.into(), hints: Vec::new() }
    }

    /// Attach a secondary byte span and contextual label to this diagnostic.
    #[must_use]
    pub fn with_secondary(mut self, span: DslSpan, label: impl Into<String>) -> Self {
        self.secondary_span = Some((span, label.into()));
        self
    }

    /// Append an actionable user-facing hint to this diagnostic.
    #[must_use]
    pub fn with_hint(mut self, hint: impl Into<String>) -> Self {
        self.hints.push(hint.into());
        self
    }

    /// Shift the primary and secondary spans forward by `byte_offset`.
    #[must_use]
    pub fn offset_by(mut self, byte_offset: usize) -> Self {
        self.primary_span = self.primary_span.offset_by(byte_offset);
        if let Some((span, _)) = &mut self.secondary_span {
            *span = span.offset_by(byte_offset);
        }
        self
    }

    /// Construct a duplicate parameter or variable definition diagnostic pairing the offending
    /// redefinition span with the prior definition span.
    #[must_use]
    pub fn duplicate_definition(kind: &str, name: &str, primary_span: DslSpan, prior_span: DslSpan) -> Self {
        Self::new(primary_span, format!("Duplicate {kind} definition `{name}`"))
            .with_secondary(prior_span, format!("prior definition of `{name}` here"))
            .with_hint(format!("Rename or remove the duplicate {kind} `{name}`."))
    }

    /// Format the primary message together with any secondary span context and hints for display
    /// inside [`FitError::DslCompileError`].
    #[must_use]
    pub fn format_message(&self) -> String {
        use std::fmt::Write as _;

        let mut out = self.message.clone();
        if let Some((span, label)) = &self.secondary_span {
            let _ = write!(out, " ({label} at bytes {}..{})", span.start, span.end);
        }
        for hint in &self.hints {
            let _ = write!(out, "; hint: {hint}");
        }
        out
    }

    /// Convert this diagnostic into a [`FitError::DslCompileError`] at the given 1-based line and
    /// column while preserving backward-compatible `FitError` variant layout.
    #[must_use]
    pub fn into_fit_error(&self, line: usize, column: usize) -> FitError {
        FitError::dsl_compile_with_diagnostic(line, column, self)
    }
}

/// Structured error type returned by `curvebook-fit` routines.
#[derive(Debug, Clone, PartialEq)]
pub enum FitError {
    /// No active non-excluded observations were available.
    EmptyInput,
    /// Fewer active observations than required by model degrees of freedom.
    InsufficientData {
        /// Minimum number of active non-excluded observations needed to fit the model.
        required: usize,
        /// Actual number of active observations found in the dataset.
        actual: usize,
    },
    /// Multiple-variables regression requires at least two numeric variables (one for X and one for Y).
    InsufficientNumericColumns {
        /// Minimum number of numeric variables required.
        required: usize,
        /// Number of numeric variables available in the table.
        actual: usize,
    },
    /// Equation identifier was not found in the built-in catalog.
    UnknownEquation {
        /// Normalized or raw equation identifier supplied by the caller.
        id: String,
    },
    /// Invalid solver or analysis parameter configuration.
    InvalidParameter {
        /// Name of the offending configuration field or parameter.
        name: &'static str,
        /// Human-readable explanation of why the parameter value was rejected.
        reason: String,
    },
    /// Invalid fixed assay constant (for example non-positive radioligand concentration or `Kd`).
    InvalidConstant {
        /// Canonical constant name.
        name: &'static str,
        /// Human-readable explanation of why the constant value was rejected.
        reason: String,
    },
    /// Upstream `DataSheet` archetype is not compatible with regression.
    IncompatibleTable {
        /// Table archetype encountered in the input `DataSheet`.
        kind: TableKind,
    },
    /// Weighting or Poisson objective domain check failed (e.g. `1/Y^2` when `Y == 0` or `Y < 0` for Poisson).
    ImpossibleWeights {
        /// Description of the domain or weight-positivity violation.
        reason: String,
    },
    /// Regression analysis or option requires individual raw replicate observations rather than pre-summarized moments.
    RequiresRawReplicates {
        /// Canonical regression procedure or option label that requires raw replicates.
        analysis: &'static str,
    },
    /// Regression configuration does not support the input table's pre-summarized [`SubcolumnMode`] (for example missing `N` or missing `SD` for `1/SD^2` weighting).
    UnsupportedSubcolumnMode {
        /// Canonical regression procedure label that refused the summary mode.
        analysis: &'static str,
        /// Input table archetype (`Xy` or `Grouped`).
        table_kind: TableKind,
        /// Pre-summarized subcolumn layout encountered on the input sheet.
        mode: SubcolumnMode,
        /// Neutral explanation of why this mode is refused.
        reason: &'static str,
    },
    /// Starting parameter values produced non-finite predictions and could not be rescued.
    BadInitialValues {
        /// Diagnostic summary of why initial evaluation or simplex rescue failed.
        reason: String,
    },
    /// Custom equation DSL syntax or compilation failure.
    DslCompileError {
        /// Parser or compiler diagnostic describing the syntax/semantic error.
        message: String,
        /// One-based source line index where the error occurred.
        line: usize,
        /// One-based character column index where the error occurred.
        column: usize,
    },
    /// Custom equation bytecode VM runtime failure (e.g. step budget exceeded).
    DslEvalError {
        /// Description of the runtime VM failure (step-budget, stack, or domain error).
        message: String,
    },
    /// Fit-wide explicit custom-equation DSL bytecode VM operation budget was exceeded.
    ExplicitVmBudgetExceeded {
        /// Maximum explicit DSL VM operations permitted for this fit.
        limit: usize,
    },
    /// Regression fit was cancelled cooperatively by the caller.
    Cancelled,
    /// Adaptive RK45 ODE integration failed to reach observation times within tolerances/budget.
    OdeIntegrationFailed {
        /// Failure cause from the RK45 ODE solver (e.g. stiffness, step underflow, non-finite derivative).
        reason: String,
    },
    /// Implicit equation root-finder failed to bracket or converge for `y(x)`.
    ImplicitSolveFailed {
        /// Failure cause from Brent root bracketing or bisection for the implicit curve.
        reason: String,
    },
    /// Referenced `HookSource` could not be resolved to a finite scalar.
    HookResolutionError {
        /// Explanation of the missing, circular, or non-finite hooked reference.
        message: String,
    },
    /// Propagated linear-algebra or root-finding error from `curvebook-math`.
    Math(MathError),
    /// Propagated document validation error from `curvebook-doc`.
    Doc(DocError),
}

impl FitError {
    /// Construct a [`FitError::DslCompileError`] from a structured [`DslDiagnostic`], embedding
    /// any secondary span label and actionable hints in `message` while preserving
    /// backward-compatible `Display` and variant fields.
    #[must_use]
    pub fn dsl_compile_with_diagnostic(line: usize, column: usize, diagnostic: &DslDiagnostic) -> Self {
        Self::DslCompileError { message: diagnostic.format_message(), line, column }
    }
}

impl From<MathError> for FitError {
    fn from(value: MathError) -> Self {
        Self::Math(value)
    }
}

impl From<DocError> for FitError {
    fn from(value: DocError) -> Self {
        Self::Doc(value)
    }
}

impl From<SummaryModeViolation> for FitError {
    fn from(value: SummaryModeViolation) -> Self {
        match value.reason {
            SummaryModeRefusalReason::RequiresRawReplicates => Self::RequiresRawReplicates { analysis: value.label },
            reason => {
                Self::UnsupportedSubcolumnMode { analysis: value.label, table_kind: value.table_kind, mode: value.mode, reason: reason.message() }
            }
        }
    }
}

impl fmt::Display for FitError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => f.write_str("regression input contained zero active observations"),
            Self::InsufficientData { required, actual } => {
                write!(f, "insufficient observations: need at least {required}, got {actual}")
            }
            Self::InsufficientNumericColumns { required, actual } => {
                write!(f, "regression requires at least {required} numeric variables (one for X and one for Y), got {actual}")
            }
            Self::UnknownEquation { id } => write!(f, "unknown built-in equation `{id}`"),
            Self::InvalidParameter { name, reason } => write!(f, "invalid parameter `{name}`: {reason}"),
            Self::InvalidConstant { name, reason } => write!(f, "invalid constant `{name}`: {reason}"),
            Self::IncompatibleTable { kind } => write!(f, "table kind {kind:?} is not compatible with regression"),
            Self::ImpossibleWeights { reason } => write!(f, "impossible weights: {reason}"),
            Self::RequiresRawReplicates { analysis } => {
                write!(f, "{analysis} requires raw replicate observations rather than pre-summarized entries")
            }
            Self::UnsupportedSubcolumnMode { analysis, table_kind, mode, reason } => {
                write!(f, "{analysis} does not support {mode:?} subcolumns on {table_kind:?} tables: {reason}")
            }
            Self::BadInitialValues { reason } => write!(f, "bad initial parameter values: {reason}"),
            Self::DslCompileError { message, line, column } => {
                write!(f, "equation compile error at line {line}, column {column}: {message}")
            }
            Self::DslEvalError { message } => write!(f, "equation evaluation error: {message}"),
            Self::ExplicitVmBudgetExceeded { limit } => {
                write!(f, "explicit custom equation VM operation budget exceeded ({limit} VM ops per fit)")
            }
            Self::Cancelled => f.write_str("regression analysis cancelled by caller"),
            Self::OdeIntegrationFailed { reason } => write!(f, "ODE integration failed: {reason}"),
            Self::ImplicitSolveFailed { reason } => write!(f, "implicit equation solve failed: {reason}"),
            Self::HookResolutionError { message } => write!(f, "hook resolution failed: {message}"),
            Self::Math(err) => write!(f, "math error: {err}"),
            Self::Doc(err) => write!(f, "document error: {err}"),
        }
    }
}

impl std::error::Error for FitError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Math(err) => Some(err),
            Self::Doc(err) => Some(err),
            _ => None,
        }
    }
}
