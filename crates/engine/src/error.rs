//! Structured engine error type and conversions from lower-layer crate errors.

use std::fmt;

use curvebook_chart::ChartError;
use curvebook_doc::{DocError, ErrorCategory, ErrorCode, SummaryPointError};
use curvebook_fit::FitError;
use curvebook_format::FormatError;
use curvebook_math::MathError;
use curvebook_methods_report::MethodsReportError;
use curvebook_monte_carlo::MonteCarloExecError;
use curvebook_pdf::PdfError;
use curvebook_platform::PlatformError;
use curvebook_render::RenderError;
use curvebook_stats::StatsError;
use curvebook_svg::SvgError;
use curvebook_transform::TransformError;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Default bug-report guidance attached to internal failures (`InternalError` / `InternalPanic`).
pub const INTERNAL_BUG_REPORT_REMEDIATION: &str =
    "Please open an issue at https://github.com/HauserGroup/curvebook/issues or email jakob@curvebook.org.";

/// Boxed inner payload for [`EngineError`] so `Result<T, EngineError>` stays pointer-sized
/// (`8` bytes on 64-bit targets) across all engine commands (`R37.8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EngineErrorInner {
    pub code: ErrorCode,
    pub category: ErrorCategory,
    pub(crate) message: String,
    pub retryable: bool,
    pub remediation: Option<String>,
    pub details: Option<Value>,
}

impl EngineErrorInner {
    /// Diagnostic message text.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.message
    }
}

/// Structured error returned by engine commands and file I/O operations.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct EngineError(Box<EngineErrorInner>);

impl std::ops::Deref for EngineError {
    type Target = EngineErrorInner;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl std::ops::DerefMut for EngineError {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}

impl EngineError {
    /// Construct an engine error with [`ErrorCode::BadInput`] and a user-facing diagnostic message.
    #[must_use]
    pub fn new(message: impl Into<String>) -> Self {
        Self::with_code(ErrorCode::BadInput, message)
    }

    /// Construct a structured engine error with an explicit [`ErrorCode`].
    #[must_use]
    pub fn with_code(code: ErrorCode, message: impl Into<String>) -> Self {
        let default_remediation =
            matches!(code, ErrorCode::InternalError | ErrorCode::InternalPanic).then(|| String::from(INTERNAL_BUG_REPORT_REMEDIATION));
        Self(Box::new(EngineErrorInner {
            code,
            category: code.category(),
            message: message.into(),
            retryable: false,
            remediation: default_remediation,
            details: None,
        }))
    }

    /// Attach an actionable remediation suggestion for callers and users.
    #[must_use]
    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.0.remediation = Some(remediation.into());
        self
    }

    /// Attach structured diagnostic details metadata.
    #[must_use]
    pub fn with_details(mut self, details: Value) -> Self {
        self.0.details = Some(details);
        self
    }

    /// Mark whether retrying the operation might succeed without input changes.
    #[must_use]
    pub fn with_retryable(mut self, retryable: bool) -> Self {
        self.0.retryable = retryable;
        self
    }

    /// Diagnostic message text.
    #[must_use]
    pub fn message(&self) -> &str {
        &self.0.message
    }

    /// Consume this error and return the owned diagnostic message without cloning.
    #[must_use]
    pub fn into_message(self) -> String {
        self.0.message
    }

    /// Consume this error and unbox its inner payload without cloning.
    #[must_use]
    pub fn into_inner(self) -> EngineErrorInner {
        *self.0
    }
}

impl fmt::Display for EngineError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for EngineError {}

fn build_mapped_error(code: ErrorCode, message: String, details: Option<Value>, remediation: Option<&'static str>, retryable: bool) -> EngineError {
    let mut err = EngineError::with_code(code, message).with_retryable(retryable);
    if let Some(d) = details {
        err = err.with_details(d);
    }
    if let Some(r) = remediation {
        err = err.with_remediation(r);
    }
    err
}

