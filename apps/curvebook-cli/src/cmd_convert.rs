//! Document loading helpers and `curvebook-cli convert <in> <out>` implementation.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{ColumnEqualsFilter, ErrorCode, ProjectDocument, ResultStatus, SheetId};
use curvebook_engine::EngineError;
use curvebook_engine::services::with_file_hook_path;
use curvebook_engine::services::{
    self, DEFAULT_EXPORT_DPI, DocumentExportFormat, ExportArtifactRequest, ExportOptionApplicability, ExportOptionsSpec, ExportTarget,
    RasterSizingPolicy, export_document_artifact, find_sheet_id_by_name, format_import_or_archive_warning, format_pzfx_export_warning,
    has_unpacked_dir_suffix, resolve_json_target_by_name_or_id, resolve_tabular_sheet_by_name_or_id, resolve_visual_sheet_by_name_or_id,
};
pub use curvebook_engine::services::{LoadedProject, is_unpacked_project_path, pdf_version_str};
pub(crate) use curvebook_engine::services::{MAX_RASTER_DPI, MIN_RASTER_DPI};
use curvebook_engine::{ExternalPathPolicy, WriteGuardContext, WriteTargetKind};
use curvebook_format::registry::{DESC_PRISM, FormatRegistry};
use curvebook_format::{CsvOptions, ExcludedExportMode, XlsxImportOptions, count_excluded_cells, export_prism_bytes, export_pzfx_bytes};
use curvebook_pdf::{PdfColorSpace, PdfVersion};
use curvebook_render::{MAX_RASTER_DIM_PX, TiffCompression};
use serde_json::json;

use crate::error::CliError;

/// Supported target export formats for `convert`, `export`, and batch manifest `exports`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    CurveBook,
    CurveBookDir,
    Cbtemplate,
    Pzfx,
    ExternalArchive,
    Document(DocumentExportFormat),
}

impl ExportFormat {
    /// Canonical lowercase format name.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CurveBook => "curvebook",
            Self::CurveBookDir => "curvebook.d",
            Self::Cbtemplate => "cbtemplate",
            Self::Pzfx => "pzfx",
            Self::ExternalArchive => DESC_PRISM.id,
            Self::Document(doc_fmt) => doc_fmt.as_str(),
        }
    }

    /// Return `true` for tabular/JSON data exports whose stale results still write out data.
    #[must_use]
    const fn is_tabular_or_json(self) -> bool {
        matches!(self, Self::Document(DocumentExportFormat::Csv | DocumentExportFormat::Tsv | DocumentExportFormat::Json))
    }
}

/// Advanced figure and tabular export options shared by CLI `convert`/`export` and batch manifests.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AdvancedExportOptions {
    pub transparent_bg: bool,
    pub grayscale: bool,
    pub jpeg_quality: Option<u8>,
    pub tiff_compression: Option<TiffCompression>,
    pub width_px: Option<u32>,
    pub height_px: Option<u32>,
    pub pdf_color_space: Option<PdfColorSpace>,
    pub svg_precision: Option<u8>,
    pub svg_outline_text: bool,
    pub pdf_outline_text: bool,
    pub tidy: Option<bool>,
    pub excluded_mode: Option<ExcludedExportMode>,
    pub include_column_titles: Option<bool>,
    pub strict: bool,
    /// Caller explicitly provided `--pdf-version` / `pdf_version` (even if equal to default `1.7`).
    pub pdf_version_explicit: bool,
    /// Caller explicitly provided `pretty` (even if equal to default `true`).
    pub pretty_explicit: bool,
}

/// Export configuration shared by `convert` and `batch`.
pub struct ExportRequest<'a> {
    pub doc: &'a ProjectDocument,
    pub out_path: &'a Path,
    pub format: ExportFormat,
    pub sheet: Option<&'a str>,
    pub dpi: Option<u16>,
    pub pretty: bool,
    pub tab_index: Option<usize>,
    pub pdf_version: PdfVersion,
    pub embedded_truetype_font: Option<&'a [u8]>,
    pub experimental: bool,
    pub advanced: AdvancedExportOptions,
    pub cancelled: Option<&'a AtomicBool>,
}

/// Summary metadata produced after writing an export artifact.
#[derive(Debug, Clone)]
pub struct ExportOutcomeSummary {
    pub out_path: String,
    pub format: &'static str,
    pub sheet_id: Option<String>,
    pub bytes_written: usize,
    /// Excluded-value serialization mode used for `csv`/`tsv` exports.
    pub excluded_mode: Option<&'static str>,
    /// Number of excluded cells present in the exported data sheet (`0` for non-data exports).
    pub excluded_cells_count: usize,
    /// Figure warnings as `code: message` lines (for example a fitted curve omitted because its fit
    /// failed or is pending recalculation). Callers are responsible for printing them.
    pub warnings: Vec<String>,
    /// Format export report warnings (such as dropped non-tabular items or corpus-coverage notices
    /// for `.pzfx` and experimental `.prism` exports); each is printed to stderr and surfaced in JSON `warnings`.
    pub export_warnings: Vec<String>,
}

struct ConvertArgs {
    input_path: String,
    output_path: String,
    format: Option<ExportFormat>,
    sheet: Option<String>,
    xlsx_sheets: Option<Vec<String>>,
    xlsx_range: Option<String>,
    xlsx_skip_rows: Option<usize>,
    xlsx_fill_merged: bool,
    xlsx_split_by_column: Option<usize>,
    xlsx_row_match: Option<ColumnEqualsFilter>,
    xlsx_extract_preamble: bool,
    xlsx_no_header: bool,
    dpi: Option<u16>,
    pdf_version: PdfVersion,
    ttf_font: Option<String>,
    experimental: bool,
    advanced: AdvancedExportOptions,
    json: bool,
}

impl ConvertArgs {
    fn build_xlsx_options(&self) -> Option<XlsxImportOptions> {
        let any_xlsx = self.xlsx_sheets.is_some()
            || self.xlsx_range.is_some()
            || self.xlsx_skip_rows.is_some()
            || self.xlsx_fill_merged
            || self.xlsx_split_by_column.is_some()
            || self.xlsx_row_match.is_some()
            || self.xlsx_extract_preamble
            || self.xlsx_no_header;
        if !any_xlsx {
            return None;
        }
        let has_header = !self.xlsx_no_header;
        Some(XlsxImportOptions {
            sheet_names: self.xlsx_sheets.clone(),
            has_header,
            header_rows: usize::from(has_header),
            cell_range: self.xlsx_range.clone(),
            skip_rows: self.xlsx_skip_rows.unwrap_or(0),
            fill_merged_cells: self.xlsx_fill_merged,
            split_by_column: self.xlsx_split_by_column,
            row_match: self.xlsx_row_match.clone(),
            extract_preamble_info: self.xlsx_extract_preamble,
            ..XlsxImportOptions::default()
        })
    }
}

/// Execute `curvebook-cli convert <in> <out> [--sheet <id>] [--format <fmt>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--json]`.
pub fn run_convert(args: &[String]) -> Result<(), CliError> {
    run_convert_or_export(args, "convert", "converted")
}

