//! `ResultSheet` model: multi-tab statistical/regression outputs, unrounded *p*-values, profile-likelihood
//! `CiBound` endpoints (`Finite` | `Open`), hookable scalar outputs, live pairwise comparison
//! records, fitted curve overlays, and plain-language `ChecklistItem` diagnostics
//! (`docs/architecture.md`, `docs/implementation/statistics-implementation.md` §6, `docs/implementation/curve-fitting-implementation.md` §2).

use std::fmt;

use curvebook_palette::Rgba8;

use crate::analysis::{AnalysisKind, AnalysisSpec};
use crate::error::{DocError, validate_title};
use crate::ids::{FloatingNote, SheetId, SheetOrigin};
use crate::links::DataSheet;

/// High-level grouping for structured [`ErrorCode`] diagnostics across L1/L2 crates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ErrorCategory {
    /// Caller-supplied parameter, coordinate, or domain validation failure.
    Input,
    /// Document state conflict (missing sheet, duplicate ID, frozen sheet, or dependency cycle).
    State,
    /// Archive, schema version, or import file-format parsing failure.
    Format,
    /// Operating-system filesystem or stream I/O failure.
    Io,
    /// Security, sandbox, or resource-budget policy rejection.
    Policy,
    /// Statistical, regression, or numerical solver failure (non-convergence, singular design, or insufficient observations).
    Compute,
    /// Unexpected internal invariant failure or caught panic boundary diagnostic.
    Internal,
}

impl ErrorCategory {
    /// Complete ordered list of all canonical [`ErrorCategory`] variants.
    pub const ALL: [Self; 7] = [Self::Input, Self::State, Self::Format, Self::Io, Self::Policy, Self::Compute, Self::Internal];

    /// Canonical `snake_case` identifier for this error category.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Input => "input",
            Self::State => "state",
            Self::Format => "format",
            Self::Io => "io",
            Self::Policy => "policy",
            Self::Compute => "compute",
            Self::Internal => "internal",
        }
    }
}

impl fmt::Display for ErrorCategory {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Stable machine-readable error code for structured diagnostics across document, engine, format, and UI layers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ErrorCode {
    /// Invalid parameter value, malformed expression, out-of-bounds cell coordinate, or incompatible table archetype (`"bad_input"`).
    BadInput,
    /// Target sheet, column, checkpoint, or resource identifier does not exist (`"not_found"`).
    NotFound,
    /// Attempted to create a sheet or entity whose identifier is already in use (`"already_exists"`).
    AlreadyExists,
    /// Concurrent or mutually exclusive state conflict (`"conflict"`).
    Conflict,
    /// Edit attempted on a [`DataSheet`] locked with `frozen == true` (`"frozen_sheet"`).
    FrozenSheet,
    /// Directed cycle detected in formula, constant-hook, or linked-data dependencies (`"cycle_detected"`).
    CycleDetected,
    /// Unrecognized or unsupported external file container or variant (`"unsupported_format"`).
    UnsupportedFormat,
    /// Persisted schema version is newer than this release supports (refusing destructive downgrade/overwrite; `"unsupported_version"`).
    UnsupportedVersion,
    /// Malformed archive, checksum mismatch, or corrupt serialized payload (`"corrupt_data"`).
    CorruptData,
    /// Filesystem read, atomic write, or subprocess I/O error (`"io_error"`).
    IoError,
    /// Archive entry or caller path attempted directory traversal (`..` or absolute escape; `"path_escape"`).
    PathEscape,
    /// Dimension, cell count, archive entry count, decompression size, or timeout exceeded configured safety limits (`"resource_limit"`).
    ResourceLimit,
    /// Iterative numerical, statistical, or nonlinear regression solver failed to converge or encountered a singular system (`"solver_failed"`).
    SolverFailed,
    /// Too few active observations, events, or degrees of freedom for the requested statistical or regression model (`"insufficient_data"`).
    InsufficientData,
    /// Long-running computation or user workflow was explicitly cancelled (`"cancelled"`).
    Cancelled,
    /// Caught panic converted into a structured error at the `guard.rs` defence-in-depth boundary (`"internal_panic"`).
    InternalPanic,
    /// Fallback code for unclassified internal failures or unrecognized legacy error strings (`"internal_error"`).
    InternalError,
}

impl ErrorCode {
    /// Complete ordered list of all canonical [`ErrorCode`] variants.
    pub const ALL: [Self; 17] = [
        Self::BadInput,
        Self::NotFound,
        Self::AlreadyExists,
        Self::Conflict,
        Self::FrozenSheet,
        Self::CycleDetected,
        Self::UnsupportedFormat,
        Self::UnsupportedVersion,
        Self::CorruptData,
        Self::IoError,
        Self::PathEscape,
        Self::ResourceLimit,
        Self::SolverFailed,
        Self::InsufficientData,
        Self::Cancelled,
        Self::InternalPanic,
        Self::InternalError,
    ];

    /// Canonical stable `snake_case` identifier for this error code.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::BadInput => "bad_input",
            Self::NotFound => "not_found",
            Self::AlreadyExists => "already_exists",
            Self::Conflict => "conflict",
            Self::FrozenSheet => "frozen_sheet",
            Self::CycleDetected => "cycle_detected",
            Self::UnsupportedFormat => "unsupported_format",
            Self::UnsupportedVersion => "unsupported_version",
            Self::CorruptData => "corrupt_data",
            Self::IoError => "io_error",
            Self::PathEscape => "path_escape",
            Self::ResourceLimit => "resource_limit",
            Self::SolverFailed => "solver_failed",
            Self::InsufficientData => "insufficient_data",
            Self::Cancelled => "cancelled",
            Self::InternalPanic => "internal_panic",
            Self::InternalError => "internal_error",
        }
    }

    /// Coarse [`ErrorCategory`] classification for this error code.
    #[must_use]
    pub const fn category(self) -> ErrorCategory {
        match self {
            Self::BadInput => ErrorCategory::Input,
            Self::NotFound | Self::AlreadyExists | Self::Conflict | Self::FrozenSheet | Self::CycleDetected => ErrorCategory::State,
            Self::UnsupportedFormat | Self::UnsupportedVersion | Self::CorruptData => ErrorCategory::Format,
            Self::IoError => ErrorCategory::Io,
            Self::PathEscape | Self::ResourceLimit => ErrorCategory::Policy,
            Self::SolverFailed | Self::InsufficientData | Self::Cancelled => ErrorCategory::Compute,
            Self::InternalPanic | Self::InternalError => ErrorCategory::Internal,
        }
    }

    /// Parse a canonical `snake_case` code or known legacy alias, mapping unknown legacy strings to
    /// [`Self::InternalError`] so historical snapshots remain readable.
    #[must_use]
    pub fn from_code_str(raw: &str) -> Self {
        match raw.trim().to_ascii_lowercase().as_str() {
            "bad_input" | "invalid_input" | "validation_error" => Self::BadInput,
            "not_found" | "missing_source" | "sheet_not_found" => Self::NotFound,
            "already_exists" | "duplicate_id" => Self::AlreadyExists,
            "conflict" => Self::Conflict,
            "frozen_sheet" | "frozen" => Self::FrozenSheet,
            "cycle_detected" | "cycle" => Self::CycleDetected,
            "unsupported_format" => Self::UnsupportedFormat,
            "unsupported_version" => Self::UnsupportedVersion,
            "corrupt_data" | "corrupt" => Self::CorruptData,
            "io_error" | "io" => Self::IoError,
            "path_escape" => Self::PathEscape,
            "resource_limit" => Self::ResourceLimit,
            "solver_failed" | "analysis_error" => Self::SolverFailed,
            "insufficient_data" => Self::InsufficientData,
            "cancelled" | "canceled" => Self::Cancelled,
            "internal_panic" | "panic" => Self::InternalPanic,
            _ => Self::InternalError,
        }
    }
}

impl fmt::Display for ErrorCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl serde::Serialize for ErrorCode {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> serde::Deserialize<'de> for ErrorCode {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ErrorCodeVisitor;
        impl serde::de::Visitor<'_> for ErrorCodeVisitor {
            type Value = ErrorCode;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a snake_case error code string")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                Ok(ErrorCode::from_code_str(value))
            }
        }
        deserializer.deserialize_str(ErrorCodeVisitor)
    }
}