impl From<DocError> for EngineError {
    fn from(err: DocError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation) = match err {
            DocError::EmptyIdentifier => (ErrorCode::BadInput, None, Some("Provide a non-empty identifier.")),
            DocError::InvalidIdentifier { reason } => (
                ErrorCode::BadInput,
                Some(json!({ "reason": reason })),
                Some("Provide a valid sheet identifier up to 256 UTF-8 bytes without whitespace, control characters, or hook delimiters."),
            ),
            DocError::TooManyRows { count, max } => {
                (ErrorCode::ResourceLimit, Some(json!({ "count": count, "max": max })), Some("Reduce row count below the project maximum."))
            }
            DocError::TooManyDataSets { count, max } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "count": count, "max": max })),
                Some("Reduce dataset column count below the project maximum."),
            ),
            DocError::TooManySubcolumns { count, max } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "count": count, "max": max })),
                Some("Reduce replicate subcolumn count below the project maximum."),
            ),
            DocError::TooManyCells { count, max } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "count": count, "max": max })),
                Some("Reduce rows, data sets, or replicate subcolumns below the cell limit."),
            ),
            DocError::ProjectCellTextTooLarge { total_bytes, max_bytes } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "total_bytes": total_bytes, "max_bytes": max_bytes })),
                Some("Shorten or prune large text cells so total project cell text stays within the memory limit."),
            ),
            DocError::TooManyLayoutItems { count, max } => {
                (ErrorCode::ResourceLimit, Some(json!({ "count": count, "max": max })), Some("Reduce layout item count below the project maximum."))
            }
            DocError::TooManySheets { count, max } => {
                (ErrorCode::ResourceLimit, Some(json!({ "count": count, "max": max })), Some("Delete unused sheets before adding more."))
            }
            DocError::TooManyImageAssets { count, max } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "count": count, "max": max })),
                Some("Remove unused embedded images before adding more assets."),
            ),
            DocError::ImageAssetsTooLarge { total_bytes, max_bytes } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "total_bytes": total_bytes, "max_bytes": max_bytes })),
                Some("Remove unused embedded images or use smaller image files to stay within the project asset byte limit."),
            ),
            DocError::TitleTooLong { byte_len, max } => {
                (ErrorCode::ResourceLimit, Some(json!({ "byte_len": byte_len, "max": max })), Some("Shorten the title to fit within the byte limit."))
            }
            DocError::InvalidSubcolumnCount { count } => (ErrorCode::BadInput, Some(json!({ "count": count })), None),
            DocError::IncompatibleSubcolumnMode { archetype, mode } => (
                ErrorCode::BadInput,
                Some(json!({ "archetype": format!("{archetype:?}"), "mode": format!("{mode:?}") })),
                Some("Choose a subcolumn mode supported by this table archetype."),
            ),
            DocError::SheetFrozen { sheet_id } => (
                ErrorCode::FrozenSheet,
                Some(json!({ "sheet_id": sheet_id.as_str() })),
                Some("Unfreeze the sheet before editing its cells or links."),
            ),
            DocError::CellOutOfBounds { row, col, subcol } => (ErrorCode::BadInput, Some(json!({ "row": row, "col": col, "subcol": subcol })), None),
            DocError::InvalidCellValue { archetype, row, col, reason } => {
                let remediation = matches!(archetype, curvebook_doc::TableKind::Contingency)
                    .then_some("Contingency tests require whole-number raw counts, not percentages or decimals.");
                (ErrorCode::BadInput, Some(json!({ "archetype": format!("{archetype:?}"), "row": row, "col": col, "reason": reason })), remediation)
            }
            DocError::InvalidGraphSpec { field, reason } => (ErrorCode::BadInput, Some(json!({ "field": field, "reason": reason })), None),
            DocError::InvalidLayoutSpec { reason }
            | DocError::InvalidResultSheet { reason }
            | DocError::InvalidImageAsset { reason }
            | DocError::InvalidInfoSheet { reason }
            | DocError::InvalidFloatingNote { reason }
            | DocError::InvalidAnalysisSpec { reason } => (ErrorCode::BadInput, Some(json!({ "reason": reason })), None),
            DocError::SheetNotFound { sheet_id } => {
                (ErrorCode::NotFound, Some(json!({ "sheet_id": sheet_id.as_str() })), Some("Inspect project sheets to locate a valid sheet ID."))
            }
            DocError::SheetIndexOutOfBounds { folder, index, len } => {
                (ErrorCode::BadInput, Some(json!({ "folder": format!("{folder:?}"), "index": index, "len": len })), None)
            }
            DocError::DuplicateSheetId { sheet_id } => {
                (ErrorCode::AlreadyExists, Some(json!({ "sheet_id": sheet_id.as_str() })), Some("Choose a unique sheet identifier."))
            }
            DocError::InvalidConfidenceLevel { percent } => {
                (ErrorCode::BadInput, Some(json!({ "percent": percent })), Some("Specify a confidence level strictly between 0 and 100."))
            }
            DocError::InvalidAxisSegments { count } => (ErrorCode::BadInput, Some(json!({ "count": count })), Some("Provide 1 to 3 axis segments.")),
            DocError::InvalidAxisSegmentOrder { first_index, second_index } => (
                ErrorCode::BadInput,
                Some(json!({ "first_segment": first_index, "second_segment": second_index })),
                Some("Ensure broken axis segment ranges are strictly increasing and non-overlapping."),
            ),
            DocError::IncompatibleRetargetTable { analysis_title, target_kind } => (
                ErrorCode::BadInput,
                Some(json!({ "analysis_title": analysis_title, "target_kind": format!("{target_kind:?}") })),
                Some("Select a target table whose archetype matches this analysis."),
            ),
        };
        build_mapped_error(code, msg, details, remediation, false)
    }
}

impl From<SummaryPointError> for EngineError {
    fn from(err: SummaryPointError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation) = match err {
            SummaryPointError::NotParametricSummaryMode { mode } => (ErrorCode::BadInput, Some(json!({ "mode": format!("{mode:?}") })), None),
            SummaryPointError::MissingSpread => (ErrorCode::InsufficientData, None, Some("Provide SD or SEM spread values for every summary point.")),
            SummaryPointError::MissingSampleSize => (ErrorCode::InsufficientData, None, Some("Provide sample size N >= 1 for every summary point.")),
            SummaryPointError::SampleSizeBelowOne { n } => (ErrorCode::InsufficientData, Some(json!({ "n": n })), Some("Use sample size N >= 1.")),
            SummaryPointError::NegativeSpread { spread } => {
                (ErrorCode::BadInput, Some(json!({ "spread": spread })), Some("Use non-negative spread values."))
            }
            SummaryPointError::SpreadOverflow { spread } => (
                ErrorCode::BadInput,
                Some(json!({ "spread": spread })),
                Some("Use finite spread values whose squared variance stays within f64 range."),
            ),
        };
        build_mapped_error(code, msg, details, remediation, false)
    }
}