/// Execute `curvebook-cli export <in> (<out> | --out <out>) [--sheet <id>] [--format <fmt>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--json]`.
pub fn run_export(args: &[String]) -> Result<(), CliError> {
    run_convert_or_export(args, "export", "exported")
}

pub(crate) fn run_guarded_cli<T, F>(op: &str, f: F) -> Result<T, CliError>
where
    F: FnOnce() -> Result<T, CliError>,
{
    match curvebook_engine::guard::run_guarded(op, || Ok(f())) {
        Ok(res) => res,
        Err(engine_err) => Err(CliError::Engine(engine_err)),
    }
}

fn run_convert_or_export(args: &[String], command_name: &str, verb: &str) -> Result<(), CliError> {
    let guard_op = if command_name == "export" { "cli.export" } else { "cli.convert" };
    run_guarded_cli(guard_op, || {
        let parsed = parse_export_or_convert_args(args, command_name)?;
        let in_path = Path::new(&parsed.input_path);
        let out_path = Path::new(&parsed.output_path);

        let xlsx_options = parsed.build_xlsx_options();
        let (mut loaded, _input_bytes) = load_project_from_path_with_xlsx_options(in_path, true, xlsx_options.as_ref())?;
        if xlsx_options.is_some() && loaded.format_tag != "xlsx" {
            return Err(CliError::Usage(format!("`--xlsx-*` options are only supported for `.xlsx` inputs (got `{}`)", loaded.format_tag)));
        }
        let format = match parsed.format {
            Some(fmt) => {
                validate_export_extension_matches_format(out_path, fmt)?;
                fmt
            }
            None => detect_export_format_from_path(out_path)?,
        };
        validate_cli_export_option_applicability(CliExportApplicabilityInput {
            format,
            dpi: parsed.dpi,
            pretty: true,
            tab_index: None,
            pdf_version: parsed.pdf_version,
            has_ttf_font: parsed.ttf_font.is_some(),
            experimental: parsed.experimental,
            transparent_bg_explicit: false,
            grayscale_explicit: false,
            svg_outline_text_explicit: false,
            pdf_outline_text_explicit: false,
            advanced: &parsed.advanced,
        })?;
        let font_bytes = parsed.ttf_font.as_deref().map(Path::new).map(load_validated_ttf_font).transpose()?;
        if parsed.sheet.is_some()
            && matches!(
                format,
                ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate | ExportFormat::Pzfx | ExportFormat::ExternalArchive
            )
        {
            return Err(CliError::Usage(format!(
                "`--sheet` is not supported for whole-project `{}` exports (only single-sheet or report formats support `--sheet`)",
                format.as_str()
            )));
        }

        let all_dirty_ids: Vec<SheetId> =
            loaded.doc.result_sheets.iter().filter(|res| matches!(res.status, ResultStatus::Dirty)).map(|res| res.id.clone()).collect();
        if !all_dirty_ids.is_empty() {
            if matches!(format, ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate) {
                let ids = all_dirty_ids.iter().map(SheetId::as_str).collect::<Vec<_>>().join(", ");
                loaded.warnings.push(format!("pending_result_sheet: {} analysis sheet(s) pending recalculation ({ids})", all_dirty_ids.len()));
            } else if matches!(format, ExportFormat::Pzfx | ExportFormat::ExternalArchive) {
                // Data-only interchange exports drop analysis sheets and report them via ExportReport warnings.
            } else {
                // For single-sheet exports, scope dirty recalculation to the exported sheet's upstream
                // dependency closure; keep the full dirty set for whole-project multi-sheet reports (`CB-1214`).
                let recalc_seeds = match resolve_single_sheet_export_target(&loaded.doc, format, parsed.sheet.as_deref())? {
                    Some(target_id) => dirty_upstream_result_sheets_for_target(&loaded.doc, &target_id),
                    None => all_dirty_ids,
                };
                if !recalc_seeds.is_empty() {
                    let budget = crate::cmd_run_batch::RunBudget::default_budget();
                    recalculate_dirty_for_export(&mut loaded.doc, &recalc_seeds, format, &budget, &mut loaded.warnings)?;
                }
            }
        }

        let export = ExportRequest {
            doc: &loaded.doc,
            out_path,
            format,
            sheet: parsed.sheet.as_deref(),
            dpi: parsed.dpi,
            pretty: true,
            tab_index: None,
            pdf_version: parsed.pdf_version,
            embedded_truetype_font: font_bytes.as_deref(),
            experimental: parsed.experimental,
            advanced: parsed.advanced.clone(),
            cancelled: None,
        };
        let summary = with_file_hook_path(Some(Path::new(&parsed.input_path)), || export_from_document(&export))?;

        if parsed.json {
            let mut combined_warnings = loaded.warnings;
            combined_warnings.extend(summary.export_warnings);
            let mut payload = json!({
                "ok": true,
                "input": parsed.input_path,
                "input_format": loaded.format_tag,
                "output": summary.out_path,
                "format": summary.format,
                "sheet_id": summary.sheet_id,
                "bytes_written": summary.bytes_written,
                "warnings": combined_warnings,
                "figure_warnings": summary.warnings,
            });
            if let Some(obj) = payload.as_object_mut() {
                if format == ExportFormat::Document(DocumentExportFormat::Pdf) {
                    obj.insert(String::from("pdf_version"), json!(pdf_version_str(parsed.pdf_version)));
                    obj.insert(String::from("ttf_font_embedded"), json!(font_bytes.is_some()));
                } else if matches!(format, ExportFormat::Document(DocumentExportFormat::Csv | DocumentExportFormat::Tsv)) {
                    obj.insert(String::from("excluded_mode"), json!(summary.excluded_mode));
                    obj.insert(String::from("excluded_cells_count"), json!(summary.excluded_cells_count));
                }
            }
            crate::error::print_json_pretty(&payload)?;
        } else {
            for warning in &loaded.warnings {
                eprintln!("warning: {warning}");
            }
            for warning in &summary.warnings {
                eprintln!("warning: {warning}");
            }
            for warning in &summary.export_warnings {
                eprintln!("warning: {warning}");
            }
            println!(
                "{verb} `{}` ({}) -> `{}` ({}, {} bytes)",
                parsed.input_path, loaded.format_tag, summary.out_path, summary.format, summary.bytes_written
            );
        }
        Ok(())
    })
}

/// Warning for a failed pre-export recalculation; the consequence wording matches the export kind
/// (tabular data exports still write the stale table, figure exports omit it).
fn recalculation_failed_warning(format: ExportFormat, err: &dyn std::fmt::Display) -> String {
    let consequence = if format.is_tabular_or_json() { "exported data may be stale" } else { "stale results omitted" };
    format!("pending_recalculation_failed: could not recalculate pending analyses before export ({err}); {consequence}")
}