/// Provenance distinguishing natively computed results from read-only snapshots imported from
/// external file formats.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultProvenance {
    /// Result is computed (or pending computation) by CurveBook's own analysis engines.
    #[default]
    Computed,
    /// Result is a preserved read-only snapshot imported from an external file and not computed by CurveBook.
    Imported {
        /// Lowercase source format identifier (for example `"pzfx"` or `"external_archive"`).
        source_format: String,
        /// Human-readable original analysis kind label from the source file.
        original_kind_label: String,
        /// Plain-language explanation of why this result was imported as a snapshot rather than natively recomputed.
        reason: String,
    },
}

impl ResultProvenance {
    /// Return `true` when this result originated as an external imported snapshot rather than a CurveBook computation.
    #[must_use]
    pub const fn is_imported(&self) -> bool {
        matches!(self, Self::Imported { .. })
    }

    /// Validate string bounds and non-empty format tag on imported provenance metadata.
    pub fn validate(&self) -> Result<(), DocError> {
        if let Self::Imported { source_format, original_kind_label, reason } = self {
            if source_format.trim().is_empty() {
                return Err(DocError::EmptyIdentifier);
            }
            validate_title(source_format)?;
            validate_title(original_kind_label)?;
            validate_title(reason)?;
        }
        Ok(())
    }
}

/// Recalculation status of a [`ResultSheet`] inside `curvebook-engine`'s reactive DAG.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultStatus {
    /// Upstream inputs or [`AnalysisSpec`] parameters changed and recalculation is pending.
    #[default]
    Dirty,
    /// `tabs`, `scalars`, `pairwise_comparisons`, `fitted_curves`, and `checklist` reflect the latest upstream state.
    UpToDate,
    /// Preserved read-only snapshot imported from an external format whose upstream source (if linked) has not been edited since import.
    Imported,
    /// Preserved read-only imported snapshot whose upstream source table was edited or removed after import; cached tabs remain inspectable as a stale snapshot.
    ImportedStale,
    /// Most recent recalculation failed; [`ResultSheet::lookup_scalar`] returns `None` while failed so stale values never propagate through hooks.
    Failed {
        /// Machine-readable failure classification.
        code: ErrorCode,
        /// Human-readable diagnostic message explaining why the analysis failed.
        message: String,
    },
}

/// Confidence-interval endpoint supporting unbounded profile-likelihood plateaus (`CiBound::Open`)
/// and uncomputed intervals (`CiBound::Unavailable`); see
/// `docs/implementation/curve-fitting-implementation.md` §2.2.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum CiBound {
    /// Resolved finite endpoint in the parameter's or effect size's native scale.
    Finite(f64),
    /// Profile-likelihood or survival bound threshold was not crossed within the identifiable search domain (open / unbounded interval).
    Open,
    /// Confidence interval could not be computed (for example `DF = 0`, robust Cauchy, or singular covariance).
    Unavailable,
}

/// Typed cell inside a [`ResultTab`].
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultCell {
    /// Blank table cell (not applicable or suppressed entry).
    #[default]
    Empty,
    /// Scalar floating-point estimate, test statistic, ratio, or fractional degrees of freedom.
    Number {
        /// Numeric value in the row/column's reported scale (guaranteed finite after result sanitization; non-identifiable values use `Empty` or `Text` rather than `NaN`).
        value: f64,
        /// Optional diagnostic prefix such as `"~"` on ambiguous nonlinear parameters.
        prefix: Option<String>,
        /// Optional physical or percentage unit suffix (for example `"%"` or `"nM"`), or `None` when dimensionless.
        units: Option<String>,
    },
    /// Exact integer count, sample size *N*, discrete rank, or integer degrees of freedom.
    ///
    /// Formatted verbatim in base 10 without significant-digit rounding or scientific notation.
    Integer(i64),
    /// Two-sided confidence interval at the owning [`AnalysisSpec::confidence_level`].
    ConfidenceInterval {
        /// Lower confidence bound (`CiBound::Open` when unbounded on the left).
        lower: CiBound,
        /// Upper confidence bound (`CiBound::Open` when unbounded on the right).
        upper: CiBound,
    },
    /// Stores the exact unrounded `raw` probability alongside display strings.
    PValue {
        /// Unrounded probability `p` (or multiplicity-adjusted *p* / FDR *q*) in `[0.0, 1.0]`.
        raw: f64,
        /// Pre-formatted publication string rendered via [`AnalysisSpec::p_value_format`] (for example `"< 0.0001"` or `".002"`).
        formatted: String,
        /// Significance summary token (`"ns"`, `"*"`, `"**"`, `"***"`, or `"****"`) under [`AnalysisSpec::p_value_format`].
        stars: String,
    },
    /// Plain-text label, conclusion, CLD letter group, or categorical note.
    Text(String),
    /// Logical pass/fail or significance flag (`true` / `false`).
    Boolean(bool),
}

impl ResultCell {
    /// Returns the numeric scalar value of a [`ResultCell::Number`] or [`ResultCell::Integer`] cell.
    #[must_use]
    pub const fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Number { value, .. } => Some(*value),
            Self::Integer(n) => Some(*n as f64),
            Self::Empty | Self::ConfidenceInterval { .. } | Self::PValue { .. } | Self::Text(_) | Self::Boolean(_) => None,
        }
    }

    /// Returns the exact integer value when the cell is [`ResultCell::Integer`].
    #[must_use]
    pub const fn as_i64(&self) -> Option<i64> {
        match self {
            Self::Integer(n) => Some(*n),
            Self::Empty | Self::Number { .. } | Self::ConfidenceInterval { .. } | Self::PValue { .. } | Self::Text(_) | Self::Boolean(_) => None,
        }
    }
}

/// Semantic category of a sub-tab inside a [`ResultSheet`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ResultTabKind {
    /// Primary test summary, omnibus statistics, or effect-size overview.
    #[default]
    MainSummary,
    /// Sum-of-squares, degrees-of-freedom, mean-square, *F*, and *p* decomposition table.
    AnovaTable,
    /// Post-hoc pairwise or vs-control multiplicity-adjusted comparison table (with optional CLD letters).
    MultipleComparisons,
    /// Regression parameter estimates, standard errors, confidence intervals, and identifiability notes.
    ParametersAndConfidenceIntervals,
    /// Nested extra-sum-of-squares *F*, likelihood-ratio, or Burnham–Anderson AICc model comparison table.
    ModelComparison,
    /// Observation-level fitted values, raw/weighted/studentized residuals, and outlier audit flags.
    Residuals,
    /// Per-group or per-column sample sizes, means, SDs, SEMs, medians, quartiles, and CIs.
    DescriptiveSummary,
    /// Inverse (`X` from `Y`) or forward (`Y` from `X`) calibration/standard-curve interpolations with CIs.
    InterpolatedUnknowns,
    /// Sampled `(X, Y)` curve coordinates and optional confidence/prediction band envelopes.
    CurveCoordinates,
    /// Kaplan–Meier subject counts remaining at risk across follow-up time landmarks.
    NumberAtRisk,
    /// Normality, homoscedasticity, collinearity (VIF), sphericity, or convergence diagnostic summary.
    Diagnostics,
    /// Parameter variance–covariance or correlation matrix from linear/nonlinear/GLM estimation.
    CovarianceMatrix,
    /// Theoretical normal quantiles paired with observed/residual values for Q–Q plotting.
    NormalQq,
    /// Breslow baseline survival schedule `S_0(t)` and cumulative hazard `H_0(t)` for Cox PH models.
    BaselineSurvival,
    /// Complementary log-log `ln(-ln S(t))` vs `ln(t)` coordinates for proportional-hazards visual checks.
    LogMinusLog,
}

/// Single tabular view within a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultTab {
    /// Stable tab identifier within `ResultSheet::tabs` (used by embedded result-table annotations on graphs and layouts).
    pub id: String,
    /// User-facing tab header title.
    pub title: String,
    /// Semantic role of the tab for automated UI/graph inspection.
    pub kind: ResultTabKind,
    /// Column header titles (`rows[r].len() == column_headers.len()`).
    pub column_headers: Vec<String>,
    /// Row stub labels (`row_labels.len() == rows.len()`).
    pub row_labels: Vec<String>,
    /// Row-major matrix of typed [`ResultCell`] entries.
    pub rows: Vec<Vec<ResultCell>>,
    /// Plain-text methodological notes, df/adjustment conventions, and filtering disclosures rendered beneath the table.
    pub footnotes: Vec<String>,
}

