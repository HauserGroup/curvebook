//! Structured error types for `curvebook-stats`.

use std::fmt;

use curvebook_doc::{DocError, SubcolumnMode, SummaryModeRefusalReason, SummaryModeViolation, SummaryPointError, TableKind};
use curvebook_math::MathError;

/// Errors returned by statistical computation engines and `ResultSheet` builders.
#[derive(Debug, Clone, PartialEq)]
pub enum StatsError {
    /// Analysis received an empty dataset or zero complete finite cases after filtering exclusions/missing cells.
    EmptyInput,
    /// Too few active observations remained to satisfy minimum model/test sample size (`n < required`).
    InsufficientSampleSize {
        /// Descriptive name of the statistical procedure or sub-step enforcing the minimum.
        context: &'static str,
        /// Minimum required number of observations or levels.
        required: usize,
        /// Actual number of valid observations supplied.
        actual: usize,
    },
    /// Invalid numerical parameter, option combination, or domain violation (e.g. non-finite or out-of-range configuration).
    InvalidParameter {
        /// Identifier of the offending parameter or configuration field.
        name: &'static str,
        /// Numerical value observed (`0.0` or count when indexing integer structural bounds).
        value: f64,
    },
    /// Input arrays, design matrices, or paired series differ in length where exact alignment is required.
    DimensionMismatch {
        /// Expected vector/row/column length.
        expected: usize,
        /// Actual supplied length.
        actual: usize,
    },
    /// Selected procedure (e.g. rank test, normality battery, ROUT, PCA) requires individual replicate cells rather than pre-summarized moments.
    RequiresRawReplicates,
    /// Selected procedure does not support the input table's pre-summarized [`SubcolumnMode`] (for example missing `N` or parametric variance).
    UnsupportedSubcolumnMode {
        /// Canonical matrix procedure label that refused the summary mode.
        analysis: &'static str,
        /// Input table archetype (`Column`, `Xy`, or `Grouped`).
        table_kind: TableKind,
        /// Pre-summarized subcolumn layout encountered on the input sheet.
        mode: SubcolumnMode,
        /// Neutral explanation of why this mode is refused.
        reason: &'static str,
    },
    /// Input `DataSheet` archetype does not support the requested analysis.
    IncompatibleTable {
        /// Name of the requested statistical analysis.
        analysis: &'static str,
        /// Table archetype actually present on the input `DataSheet`.
        actual: TableKind,
    },
    /// `AnalysisSpec` variant passed to an internal dispatcher did not match the expected analysis kind.
    IncompatibleAnalysisSpec {
        /// Name of the expected `AnalysisKind` variant.
        expected: &'static str,
    },
    /// Sample variance or difference variance equals zero where strict positivity is needed (e.g. denominator of Student *t*).
    ZeroVariance {
        /// Name of the routine encountering zero variance.
        context: &'static str,
    },
    /// One or more named analyzed groups have zero sample variance where strict within-group positivity is required (e.g. Welch one-way ANOVA or Welch *t*-test with constant groups).
    ZeroVarianceGroups {
        /// Name of the routine encountering zero-variance group(s).
        context: &'static str,
        /// Display labels of the analyzed group(s) with zero within-group variance.
        groups: Vec<String>,
    },
    /// Referenced dataset, predictor, response, or factor column index is out of bounds for the source table.
    MissingColumn {
        /// Zero-based column/dataset index requested by the caller or spec.
        index: usize,
    },
    /// A control group, selected pair or preselected cell names a group that has no usable data.
    ReferenceLevelWithoutData {
        /// Name of the group as shown in the table.
        level: String,
    },
    /// A tidy paired comparison found duplicate active observations for the same `(subject_id, group)`.
    DuplicateSubjectGroupEntry {
        /// Trimmed subject/block identifier that appeared more than once in `group`.
        subject_id: String,
        /// Group level name containing the duplicate active entries.
        group: String,
        /// Number of active observations recorded for `(subject_id, group)`.
        count: usize,
    },
    /// Iterative optimization (e.g. REML, IRLS logistic/Poisson, Cox NR) failed to reach convergence tolerance.
    NotConverged {
        /// Name of the iterative algorithm that failed to converge.
        algorithm: &'static str,
    },
    /// Error reconstructing `(Mean, SD/SEM/%CV, N)` summarized point statistics (`SummaryPointError`).
    SummaryPoint(SummaryPointError),
    /// Lower-level numerical/special-function/distribution failure propagated from `curvebook-math`.
    Math(MathError),
    /// Document validation or sheet-schema error propagated from `curvebook-doc`.
    Doc(DocError),
}