/// Resolve the single target [`SheetId`] for a single-sheet export (returning `None` for
/// whole-project multi-sheet reports such as un-scoped JSON/PPTX/DOCX; `CB-1214`).
fn resolve_single_sheet_export_target(doc: &ProjectDocument, format: ExportFormat, sheet: Option<&str>) -> Result<Option<SheetId>, CliError> {
    let ExportFormat::Document(doc_format) = format else {
        return Ok(None);
    };
    match doc_format {
        DocumentExportFormat::Svg
        | DocumentExportFormat::Pdf
        | DocumentExportFormat::Emf
        | DocumentExportFormat::Png
        | DocumentExportFormat::Tiff
        | DocumentExportFormat::Jpg => Ok(Some(resolve_visual_sheet_by_name_or_id(doc, sheet)?)),
        DocumentExportFormat::Csv | DocumentExportFormat::Tsv => Ok(Some(resolve_tabular_sheet_by_name_or_id(doc, sheet)?)),
        DocumentExportFormat::Json => {
            let (target, _) = resolve_json_target_by_name_or_id(doc, sheet)?;
            match target {
                ExportTarget::Explicit(id) => Ok(Some(id)),
                ExportTarget::AutoOrExplicit(opt) => Ok(opt),
            }
        }
        DocumentExportFormat::Pptx => sheet.map(|needle| resolve_visual_sheet_by_name_or_id(doc, Some(needle))).transpose().map_err(CliError::from),
        DocumentExportFormat::Docx => {
            let Some(needle) = sheet else {
                return Ok(None);
            };
            let found = find_sheet_id_by_name(&doc.graph_sheets, needle, |g| &g.id, |g| &g.title)
                .or_else(|| find_sheet_id_by_name(&doc.layout_sheets, needle, |l| &l.id, |l| &l.title))
                .or_else(|| find_sheet_id_by_name(&doc.result_sheets, needle, |r| &r.id, |r| r.title()));
            let id = found.ok_or_else(|| {
                CliError::Engine(EngineError::with_code(ErrorCode::NotFound, format!("graph, layout, or result sheet `{needle}` was not found")))
            })?;
            Ok(Some(id))
        }
    }
}

/// Collect only the `ResultStatus::Dirty` result sheets in `target_id`'s transitive upstream
/// dependency closure (`CB-1214`).
fn dirty_upstream_result_sheets_for_target(doc: &ProjectDocument, target_id: &SheetId) -> Vec<SheetId> {
    let index = doc.sheet_index();
    let mut visited = std::collections::HashSet::new();
    let mut stack = vec![target_id.clone()];
    while let Some(curr) = stack.pop() {
        if !visited.insert(curr.clone()) {
            continue;
        }
        for dep in index.upstream_dependencies(&curr) {
            if !visited.contains(&dep) {
                stack.push(dep);
            }
        }
    }
    doc.result_sheets.iter().filter(|res| matches!(res.status, ResultStatus::Dirty) && visited.contains(&res.id)).map(|res| res.id.clone()).collect()
}

/// Parse a PDF specification version string (`1.4` or `1.7`).
pub fn parse_pdf_version(raw: &str) -> Result<PdfVersion, CliError> {
    services::parse_pdf_version(raw).map_err(|_| CliError::Usage(format!("invalid --pdf-version `{}` (expected `1.4` or `1.7`)", raw.trim())))
}

/// Parse a PDF color space token (`srgb`, `rgb`, `cmyk`, `grayscale`, `gray`).
pub fn parse_pdf_color_space(raw: &str) -> Result<PdfColorSpace, CliError> {
    services::parse_pdf_color_space(raw)
        .map_err(|_| CliError::Usage(format!("invalid --pdf-color-space `{}` (expected `srgb`, `rgb`, `cmyk`, `grayscale`, or `gray`)", raw.trim())))
}

/// Parse a TIFF compression codec token (`none`, `deflate`, `lzw`).
pub fn parse_tiff_compression(raw: &str) -> Result<TiffCompression, CliError> {
    services::parse_tiff_compression(raw)
        .map_err(|_| CliError::Usage(format!("invalid --tiff-compression `{}` (expected `none`, `deflate`, or `lzw`)", raw.trim())))
}

/// Read and validate TrueType SFNT bytes from `path`.
pub fn load_validated_ttf_font(path: &Path) -> Result<Vec<u8>, CliError> {
    services::load_validated_ttf_font_bytes(path).map_err(|err| CliError::with_context(err, &format!("TrueType font `{}`", path.display())))
}

fn export_format_from_descriptor_id(id: &str) -> Option<ExportFormat> {
    match id {
        "curvebook" => Some(ExportFormat::CurveBook),
        "curvebook.d" => Some(ExportFormat::CurveBookDir),
        "cbtemplate" => Some(ExportFormat::Cbtemplate),
        "pzfx" => Some(ExportFormat::Pzfx),
        other if other == DESC_PRISM.id => Some(ExportFormat::ExternalArchive),
        other => DocumentExportFormat::parse(other).ok().map(ExportFormat::Document),
    }
}

/// Parse an export format keyword or file extension via [`FormatRegistry`].
pub fn parse_export_format(raw: &str) -> Result<ExportFormat, CliError> {
    let norm = raw.trim().trim_start_matches('.').to_ascii_lowercase();
    let canonical = match norm.as_str() {
        "curvebook-dir" | "unpacked" | "dir" => "curvebook.d",
        other => other,
    };
    if let Some(fmt) = export_format_from_descriptor_id(canonical) {
        return Ok(fmt);
    }
    let registry = FormatRegistry::default_registry();
    if let Some(exporter) = registry.exporter_by_format(canonical)
        && let Some(fmt) = export_format_from_descriptor_id(exporter.descriptor().id)
    {
        return Ok(fmt);
    }
    Err(CliError::Usage(format!(
        "unsupported export format `{raw}` (expected curvebook, curvebook.d, cbtemplate, pzfx, .prism, svg, pdf, emf, png, tiff, jpg, csv, tsv, json, pptx, docx)"
    )))
}

fn detect_non_dir_export_format(path: &Path) -> Result<ExportFormat, CliError> {
    let registry = FormatRegistry::default_registry();
    if let Some(exporter) = registry.exporter_for_path_with_dir_state(path, false, false)
        && exporter.descriptor().id != "curvebook.d"
        && let Some(fmt) = export_format_from_descriptor_id(exporter.descriptor().id)
    {
        return Ok(fmt);
    }
    let ext = path
        .extension()
        .and_then(std::ffi::OsStr::to_str)
        .ok_or_else(|| CliError::Usage(format!("output path `{}` has no recognizable format extension", path.display())))?;
    parse_export_format(ext)
}

/// Infer [`ExportFormat`] from an output path via [`FormatRegistry`] (including `.curvebook.d` directories).
pub fn detect_export_format_from_path(path: &Path) -> Result<ExportFormat, CliError> {
    if is_unpacked_project_path(path) {
        return Ok(ExportFormat::CurveBookDir);
    }
    if path.is_dir() {
        return Err(CliError::Usage(format!("output path `{}` is a directory without a `.curvebook.d` suffix", path.display())));
    }
    detect_non_dir_export_format(path)
}