/// Named scalar published by a [`ResultSheet`] for constant hooking (`{{result:fit-1:EC50}}`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultScalarEntry {
    /// Canonical parameter or statistic key matched case-insensitively by [`ResultSheet::lookup_scalar`] (for example `"t"`, `"df"`, `"p"`, `"LogEC50"`, or `"AUC"`).
    pub key: String,
    /// Zero-based upstream data-set index when the scalar is series-specific; `None` for omnibus or whole-table scalars.
    pub data_set_index: Option<usize>,
    /// Finite unrounded numeric value in the reported quantity's native units.
    pub value: f64,
    /// Optional physical or percentage unit string; `None` when dimensionless or inherited from the source axis.
    pub units: Option<String>,
}

/// Pairwise group comparison record consumed by live significance brackets on [`crate::GraphSpec`]
/// (`docs/implementation/graphing-and-layouts.md` §4).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairwiseComparisonRecord {
    /// Zero-based index of the first compared group or column on the plotted categorical axis.
    pub group_a: usize,
    /// Zero-based index of the second compared group or column on the plotted categorical axis.
    pub group_b: usize,
    /// Display label of `group_a`.
    pub label_a: String,
    /// Display label of `group_b`.
    pub label_b: String,
    /// Point estimate of the contrast (`mean_a - mean_b`, Hodges–Lehmann shift, log-rank ratio, etc.); `None` for omnibus/rank procedures that do not define an additive location contrast.
    pub estimate_diff: Option<f64>,
    /// Exact unrounded adjusted *p*-value (FWER/unadjusted, `is_fdr_q == false`) or *q*-value (FDR procedures such as Benjamini–Hochberg, Benjamini–Krieger–Yekutieli, or Benjamini–Yekutieli, `is_fdr_q == true`) in `[0.0, 1.0]`.
    pub raw_p_or_q: f64,
    /// `true` when `raw_p_or_q` is an FDR *q*-value compared against `fdr_q`, `false` when it is an unadjusted or FWER-adjusted *p*-value compared against `alpha = 1 - confidence_level`.
    pub is_fdr_q: bool,
    /// `true` when the comparison crosses the configured family-wise `alpha` or FDR `Q` threshold.
    pub significant: bool,
}

/// Sampled curve coordinate plus optional confidence and prediction band bounds for `curvebook-chart`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CurveSamplePoint {
    /// Independent variable coordinate in data-space *X* units.
    pub x: f64,
    /// Fitted curve, survival step, or ROC sensitivity coordinate in data-space *Y* units.
    pub y: f64,
    /// Lower two-sided confidence band bound at [`AnalysisSpec::confidence_level`]; `None` when bands are disabled or not identifiable at `x`.
    pub ci_lower: Option<f64>,
    /// Upper two-sided confidence band bound at [`AnalysisSpec::confidence_level`]; `None` when bands are disabled or not identifiable at `x`.
    pub ci_upper: Option<f64>,
    /// Lower two-sided single-observation prediction band bound at [`AnalysisSpec::confidence_level`]; `None` when prediction bands are disabled or undefined for the model family.
    pub pred_lower: Option<f64>,
    /// Upper two-sided single-observation prediction band bound at [`AnalysisSpec::confidence_level`]; `None` when prediction bands are disabled or undefined for the model family.
    pub pred_upper: Option<f64>,
}

/// Evaluated regression curve overlay associated with a data set on an upstream `DataSheet`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FittedCurveOverlay {
    /// Zero-based data-set column index on the upstream [`DataSheet`].
    pub data_set_index: usize,
    /// Canonical built-in equation ID (for example `"log_agonist_vs_response_4pl"`), `"linear"`, `"deming"`, or `"custom_dsl"`.
    pub equation_id: String,
    /// `true` when the regression solver converged cleanly for this series.
    pub converged: bool,
    /// `true` when the Jacobian/covariance was numerically rank-deficient (`HitAmbiguous` in Motulsky & Christopoulos 2004; rendered with a dashed warning stroke when plotted).
    pub ambiguous: bool,
    /// Ordered sequence of evaluated `(x, y)` coordinates and optional band envelopes across the plotted domain.
    pub points: Vec<CurveSamplePoint>,
}

/// Recommended non-destructive alternative statistical method for a violated assumption (`QOL-7` / `C2`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum RemediationKind {
    /// Unpaired Welch *t*-test with Welch–Satterthwaite degrees of freedom (Welch 1947; recommended when equal-variance assumptions fail between two groups).
    WelchT,
    /// Exact/asymptotic Mann–Whitney *U* rank-sum test (Mann & Whitney 1947; recommended when unpaired normality fails).
    MannWhitneyU,
    /// Paired Wilcoxon signed-rank test (Wilcoxon 1945; Pratt 1959; recommended when paired differences violate normality).
    WilcoxonSignedRank,
    /// One-sample Wilcoxon signed-rank test against a hypothetical median (recommended when one-sample normality fails).
    OneSampleWilcoxon,
    /// Brown–Forsythe and Welch heteroscedastic one-way ANOVA (Brown & Forsythe 1974; Welch 1951; recommended when homoscedasticity fails across `>= 3` groups).
    WelchAnova,
    /// Kruskal–Wallis one-way rank ANOVA (Kruskal & Wallis 1952; recommended when normality fails across `>= 3` independent groups).
    KruskalWallis,
    /// Friedman nonparametric repeated-measures rank test (Friedman 1937; recommended when repeated-measures normality fails).
    Friedman,
}

impl RemediationKind {
    /// Complete ordered list of all canonical [`RemediationKind`] variants.
    pub const ALL: [Self; 7] =
        [Self::WelchT, Self::MannWhitneyU, Self::WilcoxonSignedRank, Self::OneSampleWilcoxon, Self::WelchAnova, Self::KruskalWallis, Self::Friedman];

    /// Engine shorthand identifier accepted by `analysis.run` / `stats.run`.
    #[must_use]
    pub const fn engine_kind(self) -> &'static str {
        match self {
            Self::WelchT => "welch_t",
            Self::MannWhitneyU => "mann_whitney",
            Self::WilcoxonSignedRank => "wilcoxon",
            Self::OneSampleWilcoxon => "one_sample_wilcoxon",
            Self::WelchAnova => "welch_anova",
            Self::KruskalWallis => "kruskal_wallis",
            Self::Friedman => "friedman",
        }
    }

    /// Short human-readable label for the sibling remediation analysis.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::WelchT => "Welch's t test",
            Self::MannWhitneyU => "Mann-Whitney U test",
            Self::WilcoxonSignedRank => "Wilcoxon matched-pairs test",
            Self::OneSampleWilcoxon => "One-sample Wilcoxon test",
            Self::WelchAnova => "Brown-Forsythe & Welch ANOVA",
            Self::KruskalWallis => "Kruskal-Wallis test",
            Self::Friedman => "Friedman test",
        }
    }
}

/// Severity status of an assumption check in [`ChecklistItem`] (`docs/implementation/statistics-implementation.md` §6).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ChecklistStatus {
    /// Tested statistical assumption passed at the diagnostic threshold.
    Pass,
    /// Mild departure, low sample size, or borderline diagnostic warranting inspection.
    Warn,
    /// Tested assumption was clearly violated (often paired with a [`ChecklistItem::remediation`] suggestion).
    Violated,
    /// Informational disclosure (for example excluded cells, listwise deletion counts, or model parameterizations).
    Info,
}

/// Plain-language statistical assumption diagnostic attached to a [`ResultSheet`].
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ChecklistItem {
    /// Short name of the assumption or data-hygiene check (for example `"Normality of residuals"` or `"Homogeneity of variances"`).
    pub assumption: String,
    /// Pass/warning/violation/informational severity badge.
    pub status: ChecklistStatus,
    /// Formatted test statistic and *p*-value backing the check (for example `"Shapiro-Wilk W = 0.912, p = 0.018"`); `None` for non-quantitative informational notes.
    pub diagnostic_metric: Option<String>,
    /// Plain-language interpretation of what the check found and how it affects inference.
    pub explanation: String,
    /// Optional non-destructive sibling test that can be spawned in one action when an assumption is [`ChecklistStatus::Warn`] or [`ChecklistStatus::Violated`]; `None` when no automated alternative applies.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remediation: Option<RemediationKind>,
}

/// Cell-level diagnostic metadata attached to a coordinate in [`ResultSheet::tabs`]
/// (e.g. preserving raw unstable solver iterates for tooltips and JSON inspection without
/// leaking unidentifiable values into [`ResultSheet::scalars`]).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultCellDetail {
    /// Identifier of the target [`ResultTab`] (e.g. `"nonlinear_parameters"`).
    pub tab_id: String,
    /// Zero-based row index inside `tab.rows`.
    pub row: usize,
    /// Zero-based column index inside `tab.rows[row]`.
    pub col: usize,
    /// Optional finite numeric raw solver iterate behind a masked `"Unstable"` cell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub raw_value: Option<f64>,
    /// Human-readable detail string for hover tooltips, Inspect Details, and JSON export.
    pub detail: String,
}

