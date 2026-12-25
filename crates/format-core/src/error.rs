//! Structured errors and non-fatal import diagnostics for `curvebook-format-core`.

use std::fmt;

use curvebook_doc::{DocError, ProjectDocument, ResultScalarEntry, ResultTab, SheetId, Warned};

/// Structured error type returned by all archive, CSV/TSV, XML, and interchange operations.
#[derive(Debug, Clone, PartialEq)]
pub enum FormatError {
    Io(String),
    Json(String),
    Doc(DocError),
    InvalidZip { reason: String },
    UnsupportedZip64 { reason: String },
    CorruptCrc { entry: String, expected: u32, actual: u32 },
    UnsupportedCompression { entry: String, method: u16 },
    ZipBomb { reason: String },
    FileTooLarge { path: String, actual_bytes: Option<u64>, limit_bytes: usize },
    UnsafePath { path: String },
    DuplicateEntry { path: String },
    MissingArchiveEntry { path: String },
    UnsupportedSchemaVersion { version: u32, max_supported: u32 },
    InvalidArchiveKind { expected: &'static str, found: &'static str },
    DependencyCycle { cycle: Vec<SheetId> },
    NonFiniteFloat { location: String },
    CsvParse { line: usize, reason: String },
    XmlParse { offset: usize, reason: String },
    XmlLimitExceeded { offset: usize, reason: String },
    XmlDepthExceeded { depth: usize, max: usize },
    UnsupportedFormat { reason: String },
    InvalidPipeline { reason: String },
    ExportRefused { reason: String },
    InvalidJournal { reason: String },
    LeaseContention { reason: String },
    JournalLimitExceeded { reason: String },
    WorksheetRangeExceeded { sheet_name: String, cell: String, detail: String },
    ReadOnlyTarget { path: String },
    ModifiedExternally { path: String },
}

impl fmt::Display for FormatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(msg) => write!(f, "I/O error: {msg}"),
            Self::Json(msg) => write!(f, "JSON serialization error: {msg}"),
            Self::Doc(err) => write!(f, "document validation error: {err}"),
            Self::InvalidZip { reason } => write!(f, "invalid ZIP archive: {reason}"),
            Self::UnsupportedZip64 { reason } => write!(f, "unsupported ZIP64 archive: {reason}"),
            Self::CorruptCrc { entry, expected, actual } => {
                write!(f, "CRC-32 mismatch for archive entry `{entry}`: expected {expected:#010x}, got {actual:#010x}")
            }
            Self::UnsupportedCompression { entry, method } => {
                write!(f, "unsupported ZIP compression method {method} for entry `{entry}`")
            }
            Self::ZipBomb { reason } => write!(f, "archive security limit exceeded: {reason}"),
            Self::FileTooLarge { path, actual_bytes, limit_bytes } => match actual_bytes {
                Some(actual) => write!(f, "file `{path}` size {actual} bytes exceeds limit of {limit_bytes} bytes"),
                None => write!(f, "file `{path}` exceeds limit of {limit_bytes} bytes"),
            },
            Self::UnsafePath { path } => write!(f, "unsafe archive entry path `{path}`"),
            Self::DuplicateEntry { path } => write!(f, "duplicate archive entry `{path}`"),
            Self::MissingArchiveEntry { path } => write!(f, "missing required archive entry `{path}`"),
            Self::UnsupportedSchemaVersion { version, max_supported } => {
                write!(f, "unsupported schema version {version} (max supported: {max_supported})")
            }
            Self::InvalidArchiveKind { expected, found } => {
                write!(f, "unexpected archive kind: expected {expected}, found {found}")
            }
            Self::DependencyCycle { cycle } => {
                let path: Vec<&str> = cycle.iter().map(SheetId::as_str).collect();
                write!(f, "circular sheet dependency detected: {}", path.join(" -> "))
            }
            Self::NonFiniteFloat { location } => write!(f, "non-finite floating-point value at {location}"),
            Self::CsvParse { line, reason } => write!(f, "CSV parse error at line {line}: {reason}"),
            Self::XmlParse { offset, reason } => write!(f, "XML parse error at byte offset {offset}: {reason}"),
            Self::XmlLimitExceeded { offset, reason } => write!(f, "XML resource limit exceeded at byte offset {offset}: {reason}"),
            Self::XmlDepthExceeded { depth, max } => write!(f, "XML nesting depth {depth} exceeds maximum {max}"),
            Self::UnsupportedFormat { reason } => write!(f, "unsupported format: {reason}"),
            Self::InvalidPipeline { reason } => write!(f, "invalid import pipeline: {reason}"),
            Self::ExportRefused { reason } => write!(f, "export refused: {reason}"),
            Self::InvalidJournal { reason } => write!(f, "invalid recovery journal: {reason}"),
            Self::LeaseContention { reason } => write!(f, "recovery journal lease contention: {reason}"),
            Self::JournalLimitExceeded { reason } => write!(f, "crash-recovery journal capacity limit exceeded: {reason}"),
            Self::WorksheetRangeExceeded { sheet_name, cell, detail } => {
                write!(f, "worksheet `{sheet_name}` cell `{cell}` {detail}")
            }
            Self::ReadOnlyTarget { path } => {
                write!(f, "target `{path}` is read-only and cannot be overwritten")
            }
            Self::ModifiedExternally { path } => {
                write!(f, "target `{path}` was modified externally since it was last opened or saved")
            }
        }
    }
}