/// Infer [`ExportFormat`] from `raw_path` via [`FormatRegistry`], probing directory and
/// unpacked-project state strictly through `policy` without ambient `std::fs` calls under
/// [`ExternalPathPolicy::Workdir`].
pub fn detect_export_format_from_path_with_policy(policy: &ExternalPathPolicy, raw_path: &str) -> Result<ExportFormat, CliError> {
    let path = Path::new(raw_path);
    let is_unpacked_dir = policy.is_unpacked_project_dir(raw_path)?;
    if has_unpacked_dir_suffix(path) || is_unpacked_dir {
        return Ok(ExportFormat::CurveBookDir);
    }
    if policy.is_dir(raw_path)? {
        return Err(CliError::Usage(format!("output path `{}` is a directory without a `.curvebook.d` suffix", path.display())));
    }
    detect_non_dir_export_format(path)
}

fn map_project_load_error(path: &Path, err: EngineError) -> CliError {
    if err.code == ErrorCode::UnsupportedFormat && err.message().contains("delimited CSV/TSV") {
        return CliError::Usage(err.message().to_owned());
    }
    if err.code == ErrorCode::IoError || (err.code == ErrorCode::BadInput && err.message().starts_with("invalid file ")) {
        // Keep the code: a directory or FIFO named like an archive is `bad_input`, not a retryable I/O error.
        return CliError::with_context(err, &format!("failed to read `{}`", path.display()));
    }
    CliError::from(err)
}

/// Load a [`ProjectDocument`] from a file path or unpacked `.curvebook.d` directory, returning `(loaded, input_bytes)`.
pub fn load_project_from_path(path: &Path, allow_delimited: bool) -> Result<(LoadedProject, usize), CliError> {
    load_project_from_path_with_xlsx_sheets(path, allow_delimited, None)
}

/// Load a [`ProjectDocument`] from a file path or unpacked `.curvebook.d` directory, optionally
/// restricting `.xlsx` imports to specific worksheet tab names.
pub fn load_project_from_path_with_xlsx_sheets(
    path: &Path,
    allow_delimited: bool,
    xlsx_sheets: Option<&[String]>,
) -> Result<(LoadedProject, usize), CliError> {
    services::load_project_from_path_with_xlsx_sheets(path, allow_delimited, xlsx_sheets).map_err(|err| map_project_load_error(path, err))
}

/// Load a [`ProjectDocument`] from a file path or unpacked `.curvebook.d` directory, optionally
/// forwarding full [`XlsxImportOptions`] for `.xlsx` workbooks.
pub fn load_project_from_path_with_xlsx_options(
    path: &Path,
    allow_delimited: bool,
    xlsx_options: Option<&XlsxImportOptions>,
) -> Result<(LoadedProject, usize), CliError> {
    services::load_project_from_path_with_xlsx_options(path, allow_delimited, xlsx_options).map_err(|err| map_project_load_error(path, err))
}

/// Load a [`ProjectDocument`] from a file path or unpacked `.curvebook.d` directory strictly
/// through `policy`, optionally forwarding full [`XlsxImportOptions`] for `.xlsx` workbooks.
pub fn load_project_from_path_with_policy(
    policy: &ExternalPathPolicy,
    raw_path: &str,
    allow_delimited: bool,
    xlsx_options: Option<&XlsxImportOptions>,
) -> Result<(LoadedProject, usize), CliError> {
    services::load_project_with_policy(policy, raw_path, allow_delimited, xlsx_options)
        .map_err(|err| map_project_load_error(Path::new(raw_path), err))
}

/// Refusal of a `--strict` export, raised before anything is written.
fn strict_refusal(issues: &[String], remediation: &str) -> CliError {
    let (count, plural) = (issues.len(), if issues.len() == 1 { "" } else { "s" });
    CliError::Engine(
        EngineError::with_code(
            ErrorCode::Conflict,
            format!("strict export refused `cli.export_from_document` ({count} issue{plural}): {}", issues.join("; ")),
        )
        .with_remediation(remediation)
        .with_details(json!({ "strict_export_refused": true, "issue_count": count, "issues": issues })),
    )
}

/// Write an exported sheet or whole document to `req.out_path` using atomic writes and [`FormatRegistry`].
pub fn export_from_document(req: &ExportRequest<'_>) -> Result<ExportOutcomeSummary, CliError> {
    export_from_document_with_policy(req, &ExternalPathPolicy::Unconstrained)
}

/// Verify that a non-empty output file extension matches an explicitly selected [`ExportFormat`].
pub(crate) fn validate_export_extension_matches_format(out_path: &Path, format: ExportFormat) -> Result<(), CliError> {
    if format == ExportFormat::CurveBookDir {
        return Ok(());
    }
    let Some(ext) = out_path.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase) else {
        return Ok(());
    };
    let ok = match format {
        ExportFormat::CurveBook => ext == "curvebook",
        ExportFormat::CurveBookDir => true,
        ExportFormat::Cbtemplate => ext == "cbtemplate",
        ExportFormat::Pzfx => ext == "pzfx",
        ExportFormat::ExternalArchive => ext == DESC_PRISM.id,
        ExportFormat::Document(DocumentExportFormat::Jpg) => matches!(ext.as_str(), "jpg" | "jpeg"),
        ExportFormat::Document(DocumentExportFormat::Tiff) => matches!(ext.as_str(), "tiff" | "tif"),
        ExportFormat::Document(DocumentExportFormat::Csv) => matches!(ext.as_str(), "csv" | "txt"),
        ExportFormat::Document(DocumentExportFormat::Tsv) => matches!(ext.as_str(), "tsv" | "txt"),
        ExportFormat::Document(other) => ext == other.as_str(),
    };
    if !ok {
        return Err(CliError::Usage(format!(
            "output path `{}` extension `.{ext}` does not match export format `{}`",
            out_path.display(),
            format.as_str()
        )));
    }
    Ok(())
}

/// Inputs for validating CLI/batch export option applicability against a target format.
pub(crate) struct CliExportApplicabilityInput<'a> {
    pub(crate) format: ExportFormat,
    pub(crate) dpi: Option<u16>,
    pub(crate) pretty: bool,
    pub(crate) tab_index: Option<usize>,
    pub(crate) pdf_version: PdfVersion,
    pub(crate) has_ttf_font: bool,
    pub(crate) experimental: bool,
    pub(crate) transparent_bg_explicit: bool,
    pub(crate) grayscale_explicit: bool,
    pub(crate) svg_outline_text_explicit: bool,
    pub(crate) pdf_outline_text_explicit: bool,
    pub(crate) advanced: &'a AdvancedExportOptions,
}