/// Maximum number of pre-evaluated bootstrap sampling distributions stored per [`ResultSheet`].
pub const MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS: usize = 64;
/// Maximum number of `(value, normalized_density)` sample points stored per [`ResultBootstrapDistribution`].
pub const MAX_BOOTSTRAP_DENSITY_POINTS: usize = 128;

/// Pre-evaluated bootstrap sampling distribution and CI cached on a [`ResultSheet`] for fast
/// [`crate::DiagnosticPlotKind::EstimationPlot`] rendering (`R26.7`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ResultBootstrapDistribution {
    /// Metric identifier (`"mean_diff"`, `"median_diff"`, `"hedges_g"`, `"cliffs_delta"`, or `"geom_ratio"`).
    pub metric: String,
    /// Point estimate evaluated on the observed sample.
    pub estimate: f64,
    /// Lower endpoint of the bootstrap confidence interval.
    pub lower: f64,
    /// Upper endpoint of the bootstrap confidence interval.
    pub upper: f64,
    /// Bootstrap standard error.
    pub bootstrap_se: f64,
    /// Nominal confidence percentage (for example `95.0`).
    pub confidence_percent: f64,
    /// Number of bootstrap resamples `B`.
    pub resamples: u32,
    /// Deterministic RNG seed used to generate this distribution.
    pub seed: u64,
    /// Bootstrap CI method (`Bca` or `Percentile`).
    pub method: crate::analysis::BootstrapCiMethod,
    /// Compact normalized `(value, density)` pairs with peak density scaled to `1.0`.
    pub density_points: Vec<(f64, f64)>,
    /// Minimum finite bootstrap replicate.
    pub support_min: f64,
    /// Maximum finite bootstrap replicate.
    pub support_max: f64,
}

/// Structured runtime *P*-value calculation method recorded on [`ResultSheet`] for tests
/// whose *P*-value algorithm can vary or fall back at runtime (`R28.20`).
///
/// Fixed-method tests leave `ResultSheet::p_value_method` as `None` (omitted from serialization)
/// to avoid unnecessary schema/golden churn.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RuntimePValueMethod {
    /// Exact conditional permutation / rank-sum / Spearman / Kruskal–Wallis distribution.
    ExactConditionalPermutation,
    /// Exact Wilcoxon signed-rank distribution.
    ExactSignedRank,
    /// Exact two-sample Smirnov distribution (Kolmogorov–Smirnov).
    ExactSmirnov,
    /// Exact 2x2 Fisher hypergeometric distribution.
    ExactHypergeometric,
    /// Exact complete permutation enumeration with recorded split count (e.g., Brunner–Munzel).
    ExactPermutation {
        /// Total exact splits evaluated.
        evaluations: u64,
    },
    /// Seeded Monte Carlo permutation approximation (e.g., Brunner–Munzel, R×C Freeman–Halton Fisher).
    MonteCarloPermutation {
        /// Number of Monte Carlo draws evaluated.
        evaluations: u64,
        /// Optional explicit RNG seed when user-specified or recorded.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        seed: Option<u64>,
    },
    /// Tie-corrected asymptotic normal (*z*) approximation.
    AsymptoticNormal,
    /// Asymptotic chi-square approximation (e.g., Kruskal–Wallis `chi-square(k - 1)`).
    AsymptoticChiSquare,
    /// Asymptotic Kolmogorov distribution (two-sample KS).
    AsymptoticKolmogorov,
    /// Asymptotic Student-*t* approximation (e.g., Spearman `n - 2` df).
    AsymptoticStudentT,
    /// Satterthwaite Student-*t* approximation (Brunner–Munzel).
    SatterthwaiteT,
    /// DeLong (1988) *z*-test against AUC = 0.5 (ROC).
    DeLongZ,
    /// Hanley–McNeil (1982) *z*-test against AUC = 0.5 (ROC).
    HanleyMcNeilZ,
    /// Newcombe (2006) score test at AUC = 0.5 (ROC).
    NewcombeScore,
    /// Exact Mann–Whitney rank test fallback for ROC AUC = 0.5.
    ExactMannWhitneyRank,
    /// Asymptotic Mann–Whitney rank test fallback for ROC AUC = 0.5.
    AsymptoticMannWhitneyRank,
    /// Matrix analysis where some pairs used exact permutation and others used asymptotic approximation.
    MixedExactAndAsymptotic,
}

/// Complete output node produced by running an [`AnalysisSpec`].
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
pub struct ResultSheet {
    /// Project-unique sheet identifier (matches `analysis.id`).
    pub id: SheetId,
    /// Persisted [`AnalysisSpec`] configuration that produced (or will produce) this result sheet.
    pub analysis: AnalysisSpec,
    /// Current reactive recalculation state (`Dirty`, `UpToDate`, `Imported`, `ImportedStale`, or `Failed`).
    pub status: ResultStatus,
    /// Whether this result was computed natively by CurveBook or preserved as an imported read-only snapshot.
    #[serde(default)]
    pub provenance: ResultProvenance,
    /// Present when this result is a derived data transform (`Transform`, `Normalize`, `Transpose`,
    /// `Simulate`) that can feed downstream statistical analyses, curve fits, and graphs; `None` for terminal statistical/regression result sheets.
    pub analyzable_data: Option<DataSheet>,
    /// Ordered tabular output views (`MainSummary`, `AnovaTable`, `MultipleComparisons`, `Residuals`, etc.).
    pub tabs: Vec<ResultTab>,
    /// Machine-readable scalar outputs addressable via [`Self::lookup_scalar`] and `{{result:...}}` hooks.
    pub scalars: Vec<ResultScalarEntry>,
    /// Pairwise comparison records consumed by live significance brackets and compact letter displays on graphs.
    pub pairwise_comparisons: Vec<PairwiseComparisonRecord>,
    /// Sampled regression, survival, or ROC curves with optional confidence/prediction bands for graph overlays.
    pub fitted_curves: Vec<FittedCurveOverlay>,
    /// Source observations excluded by ROUT when fitting the curves in this result.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub eliminated_outliers: Vec<crate::SourceCellId>,
    /// Plain-language assumption and data-hygiene diagnostics.
    pub checklist: Vec<ChecklistItem>,
    /// Optional per-cell diagnostic metadata (such as raw iterates behind `"Unstable"` cells).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cell_details: Vec<ResultCellDetail>,
    /// Structured observation accounting recorded by the analysis (analyzed units, omitted rows
    /// by reason, ignored non-numeric cells, and excluded cells in scope); `None` when not recorded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub observation_accounting: Option<ObservationAccounting>,
    /// Structured runtime *P*-value calculation method for analyses whose *P*-value algorithm
    /// can vary or fall back at runtime; `None` for fixed-method analyses or when not computed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub p_value_method: Option<RuntimePValueMethod>,
    /// Pre-evaluated bootstrap sampling distributions cached for instant estimation-plot rendering (`R26.7`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bootstrap_distributions: Vec<ResultBootstrapDistribution>,
    /// Sticky-note callouts attached to this result sheet.
    pub floating_notes: Vec<FloatingNote>,
    /// Optional navigator color swatch; `None` uses no color badge.
    pub color_tag: Option<Rgba8>,
    /// Optional external import/merge origin metadata; `None` for natively authored sheets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<SheetOrigin>,
}

impl ResultSheet {
    /// Construct an initially [`ResultStatus::Dirty`] empty `ResultSheet` wrapping `analysis`, rejecting empty or oversized IDs and invalid specs.
    pub fn new(analysis: AnalysisSpec) -> Result<Self, DocError> {
        analysis.id.validate_non_empty_bounded()?;
        analysis.validate_structural()?;
        if matches!(analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
            return Err(DocError::InvalidIdentifier { reason: "ImportedSnapshot analysis requires ResultSheet::new_imported" });
        }
        Ok(Self {
            id: analysis.id.clone(),
            analysis,
            status: ResultStatus::Dirty,
            provenance: ResultProvenance::Computed,
            analyzable_data: None,
            tabs: Vec::new(),
            scalars: Vec::new(),
            pairwise_comparisons: Vec::new(),
            fitted_curves: Vec::new(),
            eliminated_outliers: Vec::new(),
            checklist: Vec::new(),
            cell_details: Vec::new(),
            observation_accounting: None,
            p_value_method: None,
            bootstrap_distributions: Vec::new(),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        })
    }