impl From<MathError> for EngineError {
    fn from(err: MathError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation, retryable) = match err {
            MathError::EmptyInput => (ErrorCode::InsufficientData, None, Some("Provide at least one finite value."), false),
            MathError::DimensionMismatch { expected, actual } => {
                (ErrorCode::BadInput, Some(json!({ "expected": expected, "actual": actual })), None, false)
            }
            MathError::InvalidParameter { name, value } => (ErrorCode::BadInput, Some(json!({ "name": name, "value": value })), None, false),
            MathError::DomainError { name, value } => (ErrorCode::BadInput, Some(json!({ "name": name, "value": value })), None, false),
            MathError::SingularMatrix { rank, expected_rank } => (
                ErrorCode::SolverFailed,
                Some(json!({ "rank": rank, "expected_rank": expected_rank })),
                Some("Check for collinear predictors, duplicate rows, or constant columns."),
                false,
            ),
            MathError::NotPositiveDefinite { index, pivot } => {
                (ErrorCode::SolverFailed, Some(json!({ "index": index, "pivot": pivot })), Some("Inspect the matrix for linear dependence."), false)
            }
            MathError::NotConverged { algorithm, iterations } => (
                ErrorCode::SolverFailed,
                Some(json!({ "algorithm": algorithm, "iterations": iterations })),
                Some("Adjust initial guesses, scaling, or maximum iteration count."),
                true,
            ),
        };
        build_mapped_error(code, msg, details, remediation, retryable)
    }
}

impl From<FormatError> for EngineError {
    fn from(err: FormatError) -> Self {
        let msg = err.to_string();
        if let FormatError::UnsupportedSchemaVersion { version, max_supported } = err {
            return Self::with_code(ErrorCode::UnsupportedVersion, msg)
                .with_details(json!({ "version": version, "max_supported": max_supported }))
                .with_remediation(format!(
                    "This file uses schema v{version} (this version of CurveBook supports up to v{max_supported}). Visit https://curvebook.org to find the newest version for your platform."
                ));
        }
        let (code, details, remediation, retryable) = match err {
            FormatError::Doc(doc_err) => return Self::from(doc_err),
            FormatError::Io(detail) => {
                (ErrorCode::IoError, Some(json!({ "io_error": detail })), Some("Verify file path permissions and disk availability."), true)
            }
            FormatError::Json(detail) => (
                ErrorCode::CorruptData,
                Some(json!({ "json_error": detail })),
                Some("Verify the file is valid JSON and not truncated, or restore from a backup."),
                false,
            ),
            FormatError::InvalidZip { reason } => (
                ErrorCode::CorruptData,
                Some(json!({ "reason": reason })),
                Some("Verify the file is an intact `.curvebook`/`.cbtemplate` ZIP archive, or restore from a backup."),
                false,
            ),
            FormatError::UnsupportedZip64 { reason } => (
                ErrorCode::UnsupportedFormat,
                Some(json!({ "reason": reason })),
                Some("Upgrade CurveBook or re-save the archive in standard ZIP format."),
                false,
            ),
            FormatError::CorruptCrc { entry, expected, actual } => (
                ErrorCode::CorruptData,
                Some(json!({ "entry": entry, "expected": expected, "actual": actual })),
                Some("Restore from backup or checkpoint; archive CRC verification failed."),
                false,
            ),
            FormatError::UnsupportedCompression { entry, method } => (
                ErrorCode::UnsupportedFormat,
                Some(json!({ "entry": entry, "method": method })),
                Some("Re-save the archive using standard Store or Deflate compression, or upgrade CurveBook."),
                false,
            ),
            FormatError::ZipBomb { reason } => {
                (ErrorCode::ResourceLimit, Some(json!({ "reason": reason })), Some("Archive exceeds decompression safety limits."), false)
            }
            FormatError::FileTooLarge { path, actual_bytes, limit_bytes } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "path": path, "actual_bytes": actual_bytes, "limit_bytes": limit_bytes })),
                Some("Reduce the input file size below the format limit."),
                false,
            ),
            FormatError::UnsafePath { path } => {
                (ErrorCode::PathEscape, Some(json!({ "path": path })), Some("Ensure all archive or file paths stay inside the allowed root."), false)
            }
            FormatError::DuplicateEntry { path } => (ErrorCode::AlreadyExists, Some(json!({ "path": path })), None, false),
            FormatError::MissingArchiveEntry { path } => (
                ErrorCode::CorruptData,
                Some(json!({ "path": path })),
                Some("The archive is incomplete or corrupt; restore from a backup or checkpoint."),
                false,
            ),
            FormatError::UnsupportedSchemaVersion { .. } => (ErrorCode::UnsupportedVersion, None, None, false),
            FormatError::InvalidArchiveKind { expected, found } => {
                (ErrorCode::UnsupportedFormat, Some(json!({ "expected": expected, "found": found })), None, false)
            }
            FormatError::DependencyCycle { cycle } => {
                (ErrorCode::CycleDetected, Some(json!({ "cycle": cycle })), Some("Break circular table link or formula references."), false)
            }
            FormatError::NonFiniteFloat { location } => (ErrorCode::CorruptData, Some(json!({ "location": location })), None, false),
            FormatError::CsvParse { line, reason } => (
                ErrorCode::CorruptData,
                Some(json!({ "line": line, "reason": reason })),
                Some("Verify delimiter, quoting, and decimal separator settings."),
                false,
            ),
            FormatError::XmlParse { offset, reason } => (
                ErrorCode::CorruptData,
                Some(json!({ "offset": offset, "reason": reason })),
                Some("Verify the XML file is well-formed and not truncated."),
                false,
            ),
            FormatError::XmlLimitExceeded { offset, reason } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "offset": offset, "reason": reason })),
                Some("Reduce the XML file size, cell count, or element complexity below the import limit."),
                false,
            ),
            FormatError::XmlDepthExceeded { depth, max } => (ErrorCode::ResourceLimit, Some(json!({ "depth": depth, "max": max })), None, false),
            FormatError::UnsupportedFormat { reason } => (ErrorCode::UnsupportedFormat, Some(json!({ "reason": reason })), None, false),
            FormatError::InvalidPipeline { reason } => (ErrorCode::BadInput, Some(json!({ "reason": reason })), None, false),
            FormatError::ExportRefused { reason } => (ErrorCode::BadInput, Some(json!({ "reason": reason })), None, false),
            FormatError::InvalidJournal { reason } => (ErrorCode::BadInput, Some(json!({ "reason": reason })), None, false),
            FormatError::LeaseContention { reason } => (
                ErrorCode::Conflict,
                Some(json!({ "reason": reason })),
                Some("Close the other CurveBook instance or use an isolated recovery journal directory."),
                true,
            ),
            FormatError::JournalLimitExceeded { reason } => {
                (ErrorCode::ResourceLimit, Some(json!({ "reason": reason })), Some("Checkpoint the crash-recovery journal to reclaim space."), true)
            }
            FormatError::WorksheetRangeExceeded { sheet_name, cell, .. } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "sheet_name": sheet_name, "cell": cell })),
                Some("Specify `cell_range` (for example `A1:D10`) to import a smaller region, or remove stray distant cells."),
                false,
            ),
            FormatError::ReadOnlyTarget { path } => (
                ErrorCode::Conflict,
                Some(json!({ "conflict_kind": "read_only_target", "path": path })),
                Some("Use Save As to write to a new file, or clear the read-only attribute on the target file."),
                false,
            ),
            FormatError::ModifiedExternally { path } => (
                ErrorCode::Conflict,
                Some(json!({ "conflict_kind": "external_modification", "path": path })),
                Some("Use Save As to save a separate copy, or retry with overwrite confirmation to replace the external changes."),
                false,
            ),
        };
        build_mapped_error(code, msg, details, remediation, retryable)
    }
}