impl FormatError {
    /// Construct an I/O error that preserves both the failed operation and the target path.
    #[must_use]
    pub fn io_context(action: &str, path: &std::path::Path, err: &std::io::Error) -> Self {
        Self::Io(format!("{action} `{}`: {err}", path.display()))
    }

    /// Construct a JSON error that identifies which file or archive entry failed to parse/serialize.
    #[must_use]
    pub fn json_context(target: &str, err: &serde_json::Error) -> Self {
        Self::Json(format!("{target}: {err}"))
    }
}

impl std::error::Error for FormatError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Doc(err) => Some(err),
            _ => None,
        }
    }
}

impl From<DocError> for FormatError {
    fn from(value: DocError) -> Self {
        Self::Doc(value)
    }
}

impl From<std::io::Error> for FormatError {
    fn from(value: std::io::Error) -> Self {
        Self::Io(value.to_string())
    }
}

impl From<serde_json::Error> for FormatError {
    fn from(value: serde_json::Error) -> Self {
        Self::Json(value.to_string())
    }
}

impl From<curvebook_platform::PlatformError> for FormatError {
    fn from(value: curvebook_platform::PlatformError) -> Self {
        match value {
            curvebook_platform::PlatformError::PathEscape { path, .. } => Self::UnsafePath { path },
            curvebook_platform::PlatformError::FileTooLarge { path, actual_bytes, limit_bytes } => {
                Self::FileTooLarge { path, actual_bytes, limit_bytes }
            }
            curvebook_platform::PlatformError::ReadOnlyTarget { path } => Self::ReadOnlyTarget { path },
            curvebook_platform::PlatformError::ModifiedExternally { path } => Self::ModifiedExternally { path },
            curvebook_platform::PlatformError::InvalidPath { reason } => Self::Io(reason),
            other => Self::Io(other.to_string()),
        }
    }
}

/// Classification of a non-fatal compatibility warning emitted during external import.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum ImportWarningKind {
    UnsupportedTableType,
    UnsupportedChunk,
    IgnoredSection,
    UnsupportedAnalysis,
    UnsupportedEquation,
    UnsupportedGraphOrLayout,
    UnsupportedScript,
    TruncatedTitle,
    TruncatedMetadata,
    CoercedValue,
    MissingMetadata,
    /// A spreadsheet formula cell had no stored result, so it was imported as an empty cell.
    MissingCachedValue,
    /// A promoted live-recomputed imported analysis differed from the file's cached result.
    RecomputedResultDisagreement,
    /// A promoted live-recomputed imported analysis failed on import and fell back to its cached snapshot.
    AnalysisRecomputeFallback,
}

/// Non-fatal compatibility note emitted during `.pzfx` or `.prism` project import.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct ImportWarning {
    pub kind: ImportWarningKind,
    pub source: String,
    pub message: String,
}