    /// Look up attached diagnostic metadata for `(tab_id, row, col)` if present.
    #[must_use]
    pub fn cell_detail(&self, tab_id: &str, row: usize, col: usize) -> Option<&ResultCellDetail> {
        self.cell_details.iter().find(|d| d.tab_id == tab_id && d.row == row && d.col == col)
    }

    /// Construct an imported read-only [`ResultSheet`] with [`ResultStatus::Imported`] and [`ResultProvenance::Imported`].
    pub fn new_imported(
        analysis: AnalysisSpec,
        source_format: impl Into<String>,
        original_kind_label: impl Into<String>,
        reason: impl Into<String>,
    ) -> Result<Self, DocError> {
        let sheet = Self {
            id: analysis.id.clone(),
            analysis,
            status: ResultStatus::Imported,
            provenance: ResultProvenance::Imported {
                source_format: source_format.into(),
                original_kind_label: original_kind_label.into(),
                reason: reason.into(),
            },
            analyzable_data: None,
            tabs: Vec::new(),
            scalars: Vec::new(),
            pairwise_comparisons: Vec::new(),
            fitted_curves: Vec::new(),
            eliminated_outliers: Vec::new(),
            checklist: Vec::new(),
            cell_details: Vec::new(),
            observation_accounting: None,
            p_value_method: None,
            bootstrap_distributions: Vec::new(),
            floating_notes: Vec::new(),
            color_tag: None,
            origin: None,
        };
        sheet.validate()?;
        Ok(sheet)
    }

    /// Return `true` when this result sheet is an imported read-only snapshot (whether fresh or stale).
    #[must_use]
    pub const fn is_imported(&self) -> bool {
        self.provenance.is_imported() || matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale)
    }

    /// Return `true` strictly when this result sheet was computed natively by CurveBook and is [`ResultStatus::UpToDate`].
    ///
    /// Use this gate for downstream computation inputs (`analyzable_data`, scalar constant hooks, and DAG chaining)
    /// so imported snapshots never masquerade as CurveBook-computed inputs.
    #[must_use]
    pub const fn is_computed_up_to_date(&self) -> bool {
        !self.provenance.is_imported() && matches!(self.status, ResultStatus::UpToDate)
    }

    /// Return `true` when this result sheet carries displayable output tables, overlays, or comparisons
    /// (`UpToDate`, `Imported`, or `ImportedStale`).
    #[must_use]
    pub const fn has_displayable_output(&self) -> bool {
        matches!(self.status, ResultStatus::UpToDate | ResultStatus::Imported | ResultStatus::ImportedStale)
    }

    /// Validate result sheet identifier bounds, analysis spec, provenance invariants, finite numeric outputs, origin metadata, and floating notes.
    pub fn validate(&self) -> Result<(), DocError> {
        self.id.validate_non_empty_bounded()?;
        self.analysis.validate_structural()?;
        self.provenance.validate()?;
        if let Some(origin) = &self.origin {
            origin.validate()?;
        }
        if self.provenance.is_imported() {
            if self.analyzable_data.is_some() {
                return Err(DocError::InvalidIdentifier { reason: "imported result sheet cannot populate analyzable_data" });
            }
            if !matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                return Err(DocError::InvalidIdentifier { reason: "imported result sheet must have Imported or ImportedStale status" });
            }
        } else {
            if matches!(self.status, ResultStatus::Imported | ResultStatus::ImportedStale) {
                return Err(DocError::InvalidIdentifier { reason: "computed result sheet cannot have Imported or ImportedStale status" });
            }
            if matches!(self.analysis.kind, AnalysisKind::ImportedSnapshot(_)) {
                return Err(DocError::InvalidIdentifier { reason: "ImportedSnapshot analysis requires Imported result provenance" });
            }
        }
        if let Some(ds) = &self.analyzable_data {
            ds.validate()?;
            ds.validate_finite_metadata()?;
        }
        for s in &self.scalars {
            if !s.value.is_finite() {
                return Err(DocError::InvalidCellValue { archetype: crate::TableKind::Column, row: 0, col: 0, reason: "result.scalars.value" });
            }
        }
        for tab in &self.tabs {
            let tab_cells: usize = tab.rows.iter().try_fold(0usize, |acc, row| acc.checked_add(row.len())).unwrap_or(usize::MAX);
            if tab_cells > crate::error::MAX_RESULT_TAB_CELLS {
                return Err(DocError::TooManyCells { count: tab_cells, max: crate::error::MAX_RESULT_TAB_CELLS });
            }
            for row in &tab.rows {
                for cell in row {
                    match cell {
                        ResultCell::Number { value, .. } if !value.is_finite() => {
                            return Err(DocError::InvalidCellValue {
                                archetype: crate::TableKind::Column,
                                row: 0,
                                col: 0,
                                reason: "result.tabs.rows.number",
                            });
                        }
                        ResultCell::PValue { raw, .. } if !raw.is_finite() => {
                            return Err(DocError::InvalidCellValue {
                                archetype: crate::TableKind::Column,
                                row: 0,
                                col: 0,
                                reason: "result.tabs.rows.p_value",
                            });
                        }
                        ResultCell::ConfidenceInterval { lower, upper } => {
                            if let CiBound::Finite(v) = lower
                                && !v.is_finite()
                            {
                                return Err(DocError::InvalidCellValue {
                                    archetype: crate::TableKind::Column,
                                    row: 0,
                                    col: 0,
                                    reason: "result.tabs.rows.ci_lower",
                                });
                            }
                            if let CiBound::Finite(v) = upper
                                && !v.is_finite()
                            {
                                return Err(DocError::InvalidCellValue {
                                    archetype: crate::TableKind::Column,
                                    row: 0,
                                    col: 0,
                                    reason: "result.tabs.rows.ci_upper",
                                });
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        for detail in &self.cell_details {
            if detail.raw_value.is_some_and(|v| !v.is_finite()) {
                return Err(DocError::InvalidCellValue {
                    archetype: crate::TableKind::Column,
                    row: detail.row,
                    col: detail.col,
                    reason: "result.cell_details.raw_value",
                });
            }
        }
        for pc in &self.pairwise_comparisons {
            if !pc.raw_p_or_q.is_finite() || pc.estimate_diff.is_some_and(|v| !v.is_finite()) {
                return Err(DocError::InvalidCellValue {
                    archetype: crate::TableKind::Column,
                    row: 0,
                    col: 0,
                    reason: "result.pairwise_comparisons",
                });
            }
        }
        for curve in &self.fitted_curves {
            for pt in &curve.points {
                if !pt.x.is_finite()
                    || !pt.y.is_finite()
                    || pt.ci_lower.is_some_and(|v| !v.is_finite())
                    || pt.ci_upper.is_some_and(|v| !v.is_finite())
                    || pt.pred_lower.is_some_and(|v| !v.is_finite())
                    || pt.pred_upper.is_some_and(|v| !v.is_finite())
                {
                    return Err(DocError::InvalidCellValue {
                        archetype: crate::TableKind::Column,
                        row: 0,
                        col: 0,
                        reason: "result.fitted_curves.points",
                    });
                }
            }
        }
        if self.id != self.analysis.id {
            return Err(DocError::InvalidIdentifier { reason: "ResultSheet id must equal analysis.id" });
        }
        for outlier in &self.eliminated_outliers {
            outlier.sheet_id.validate_non_empty_bounded()?;
        }
        if self.bootstrap_distributions.len() > MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS {
            return Err(DocError::TooManyCells { count: self.bootstrap_distributions.len(), max: MAX_RESULT_BOOTSTRAP_DISTRIBUTIONS });
        }
        for dist in &self.bootstrap_distributions {
            if dist.metric.trim().is_empty() || dist.metric.len() > crate::error::MAX_TITLE_BYTES {
                return Err(DocError::InvalidIdentifier { reason: "result.bootstrap_distributions.metric" });
            }
            if !dist.estimate.is_finite()
                || !dist.lower.is_finite()
                || !dist.upper.is_finite()
                || !dist.bootstrap_se.is_finite()
                || !dist.confidence_percent.is_finite()
                || !dist.support_min.is_finite()
                || !dist.support_max.is_finite()
                || dist.support_min > dist.support_max
            {
                return Err(DocError::InvalidCellValue {
                    archetype: crate::TableKind::Column,
                    row: 0,
                    col: 0,
                    reason: "result.bootstrap_distributions",
                });
            }
            if dist.density_points.len() > MAX_BOOTSTRAP_DENSITY_POINTS {
                return Err(DocError::TooManyCells { count: dist.density_points.len(), max: MAX_BOOTSTRAP_DENSITY_POINTS });
            }
            for &(x, d) in &dist.density_points {
                if !x.is_finite() || !d.is_finite() || !(0.0..=1.0 + 1e-9).contains(&d) {
                    return Err(DocError::InvalidCellValue {
                        archetype: crate::TableKind::Column,
                        row: 0,
                        col: 0,
                        reason: "result.bootstrap_distributions.density_points",
                    });
                }
            }
        }
        crate::ids::validate_floating_notes(&self.floating_notes)?;
        Ok(())
    }

    /// Validate or normalize result sheet metadata and floating notes under `mode`, then run [`Self::validate`].
    pub fn validate_with_mode(&mut self, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<(), DocError> {
        if mode == crate::error::ValidationMode::Normalize {
            if let Some(ds) = &mut self.analyzable_data {
                ds.validate_with_mode(mode, warnings)?;
                ds.validate_finite_metadata_with_mode(mode, warnings)?;
            }
            crate::ids::validate_floating_notes_with_mode(&mut self.floating_notes, true, mode, warnings)?;
            if let Some(origin) = &mut self.origin {
                origin.validate_with_mode(mode, warnings)?;
            }
        }
        self.validate()
    }

    /// Effective navigator title delegated from `self.analysis`.
    #[must_use]
    pub fn title(&self) -> &str {
        self.analysis.effective_title()
    }

    /// Resolve a hooked scalar by case-insensitive parameter key and optional dataset index.
    ///
    /// Returns `None` for non-[`ResultStatus::UpToDate`] or imported result sheets so imported
    /// snapshots never leak into live constant hooks or downstream computations.
    #[must_use]
    pub fn lookup_scalar(&self, key: &str, data_set_index: Option<usize>) -> Option<f64> {
        if !self.is_computed_up_to_date() {
            return None;
        }
        let needle = key.trim();
        self.scalars
            .iter()
            .find(|s| s.key.trim().eq_ignore_ascii_case(needle) && (data_set_index.is_none() || s.data_set_index == data_set_index))
            .map(|s| s.value)
            .filter(|v| v.is_finite())
    }

    /// Complete-case pairing counts recorded by a paired analysis, or `None` when this result is not
    /// up to date or its analysis records no pairing (see [`PairedObservationAccounting`]).
    #[must_use]
    pub fn paired_observation_accounting(&self) -> Option<PairedObservationAccounting> {
        PairedObservationAccounting::from_result(self)
    }

    /// Structured observation accounting recorded by this analysis, or `None` when this result is
    /// not computed and up to date (see [`ObservationAccounting`]).
    #[must_use]
    pub fn observation_accounting(&self) -> Option<&ObservationAccounting> {
        self.observation_accounting.as_ref().filter(|_| self.is_computed_up_to_date())
    }

    /// Structured runtime *P*-value calculation method recorded by this analysis, or `None` when
    /// this result is not computed and up to date or uses a fixed method (see [`RuntimePValueMethod`]).
    #[must_use]
    pub fn runtime_p_value_method(&self) -> Option<&RuntimePValueMethod> {
        self.p_value_method.as_ref().filter(|_| self.is_computed_up_to_date())
    }
}

/// Return sorted, deduplicated zero-based column indices analyzed by `spec` on `ds`.
#[must_use]
pub fn analyzed_column_indices(ds: &crate::DataSheet, spec: &AnalysisSpec) -> Vec<usize> {
    let total = ds.archetype.column_count();
    let mut cols: Vec<usize> = if !spec.selected_data_sets.is_empty() {
        spec.selected_data_sets.iter().copied().filter(|&i| i < total).collect()
    } else {
        match &spec.kind {
            crate::AnalysisKind::TwoGroupComparison(s) => {
                if matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_))
                    && (s.mv_group_column.is_some() || s.mv_response_column.is_some())
                {
                    [s.mv_group_column, s.mv_response_column].into_iter().flatten().filter(|&i| i < total).collect()
                } else if matches!(ds.archetype, crate::TableArchetype::Column(_) | crate::TableArchetype::Grouped(_)) && total >= 2 {
                    vec![0, 1]
                } else {
                    (0..total).collect()
                }
            }
            crate::AnalysisKind::Ancova(s) if matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_)) => {
                std::iter::once(s.response_column)
                    .chain(std::iter::once(s.group_column))
                    .chain(s.covariate_columns.iter().copied())
                    .filter(|&i| i < total)
                    .collect()
            }
            crate::AnalysisKind::GeneralizedLinearModel(s) => std::iter::once(s.response_column)
                .chain(s.predictor_columns.iter().copied())
                .chain(match s.weights {
                    crate::GlmWeightSpec::Column(c) => Some(c),
                    crate::GlmWeightSpec::None | crate::GlmWeightSpec::Scheme(_) => None,
                })
                .filter(|&i| i < total)
                .collect(),
            crate::AnalysisKind::PassingBablok(s) => {
                if matches!(ds.archetype, crate::TableArchetype::Xy(_)) {
                    (s.y_column < total).then_some(s.y_column).into_iter().collect()
                } else {
                    [s.x_column, s.y_column].into_iter().filter(|&i| i < total).collect()
                }
            }
            crate::AnalysisKind::CompetingRisks(s) if matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_)) => {
                let explicit: Vec<usize> = [s.time_column, s.status_column, s.group_column].into_iter().flatten().filter(|&i| i < total).collect();
                if explicit.is_empty() { (0..total).collect() } else { explicit }
            }
            crate::AnalysisKind::CochranMantelHaenszel(s) if matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_)) => {
                let explicit: Vec<usize> =
                    [s.exposure_column, s.outcome_column, s.stratum_column, s.count_column].into_iter().flatten().filter(|&i| i < total).collect();
                if explicit.is_empty() { (0..total).collect() } else { explicit }
            }
            crate::AnalysisKind::Manova(s) if matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_)) => {
                if s.group_column.is_none() && s.response_columns.is_empty() {
                    (0..total).collect()
                } else {
                    s.group_column.into_iter().chain(s.response_columns.iter().copied()).filter(|&i| i < total).collect()
                }
            }
            crate::AnalysisKind::FactorialAnova(s)
                if !s.multifactor_columns.is_empty() && matches!(ds.archetype, crate::TableArchetype::MultipleVariables(_)) =>
            {
                s.response_column.into_iter().chain(s.multifactor_columns.iter().copied()).filter(|&i| i < total).collect()
            }
            _ => (0..total).collect(),
        }
    };
    cols.sort_unstable();
    cols.dedup();
    cols
}