impl From<TransformError> for EngineError {
    fn from(err: TransformError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation) = match err {
            TransformError::Doc(e) => return Self::from(e),
            TransformError::Math(e) => return Self::from(e),
            TransformError::SummaryPoint(e) => return Self::from(e),
            TransformError::CircularDependency { cycle } => {
                (ErrorCode::CycleDetected, Some(json!({ "cycle": cycle })), Some("Remove circular formula dependencies."))
            }
            TransformError::ParseError { position, message } => (
                ErrorCode::BadInput,
                Some(json!({ "position": position, "reason": message })),
                Some("Check formula syntax near the reported character offset."),
            ),
            TransformError::EvalError { message } => (ErrorCode::SolverFailed, Some(json!({ "reason": message })), None),
            TransformError::UnknownVariable { name } => {
                (ErrorCode::BadInput, Some(json!({ "variable": name })), Some("Verify column or calculated-variable spelling."))
            }
            TransformError::UnknownFunction { name } => (ErrorCode::BadInput, Some(json!({ "function": name })), None),
            TransformError::ArityMismatch { function, expected, actual } => {
                (ErrorCode::BadInput, Some(json!({ "function": function, "expected": expected, "actual": actual })), None)
            }
            TransformError::InvalidSpec { message } => (ErrorCode::BadInput, Some(json!({ "reason": message })), None),
            TransformError::IncompatibleTable { operation, kind } => {
                (ErrorCode::BadInput, Some(json!({ "operation": operation, "kind": format!("{kind:?}") })), None)
            }
            TransformError::UnsupportedSubcolumnMode { operation, table_kind, mode, reason } => (
                ErrorCode::BadInput,
                Some(
                    json!({ "operation": operation, "table_kind": format!("{table_kind:?}"), "subcolumn_mode": format!("{mode:?}"), "reason": reason }),
                ),
                Some("Use a compatible subcolumn layout or raw observations for this transform."),
            ),
            TransformError::MissingHook { description } => {
                (ErrorCode::NotFound, Some(json!({ "hook": description })), Some("Create or bind the referenced sheet, column, or constant hook."))
            }
            TransformError::UnknownEquation { equation_id } => (ErrorCode::NotFound, Some(json!({ "equation_id": equation_id })), None),
            TransformError::InvalidInput { message } => (ErrorCode::BadInput, Some(json!({ "reason": message })), None),
            TransformError::FormulaWorkLimitExceeded { ops, limit } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "ops": ops, "limit": limit })),
                Some("Simplify the calculated-column formula or reduce the number of rows."),
            ),
            TransformError::Cancelled => return EngineError::with_code(ErrorCode::Cancelled, msg).with_retryable(true),
        };
        build_mapped_error(code, msg, details, remediation, false)
    }
}