/// Validate that all explicitly provided CLI/batch export options apply to `input.format`.
pub(crate) fn validate_cli_export_option_applicability(input: CliExportApplicabilityInput<'_>) -> Result<(), CliError> {
    let CliExportApplicabilityInput {
        format,
        dpi,
        pretty,
        tab_index,
        pdf_version,
        has_ttf_font,
        experimental,
        transparent_bg_explicit,
        grayscale_explicit,
        svg_outline_text_explicit,
        pdf_outline_text_explicit,
        advanced,
    } = input;
    if experimental && format != ExportFormat::ExternalArchive {
        return Err(CliError::Usage(format!("`experimental` is not supported for `{}` exports", format.as_str())));
    }
    let doc_format = match format {
        ExportFormat::Document(df) => Some(df),
        ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate | ExportFormat::Pzfx | ExportFormat::ExternalArchive => None,
    };
    ExportOptionApplicability {
        transparent_bg: advanced.transparent_bg || transparent_bg_explicit,
        grayscale: advanced.grayscale || grayscale_explicit,
        jpeg_quality: advanced.jpeg_quality.is_some(),
        tiff_compression: advanced.tiff_compression.is_some(),
        dpi: dpi.is_some(),
        width_px: advanced.width_px.is_some(),
        height_px: advanced.height_px.is_some(),
        svg_precision: advanced.svg_precision.is_some(),
        svg_outline_text: advanced.svg_outline_text || svg_outline_text_explicit,
        pdf_color_space: advanced.pdf_color_space.is_some(),
        pdf_version: advanced.pdf_version_explicit || pdf_version != PdfVersion::Pdf17,
        pdf_outline_text: advanced.pdf_outline_text || pdf_outline_text_explicit,
        ttf_font: has_ttf_font,
        all_graphs: false,
        csv_delimiter: false,
        excluded_mode: advanced.excluded_mode.is_some(),
        include_column_titles: advanced.include_column_titles.is_some(),
        tidy: advanced.tidy.is_some(),
        tab_id: false,
        tab_index: tab_index.is_some(),
        pretty: advanced.pretty_explicit || !pretty,
    }
    .validate(doc_format, format.as_str())
    .map_err(|err| CliError::Usage(err.message().to_owned()))
}

/// Write an exported sheet or whole document to `req.out_path` enforcing `policy`.
pub fn export_from_document_with_policy(req: &ExportRequest<'_>, policy: &ExternalPathPolicy) -> Result<ExportOutcomeSummary, CliError> {
    run_guarded_cli("cli.export_from_document", || {
        if let Some(dpi) = req.dpi {
            let _ = services::validate_dpi(dpi).map_err(|err| CliError::Usage(err.message().to_owned()))?;
        }

        validate_cli_export_option_applicability(CliExportApplicabilityInput {
            format: req.format,
            dpi: req.dpi,
            pretty: req.pretty,
            tab_index: req.tab_index,
            pdf_version: req.pdf_version,
            has_ttf_font: req.embedded_truetype_font.is_some(),
            experimental: req.experimental,
            transparent_bg_explicit: false,
            grayscale_explicit: false,
            svg_outline_text_explicit: false,
            pdf_outline_text_explicit: false,
            advanced: &req.advanced,
        })?;

        if matches!(
            req.format,
            ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate | ExportFormat::Pzfx | ExportFormat::ExternalArchive
        ) && req.sheet.is_some()
        {
            return Err(CliError::Usage(format!(
                "`--sheet` is not supported for whole-project `{}` exports (only single-sheet or report formats support `--sheet`)",
                req.format.as_str()
            )));
        }

        if matches!(req.format, ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate) {
            if req.advanced.strict {
                let mut issues = Vec::new();
                for res in &req.doc.result_sheets {
                    match &res.status {
                        ResultStatus::Dirty => {
                            issues.push(format!("pending_result_sheet: result sheet '{}' is pending recalculation", res.id));
                        }
                        ResultStatus::Failed { code, message } => {
                            issues.push(format!("failed_result_sheet: result sheet '{}' failed ({}): {message}", res.id, code.as_str()));
                        }
                        _ => {}
                    }
                }
                if !issues.is_empty() {
                    return Err(strict_refusal(&issues, "Recalculate or fix pending/failed result sheets before exporting, or omit `--strict`."));
                }
            }
            let out_str = req.out_path.to_string_lossy();
            // An explicit `--format curvebook.d` gets the same target rule as path detection: a `.curvebook.d`
            // suffix or an existing unpacked project, never an arbitrary directory whose own `manifest.json`
            // would be replaced (`CB-1129`).
            if req.format == ExportFormat::CurveBookDir && !has_unpacked_dir_suffix(req.out_path) && !policy.is_unpacked_project_dir(&out_str)? {
                return Err(CliError::Usage(format!(
                    "unpacked project output `{}` must end in `.curvebook.d` or be an existing unpacked CurveBook project",
                    req.out_path.display()
                )));
            }
            let bytes_written = match req.format {
                ExportFormat::CurveBookDir => match policy.guard_for_write(&out_str)? {
                    Some(guard) => {
                        let dir = guard.create_dir_all_and_open(&out_str).map_err(CliError::from)?;
                        policy.guard_unpacked_project_write_in(&dir, &out_str, &WriteGuardContext::default())?;
                        // The writer reports its own entries' bytes: re-walking a directory that may hold `.git`
                        // or user files could fail an export that already committed (`CB-1116`).
                        curvebook_format::save_project_unpacked_dir_in(req.doc, &dir)?
                    }
                    None => curvebook_format::save_project_unpacked_dir(req.doc, req.out_path)?,
                },
                ExportFormat::CurveBook => {
                    let preview = crate::cmd_thumbnail::render_embedded_preview_png_best_effort(req.doc);
                    let bytes = curvebook_format::save_project_bytes_with_preview(req.doc, preview.as_deref())?;
                    let _ = policy.write_guarded_bytes(&out_str, &bytes, WriteTargetKind::ProjectArchive, &WriteGuardContext::default())?;
                    bytes.len()
                }
                ExportFormat::Cbtemplate => {
                    let bytes = curvebook_format::save_template_bytes(req.doc)?;
                    let _ = policy.write_guarded_bytes(&out_str, &bytes, WriteTargetKind::TemplateArchive, &WriteGuardContext::default())?;
                    bytes.len()
                }
                _ => {
                    return Err(CliError::Runtime(format!("unexpected archive format `{}`", req.format.as_str())));
                }
            };
            return Ok(ExportOutcomeSummary {
                out_path: req.out_path.to_string_lossy().into_owned(),
                format: req.format.as_str(),
                sheet_id: None,
                bytes_written,
                excluded_mode: None,
                excluded_cells_count: 0,
                warnings: Vec::new(),
                export_warnings: Vec::new(),
            });
        }

        if matches!(req.format, ExportFormat::Pzfx | ExportFormat::ExternalArchive) {
            // `lost` counts content that is missing or changed in the file, not remarks about it.
            let (bytes, export_warnings, lost) = if req.format == ExportFormat::Pzfx {
                let report = export_pzfx_bytes(req.doc)?;
                let is_loss = |w: &&curvebook_format::PzfxExportWarning| w.kind == curvebook_format::PzfxExportWarningKind::DroppedContent;
                let lost: Vec<String> = report.warnings.iter().filter(is_loss).map(format_pzfx_export_warning).collect();
                (report.bytes, report.warnings.iter().map(format_pzfx_export_warning).collect::<Vec<_>>(), lost)
            } else {
                let _ = req.experimental;
                let report = export_prism_bytes(req.doc)?;
                // The file name stands in for the project title in this format.
                let is_loss = |w: &&curvebook_format::ImportWarning| {
                    !(w.kind == curvebook_format::ImportWarningKind::MissingMetadata && w.source == "document")
                };
                let lost: Vec<String> = report.warnings.iter().filter(is_loss).map(format_import_or_archive_warning).collect();
                (report.bytes, report.warnings.iter().map(format_import_or_archive_warning).collect::<Vec<_>>(), lost)
            };
            if req.advanced.strict && !lost.is_empty() {
                return Err(strict_refusal(&lost, "Omit `--strict` to write the file without the listed content."));
            }
            let out_str = req.out_path.to_string_lossy();
            let _ = policy.write_guarded_bytes(&out_str, &bytes, WriteTargetKind::Export(req.format.as_str()), &WriteGuardContext::default())?;
            return Ok(ExportOutcomeSummary {
                out_path: req.out_path.to_string_lossy().into_owned(),
                format: req.format.as_str(),
                sheet_id: None,
                bytes_written: bytes.len(),
                excluded_mode: None,
                excluded_cells_count: 0,
                warnings: Vec::new(),
                export_warnings,
            });
        }

        let (artifact_req, sheet_id) = build_cli_export_request(req)?;
        let artifact = export_document_artifact(req.doc, &artifact_req, req.cancelled, "cli.export_from_document")?;

        let mut warnings: Vec<String> = artifact.warnings.iter().map(|w| format!("{}: {}", w.code, w.message)).collect();
        let mut stale_warnings: Vec<String> = Vec::new();
        if req.format.is_tabular_or_json() {
            match sheet_id.as_deref() {
                Some(sid) => {
                    if let Some(res) = req.doc.result_sheet(&SheetId::new(sid))
                        && matches!(res.status, ResultStatus::Dirty)
                    {
                        stale_warnings
                            .push(format!("pending_result_sheet: result sheet '{sid}' is pending recalculation; exported data may be stale"));
                    }
                }
                None => {
                    for res in &req.doc.result_sheets {
                        if matches!(res.status, ResultStatus::Dirty) {
                            stale_warnings.push(format!(
                                "pending_result_sheet: result sheet '{}' is pending recalculation; exported data may be stale",
                                res.id
                            ));
                        }
                    }
                }
            }
        }
        if req.advanced.strict && !stale_warnings.is_empty() {
            return Err(strict_refusal(
                &stale_warnings,
                "Recalculate pending result sheets before exporting, or omit `--strict` to allow stale data.",
            ));
        }
        warnings.extend(stale_warnings);

        let out_str = req.out_path.to_string_lossy();
        let _ = policy.write_guarded_bytes(&out_str, &artifact.bytes, WriteTargetKind::Export(req.format.as_str()), &WriteGuardContext::default())?;

        let is_delimited = matches!(req.format, ExportFormat::Document(DocumentExportFormat::Csv | DocumentExportFormat::Tsv));
        let excluded_mode = is_delimited.then(|| req.advanced.excluded_mode.unwrap_or(ExcludedExportMode::Marked).as_str());
        let excluded_cells_count =
            if is_delimited { sheet_id.as_deref().and_then(|sid| req.doc.data_sheet(&SheetId::new(sid))).map_or(0, count_excluded_cells) } else { 0 };

        Ok(ExportOutcomeSummary {
            out_path: req.out_path.to_string_lossy().into_owned(),
            format: req.format.as_str(),
            sheet_id,
            bytes_written: artifact.bytes.len(),
            excluded_mode,
            excluded_cells_count,
            warnings,
            export_warnings: Vec::new(),
        })
    })
}