impl fmt::Display for StatsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => f.write_str("input dataset contains no valid observations"),
            Self::InsufficientSampleSize { context, required, actual } => {
                write!(f, "{context}: requires at least {required} observations, got {actual}")
            }
            Self::InvalidParameter { name: "three_way_column_count", value } => {
                let actual = if value.is_finite() && *value >= 0.0 && value.fract() == 0.0 { format!("{value:.0}") } else { format!("{value}") };
                if *value > 4.0 {
                    write!(
                        f,
                        "grouped three-way ANOVA requires exactly 4 columns (2×2 between-column factors), got {actual}; remove or exclude the extra column(s) or explicitly select 4 columns"
                    )
                } else {
                    write!(
                        f,
                        "grouped three-way ANOVA requires exactly 4 columns (2×2 between-column factors), got {actual}; add columns or explicitly select 4 columns"
                    )
                }
            }
            Self::InvalidParameter { name: "paired_method_on_mv_categorical_grouping", .. } => {
                f.write_str(
                    "paired tests on a multivariable table require a subject or block ID column to match observations across groups; select a subject column in the analysis options or switch to an unpaired test",
                )
            }
            Self::InvalidParameter { name, value } => {
                write!(f, "invalid parameter `{name}` = {value}")
            }
            Self::DimensionMismatch { expected, actual } => {
                write!(f, "dimension mismatch: expected {expected}, got {actual}")
            }
            Self::RequiresRawReplicates => f.write_str("analysis requires raw replicate observations rather than pre-summarized points"),
            Self::UnsupportedSubcolumnMode { analysis, table_kind, mode, reason } => {
                write!(f, "{analysis} does not support {mode:?} subcolumns on {table_kind:?} tables: {reason}")
            }
            Self::IncompatibleTable { analysis, actual } => {
                write!(f, "{analysis} is not compatible with {actual:?} tables")
            }
            Self::IncompatibleAnalysisSpec { expected } => {
                write!(f, "analysis specification does not match expected family `{expected}`")
            }
            Self::ZeroVariance { context } => {
                write!(f, "{context}: sample variance is zero")
            }
            Self::ZeroVarianceGroups { context, groups } => match groups.as_slice() {
                [] => write!(f, "{context}: sample variance is zero"),
                [only] => write!(f, "{context}: group \"{only}\" has zero variance (all active observations are identical)"),
                many => {
                    let quoted: Vec<String> = many.iter().map(|g| format!("\"{g}\"")).collect();
                    write!(f, "{context}: groups {} have zero variance (all active observations are identical)", quoted.join(", "))
                }
            },
            Self::MissingColumn { index } => {
                write!(f, "requested column index {index} does not exist")
            }
            Self::ReferenceLevelWithoutData { level } => {
                write!(f, "the comparisons refer to group `{level}`, which has no data in this analysis")
            }
            Self::DuplicateSubjectGroupEntry { subject_id, group, count } => {
                write!(
                    f,
                    "duplicate subject-group entries: subject `{subject_id}` has {count} active observations in group `{group}`; aggregate replicates explicitly or use a nested/mixed model"
                )
            }
            Self::NotConverged { algorithm } => {
                write!(f, "iterative algorithm `{algorithm}` failed to converge")
            }
            Self::SummaryPoint(err) => write!(f, "pre-summarized cell error: {err}"),
            Self::Math(err) => write!(f, "numerical error: {err}"),
            Self::Doc(err) => write!(f, "document error: {err}"),
        }
    }
}

impl std::error::Error for StatsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SummaryPoint(err) => Some(err),
            Self::Math(err) => Some(err),
            Self::Doc(err) => Some(err),
            _ => None,
        }
    }
}

impl From<MathError> for StatsError {
    fn from(value: MathError) -> Self {
        Self::Math(value)
    }
}

impl From<DocError> for StatsError {
    fn from(value: DocError) -> Self {
        Self::Doc(value)
    }
}

impl From<SummaryPointError> for StatsError {
    fn from(value: SummaryPointError) -> Self {
        Self::SummaryPoint(value)
    }
}

impl From<SummaryModeViolation> for StatsError {
    fn from(value: SummaryModeViolation) -> Self {
        match value.reason {
            SummaryModeRefusalReason::RequiresRawReplicates => Self::RequiresRawReplicates,
            reason => {
                Self::UnsupportedSubcolumnMode { analysis: value.label, table_kind: value.table_kind, mode: value.mode, reason: reason.message() }
            }
        }
    }
}

/// Error returned by cooperatively cancellable statistical dispatch entry points.
#[derive(Debug, Clone, PartialEq)]
pub enum CancellableStatsError {
    /// Computation stopped cleanly because the caller's cancellation flag was set.
    Cancelled,
    /// Underlying statistical validation or computation failure.
    Stats(StatsError),
}

impl fmt::Display for CancellableStatsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cancelled => f.write_str("statistical analysis cancelled by caller"),
            Self::Stats(err) => fmt::Display::fmt(err, f),
        }
    }
}

impl std::error::Error for CancellableStatsError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Cancelled => None,
            Self::Stats(err) => Some(err),
        }
    }
}

impl From<StatsError> for CancellableStatsError {
    fn from(value: StatsError) -> Self {
        Self::Stats(value)
    }
}

impl From<MathError> for CancellableStatsError {
    fn from(value: MathError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<DocError> for CancellableStatsError {
    fn from(value: DocError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<SummaryPointError> for CancellableStatsError {
    fn from(value: SummaryPointError) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

impl From<SummaryModeViolation> for CancellableStatsError {
    fn from(value: SummaryModeViolation) -> Self {
        Self::Stats(StatsError::from(value))
    }
}

/// Returns `true` if a cooperative cancellation flag is present and has been raised.
#[inline]
#[must_use]
pub fn is_cancelled(flag: Option<&std::sync::atomic::AtomicBool>) -> bool {
    flag.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed))
}