impl From<StatsError> for EngineError {
    fn from(err: StatsError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation, retryable) = match err {
            StatsError::Doc(e) => return Self::from(e),
            StatsError::Math(e) => return Self::from(e),
            StatsError::SummaryPoint(e) => return Self::from(e),
            StatsError::EmptyInput => (ErrorCode::InsufficientData, None, Some("Provide finite observations in the selected columns."), false),
            StatsError::InsufficientSampleSize { context, required, actual } => (
                ErrorCode::InsufficientData,
                Some(json!({ "context": context, "required": required, "actual": actual })),
                Some("Add more observations to meet the test sample-size requirement."),
                false,
            ),
            StatsError::ReferenceLevelWithoutData { level } => (
                ErrorCode::InsufficientData,
                Some(json!({ "level": level })),
                Some("Restore data for that group, or choose another control group or other pairs."),
                false,
            ),
            StatsError::DuplicateSubjectGroupEntry { subject_id, group, count } => (
                ErrorCode::BadInput,
                Some(json!({ "subject_id": subject_id, "group": group, "count": count })),
                Some("Aggregate duplicate replicates explicitly or use a nested/mixed model."),
                false,
            ),
            StatsError::InvalidParameter { name, value } => (ErrorCode::BadInput, Some(json!({ "name": name, "value": value })), None, false),
            StatsError::DimensionMismatch { expected, actual } => {
                (ErrorCode::BadInput, Some(json!({ "expected": expected, "actual": actual })), None, false)
            }
            StatsError::RequiresRawReplicates => {
                (ErrorCode::BadInput, None, Some("Provide raw replicate values rather than pre-averaged summary statistics."), false)
            }
            StatsError::UnsupportedSubcolumnMode { analysis, table_kind, mode, reason } => (
                ErrorCode::BadInput,
                Some(
                    json!({ "analysis": analysis, "table_kind": format!("{table_kind:?}"), "subcolumn_mode": format!("{mode:?}"), "reason": reason }),
                ),
                Some("Provide Mean/SD/N, Mean/SEM/N, Mean/%CV/N, or raw replicate observations for this analysis."),
                false,
            ),
            StatsError::IncompatibleTable { analysis, actual } => (
                ErrorCode::BadInput,
                Some(json!({ "analysis": analysis, "actual": format!("{actual:?}") })),
                Some("Select a table archetype compatible with this statistical analysis."),
                false,
            ),
            StatsError::IncompatibleAnalysisSpec { expected } => (ErrorCode::BadInput, Some(json!({ "expected": expected })), None, false),
            StatsError::ZeroVariance { context } => {
                (ErrorCode::InsufficientData, Some(json!({ "context": context })), Some("Provide data with non-zero variance."), false)
            }
            StatsError::ZeroVarianceGroups { context, groups } => (
                ErrorCode::InsufficientData,
                Some(json!({ "context": context, "groups": groups })),
                Some(
                    "Inspect the listed group(s) whose active observations are identical; Welch's test requires positive variance within each group.",
                ),
                false,
            ),
            StatsError::MissingColumn { index } => (ErrorCode::BadInput, Some(json!({ "column": index })), None, false),
            StatsError::NotConverged { algorithm } => {
                (ErrorCode::SolverFailed, Some(json!({ "algorithm": algorithm })), Some("Adjust model complexity or convergence settings."), true)
            }
        };
        build_mapped_error(code, msg, details, remediation, retryable)
    }
}