/// Return `true` when `kind` consumes the independent *X* column on an [`crate::XyTable`].
#[must_use]
pub const fn analysis_uses_xy_x(kind: &crate::AnalysisKind) -> bool {
    matches!(
        kind,
        crate::AnalysisKind::LinearRegression(_)
            | crate::AnalysisKind::NonlinearRegression(_)
            | crate::AnalysisKind::FitSplineLowess(_)
            | crate::AnalysisKind::AreaUnderCurve(_)
            | crate::AnalysisKind::CurveCalculus(_)
            | crate::AnalysisKind::SimpleLogisticRegression(_)
            | crate::AnalysisKind::PassingBablok(_)
            | crate::AnalysisKind::GeneralizedLinearModel(_)
            | crate::AnalysisKind::Ancova(_)
    )
}

/// Count cells marked `excluded == true` in `ds` that fall within the columns analyzed by `spec`
/// (including `XyTable::x_cells` when [`analysis_uses_xy_x`] is true and `SurvivalTable::times`).
#[must_use]
pub fn count_excluded_cells_scoped(ds: &crate::DataSheet, spec: &AnalysisSpec, analyzed_cols: &[usize]) -> usize {
    let cols_excluded = |cols: &[crate::DataSetColumn]| -> usize {
        analyzed_cols
            .iter()
            .filter_map(|&idx| cols.get(idx))
            .flat_map(|c| c.cells.iter())
            .flat_map(|row| row.iter())
            .filter(|cell| cell.excluded)
            .count()
    };
    match &ds.archetype {
        crate::TableArchetype::Xy(t) => {
            let x_ex = if analysis_uses_xy_x(&spec.kind) { t.x_cells.iter().flat_map(|r| r.iter()).filter(|c| c.excluded).count() } else { 0 };
            x_ex + cols_excluded(&t.data_sets)
        }
        crate::TableArchetype::Column(t) => cols_excluded(&t.data_sets),
        crate::TableArchetype::Grouped(t) => cols_excluded(&t.data_sets),
        crate::TableArchetype::Contingency(t) => cols_excluded(&t.data_sets),
        crate::TableArchetype::Survival(t) => {
            let t_ex = t.times.iter().filter(|c| c.excluded).count();
            t_ex + cols_excluded(&t.cohorts)
        }
        crate::TableArchetype::PartsOfWhole(t) => cols_excluded(&t.data_sets),
        crate::TableArchetype::MultipleVariables(t) => {
            analyzed_cols.iter().filter_map(|&idx| t.variables.get(idx)).flat_map(|v| v.cells.iter()).filter(|c| c.excluded).count()
        }
        crate::TableArchetype::Nested(t) => analyzed_cols
            .iter()
            .filter_map(|&idx| t.groups.get(idx))
            .flat_map(|g| g.cells.iter())
            .flat_map(|r| r.iter())
            .filter(|c| c.excluded)
            .count(),
    }
}