fn build_cli_export_request(req: &ExportRequest<'_>) -> Result<(ExportArtifactRequest, Option<String>), CliError> {
    let ExportFormat::Document(doc_format) = req.format else {
        return Err(CliError::Runtime(format!("format `{}` is exported directly", req.format.as_str())));
    };
    let mut spec = ExportOptionsSpec::new(doc_format);
    spec.pretty = req.pretty;
    spec.dpi = Some(req.dpi.unwrap_or(DEFAULT_EXPORT_DPI));
    spec.sizing = RasterSizingPolicy::StrictLimits;
    spec.transparent_bg = req.advanced.transparent_bg;
    spec.grayscale = req.advanced.grayscale;
    spec.jpeg_quality = req.advanced.jpeg_quality;
    spec.tiff_compression = req.advanced.tiff_compression.unwrap_or(TiffCompression::Deflate);
    spec.width_px = req.advanced.width_px;
    spec.height_px = req.advanced.height_px;
    spec.pdf_color_space = req.advanced.pdf_color_space.unwrap_or(PdfColorSpace::Srgb);
    spec.svg_precision = req.advanced.svg_precision;
    spec.svg_outline_text = req.advanced.svg_outline_text;
    spec.pdf_outline_text = req.advanced.pdf_outline_text;
    spec.pdf_version = req.pdf_version;
    spec.embedded_ttf_font = req.embedded_truetype_font.map(<[u8]>::to_vec);
    spec.tab_index = req.tab_index;
    spec.tidy = false;
    spec.strict = req.advanced.strict;

    let sheet_label = match doc_format {
        DocumentExportFormat::Svg
        | DocumentExportFormat::Pdf
        | DocumentExportFormat::Emf
        | DocumentExportFormat::Png
        | DocumentExportFormat::Tiff
        | DocumentExportFormat::Jpg => {
            let id = resolve_visual_sheet_by_name_or_id(req.doc, req.sheet)?;
            let label = id.as_str().to_owned();
            spec.sheet_id = Some(id);
            Some(label)
        }
        DocumentExportFormat::Csv | DocumentExportFormat::Tsv => {
            let id = resolve_tabular_sheet_by_name_or_id(req.doc, req.sheet)?;
            let label = id.as_str().to_owned();
            spec.tidy = req.advanced.tidy.unwrap_or_else(|| req.tab_index.is_none() && req.doc.result_sheet(&id).is_some());
            if req.advanced.excluded_mode.is_some() || req.advanced.include_column_titles.is_some() {
                let mut opts = if doc_format == DocumentExportFormat::Tsv { CsvOptions::tsv() } else { CsvOptions::csv() };
                if let Some(mode) = req.advanced.excluded_mode {
                    opts.excluded_mode = mode;
                }
                if let Some(include_titles) = req.advanced.include_column_titles {
                    opts.include_column_titles = include_titles;
                }
                spec.csv_options = Some(opts);
            }
            spec.sheet_id = Some(id);
            Some(label)
        }
        DocumentExportFormat::Json => {
            let (target, label) = resolve_json_target_by_name_or_id(req.doc, req.sheet)?;
            if let ExportTarget::Explicit(id) = target {
                spec.sheet_id = Some(id);
            }
            label
        }
        DocumentExportFormat::Pptx => {
            if let Some(needle) = req.sheet {
                let id = resolve_visual_sheet_by_name_or_id(req.doc, Some(needle))?;
                let label = id.as_str().to_owned();
                spec.sheet_id = Some(id);
                Some(label)
            } else {
                None
            }
        }
        DocumentExportFormat::Docx => {
            if let Some(needle) = req.sheet {
                let found = find_sheet_id_by_name(&req.doc.graph_sheets, needle, |g| &g.id, |g| &g.title)
                    .or_else(|| find_sheet_id_by_name(&req.doc.layout_sheets, needle, |l| &l.id, |l| &l.title))
                    .or_else(|| find_sheet_id_by_name(&req.doc.result_sheets, needle, |r| &r.id, |r| r.title()));
                let id = found.ok_or_else(|| {
                    CliError::Engine(EngineError::with_code(ErrorCode::NotFound, format!("graph, layout, or result sheet `{needle}` was not found")))
                })?;
                let label = id.as_str().to_owned();
                spec.sheet_id = Some(id);
                Some(label)
            } else {
                None
            }
        }
    };
    let artifact_req = spec.into_artifact_request(req.doc, false)?;
    Ok((artifact_req, sheet_label))
}