impl From<FitError> for EngineError {
    fn from(err: FitError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation, retryable) = match err {
            FitError::Doc(e) => return Self::from(e),
            FitError::Math(e) => return Self::from(e),
            FitError::EmptyInput => (ErrorCode::InsufficientData, None, Some("Provide finite (X, Y) points to fit."), false),
            FitError::InsufficientData { required, actual } => (
                ErrorCode::InsufficientData,
                Some(json!({ "required": required, "actual": actual })),
                Some("Provide at least as many distinct points as fitted parameters."),
                false,
            ),
            FitError::InsufficientNumericColumns { required, actual } => (
                ErrorCode::InsufficientData,
                Some(json!({ "required": required, "actual": actual })),
                Some("Add at least two numeric variables (one for X and one for Y) before running regression."),
                false,
            ),
            FitError::UnknownEquation { id } => (
                ErrorCode::NotFound,
                Some(json!({ "equation_id": id })),
                Some("Use a built-in equation ID or specify a custom model DSL formula."),
                false,
            ),
            FitError::InvalidParameter { name, reason } => (ErrorCode::BadInput, Some(json!({ "name": name, "reason": reason })), None, false),
            FitError::InvalidConstant { name, reason } => (
                ErrorCode::BadInput,
                Some(json!({ "constant": name, "reason": reason })),
                Some("Provide a strictly positive finite assay constant value."),
                false,
            ),
            FitError::IncompatibleTable { kind } => (
                ErrorCode::BadInput,
                Some(json!({ "kind": format!("{kind:?}") })),
                Some("Linear and nonlinear regression require an XY data table."),
                false,
            ),
            FitError::ImpossibleWeights { reason } => {
                (ErrorCode::BadInput, Some(json!({ "reason": reason })), Some("Switch weighting mode or remove non-positive Y values."), false)
            }
            FitError::RequiresRawReplicates { analysis } => {
                (ErrorCode::BadInput, Some(json!({ "analysis": analysis })), Some("Provide raw Y replicates instead of summary-only entries."), false)
            }
            FitError::UnsupportedSubcolumnMode { analysis, table_kind, mode, reason } => (
                ErrorCode::BadInput,
                Some(
                    json!({ "analysis": analysis, "table_kind": format!("{table_kind:?}"), "subcolumn_mode": format!("{mode:?}"), "reason": reason }),
                ),
                Some("Provide Mean/SD/N, Mean/SEM/N, Mean/%CV/N, or raw replicate observations for this regression."),
                false,
            ),
            FitError::BadInitialValues { reason } => (
                ErrorCode::BadInput,
                Some(json!({ "reason": reason })),
                Some("Provide finite starting parameter guesses within the model domain."),
                false,
            ),
            FitError::DslCompileError { message, line, column } => (
                ErrorCode::BadInput,
                Some(json!({ "reason": message, "line": line, "column": column })),
                Some("Fix DSL syntax or undefined identifiers at the reported line and column."),
                false,
            ),
            FitError::DslEvalError { message } => (
                ErrorCode::SolverFailed,
                Some(json!({ "reason": message })),
                Some("Check parameter bounds to avoid domain errors during evaluation."),
                false,
            ),
            FitError::ExplicitVmBudgetExceeded { limit } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "limit": limit })),
                Some("Simplify the custom equation or reduce the number of observations or iterations."),
                false,
            ),
            FitError::Cancelled => return EngineError::with_code(ErrorCode::Cancelled, msg).with_retryable(true),
            FitError::OdeIntegrationFailed { reason } => {
                (ErrorCode::SolverFailed, Some(json!({ "reason": reason })), Some("Inspect ODE initial values, stiffness, or X domain bounds."), true)
            }
            FitError::ImplicitSolveFailed { reason } => {
                (ErrorCode::SolverFailed, Some(json!({ "reason": reason })), Some("Inspect implicit root bracketing or parameter guesses."), true)
            }
            FitError::HookResolutionError { message } => (
                ErrorCode::NotFound,
                Some(json!({ "reason": message })),
                Some("Verify referenced info constants or upstream hook sources exist."),
                false,
            ),
        };
        build_mapped_error(code, msg, details, remediation, retryable)
    }
}

impl From<ChartError> for EngineError {
    fn from(err: ChartError) -> Self {
        let msg = err.to_string();
        let (code, details) = match err {
            ChartError::SheetNotFound { sheet_id } => (ErrorCode::NotFound, Some(json!({ "sheet_id": sheet_id }))),
            ChartError::InvalidSpec { message } => (ErrorCode::BadInput, Some(json!({ "reason": message }))),
            ChartError::ResourceLimit { message } => (ErrorCode::ResourceLimit, Some(json!({ "reason": message }))),
            ChartError::CompileFailed { message } => (ErrorCode::InternalError, Some(json!({ "reason": message }))),
        };
        build_mapped_error(code, msg, details, None, false)
    }
}

impl From<MethodsReportError> for EngineError {
    fn from(err: MethodsReportError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation) = match err {
            MethodsReportError::EmptyResultId => (ErrorCode::BadInput, None, Some("Provide a non-empty result sheet identifier.")),
            MethodsReportError::ResultSheetNotFound(sheet_id) => (
                ErrorCode::NotFound,
                Some(json!({ "sheet_id": sheet_id.as_str() })),
                Some("Inspect project sheets to locate a valid result sheet ID."),
            ),
        };
        build_mapped_error(code, msg, details, remediation, false)
    }
}

impl From<SvgError> for EngineError {
    fn from(err: SvgError) -> Self {
        let msg = err.to_string();
        let (code, details) = match err {
            SvgError::InvalidScene { message } => (ErrorCode::BadInput, Some(json!({ "reason": message }))),
            SvgError::ResourceLimit { message } => (ErrorCode::ResourceLimit, Some(json!({ "reason": message }))),
            SvgError::EncodingFailed { message } | SvgError::ValidationFailed { message } => {
                (ErrorCode::InternalError, Some(json!({ "reason": message })))
            }
        };
        build_mapped_error(code, msg, details, None, false)
    }
}

impl From<PdfError> for EngineError {
    fn from(err: PdfError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation) = match err {
            PdfError::EmptyDocument => (ErrorCode::BadInput, None, Some("Add at least one page before exporting PDF.")),
            PdfError::InvalidScene { message } => (ErrorCode::BadInput, Some(json!({ "reason": message })), None),
            PdfError::ResourceLimit { message } => {
                (ErrorCode::ResourceLimit, Some(json!({ "reason": message })), Some("Reduce the number of PDF pages or chart complexity."))
            }
            PdfError::CompressionFailed { message } => (ErrorCode::InternalError, Some(json!({ "reason": message })), None),
        };
        build_mapped_error(code, msg, details, remediation, false)
    }
}

impl From<RenderError> for EngineError {
    fn from(err: RenderError) -> Self {
        let msg = err.to_string();
        let (code, details) = match err {
            RenderError::InvalidTarget { message } => (ErrorCode::BadInput, Some(json!({ "reason": message }))),
            RenderError::BufferSizeMismatch { expected, actual } => (ErrorCode::BadInput, Some(json!({ "expected": expected, "actual": actual }))),
            RenderError::EncodingFailed { message } => (ErrorCode::InternalError, Some(json!({ "reason": message }))),
        };
        build_mapped_error(code, msg, details, None, false)
    }
}