impl ImportWarning {
    #[must_use]
    pub fn new(kind: ImportWarningKind, source: impl Into<String>, message: impl Into<String>) -> Self {
        Self { kind, source: source.into(), message: message.into() }
    }
}

/// Maximum number of individual [`ImportWarning`] entries retained per import before
/// collapsing further warnings into a single suppression summary entry.
pub const MAX_IMPORT_WARNINGS: usize = 128;

fn format_suppressed_warnings_message(suppressed: usize, limit: usize) -> String {
    format!("suppressed {suppressed} additional import warning(s) after reaching the {limit}-warning retention limit")
}

fn is_suppression_summary_warning(warning: &ImportWarning) -> bool {
    warning.kind == ImportWarningKind::MissingMetadata
        && warning.source == "import"
        && warning.message.starts_with("suppressed ")
        && warning.message.contains("additional import warning(s) after reaching the")
}

/// Bounded collector for [`ImportWarning`] entries that stops allocating once
/// [`MAX_IMPORT_WARNINGS`] entries are retained and emits at most one suppression
/// summary warning on finalization.
#[derive(Debug, Clone)]
pub struct BoundedImportWarnings {
    retained: Vec<ImportWarning>,
    suppressed: usize,
    max_retained: usize,
}

impl Default for BoundedImportWarnings {
    fn default() -> Self {
        Self::new()
    }
}

impl BoundedImportWarnings {
    /// Create a new collector using the default [`MAX_IMPORT_WARNINGS`] ceiling.
    #[must_use]
    pub fn new() -> Self {
        Self::with_limit(MAX_IMPORT_WARNINGS)
    }

    /// Create a new collector with an explicit maximum retained warning count.
    #[must_use]
    pub fn with_limit(max_retained: usize) -> Self {
        Self { retained: Vec::new(), suppressed: 0, max_retained }
    }

    /// Wrap an existing warning vector, folding any excess entries into the suppressed count.
    #[must_use]
    pub fn from_vec(mut warnings: Vec<ImportWarning>) -> Self {
        let mut collector = Self::new();
        if warnings.len() > collector.max_retained {
            collector.suppressed = warnings.len().saturating_sub(collector.max_retained);
            warnings.truncate(collector.max_retained);
        }
        collector.retained = warnings;
        collector
    }

    /// Number of individual warnings currently retained (excluding any final suppression summary).
    #[must_use]
    pub fn retained_len(&self) -> usize {
        self.retained.len()
    }

    /// Number of additional warnings suppressed after reaching the retention limit.
    #[must_use]
    pub fn suppressed_count(&self) -> usize {
        self.suppressed
    }

    /// Whether the retention limit has been reached.
    #[must_use]
    pub fn is_full(&self) -> bool {
        self.retained.len() >= self.max_retained
    }