#[cfg(test)]
fn parse_convert_args(args: &[String]) -> Result<ConvertArgs, CliError> {
    parse_export_or_convert_args(args, "convert")
}

fn parse_export_or_convert_args(args: &[String], cmd_name: &str) -> Result<ConvertArgs, CliError> {
    let mut positionals = Vec::new();
    let mut explicit_out = None;
    let mut format = None;
    let mut sheet = None;
    let mut xlsx_sheets = None;
    let mut xlsx_range = None;
    let mut xlsx_skip_rows = None;
    let mut xlsx_fill_merged = false;
    let mut xlsx_split_by_column = None;
    let mut xlsx_row_match = None;
    let mut xlsx_extract_preamble = false;
    let mut xlsx_no_header = false;
    let mut dpi = None;
    let mut pdf_version = PdfVersion::Pdf17;
    let mut ttf_font = None;
    let mut experimental = false;
    let mut advanced = AdvancedExportOptions::default();
    let mut json = false;
    let mut after_double_dash = false;
    let mut cursor = crate::FlagCursor::new(args);

    while let Some(arg) = cursor.peek() {
        if after_double_dash {
            if let Some(pos) = cursor.next_arg() {
                positionals.push(pos.to_owned());
            }
            continue;
        }
        if cursor.take_bool("--") {
            after_double_dash = true;
        } else if cursor.take_bool("--json") {
            json = true;
        } else if cursor.take_bool("--experimental") {
            experimental = true;
        } else if try_take_advanced_export_flag(&mut cursor, &mut advanced)? {
        } else if cursor.take_bool("--xlsx-fill-merged") {
            xlsx_fill_merged = true;
        } else if cursor.take_bool("--xlsx-extract-preamble") {
            xlsx_extract_preamble = true;
        } else if cursor.take_bool("--xlsx-no-header") {
            xlsx_no_header = true;
        } else if let Some(val) = cursor.take_value("--out", "--out requires an output file path")? {
            set_flag_once(&mut explicit_out, val.to_owned(), "--out / -o")?;
        } else if let Some(val) = cursor.take_value("-o", "-o requires an output file path")? {
            set_flag_once(&mut explicit_out, val.to_owned(), "--out / -o")?;
        } else if let Some(val) = cursor.take_value("--format", "--format requires an export format name")? {
            set_flag_once(&mut format, parse_export_format(val)?, "--format")?;
        } else if let Some(val) = cursor.take_value("--sheet", "--sheet requires a sheet ID or title")? {
            set_flag_once(&mut sheet, val.to_owned(), "--sheet")?;
        } else if let Some(val) = cursor.take_value("--xlsx-sheets", "--xlsx-sheets requires comma-separated worksheet names")? {
            let parsed_names: Vec<String> = val.split(',').map(|s| s.trim().to_owned()).filter(|s| !s.is_empty()).collect();
            if parsed_names.is_empty() {
                return Err(CliError::Usage(String::from("--xlsx-sheets requires at least one non-empty sheet name")));
            }
            set_flag_once(&mut xlsx_sheets, parsed_names, "--xlsx-sheets")?;
        } else if let Some(val) = cursor.take_value("--xlsx-range", "--xlsx-range requires an A1 range such as B4:M11")? {
            let trimmed = val.trim();
            if trimmed.is_empty() {
                return Err(CliError::Usage(String::from("--xlsx-range requires a non-empty A1 range")));
            }
            set_flag_once(&mut xlsx_range, trimmed.to_owned(), "--xlsx-range")?;
        } else if let Some(val) = cursor.take_value("--xlsx-skip-rows", "--xlsx-skip-rows requires a non-negative integer")? {
            let n = val
                .trim()
                .parse::<usize>()
                .map_err(|_| CliError::Usage(format!("invalid --xlsx-skip-rows `{val}` (expected a non-negative integer)")))?;
            set_flag_once(&mut xlsx_skip_rows, n, "--xlsx-skip-rows")?;
        } else if let Some(val) = cursor.take_value("--xlsx-split-by-column", "--xlsx-split-by-column requires a zero-based column index")? {
            let col = val
                .trim()
                .parse::<usize>()
                .map_err(|_| CliError::Usage(format!("invalid --xlsx-split-by-column `{val}` (expected a non-negative integer)")))?;
            set_flag_once(&mut xlsx_split_by_column, col, "--xlsx-split-by-column")?;
        } else if let Some(val) = cursor.take_value("--xlsx-row-match", "--xlsx-row-match requires `<col>=<value>`")? {
            let Some((col_raw, eq_raw)) = val.split_once('=') else {
                return Err(CliError::Usage(format!("invalid --xlsx-row-match `{val}` (expected `<col>=<value>`)")));
            };
            let column = col_raw
                .trim()
                .parse::<usize>()
                .map_err(|_| CliError::Usage(format!("invalid --xlsx-row-match column `{col_raw}` (expected a non-negative integer)")))?;
            set_flag_once(&mut xlsx_row_match, ColumnEqualsFilter::new(column, eq_raw.trim()), "--xlsx-row-match")?;
        } else if let Some(val) = cursor.take_value("--dpi", "--dpi requires an integer in 18..=2400")? {
            set_flag_once(&mut dpi, parse_dpi_value(val)?, "--dpi")?;
        } else if let Some(val) = cursor.take_value("--pdf-version", "--pdf-version requires `1.4` or `1.7`")? {
            if advanced.pdf_version_explicit {
                return Err(CliError::Usage(String::from("duplicate flag `--pdf-version`")));
            }
            pdf_version = parse_pdf_version(val)?;
            advanced.pdf_version_explicit = true;
        } else if let Some(val) = cursor.take_value("--ttf-font", "--ttf-font requires a TrueType font file path")? {
            if val.trim().is_empty() {
                return Err(CliError::Usage(String::from("--ttf-font requires a non-empty font file path")));
            }
            set_flag_once(&mut ttf_font, val.to_owned(), "--ttf-font")?;
        } else if arg.starts_with('-') {
            return Err(CliError::Usage(format!("unknown flag `{arg}` for `{cmd_name}`")));
        } else if let Some(pos) = cursor.next_arg() {
            positionals.push(pos.to_owned());
        }
    }

    let (input_path, output_path) = resolve_io_positionals(&mut positionals, explicit_out, cmd_name)?;
    Ok(ConvertArgs {
        input_path,
        output_path,
        format,
        sheet,
        xlsx_sheets,
        xlsx_range,
        xlsx_skip_rows,
        xlsx_fill_merged,
        xlsx_split_by_column,
        xlsx_row_match,
        xlsx_extract_preamble,
        xlsx_no_header,
        dpi,
        pdf_version,
        ttf_font,
        experimental,
        advanced,
        json,
    })
}