impl From<PlatformError> for EngineError {
    fn from(err: PlatformError) -> Self {
        let msg = err.to_string();
        let (code, details, remediation, retryable) = match err {
            PlatformError::ProgramNotFound { program } => (
                ErrorCode::NotFound,
                Some(json!({ "program": program })),
                Some("Install the required external tool or ensure it is available on PATH."),
                false,
            ),
            PlatformError::TimedOut { program, kind, limit_ms } => (
                ErrorCode::IoError,
                Some(json!({ "program": program, "timeout_kind": kind.to_string(), "limit_ms": limit_ms })),
                Some("Retry with a smaller input or a longer timeout."),
                true,
            ),
            PlatformError::OutputLimitExceeded { program, stream, limit_bytes } => {
                (ErrorCode::ResourceLimit, Some(json!({ "program": program, "stream": stream, "limit_bytes": limit_bytes })), None, false)
            }
            PlatformError::FileTooLarge { path, actual_bytes, limit_bytes } => (
                ErrorCode::ResourceLimit,
                Some(json!({ "path": path, "actual_bytes": actual_bytes, "limit_bytes": limit_bytes })),
                Some("Reduce the input file size below the format limit."),
                false,
            ),
            PlatformError::InvalidPath { reason } => (ErrorCode::BadInput, Some(json!({ "reason": reason })), None, false),
            PlatformError::PathEscape { path, workdir } => (
                ErrorCode::PathEscape,
                Some(json!({ "path": path, "workdir": workdir })),
                Some("Keep file paths confined inside the allowed working directory."),
                false,
            ),
            PlatformError::ReadOnlyTarget { path } => (
                ErrorCode::Conflict,
                Some(json!({ "conflict_kind": "read_only_target", "path": path })),
                Some("Use Save As to write to a new file, or clear the read-only attribute on the target file."),
                false,
            ),
            PlatformError::ModifiedExternally { path } => (
                ErrorCode::Conflict,
                Some(json!({ "conflict_kind": "external_modification", "path": path })),
                Some("Use Save As to save a separate copy, or retry with overwrite confirmation to replace the external changes."),
                false,
            ),
            PlatformError::Io { context, message } => (ErrorCode::IoError, Some(json!({ "context": context, "reason": message })), None, true),
        };
        build_mapped_error(code, msg, details, remediation, retryable)
    }
}