    /// Push a warning if under the retention cap, otherwise increment the suppressed count.
    pub fn push(&mut self, warning: ImportWarning) {
        if self.retained.len() < self.max_retained {
            self.retained.push(warning);
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Lazily construct and push a warning only when under the retention cap.
    ///
    /// Once the cap is reached, `build` is never invoked, avoiding formatted-string allocations.
    pub fn push_with(&mut self, build: impl FnOnce() -> ImportWarning) {
        if self.retained.len() < self.max_retained {
            self.retained.push(build());
        } else {
            self.suppressed = self.suppressed.saturating_add(1);
        }
    }

    /// Absorb warnings produced by a helper taking `&mut Vec<ImportWarning>` into this collector.
    pub fn absorb_vec(&mut self, warnings: Vec<ImportWarning>) {
        for warning in warnings {
            self.push(warning);
        }
    }

    /// Run a helper that appends to a `&mut Vec<ImportWarning>` and absorb any emitted warnings
    /// into this bounded collector.
    pub fn with_scratch<T>(&mut self, f: impl FnOnce(&mut Vec<ImportWarning>) -> T) -> T {
        let mut scratch = Vec::new();
        let out = f(&mut scratch);
        self.absorb_vec(scratch);
        out
    }

    /// Finalize into a `Vec<ImportWarning>`, appending at most one suppression summary entry
    /// if any warnings were suppressed.
    #[must_use]
    pub fn into_vec(mut self) -> Vec<ImportWarning> {
        if self.suppressed > 0 {
            self.retained.push(ImportWarning::new(
                ImportWarningKind::MissingMetadata,
                "import",
                format_suppressed_warnings_message(self.suppressed, self.max_retained),
            ));
        }
        self.retained
    }
}

/// Cap a warning vector in place to at most [`MAX_IMPORT_WARNINGS`] individual warnings plus
/// at most one suppression summary entry.
pub fn cap_import_warnings(warnings: &mut Vec<ImportWarning>) {
    if warnings.len() <= MAX_IMPORT_WARNINGS {
        return;
    }
    if warnings.len() == MAX_IMPORT_WARNINGS.saturating_add(1) && warnings.last().is_some_and(is_suppression_summary_warning) {
        return;
    }
    let suppressed = warnings.len().saturating_sub(MAX_IMPORT_WARNINGS);
    warnings.truncate(MAX_IMPORT_WARNINGS);
    warnings.push(ImportWarning::new(
        ImportWarningKind::MissingMetadata,
        "import",
        format_suppressed_warnings_message(suppressed, MAX_IMPORT_WARNINGS),
    ));
}

/// Bound relation carried by a cached external `.prism` value (for example `pValue.state`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum CachedBound {
    /// Cached value is an exact numeric point (`P_VALUE_EQUAL` or absent `state`).
    Equal,
    /// Cached value is an upper bound (`P_VALUE_LESS`, e.g. `p < 1e-15`).
    LessThan,
    /// Cached value is a lower bound (`P_VALUE_GREATER`, e.g. `p > 0.1`).
    GreaterThan,
}

impl CachedBound {
    /// Check whether `recomputed` agrees with `cached` under this bound and tolerances.
    #[must_use]
    pub fn agrees(self, recomputed: f64, cached: f64, abs_tol: f64, rel_tol: f64) -> bool {
        let abs_t = if abs_tol.is_finite() && abs_tol >= 0.0 { abs_tol } else { 0.0 };
        let rel_t = if rel_tol.is_finite() && rel_tol >= 0.0 { rel_tol } else { 0.0 };
        match self {
            Self::Equal => {
                let abs_diff = (recomputed - cached).abs();
                let scale = recomputed.abs().max(cached.abs());
                abs_diff <= abs_t.max(rel_t * scale)
            }
            Self::LessThan => recomputed <= cached + abs_t,
            Self::GreaterThan => recomputed + abs_t >= cached,
        }
    }
}

/// How a crosswalked cached scalar is compared with CurveBook's recomputed value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CrosswalkComparison {
    /// Signed values must agree.
    Signed,
    /// Only magnitudes are compared. Used for quantities whose sign depends on which group is
    /// subtracted from which (a mean difference or a *t* statistic), where CurveBook keeps its own
    /// documented subtraction order.
    Magnitude,
}

/// Single pre-extracted cached scalar reference from a `.prism` `results.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedScalarRef {
    pub key: String,
    pub data_set_index: Option<usize>,
    pub value: f64,
    pub bound: CachedBound,
    pub comparison: CrosswalkComparison,
}

/// Single pre-extracted cached pairwise post-test reference from a `.prism` `results.json`.
#[derive(Debug, Clone, PartialEq)]
pub struct CachedPairwiseRef {
    pub col_a: usize,
    pub col_b: usize,
    /// `(value, bound, is_fdr_q)` extracted from `pValueAdjusted`, `qValue`, or `pValueIndividual`.
    pub p_or_q: Option<(f64, CachedBound, bool)>,
    pub means_diff: Option<f64>,
    /// Optional absolute tolerance override applied solely to `p_or_q` comparisons.
    pub p_abs_tol: Option<f64>,
}