fn resolve_io_positionals(positionals: &mut Vec<String>, explicit_out: Option<String>, cmd_name: &str) -> Result<(String, String), CliError> {
    if let Some(out) = explicit_out {
        if positionals.len() != 1 {
            return Err(CliError::Usage(format!(
                "usage: curvebook-cli {cmd_name} <in> --out <out> [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--json]"
            )));
        }
        let Some(input) = positionals.pop() else {
            return Err(CliError::Usage(String::from("missing <in> argument")));
        };
        return Ok((input, out));
    }

    if positionals.len() != 2 {
        return Err(CliError::Usage(format!(
            "usage: curvebook-cli {cmd_name} <in> <out> [--format <fmt>] [--sheet <id>] [--dpi <u16>] [--pdf-version <1.4|1.7>] [--ttf-font <path>] [--json]"
        )));
    }
    let Some(output_path) = positionals.pop() else {
        return Err(CliError::Usage(String::from("missing <out> argument")));
    };
    let Some(input_path) = positionals.pop() else {
        return Err(CliError::Usage(String::from("missing <in> argument")));
    };
    Ok((input_path, output_path))
}

fn parse_dpi_value(raw: &str) -> Result<u16, CliError> {
    services::parse_dpi_str(raw).map_err(|err| CliError::Usage(err.message().to_owned()))
}

fn set_flag_once<T>(slot: &mut Option<T>, value: T, flag: &str) -> Result<(), CliError> {
    if slot.is_some() {
        return Err(CliError::Usage(format!("duplicate flag `{flag}`")));
    }
    *slot = Some(value);
    Ok(())
}

fn try_take_advanced_export_flag(cursor: &mut crate::FlagCursor<'_>, advanced: &mut AdvancedExportOptions) -> Result<bool, CliError> {
    if cursor.take_bool("--transparent-bg") {
        advanced.transparent_bg = true;
    } else if cursor.take_bool("--grayscale") {
        advanced.grayscale = true;
    } else if cursor.take_bool("--svg-outline-text") {
        advanced.svg_outline_text = true;
    } else if cursor.take_bool("--pdf-outline-text") {
        advanced.pdf_outline_text = true;
    } else if cursor.take_bool("--tidy") {
        set_flag_once(&mut advanced.tidy, true, "--tidy / --no-tidy")?;
    } else if cursor.take_bool("--no-tidy") {
        set_flag_once(&mut advanced.tidy, false, "--tidy / --no-tidy")?;
    } else if cursor.take_bool("--include-column-titles") {
        set_flag_once(&mut advanced.include_column_titles, true, "--include-column-titles / --no-column-titles")?;
    } else if cursor.take_bool("--no-column-titles") {
        set_flag_once(&mut advanced.include_column_titles, false, "--include-column-titles / --no-column-titles")?;
    } else if let Some(val) = cursor.take_value("--excluded-mode", "--excluded-mode requires `marked`, `blank`, or `plain_value`")? {
        let mode = ExcludedExportMode::parse_str(val)
            .ok_or_else(|| CliError::Usage(format!("invalid --excluded-mode `{val}` (expected `marked`, `blank`, or `plain_value`)")))?;
        set_flag_once(&mut advanced.excluded_mode, mode, "--excluded-mode")?;
    } else if cursor.take_bool("--strict") {
        advanced.strict = true;
    } else if let Some(val) = cursor.take_value("--jpeg-quality", "--jpeg-quality requires an integer in 1..=100")? {
        let q = val
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|&v| (1..=100).contains(&v))
            .ok_or_else(|| CliError::Usage(format!("invalid --jpeg-quality `{val}` (expected an integer in 1..=100)")))?;
        set_flag_once(&mut advanced.jpeg_quality, q, "--jpeg-quality")?;
    } else if let Some(val) = cursor.take_value("--tiff-compression", "--tiff-compression requires `none`, `deflate`, or `lzw`")? {
        set_flag_once(&mut advanced.tiff_compression, parse_tiff_compression(val)?, "--tiff-compression")?;
    } else if let Some(val) = cursor.take_value("--width-px", "--width-px requires a positive integer pixel width")? {
        let w = val
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&v| (1..=MAX_RASTER_DIM_PX).contains(&v))
            .ok_or_else(|| CliError::Usage(format!("invalid --width-px `{val}` (expected an integer in 1..={MAX_RASTER_DIM_PX})")))?;
        set_flag_once(&mut advanced.width_px, w, "--width-px")?;
    } else if let Some(val) = cursor.take_value("--height-px", "--height-px requires a positive integer pixel height")? {
        let h = val
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|&v| (1..=MAX_RASTER_DIM_PX).contains(&v))
            .ok_or_else(|| CliError::Usage(format!("invalid --height-px `{val}` (expected an integer in 1..={MAX_RASTER_DIM_PX})")))?;
        set_flag_once(&mut advanced.height_px, h, "--height-px")?;
    } else if let Some(val) = cursor.take_value("--pdf-color-space", "--pdf-color-space requires `srgb`, `rgb`, `cmyk`, `grayscale`, or `gray`")? {
        set_flag_once(&mut advanced.pdf_color_space, parse_pdf_color_space(val)?, "--pdf-color-space")?;
    } else if let Some(val) = cursor.take_value("--svg-precision", "--svg-precision requires an integer in 1..=8")? {
        let p = val
            .trim()
            .parse::<u8>()
            .ok()
            .filter(|&v| (1..=8).contains(&v))
            .ok_or_else(|| CliError::Usage(format!("invalid --svg-precision `{val}` (expected an integer in 1..=8)")))?;
        set_flag_once(&mut advanced.svg_precision, p, "--svg-precision")?;
    } else {
        return Ok(false);
    }
    Ok(true)
}

fn recalculate_dirty_for_export(
    doc: &mut ProjectDocument,
    recalc_seeds: &[SheetId],
    format: ExportFormat,
    budget: &crate::cmd_run_batch::RunBudget,
    warnings: &mut Vec<String>,
) -> Result<(), CliError> {
    if recalc_seeds.is_empty() {
        return Ok(());
    }
    budget.check()?;
    let _watchdog = budget.start_deadline_watchdog();
    match curvebook_engine::dag::recalculate_dirty_with_report_cancellable(doc, recalc_seeds, Some(&budget.cancelled)) {
        Ok(report) => {
            budget.check()?;
            if !report.failed_result_sheets.is_empty() {
                let failed = report.failed_result_sheets.iter().map(SheetId::as_str).collect::<Vec<_>>().join(", ");
                warnings.push(format!(
                    "failed_recalculation: recalculated pending analyses before export; {} failed ({failed})",
                    report.failed_result_sheets.len()
                ));
            }
            Ok(())
        }
        Err(err) if err.code == curvebook_doc::ErrorCode::Cancelled => Err(CliError::Engine(err)),
        Err(err) => {
            budget.check()?;
            warnings.push(recalculation_failed_warning(format, &err));
            Ok(())
        }
    }
}

#[cfg(test)]
#[path = "cmd_convert_tests.rs"]
mod tests;