impl From<MonteCarloExecError> for EngineError {
    fn from(err: MonteCarloExecError) -> Self {
        match err {
            MonteCarloExecError::Cancelled(msg) => Self::with_code(ErrorCode::Cancelled, msg),
            MonteCarloExecError::Domain(msg) => Self::with_code(ErrorCode::SolverFailed, msg),
        }
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::SheetId;
    use curvebook_platform::TimeoutKind;

    use super::*;

    #[test]
    fn engine_error_builders_display_and_serde_roundtrip() {
        let basic = EngineError::new("bad input text");
        assert_eq!(basic.code, ErrorCode::BadInput);
        assert_eq!(basic.category, ErrorCategory::Input);
        assert_eq!(basic.message(), "bad input text");
        assert_eq!(basic.to_string(), "bad input text");
        assert!(!basic.retryable);
        assert!(basic.remediation.is_none());
        assert!(basic.details.is_none());

        let rich = EngineError::with_code(ErrorCode::SolverFailed, "did not converge")
            .with_remediation("Adjust initial guesses.")
            .with_details(json!({ "iterations": 500 }))
            .with_retryable(true);
        assert_eq!(rich.category, ErrorCategory::Compute);
        assert!(rich.retryable);
        assert_eq!(rich.remediation.as_deref(), Some("Adjust initial guesses."));

        let encoded = serde_json::to_string(&rich).expect("serialize EngineError");
        let decoded: EngineError = serde_json::from_str(&encoded).expect("deserialize EngineError");
        assert_eq!(decoded, rich);
    }

    #[test]
    fn from_doc_math_format_transform_errors_map_structured_codes() {
        let sheet = SheetId::new("data_1");

        let e_frozen = EngineError::from(DocError::SheetFrozen { sheet_id: sheet.clone() });
        assert_eq!(e_frozen.code, ErrorCode::FrozenSheet);
        assert_eq!(e_frozen.category, ErrorCategory::State);
        assert_eq!(e_frozen.details.as_ref().and_then(|d| d.get("sheet_id")), Some(&json!("data_1")));
        assert!(e_frozen.remediation.is_some());

        assert_eq!(EngineError::from(DocError::SheetNotFound { sheet_id: sheet.clone() }).code, ErrorCode::NotFound);
        assert_eq!(EngineError::from(DocError::DuplicateSheetId { sheet_id: sheet.clone() }).code, ErrorCode::AlreadyExists);
        assert_eq!(EngineError::from(DocError::TooManyRows { count: 999, max: 100 }).code, ErrorCode::ResourceLimit);
        assert_eq!(EngineError::from(SummaryPointError::MissingSpread).code, ErrorCode::InsufficientData);

        let e_math = EngineError::from(MathError::NotConverged { algorithm: "lm", iterations: 200 });
        assert_eq!(e_math.code, ErrorCode::SolverFailed);
        assert!(e_math.retryable);

        assert_eq!(EngineError::from(FormatError::UnsupportedSchemaVersion { version: 9, max_supported: 3 }).code, ErrorCode::UnsupportedVersion);
        assert_eq!(
            EngineError::from(FormatError::DependencyCycle { cycle: vec![SheetId::new("a"), SheetId::new("b")] }).code,
            ErrorCode::CycleDetected
        );
        assert_eq!(EngineError::from(FormatError::UnsafePath { path: String::from("../secret") }).code, ErrorCode::PathEscape);
        assert_eq!(EngineError::from(FormatError::Doc(DocError::SheetFrozen { sheet_id: sheet })).code, ErrorCode::FrozenSheet);

        let e_tx_parse = EngineError::from(TransformError::ParseError { position: 4, message: String::from("unexpected token") });
        assert_eq!(e_tx_parse.code, ErrorCode::BadInput);
        assert_eq!(e_tx_parse.details.as_ref().and_then(|d| d.get("position")), Some(&json!(4)));
    }

    #[test]
    fn from_stats_fit_render_platform_errors_map_structured_codes() {
        let e_stats = EngineError::from(StatsError::InsufficientSampleSize { context: "t_test", required: 3, actual: 1 });
        assert_eq!(e_stats.code, ErrorCode::InsufficientData);
        assert_eq!(e_stats.details.as_ref().and_then(|d| d.get("required")), Some(&json!(3)));

        let e_fit_dsl = EngineError::from(FitError::DslCompileError { message: String::from("unknown symbol"), line: 2, column: 7 });
        assert_eq!(e_fit_dsl.code, ErrorCode::BadInput);
        assert_eq!(e_fit_dsl.details.as_ref().and_then(|d| d.get("line")), Some(&json!(2)));
        assert_eq!(e_fit_dsl.details.as_ref().and_then(|d| d.get("column")), Some(&json!(7)));

        let e_fit_ode = EngineError::from(FitError::OdeIntegrationFailed { reason: String::from("step underflow") });
        assert_eq!(e_fit_ode.code, ErrorCode::SolverFailed);
        assert!(e_fit_ode.retryable);

        assert_eq!(EngineError::from(ChartError::SheetNotFound { sheet_id: String::from("g1") }).code, ErrorCode::NotFound);
        assert_eq!(EngineError::from(MethodsReportError::EmptyResultId).code, ErrorCode::BadInput);
        assert_eq!(EngineError::from(MethodsReportError::ResultSheetNotFound(SheetId::new("r1"))).code, ErrorCode::NotFound);
        assert_eq!(EngineError::from(SvgError::ValidationFailed { message: String::from("bad") }).code, ErrorCode::InternalError);
        assert_eq!(EngineError::from(PdfError::EmptyDocument).code, ErrorCode::BadInput);
        assert_eq!(EngineError::from(RenderError::BufferSizeMismatch { expected: 16, actual: 8 }).code, ErrorCode::BadInput);
        assert_eq!(
            EngineError::from(PlatformError::PathEscape { path: String::from("../out"), workdir: String::from("/safe") }).code,
            ErrorCode::PathEscape
        );
        let e_timeout = EngineError::from(PlatformError::TimedOut { program: String::from("helper"), kind: TimeoutKind::Wall, limit_ms: 500 });
        assert_eq!(e_timeout.code, ErrorCode::IoError);
        assert!(e_timeout.retryable);
    }

    #[test]
    fn format_error_mappings_carry_actionable_remediations() {
        use curvebook_format::FormatError;

        let cases = [
            FormatError::Json(String::from("manifest.json: EOF")),
            FormatError::InvalidZip { reason: String::from("truncated central directory") },
            FormatError::UnsupportedCompression { entry: String::from("document.json"), method: 93 },
            FormatError::MissingArchiveEntry { path: String::from("manifest.json") },
            FormatError::XmlParse { offset: 12, reason: String::from("unclosed tag") },
            FormatError::XmlLimitExceeded { offset: 1024, reason: String::from("DOM heap budget exceeded") },
        ];
        for err in cases {
            let mapped = EngineError::from(err);
            assert!(mapped.remediation.as_deref().is_some_and(|r| !r.is_empty()), "expected remediation for {mapped:?}");
        }
        assert_eq!(
            EngineError::from(FormatError::XmlLimitExceeded { offset: 0, reason: String::from("DOM heap budget exceeded") }).code,
            ErrorCode::ResourceLimit
        );
    }

    #[test]
    fn engine_error_is_pointer_sized_and_serializes_transparently() {
        assert_eq!(std::mem::size_of::<EngineError>(), std::mem::size_of::<usize>());
        let err = EngineError::with_code(ErrorCode::BadInput, "bad param").with_remediation("fix param").with_retryable(true);
        let json_val = serde_json::to_value(&err).expect("serialize EngineError");
        assert_eq!(json_val.get("code"), Some(&json!("bad_input")));
        assert_eq!(json_val.get("message"), Some(&json!("bad param")));
        assert_eq!(json_val.get("remediation"), Some(&json!("fix param")));
        assert_eq!(json_val.get("retryable"), Some(&json!(true)));
        let roundtrip: EngineError = serde_json::from_value(json_val).expect("deserialize EngineError");
        assert_eq!(roundtrip, err);
    }
}