/// Transient cached scalar and pairwise reference extracted from a `.prism` `results.json`
/// for post-recompute agreement checks (never persisted to `.curvebook`).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct CachedAnalysisReference {
    pub scalars: Vec<CachedScalarRef>,
    pub pairwise: Vec<CachedPairwiseRef>,
    /// `true` when `results.json` came from the external negative-slope inhibitor 4PL
    /// (`Y = Bottom + (Top - Bottom) / (1 + 10^((LogIC50 - X) * HillSlope))`), whose
    /// `HillSlope` is the exact algebraic negation of CurveBook's `log_inhibitor_vs_response_4pl`.
    pub negate_inhibitor_4pl_hill_slope: bool,
}

/// Transient 3-hop cached snapshot payload preserved alongside a promoted live `.prism` analysis
/// so `curvebook-engine` can fall back cleanly if first recalculation fails on degenerate input.
#[derive(Debug, Clone, PartialEq)]
pub struct ImportedAnalysisFallback {
    pub original_kind_label: String,
    pub tabs: Vec<ResultTab>,
    pub scalars: Vec<ResultScalarEntry>,
}

/// Transient metadata emitted in [`ImportReport::promoted_analyses`] for each promoted
/// live `.prism` analysis; consumed by `curvebook-engine` after first recalculation and never
/// serialized into `.curvebook` files.
#[derive(Debug, Clone, PartialEq)]
pub struct PromotedAnalysisRef {
    pub sheet_id: SheetId,
    pub analysis_uid: String,
    pub title: String,
    pub foreign_class: String,
    pub abs_tol: f64,
    pub rel_tol: f64,
    pub reference: CachedAnalysisReference,
    pub fallback: ImportedAnalysisFallback,
}

/// Result of importing an external project container (`.pzfx`, `.prism`, or `.xlsx`).
#[derive(Debug, Clone, PartialEq)]
pub struct ImportReport {
    pub document: ProjectDocument,
    pub warnings: Vec<ImportWarning>,
    /// Transient cached-result references and snapshot fallbacks for promoted live `.prism`
    /// analyses, consumed by `curvebook-engine` after first recalculation and never persisted.
    pub promoted_analyses: Vec<PromotedAnalysisRef>,
    /// Formula cells met while reading `.xlsx` worksheets (all zero for other formats).
    pub formula_cells: FormulaCellCounts,
}

/// Formula cells read from imported `.xlsx` worksheets, summed over every imported worksheet.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FormulaCellCounts {
    /// Formula cells imported with their stored result.
    pub cached: usize,
    /// Formula cells without a stored result, imported as empty cells.
    pub uncached: usize,
    /// First few addresses of `uncached` cells.
    pub uncached_examples: Vec<String>,
}

impl ImportReport {
    /// Construct an [`ImportReport`] with no promoted live `.prism` analyses.
    #[must_use]
    pub fn new(document: ProjectDocument, mut warnings: Vec<ImportWarning>) -> Self {
        cap_import_warnings(&mut warnings);
        Self { document, warnings, promoted_analyses: Vec::new(), formula_cells: FormulaCellCounts::default() }
    }

    /// Construct an [`ImportReport`] with promoted live `.prism` analyses and bounded warnings.
    #[must_use]
    pub fn with_promoted_analyses(document: ProjectDocument, mut warnings: Vec<ImportWarning>, promoted_analyses: Vec<PromotedAnalysisRef>) -> Self {
        cap_import_warnings(&mut warnings);
        Self { document, warnings, promoted_analyses, formula_cells: FormulaCellCounts::default() }
    }

    /// Construct an [`ImportReport`] from a [`Warned`] document, capping warnings at
    /// [`MAX_IMPORT_WARNINGS`].
    #[must_use]
    pub fn from_warned(warned: Warned<ProjectDocument, ImportWarning>) -> Self {
        let (document, warnings) = warned.into_parts();
        Self::new(document, warnings)
    }

    /// Convert this report into a `#[must_use]` [`Warned`] document so callers cannot silently
    /// drop [`ImportWarning`]s.
    ///
    /// Note: transient `.prism` [`Self::promoted_analyses`] metadata is discarded; callers that
    /// consume promoted live analyses should read `promoted_analyses` before converting or match
    /// `ImportPayload::Report` directly.
    pub fn into_warned(self) -> Warned<ProjectDocument, ImportWarning> {
        Warned::new(self.document, self.warnings)
    }
}