/// Resolve the analysis-scoped excluded cell count for `res` against its primary `DataSheet` `ds`.
///
/// Uses `res.observation_accounting().excluded_cells` when `res.is_computed_up_to_date()`,
/// otherwise falls back to [`count_excluded_cells_scoped`].
#[must_use]
pub fn resolve_result_excluded_cell_count(ds: &crate::DataSheet, res: &ResultSheet) -> usize {
    if res.is_computed_up_to_date()
        && let Some(acc) = res.observation_accounting()
    {
        return acc.excluded_cells;
    }
    let analyzed_cols = analyzed_column_indices(ds, &res.analysis);
    count_excluded_cells_scoped(ds, &res.analysis, &analyzed_cols)
}

/// Analysis category controlling observation-accounting units and methods-report phrasing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ObservationAccountingKind {
    /// Complete-case pairing across two matched columns/series (paired *t*, ratio paired *t*, Wilcoxon, paired sign, Bland–Altman).
    Paired,
    /// Listwise/complete-case repeated-measures or multifactor ANOVA filtering.
    ListwiseAnova,
    /// Mixed-effects REML repeated-measures ANOVA retaining all active measurements without listwise subject deletion.
    MixedEffectsAnova,
    /// Regression filtering across linear, Deming, nonlinear, GLM, simple logistic, and Passing–Bablok models.
    Regression,
    /// Survival analysis subject, event, and censoring accounting (Kaplan–Meier, Cox PH).
    Survival,
    /// Unpaired / column-wise analyses (unpaired/Welch/Mann–Whitney/KS, one-way ordinary/Welch/Kruskal–Wallis ANOVA, descriptive, outlier, Levene, nested).
    Unpaired,
}

/// Structured observation accounting recorded by a computed analysis so result views, checklists,
/// and methods reports agree on the exact counts analyzed, omitted, and ignored.
///
/// Every omitted row or observation is classified under at most one mutually exclusive reason in
/// canonical precedence order:
/// 1. [`Self::omitted_excluded`] — contained a cell masked as excluded,
/// 2. [`Self::omitted_non_numeric`] — contained a non-numeric or non-finite cell where a number was required,
/// 3. [`Self::omitted_invalid`] — failed a domain validity rule (e.g. an excluded survival status code),
/// 4. [`Self::omitted_missing`] — lacked a required value (blank partner, factor, predictor, time, or status),
/// 5. [`Self::omitted_out_of_range`] — filtered out by an explicit X/Y range filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ObservationAccounting {
    /// Analysis family determining units and phrasing.
    pub kind: ObservationAccountingKind,
    /// Primary count analyzed (complete pairs, complete blocks/rows, fitted observations,
    /// survival subjects, or active numeric observations across unpaired groups).
    pub analyzed: usize,
    /// Number of survival events analyzed (`Some` for Kaplan–Meier and Cox PH; `None` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub events: Option<usize>,
    /// Number of censored survival subjects analyzed (`Some` for Kaplan–Meier and Cox PH; `None` otherwise).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub censored: Option<usize>,
    /// Rows/observations omitted because a required cell was masked as excluded.
    #[serde(default)]
    pub omitted_excluded: usize,
    /// Rows/observations omitted because a required numeric cell held non-numeric text or a non-finite value.
    #[serde(default)]
    pub omitted_non_numeric: usize,
    /// Rows/observations omitted because a value violated an analysis domain rule (e.g. excluded survival status code).
    #[serde(default)]
    pub omitted_invalid: usize,
    /// Rows/observations omitted because one or more required cells were empty/missing.
    #[serde(default)]
    pub omitted_missing: usize,
    /// Observations excluded by an explicit range filter (such as regression X/Y range bounds).
    #[serde(default)]
    pub omitted_out_of_range: usize,
    /// Total unexcluded non-numeric or non-finite cells ignored in examined numeric columns.
    #[serde(default)]
    pub ignored_non_numeric_cells: usize,
    /// Total cells masked as excluded within the analyzed column/table scope.
    #[serde(default)]
    pub excluded_cells: usize,
}

impl ObservationAccounting {
    /// Construct a zero-omission accounting record for `kind` with `analyzed` primary units.
    #[must_use]
    pub const fn new(kind: ObservationAccountingKind, analyzed: usize) -> Self {
        Self {
            kind,
            analyzed,
            events: None,
            censored: None,
            omitted_excluded: 0,
            omitted_non_numeric: 0,
            omitted_invalid: 0,
            omitted_missing: 0,
            omitted_out_of_range: 0,
            ignored_non_numeric_cells: 0,
            excluded_cells: 0,
        }
    }

    /// Construct a survival accounting record with exact subject, event, and censoring counts.
    #[must_use]
    pub const fn survival(analyzed: usize, events: usize, censored: usize) -> Self {
        Self { events: Some(events), censored: Some(censored), ..Self::new(ObservationAccountingKind::Survival, analyzed) }
    }

    /// Total rows/observations omitted for any reason.
    #[must_use]
    pub const fn rows_omitted(&self) -> usize {
        self.omitted_excluded
            .saturating_add(self.omitted_non_numeric)
            .saturating_add(self.omitted_invalid)
            .saturating_add(self.omitted_missing)
            .saturating_add(self.omitted_out_of_range)
    }

    /// Convert [`PairedObservationAccounting`] into a full [`ObservationAccounting`] record.
    #[must_use]
    pub const fn from_paired(paired: PairedObservationAccounting, ignored_non_numeric_cells: usize, excluded_cells: usize) -> Self {
        Self {
            kind: ObservationAccountingKind::Paired,
            analyzed: paired.pairs_analyzed,
            events: None,
            censored: None,
            omitted_excluded: paired.omitted_excluded,
            omitted_non_numeric: paired.omitted_non_numeric,
            omitted_invalid: 0,
            omitted_missing: paired.omitted_missing_partner,
            omitted_out_of_range: 0,
            ignored_non_numeric_cells,
            excluded_cells,
        }
    }
}

/// Complete-case pairing counts for a paired analysis, stored as whole-table result scalars so the
/// results view, constant hooks, and the methods report all read the counts the analysis itself used.
///
/// Every omitted row is counted under exactly one reason, checked in this order: an excluded cell,
/// then a non-numeric cell, then an empty partner value. Rows where both cells are empty lie outside
/// the data and are not counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PairedObservationAccounting {
    /// Complete pairs entered into the analysis.
    pub pairs_analyzed: usize,
    /// Rows omitted because one member of the pair was masked as excluded.
    pub omitted_excluded: usize,
    /// Rows omitted because one member of the pair held non-numeric text.
    pub omitted_non_numeric: usize,
    /// Rows omitted because one member of the pair was empty.
    pub omitted_missing_partner: usize,
}

impl PairedObservationAccounting {
    /// Scalar key for [`Self::pairs_analyzed`].
    pub const KEY_PAIRS_ANALYZED: &'static str = "PairsAnalyzed";
    /// Scalar key for [`Self::omitted_excluded`].
    pub const KEY_OMITTED_EXCLUDED: &'static str = "PairsOmittedExcluded";
    /// Scalar key for [`Self::omitted_non_numeric`].
    pub const KEY_OMITTED_NON_NUMERIC: &'static str = "PairsOmittedNonNumeric";
    /// Scalar key for [`Self::omitted_missing_partner`].
    pub const KEY_OMITTED_MISSING_PARTNER: &'static str = "PairsOmittedMissingPartner";

    /// Total rows omitted for any reason.
    #[must_use]
    pub fn rows_omitted(&self) -> usize {
        self.omitted_excluded.saturating_add(self.omitted_non_numeric).saturating_add(self.omitted_missing_partner)
    }