/// Lossy conversion discarding [`ImportReport::promoted_analyses`]; prefer preserving
/// [`ImportReport`] when promoted live `.prism` analyses are needed.
impl From<ImportReport> for Warned<ProjectDocument, ImportWarning> {
    fn from(report: ImportReport) -> Self {
        report.into_warned()
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::path::Path;

    use curvebook_doc::ProjectDocument;

    use super::{BoundedImportWarnings, FormatError, ImportReport, ImportWarning, ImportWarningKind, MAX_IMPORT_WARNINGS, cap_import_warnings};

    #[test]
    fn format_error_preserves_source_and_contextual_messages() {
        let doc_err = curvebook_doc::DocError::TooManyImageAssets { count: 2, max: 1 };
        let wrapped = FormatError::Doc(doc_err);
        assert!(wrapped.source().is_some());

        let too_large = FormatError::from(curvebook_doc::DocError::ImageAssetsTooLarge { total_bytes: 2, max_bytes: 1 });
        assert!(too_large.source().is_some());
        assert!(too_large.to_string().contains("project image asset bytes 2 exceeds maximum 1"));

        let io_err = std::io::Error::new(std::io::ErrorKind::NotFound, "missing file");
        let with_path = FormatError::io_context("failed to inspect directory", Path::new("/tmp/missing.curvebook.d"), &io_err);
        assert!(with_path.to_string().contains("/tmp/missing.curvebook.d"));
        assert!(with_path.to_string().contains("failed to inspect directory"));

        let json_err = serde_json::from_str::<serde_json::Value>("{").unwrap_err();
        let with_target = FormatError::json_context("manifest.json", &json_err);
        assert!(with_target.to_string().contains("manifest.json"));
    }

    #[test]
    fn bounded_import_warnings_skips_closure_allocations_after_cap_and_summarizes_once() {
        let mut collector = BoundedImportWarnings::new();
        let mut built_count = 0usize;
        for i in 0..(MAX_IMPORT_WARNINGS + 42) {
            collector.push_with(|| {
                built_count += 1;
                ImportWarning::new(ImportWarningKind::MissingMetadata, format!("sheet-{i}"), format!("missing {i}"))
            });
        }
        assert_eq!(built_count, MAX_IMPORT_WARNINGS);
        assert_eq!(collector.retained_len(), MAX_IMPORT_WARNINGS);
        assert_eq!(collector.suppressed_count(), 42);
        assert!(collector.is_full());

        let finalized = collector.into_vec();
        assert_eq!(finalized.len(), MAX_IMPORT_WARNINGS + 1);
        let summary = finalized.last().expect("summary warning");
        assert_eq!(summary.kind, ImportWarningKind::MissingMetadata);
        assert_eq!(summary.source, "import");
        assert!(summary.message.contains("suppressed 42 additional import warning(s)"));
        assert!(summary.message.contains(&format!("{MAX_IMPORT_WARNINGS}-warning retention limit")));

        // Calling `cap_import_warnings` or `ImportReport::new` on an already-finalized vector is idempotent.
        let mut idempotent = finalized.clone();
        cap_import_warnings(&mut idempotent);
        assert_eq!(idempotent, finalized);

        let doc = ProjectDocument::new("Bounded Warnings").expect("valid doc");
        let report = ImportReport::new(doc.clone(), finalized.clone());
        assert_eq!(report.warnings, finalized);

        // Unbounded vectors passed directly into `ImportReport::new` are also capped in place.
        let raw: Vec<ImportWarning> =
            (0..(MAX_IMPORT_WARNINGS + 17)).map(|i| ImportWarning::new(ImportWarningKind::IgnoredSection, "src", format!("w-{i}"))).collect();
        let capped_report = ImportReport::new(doc, raw);
        assert_eq!(capped_report.warnings.len(), MAX_IMPORT_WARNINGS + 1);
        let cap_summary = capped_report.warnings.last().expect("summary");
        assert!(cap_summary.message.contains("suppressed 17 additional import warning(s)"));
    }
}