    /// Append these counts to `sheet.scalars` as whole-table entries.
    pub fn push_scalars(&self, sheet: &mut ResultSheet) {
        for (key, count) in [
            (Self::KEY_PAIRS_ANALYZED, self.pairs_analyzed),
            (Self::KEY_OMITTED_EXCLUDED, self.omitted_excluded),
            (Self::KEY_OMITTED_NON_NUMERIC, self.omitted_non_numeric),
            (Self::KEY_OMITTED_MISSING_PARTNER, self.omitted_missing_partner),
        ] {
            sheet.scalars.push(ResultScalarEntry { key: String::from(key), data_set_index: None, value: count as f64, units: None });
        }
    }

    fn from_result(sheet: &ResultSheet) -> Option<Self> {
        let count = |key: &str| -> Option<usize> {
            let v = sheet.lookup_scalar(key, None)?;
            // Counts are written as exact non-negative integers; reject anything else rather than guess.
            if v >= 0.0 && v.fract() == 0.0 && v <= u32::MAX as f64 { usize::try_from(v as u64).ok() } else { None }
        };
        Some(Self {
            pairs_analyzed: count(Self::KEY_PAIRS_ANALYZED)?,
            omitted_excluded: count(Self::KEY_OMITTED_EXCLUDED)?,
            omitted_non_numeric: count(Self::KEY_OMITTED_NON_NUMERIC)?,
            omitted_missing_partner: count(Self::KEY_OMITTED_MISSING_PARTNER)?,
        })
    }
}

#[derive(serde::Deserialize)]
pub(crate) struct RawResultSheet {
    id: SheetId,
    analysis: AnalysisSpec,
    status: ResultStatus,
    #[serde(default)]
    provenance: ResultProvenance,
    analyzable_data: Option<crate::links::RawDataSheet>,
    tabs: Vec<ResultTab>,
    scalars: Vec<ResultScalarEntry>,
    pairwise_comparisons: Vec<PairwiseComparisonRecord>,
    fitted_curves: Vec<FittedCurveOverlay>,
    #[serde(default)]
    eliminated_outliers: Vec<crate::SourceCellId>,
    checklist: Vec<ChecklistItem>,
    #[serde(default)]
    cell_details: Vec<ResultCellDetail>,
    #[serde(default)]
    observation_accounting: Option<ObservationAccounting>,
    #[serde(default)]
    p_value_method: Option<RuntimePValueMethod>,
    #[serde(default)]
    bootstrap_distributions: Vec<ResultBootstrapDistribution>,
    floating_notes: Vec<FloatingNote>,
    color_tag: Option<Rgba8>,
    #[serde(default)]
    origin: Option<SheetOrigin>,
}

impl ResultSheet {
    pub(crate) fn from_raw(raw: RawResultSheet) -> Self {
        Self {
            id: raw.id,
            analysis: raw.analysis,
            status: raw.status,
            provenance: raw.provenance,
            analyzable_data: raw.analyzable_data.map(crate::DataSheet::from_raw),
            tabs: raw.tabs,
            scalars: raw.scalars,
            pairwise_comparisons: raw.pairwise_comparisons,
            fitted_curves: raw.fitted_curves,
            eliminated_outliers: raw.eliminated_outliers,
            checklist: raw.checklist,
            cell_details: raw.cell_details,
            observation_accounting: raw.observation_accounting,
            p_value_method: raw.p_value_method,
            bootstrap_distributions: raw.bootstrap_distributions,
            floating_notes: raw.floating_notes,
            color_tag: raw.color_tag,
            origin: raw.origin,
        }
    }

    /// Deserialize a [`ResultSheet`] using `mode` to either strictly reject or normalize recoverable anomalies.
    pub fn deserialize_with_mode<'de, D>(deserializer: D, mode: crate::error::ValidationMode, warnings: &mut Vec<String>) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        let raw = <RawResultSheet as serde::Deserialize>::deserialize(deserializer)?;
        let mut sheet = Self::from_raw(raw);
        sheet.validate_with_mode(mode, warnings).map_err(serde::de::Error::custom)?;
        Ok(sheet)
    }
}

impl<'de> serde::Deserialize<'de> for ResultSheet {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: serde::Deserializer<'de>,
    {
        Self::deserialize_with_mode(deserializer, crate::error::ValidationMode::Strict, &mut Vec::new())
    }
}

/// Re-exported canonical significant-digits formatter from [`curvebook_math`].
pub use curvebook_math::format_significant_digits;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ci_bound_unavailable_serde_roundtrip_is_backwards_compatible() {
        let cell = ResultCell::ConfidenceInterval { lower: CiBound::Unavailable, upper: CiBound::Unavailable };
        let encoded = serde_json::to_string(&cell).unwrap();
        let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cell);

        let open_cell: ResultCell = serde_json::from_str(r#"{"ConfidenceInterval":{"lower":"Open","upper":{"Finite":2.5}}}"#).unwrap();
        assert_eq!(open_cell, ResultCell::ConfidenceInterval { lower: CiBound::Open, upper: CiBound::Finite(2.5) });
    }

    #[test]
    fn integer_cell_serde_roundtrip_and_accessors() {
        let cell = ResultCell::Integer(1234);
        assert_eq!(cell.as_i64(), Some(1234));
        assert_eq!(cell.as_f64(), Some(1234.0));

        let encoded = serde_json::to_string(&cell).unwrap();
        let decoded: ResultCell = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded, cell);

        let num = ResultCell::Number { value: 12.0, prefix: None, units: None };
        assert_eq!(num.as_i64(), None);
        assert_eq!(num.as_f64(), Some(12.0));
    }

    #[test]
    fn observation_accounting_serde_roundtrip_and_backward_compatibility() {
        let spec = AnalysisSpec::new("res-acc", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
        let mut sheet = ResultSheet::new(spec).unwrap();
        sheet.status = ResultStatus::UpToDate;

        // Omitted field in legacy JSON deserializes cleanly as `None`.
        let legacy_json = serde_json::to_string(&sheet).unwrap();
        assert!(!legacy_json.contains("observation_accounting"), "None accounting must be skipped on serialization: {legacy_json}");
        let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
        assert_eq!(decoded_legacy.observation_accounting(), None);

        // Populated accounting round-trips losslessly and is gated on UpToDate.
        let mut acc = ObservationAccounting::survival(12, 7, 5);
        acc.omitted_excluded = 1;
        acc.omitted_non_numeric = 2;
        acc.omitted_invalid = 1;
        acc.omitted_missing = 3;
        acc.omitted_out_of_range = 0;
        acc.ignored_non_numeric_cells = 2;
        acc.excluded_cells = 1;
        assert_eq!(acc.rows_omitted(), 7);
        sheet.observation_accounting = Some(acc);

        let encoded = serde_json::to_string(&sheet).unwrap();
        let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.observation_accounting(), Some(&acc));

        decoded.status = ResultStatus::Dirty;
        assert_eq!(decoded.observation_accounting(), None);
        decoded.status = ResultStatus::Imported;
        assert_eq!(decoded.observation_accounting(), None);
    }

    #[test]
    fn runtime_p_value_method_serde_roundtrip_and_backward_compatibility() {
        let spec = AnalysisSpec::new("res-p-method", "ds-1", AnalysisKind::DescriptiveStats(crate::DescriptiveSpec::default())).unwrap();
        let mut sheet = ResultSheet::new(spec).unwrap();
        sheet.status = ResultStatus::UpToDate;

        // Omitted when None (backward-compatible and zero churn for fixed-method tests).
        let legacy_json = serde_json::to_string(&sheet).unwrap();
        assert!(!legacy_json.contains("p_value_method"), "None p_value_method must be skipped on serialization: {legacy_json}");
        let decoded_legacy: ResultSheet = serde_json::from_str(&legacy_json).unwrap();
        assert_eq!(decoded_legacy.runtime_p_value_method(), None);

        // Populated method round-trips losslessly and is gated on UpToDate.
        let method = RuntimePValueMethod::MonteCarloPermutation { evaluations: 10_000, seed: Some(42) };
        sheet.p_value_method = Some(method.clone());

        let encoded = serde_json::to_string(&sheet).unwrap();
        let mut decoded: ResultSheet = serde_json::from_str(&encoded).unwrap();
        assert_eq!(decoded.runtime_p_value_method(), Some(&method));

        decoded.status = ResultStatus::Dirty;
        assert_eq!(decoded.runtime_p_value_method(), None);
        decoded.status = ResultStatus::Imported;
        assert_eq!(decoded.runtime_p_value_method(), None);
    }
}
