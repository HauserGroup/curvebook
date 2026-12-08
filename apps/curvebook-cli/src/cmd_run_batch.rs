//! `curvebook-cli run <script>` and `curvebook-cli batch <manifest>` execution runners.

use std::io::Read as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;

use curvebook_doc::{ErrorCode, ProjectDocument, ResultStatus};
use curvebook_engine::cmd::Caller;
use curvebook_engine::{EngineError, ExternalPathPolicy, Session};
use curvebook_format::schemas::{BATCH_MANIFEST_COMMAND_KEYS, BATCH_MANIFEST_EXPORT_KEYS, BATCH_MANIFEST_INPUT_KEYS, BATCH_MANIFEST_ROOT_KEYS};
use curvebook_format::{
    BATCH_SCHEMA_V1, FormatError, MAX_ARCHIVE_FILE_BYTES, MAX_CSV_FILE_BYTES, instantiate_template_bytes, validate_batch_manifest_version,
};
use curvebook_pdf::PdfVersion;
use curvebook_platform::PlatformError;
use serde_json::{Map, Value, json};

use crate::cmd_convert::{
    ExportFormat, ExportRequest, MAX_RASTER_DPI, MIN_RASTER_DPI, detect_export_format_from_path, load_project_from_path, parse_export_format,
    parse_pdf_version,
};
use crate::error::CliError;
use crate::sandbox::{PathResolver, WorkdirGuard};

const MAX_SCRIPT_FILE_BYTES: usize = 64 * 1024 * 1024;

struct RunnerArgs {
    source_path: String,
    workdir: Option<String>,
    json: bool,
}

#[derive(Debug, Clone)]
struct ParsedCommand {
    index: usize,
    id: Option<Value>,
    cmd: String,
    params: Value,
}

struct BatchInputSpec {
    csv_path: PathBuf,
    sheet: Option<String>,
    kind: Option<String>,
    subcolumn_mode: Option<String>,
    delimiter: Option<String>,
    decimal_separator: Option<String>,
}

struct BatchExportSpec {
    out_path: PathBuf,
    format: ExportFormat,
    sheet: Option<String>,
    dpi: Option<u16>,
    pretty: bool,
    experimental: bool,
    tab_index: Option<usize>,
    pdf_version: PdfVersion,
    ttf_font_path: Option<PathBuf>,
}

struct ParsedManifest {
    template_path: Option<PathBuf>,
    project_path: Option<PathBuf>,
    inputs: Vec<BatchInputSpec>,
    commands: Vec<ParsedCommand>,
    exports: Vec<BatchExportSpec>,
    warnings: Vec<String>,
}

struct ExecutedCommands {
    results: Vec<Value>,
    warnings: Vec<String>,
}

fn push_unique_warning(out: &mut Vec<String>, warning: String) {
    if !out.contains(&warning) {
        out.push(warning);
    }
}

/// Execute `curvebook-cli run <script> [--workdir <dir>] [--json]`.
pub fn run_script(args: &[String]) -> Result<(), CliError> {
    crate::cmd_convert::run_guarded_cli("cli.run", || {
        let parsed = parse_runner_args(args, "usage: curvebook-cli run <script> [--workdir <dir>] [--json]")?;
        let resolver = build_resolver(parsed.workdir.as_deref(), Path::new("."))?;
        let raw_text = read_text_source(&parsed.source_path)?;
        let commands = parse_script_commands(&raw_text, &resolver)?;

        let mut session = Session::new();
        if let Some(dir) = parsed.workdir.as_deref() {
            session.set_path_policy(ExternalPathPolicy::workdir(Path::new(dir))?);
        }
        let executed = execute_commands(&mut session, &commands)?;
        ensure_no_failed_result_sheets(session.document())?;

        if parsed.json {
            let mut payload = json!({
                "ok": true,
                "script": parsed.source_path,
                "commands_executed": executed.results.len(),
                "total_sheets": session.document().total_sheet_count(),
                "results": executed.results,
            });
            if !executed.warnings.is_empty()
                && let Some(obj) = payload.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(executed.warnings));
            }
            let text = serde_json::to_string_pretty(&payload).map_err(|err| CliError::Runtime(format!("JSON serialization failed: {err}")))?;
            println!("{text}");
        } else {
            println!("executed {} command(s) cleanly (sheets: {})", executed.results.len(), session.document().total_sheet_count());
        }
        Ok(())
    })
}

/// Execute `curvebook-cli batch <manifest> [--workdir <dir>] [--json]`.
pub fn run_batch(args: &[String]) -> Result<(), CliError> {
    crate::cmd_convert::run_guarded_cli("cli.batch", || {
        let parsed = parse_runner_args(args, "usage: curvebook-cli batch <manifest> [--workdir <dir>] [--json]")?;
        let manifest_base = if parsed.source_path == "-" {
            Path::new(".").to_path_buf()
        } else {
            Path::new(&parsed.source_path).parent().filter(|p| !p.as_os_str().is_empty()).unwrap_or_else(|| Path::new(".")).to_path_buf()
        };
        let resolver = build_resolver(parsed.workdir.as_deref(), &manifest_base)?;
        let raw_text = read_text_source(&parsed.source_path)?;
        let manifest = parse_batch_manifest(&raw_text, &resolver)?;
        let mut all_warnings = Vec::new();
        for w in &manifest.warnings {
            eprintln!("warning: {w}");
            push_unique_warning(&mut all_warnings, w.clone());
        }

        let (mut session, base_warnings) = open_manifest_base_session(&manifest, &resolver)?;
        for w in base_warnings {
            eprintln!("warning: {w}");
            push_unique_warning(&mut all_warnings, w);
        }
        session.set_path_policy(resolver.to_engine_policy());
        let input_warnings = load_manifest_inputs(&mut session, &manifest.inputs, &resolver)?;
        for w in input_warnings {
            eprintln!("warning: {w}");
            push_unique_warning(&mut all_warnings, w);
        }
        let executed = execute_commands(&mut session, &manifest.commands)?;
        for w in executed.warnings {
            push_unique_warning(&mut all_warnings, w);
        }
        session.recalculate_all()?;
        ensure_no_failed_result_sheets(session.document())?;

        let mut export_summaries = Vec::with_capacity(manifest.exports.len());
        for exp in &manifest.exports {
            let ttf_font_bytes = exp
                .ttf_font_path
                .as_deref()
                .map(|font_path| {
                    let raw = font_path.to_string_lossy();
                    curvebook_engine::services::load_validated_ttf_font(session.path_policy(), &raw).map_err(CliError::from)
                })
                .transpose()?;
            let summary = crate::cmd_convert::export_from_document_with_policy(
                &ExportRequest {
                    doc: session.document(),
                    out_path: &exp.out_path,
                    format: exp.format,
                    sheet: exp.sheet.as_deref(),
                    dpi: exp.dpi,
                    pretty: exp.pretty,
                    tab_index: exp.tab_index,
                    pdf_version: exp.pdf_version,
                    embedded_truetype_font: ttf_font_bytes.as_deref(),
                    experimental: exp.experimental,
                },
                session.path_policy(),
            )?;
            if !parsed.json {
                for w in &summary.warnings {
                    eprintln!("warning: {w}");
                }
            }
            for w in &summary.export_warnings {
                push_unique_warning(&mut all_warnings, w.clone());
            }
            let mut export_json = json!({
                "out": summary.out_path,
                "format": summary.format,
                "sheet_id": summary.sheet_id,
                "bytes_written": summary.bytes_written,
                "figure_warnings": summary.warnings,
            });
            if !summary.export_warnings.is_empty()
                && let Some(obj) = export_json.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(summary.export_warnings));
            }
            export_summaries.push(export_json);
        }

        if parsed.json {
            let mut payload = json!({
                "ok": true,
                "schema": BATCH_SCHEMA_V1,
                "manifest": parsed.source_path,
                "inputs_loaded": manifest.inputs.len(),
                "commands_executed": executed.results.len(),
                "exports_written": export_summaries.len(),
                "exports": export_summaries,
                "results": executed.results,
            });
            if !all_warnings.is_empty()
                && let Some(obj) = payload.as_object_mut()
            {
                obj.insert(String::from("warnings"), json!(all_warnings));
            }
            let text = serde_json::to_string_pretty(&payload).map_err(|err| CliError::Runtime(format!("JSON serialization failed: {err}")))?;
            println!("{text}");
        } else {
            println!(
                "batch completed: {} input(s), {} command(s), {} export(s)",
                manifest.inputs.len(),
                executed.results.len(),
                export_summaries.len()
            );
        }
        Ok(())
    })
}

fn ensure_no_failed_result_sheets(doc: &ProjectDocument) -> Result<(), CliError> {
    let mut failed_entries = Vec::new();
    let mut descriptions = Vec::new();
    let mut first_code: Option<ErrorCode> = None;

    for rs in &doc.result_sheets {
        if let ResultStatus::Failed { code, message } = &rs.status {
            if first_code.is_none() {
                first_code = Some(*code);
            }
            let title = rs.title();
            let label = if title.is_empty() { rs.id.to_string() } else { format!("{title} ({})", rs.id) };
            descriptions.push(format!("{label}: [{}] {message}", code.as_str()));
            failed_entries.push(json!({
                "sheet_id": rs.id.to_string(),
                "title": title,
                "code": code.as_str(),
                "message": message,
            }));
        }
    }

    if descriptions.is_empty() {
        return Ok(());
    }

    // Batch failures must always map to exit code 1 (`EXIT_RUNTIME`); Cancelled/PathEscape would otherwise map to 130/2.
    let outer_code = match first_code {
        Some(ErrorCode::Cancelled | ErrorCode::PathEscape) | None => ErrorCode::SolverFailed,
        Some(code) => code,
    };
    let err =
        EngineError::with_code(outer_code, format!("batch failed with {} failed result sheet(s): {}", descriptions.len(), descriptions.join("; ")))
            .with_remediation("Fix the input data, column types, or analysis settings for the failed result sheet(s) before exporting.")
            .with_details(json!({
                "failed_count": failed_entries.len(),
                "failed_result_sheets": failed_entries,
            }));
    Err(CliError::Engine(err))
}

fn build_resolver(workdir: Option<&str>, fallback_base: &Path) -> Result<PathResolver, CliError> {
    match workdir {
        Some(dir) => Ok(PathResolver::Sandboxed(WorkdirGuard::new(Path::new(dir))?)),
        None => Ok(PathResolver::Unconstrained { base_dir: fallback_base.to_path_buf() }),
    }
}

fn read_text_source(source: &str) -> Result<String, CliError> {
    if source == "-" {
        let mut bytes = Vec::new();
        let cap = (MAX_SCRIPT_FILE_BYTES as u64).saturating_add(1);
        std::io::stdin().take(cap).read_to_end(&mut bytes).map_err(|err| CliError::Runtime(format!("failed to read stdin: {err}")))?;
        if bytes.len() > MAX_SCRIPT_FILE_BYTES {
            return Err(CliError::from(PlatformError::FileTooLarge {
                path: String::from("<stdin>"),
                actual_bytes: None,
                limit_bytes: MAX_SCRIPT_FILE_BYTES,
            }));
        }
        return String::from_utf8(bytes).map_err(|err| CliError::Runtime(format!("failed to read stdin as UTF-8: {err}")));
    }
    curvebook_platform::fs::read_regular_file_utf8(Path::new(source), MAX_SCRIPT_FILE_BYTES).map_err(|err| match err {
        PlatformError::FileTooLarge { .. } => CliError::from(err),
        other => CliError::Runtime(format!("failed to read `{source}`: {other}")),
    })
}

fn parse_script_commands(raw_text: &str, resolver: &PathResolver) -> Result<Vec<ParsedCommand>, CliError> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        let arr: Vec<Value> = serde_json::from_str(trimmed).map_err(|err| CliError::Schema(format!("invalid JSON command array: {err}")))?;
        return arr.into_iter().enumerate().map(|(idx, val)| parse_command_value(idx, val, resolver)).collect();
    }

    let mut out = Vec::new();
    for (line_idx, raw_line) in raw_text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let val: Value = serde_json::from_str(line).map_err(|err| CliError::Schema(format!("line {}: invalid JSON command: {err}", line_idx + 1)))?;
        out.push(parse_command_value(line_idx, val, resolver)?);
    }
    Ok(out)
}

fn parse_command_value(index: usize, val: Value, resolver: &PathResolver) -> Result<ParsedCommand, CliError> {
    let line_label = index + 1;
    let Value::Object(mut map) = val else {
        return Err(CliError::Schema(format!("command #{line_label} must be a JSON object")));
    };
    reject_unknown_keys(&map, BATCH_MANIFEST_COMMAND_KEYS, &format!("command #{line_label}"))?;

    let cmd = extract_cmd_name(&map, line_label)?;
    let id = map.remove("id");
    let mut params = match map.remove("params") {
        None | Some(Value::Null) => Value::Object(Map::new()),
        Some(obj @ Value::Object(_)) => obj,
        Some(_) => return Err(CliError::Schema(format!("command #{line_label} (`{cmd}`) `params` must be an object"))),
    };

    resolver.sanitize_params(&mut params)?;
    Ok(ParsedCommand { index, id, cmd, params })
}

fn extract_cmd_name(map: &Map<String, Value>, line_label: usize) -> Result<String, CliError> {
    for key in ["cmd", "command", "method"] {
        if let Some(val) = map.get(key) {
            let Some(name) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Err(CliError::Schema(format!("command #{line_label} `{key}` must be a non-empty string")));
            };
            return Ok(name.to_owned());
        }
    }
    Err(CliError::Schema(format!("command #{line_label} must contain `cmd`, `command`, or `method`")))
}

fn parse_batch_manifest(raw_text: &str, resolver: &PathResolver) -> Result<ParsedManifest, CliError> {
    let mut val: Value = serde_json::from_str(raw_text).map_err(|err| CliError::Schema(format!("invalid manifest JSON: {err}")))?;
    if !val.is_object() {
        return Err(CliError::Schema(String::from("batch manifest root must be a JSON object")));
    }

    validate_batch_manifest_version(&val).map_err(|err| match err {
        FormatError::UnsupportedSchemaVersion { version, max_supported } => CliError::Schema(format!(
            "unsupported batch manifest schema version {version} (max supported: {max_supported}; expected `{BATCH_SCHEMA_V1}`)"
        )),
        FormatError::UnsupportedFormat { reason } | FormatError::Json(reason) => CliError::Schema(reason),
        other => CliError::Schema(other.to_string()),
    })?;

    let warnings = curvebook_format::normalize_batch_manifest_v1_with_warnings(&mut val).map_err(|err| CliError::Schema(err.to_string()))?;
    let Some(obj) = val.as_object() else {
        return Err(CliError::Schema(String::from("batch manifest root must be a JSON object")));
    };
    reject_unknown_keys(obj, BATCH_MANIFEST_ROOT_KEYS, "manifest")?;

    let template_path = parse_optional_resolved_path(obj, "template", resolver)?;
    let project_path = parse_optional_resolved_path(obj, "project", resolver)?;
    if template_path.is_some() && project_path.is_some() {
        return Err(CliError::Schema(String::from("manifest cannot specify both `template` and `project`")));
    }

    let inputs = parse_manifest_inputs(obj.get("inputs"), resolver)?;
    let commands = parse_manifest_commands(obj.get("commands"), resolver)?;
    let exports = parse_manifest_exports(obj.get("exports"), resolver)?;

    Ok(ParsedManifest { template_path, project_path, inputs, commands, exports, warnings })
}

fn parse_optional_resolved_path(obj: &Map<String, Value>, key: &str, resolver: &PathResolver) -> Result<Option<PathBuf>, CliError> {
    let Some(val) = obj.get(key) else {
        return Ok(None);
    };
    if val.is_null() {
        return Ok(None);
    }
    let Some(raw) = val.as_str() else {
        return Err(CliError::Schema(format!("manifest `{key}` must be a string path")));
    };
    Ok(Some(resolver.resolve(raw)?))
}

fn parse_manifest_inputs(val: Option<&Value>, resolver: &PathResolver) -> Result<Vec<BatchInputSpec>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(CliError::Schema(String::from("manifest `inputs` must be an array")));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let context = format!("manifest `inputs[{idx}]`");
        let Some(obj) = item.as_object() else {
            return Err(CliError::Schema(format!("{context} must be an object")));
        };
        reject_unknown_keys(obj, BATCH_MANIFEST_INPUT_KEYS, &context)?;
        let raw_path = opt_obj_str(obj, &["csv", "tsv", "path", "file"], &context)?
            .ok_or_else(|| CliError::Schema(format!("{context} requires a string `csv` (or `path`) field")))?;
        let csv_path = resolver.resolve(raw_path)?;
        out.push(BatchInputSpec {
            csv_path,
            sheet: opt_obj_str(obj, &["sheet", "sheet_id", "sheetId"], &context)?.map(str::to_owned),
            kind: opt_obj_str(obj, &["kind", "table_kind", "tableKind"], &context)?.map(str::to_owned),
            subcolumn_mode: opt_obj_str(obj, &["subcolumn_mode", "subcolumnMode"], &context)?.map(str::to_owned),
            delimiter: opt_obj_str(obj, &["delimiter"], &context)?.map(str::to_owned),
            decimal_separator: opt_obj_str(obj, &["decimal_separator", "decimalSeparator"], &context)?.map(str::to_owned),
        });
    }
    Ok(out)
}

fn parse_manifest_commands(val: Option<&Value>, resolver: &PathResolver) -> Result<Vec<ParsedCommand>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(CliError::Schema(String::from("manifest `commands` must be an array")));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        let Some(obj) = item.as_object() else {
            return Err(CliError::Schema(format!("command #{} must be a JSON object", idx + 1)));
        };
        reject_unknown_keys(obj, BATCH_MANIFEST_COMMAND_KEYS, &format!("manifest `commands[{idx}]`"))?;
        out.push(parse_command_value(idx, item.clone(), resolver)?);
    }
    Ok(out)
}

fn parse_manifest_exports(val: Option<&Value>, resolver: &PathResolver) -> Result<Vec<BatchExportSpec>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(CliError::Schema(String::from("manifest `exports` must be an array")));
    };
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.iter().enumerate() {
        out.push(parse_single_export_entry(idx, item, resolver)?);
    }
    Ok(out)
}

fn parse_single_export_entry(idx: usize, item: &Value, resolver: &PathResolver) -> Result<BatchExportSpec, CliError> {
    let context = format!("manifest `exports[{idx}]`");
    let Some(obj) = item.as_object() else {
        return Err(CliError::Schema(format!("{context} must be an object")));
    };
    reject_unknown_keys(obj, BATCH_MANIFEST_EXPORT_KEYS, &context)?;
    let raw_out =
        opt_obj_str(obj, &["out", "path"], &context)?.ok_or_else(|| CliError::Schema(format!("{context} requires string `out` (or `path`)")))?;
    let out_path = resolver.resolve(raw_out)?;
    let format = match obj.get("format") {
        Some(Value::String(s)) => parse_export_format(s).map_err(cli_error_as_schema)?,
        None | Some(Value::Null) => detect_export_format_from_path(&out_path).map_err(cli_error_as_schema)?,
        Some(_) => return Err(CliError::Schema(format!("manifest `exports[{idx}].format` must be a string"))),
    };
    let dpi = parse_export_dpi(idx, obj.get("dpi"))?;
    let pretty = parse_export_pretty(idx, obj.get("pretty"))?;
    let experimental = parse_export_experimental(idx, obj.get("experimental"))?;
    let tab_index = parse_export_tab_index(idx, obj.get("tab_index").or_else(|| obj.get("tabIndex")))?;
    let pdf_version = parse_export_pdf_version(idx, obj.get("pdf_version").or_else(|| obj.get("pdfVersion")))?;
    let ttf_font_path = parse_export_ttf_font(idx, obj.get("ttf_font").or_else(|| obj.get("ttfFont")), resolver)?;

    Ok(BatchExportSpec {
        out_path,
        format,
        sheet: opt_obj_str(obj, &["sheet", "sheet_id", "sheetId"], &context)?.map(str::to_owned),
        dpi,
        pretty,
        experimental,
        tab_index,
        pdf_version,
        ttf_font_path,
    })
}

fn parse_export_experimental(idx: usize, val: Option<&Value>) -> Result<bool, CliError> {
    match val {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].experimental` must be a boolean"))),
    }
}

fn parse_export_pretty(idx: usize, val: Option<&Value>) -> Result<bool, CliError> {
    match val {
        None | Some(Value::Null) => Ok(true),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].pretty` must be a boolean"))),
    }
}

fn parse_export_dpi(idx: usize, val: Option<&Value>) -> Result<Option<u16>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let raw_u64 = n.as_u64().ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].dpi` must be a positive integer")))?;
            let val_u16 = u16::try_from(raw_u64)
                .ok()
                .filter(|&d| (MIN_RASTER_DPI..=MAX_RASTER_DPI).contains(&d))
                .ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].dpi` out of range ({MIN_RASTER_DPI}..={MAX_RASTER_DPI})")))?;
            Ok(Some(val_u16))
        }
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].dpi` must be an integer"))),
    }
}

fn parse_export_tab_index(idx: usize, val: Option<&Value>) -> Result<Option<usize>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let raw_u64 = n.as_u64().ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].tab_index` must be an integer")))?;
            let idx_val = usize::try_from(raw_u64).map_err(|_| CliError::Schema(format!("manifest `exports[{idx}].tab_index` out of bounds")))?;
            Ok(Some(idx_val))
        }
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].tab_index` must be an integer"))),
    }
}

fn parse_export_pdf_version(idx: usize, val: Option<&Value>) -> Result<PdfVersion, CliError> {
    match val {
        None | Some(Value::Null) => Ok(PdfVersion::Pdf17),
        Some(Value::String(s)) => parse_pdf_version(s).map_err(cli_error_as_schema),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].pdf_version` must be a string (`1.4` or `1.7`)"))),
    }
}

fn parse_export_ttf_font(idx: usize, val: Option<&Value>, resolver: &PathResolver) -> Result<Option<PathBuf>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(raw)) => Ok(Some(resolver.resolve(raw)?)),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].ttf_font` must be a string path"))),
    }
}

fn open_manifest_base_session(manifest: &ParsedManifest, resolver: &PathResolver) -> Result<(Session, Vec<String>), CliError> {
    if let Some(tpl_path) = &manifest.template_path {
        let bytes = resolver.read_regular_file_bytes(tpl_path, MAX_ARCHIVE_FILE_BYTES, "template")?;
        let doc = instantiate_template_bytes(&bytes, None)?;
        return Ok((Session::from_document(doc), Vec::new()));
    }
    if let Some(proj_path) = &manifest.project_path {
        if let PathResolver::Sandboxed(guard) = resolver {
            let raw = proj_path.to_string_lossy();
            let is_unpacked = curvebook_engine::services::is_unpacked_project_path(proj_path)
                || guard.inner().open_dir(&raw).ok().is_some_and(|d| curvebook_format::is_unpacked_project_dir_in(&d));
            if is_unpacked {
                let dir = guard.inner().open_dir(&raw).map_err(CliError::from)?;
                let (doc, warnings) = curvebook_format::open_project_unpacked_dir_in_with_warnings(&dir)?;
                return Ok((Session::from_document(doc), warnings));
            }
            let bytes = resolver.read_regular_file_bytes(proj_path, MAX_ARCHIVE_FILE_BYTES, "project")?;
            let (doc, warnings) = curvebook_format::open_project_bytes_with_warnings(&bytes)?;
            return Ok((Session::from_document(doc), warnings));
        }
        let (loaded, _bytes) = load_project_from_path(proj_path, false)?;
        return Ok((Session::from_document(loaded.doc), loaded.warnings));
    }
    Ok((Session::new(), Vec::new()))
}

fn load_manifest_inputs(session: &mut Session, inputs: &[BatchInputSpec], resolver: &PathResolver) -> Result<Vec<String>, CliError> {
    let cancelled = AtomicBool::new(false);
    let mut warnings = Vec::new();
    for (idx, input) in inputs.iter().enumerate() {
        let raw_bytes = resolver.read_regular_file_bytes(&input.csv_path, MAX_CSV_FILE_BYTES, "input")?;
        let csv_text = curvebook_format::decode_delimited_text_bytes(&raw_bytes, &input.csv_path.display().to_string())?;

        let matched_sheet_id = resolve_existing_data_sheet_id(session.document(), input.sheet.as_deref());
        let target_sheet_id = matched_sheet_id.clone().or_else(|| input.sheet.clone()).unwrap_or_else(|| format!("data_{}", idx + 1));

        let mut params = Map::new();
        params.insert(String::from("csv"), Value::String(csv_text));
        params.insert(String::from("sheet_id"), Value::String(target_sheet_id));
        params.insert(String::from("replace"), Value::Bool(matched_sheet_id.is_some()));
        if let Some(kind) = &input.kind {
            params.insert(String::from("archetype"), Value::String(kind.clone()));
        } else if matched_sheet_id.is_none() {
            params.insert(String::from("archetype"), Value::String(String::from("xy")));
        }
        if let Some(mode) = &input.subcolumn_mode {
            params.insert(String::from("subcolumn_mode"), Value::String(mode.clone()));
        }
        if let Some(delim) = &input.delimiter {
            params.insert(String::from("delimiter"), Value::String(delim.clone()));
        }
        if let Some(dec) = &input.decimal_separator {
            params.insert(String::from("decimal_separator"), Value::String(dec.clone()));
        }

        let outcome = session.execute_with_caller("table.importCsv", Value::Object(params), Caller::Cli, &cancelled)?;
        for w in outcome.warnings {
            push_unique_warning(&mut warnings, w);
        }
    }
    Ok(warnings)
}

fn resolve_existing_data_sheet_id(doc: &ProjectDocument, sheet: Option<&str>) -> Option<String> {
    let needle = sheet?;
    doc.data_sheets
        .iter()
        .find(|d| d.id.as_str() == needle)
        .or_else(|| doc.data_sheets.iter().find(|d| d.title == needle))
        .or_else(|| doc.data_sheets.iter().find(|d| d.title.eq_ignore_ascii_case(needle)))
        .map(|d| d.id.as_str().to_owned())
}

fn execute_commands(session: &mut Session, commands: &[ParsedCommand]) -> Result<ExecutedCommands, CliError> {
    let mut results = Vec::with_capacity(commands.len());
    let mut warnings = Vec::new();
    for entry in commands {
        let mut params = entry.params.clone();
        apply_command_convenience_defaults(session.document(), &entry.cmd, &mut params);
        let cancelled = AtomicBool::new(false);
        let outcome = session.execute_with_caller(&entry.cmd, params, Caller::Cli, &cancelled)?;
        for w in &outcome.warnings {
            eprintln!("warning: {w}");
            push_unique_warning(&mut warnings, w.clone());
        }
        let mut entry_json = json!({
            "index": entry.index,
            "id": entry.id,
            "cmd": entry.cmd,
            "mutated": outcome.mutated,
            "message": outcome.message,
            "result": outcome.payload,
        });
        if !outcome.warnings.is_empty()
            && let Some(obj) = entry_json.as_object_mut()
        {
            obj.insert(String::from("warnings"), json!(outcome.warnings));
        }
        results.push(entry_json);
    }
    Ok(ExecutedCommands { results, warnings })
}

fn apply_command_convenience_defaults(doc: &ProjectDocument, cmd: &str, params: &mut Value) {
    if (cmd == "info.setConstant" || cmd == "info.setNotes" || cmd == "info.removeConstant")
        && let Some(obj) = params.as_object_mut()
    {
        let has_sheet = obj.contains_key("sheet_id") || obj.contains_key("sheetId") || obj.contains_key("info_sheet_id") || obj.contains_key("id");
        if !has_sheet && let [only_info] = doc.info_sheets.as_slice() {
            obj.insert(String::from("sheet_id"), Value::String(only_info.id.as_str().to_owned()));
        }
    }
}

fn reject_unknown_keys(obj: &Map<String, Value>, allowed: &[&str], context: &str) -> Result<(), CliError> {
    for key in obj.keys() {
        if !allowed.contains(&key.as_str()) {
            let hint = match (context, key.as_str()) {
                (ctx, "mode") if ctx.starts_with("manifest `inputs[") => {
                    " (sheet replacement is automatic when `sheet` matches an existing sheet by ID or title)"
                }
                (ctx, "kind") if ctx.starts_with("manifest `exports[") => {
                    " (use `format` with `curvebook`, `curvebook.d`, `pzfx`, `svg`, `pdf`, `emf`, `png`, `tiff`, `csv`, `tsv`, or `json`)"
                }
                _ => "",
            };
            return Err(CliError::Schema(format!("{context} contains unknown field `{key}`{hint}")));
        }
    }
    Ok(())
}

fn cli_error_as_schema(err: CliError) -> CliError {
    match err {
        CliError::Usage(msg) | CliError::Schema(msg) => CliError::Schema(msg),
        other => other,
    }
}

fn opt_obj_str<'a>(obj: &'a Map<String, Value>, keys: &[&str], context: &str) -> Result<Option<&'a str>, CliError> {
    for key in keys {
        if let Some(val) = obj.get(*key) {
            match val {
                Value::String(s) => return Ok(Some(s.as_str())),
                Value::Null => continue,
                _ => return Err(CliError::Schema(format!("{context} field `{key}` must be a string"))),
            }
        }
    }
    Ok(None)
}

fn parse_runner_args(args: &[String], usage: &str) -> Result<RunnerArgs, CliError> {
    let mut source_path = None;
    let mut workdir = None;
    let mut json = false;
    let mut idx = 0;

    while idx < args.len() {
        let Some(arg) = args.get(idx) else {
            break;
        };
        if arg == "--json" {
            json = true;
            idx += 1;
        } else if arg == "--workdir" {
            idx += 1;
            let dir = args.get(idx).ok_or_else(|| CliError::Usage(String::from("--workdir requires a directory path")))?;
            workdir = Some(dir.clone());
            idx += 1;
        } else if let Some(dir) = arg.strip_prefix("--workdir=") {
            workdir = Some(dir.to_owned());
            idx += 1;
        } else if arg == "-" {
            if source_path.is_none() {
                source_path = Some(arg.clone());
                idx += 1;
            } else {
                return Err(CliError::Usage(String::from(usage)));
            }
        } else if arg.starts_with('-') {
            return Err(CliError::Usage(format!("unknown flag `{arg}`\n\n{usage}")));
        } else if source_path.is_none() {
            source_path = Some(arg.clone());
            idx += 1;
        } else {
            return Err(CliError::Usage(String::from(usage)));
        }
    }

    let Some(source_path) = source_path else {
        return Err(CliError::Usage(String::from(usage)));
    };

    Ok(RunnerArgs { source_path, workdir, json })
}

#[cfg(test)]
mod tests {
    use curvebook_pdf::PdfVersion;
    use serde_json::json;

    use super::{parse_batch_manifest, parse_manifest_exports};
    use crate::error::CliError;
    use crate::sandbox::{PathResolver, WorkdirGuard};

    #[test]
    fn manifest_exports_parse_pdf_version_and_enforce_workdir_on_ttf_font() {
        let dir = std::env::temp_dir().join(format!("cb_batch_parse_{}", std::process::id()));
        std::fs::create_dir_all(dir.join("fonts")).unwrap();
        let guard = WorkdirGuard::new(&dir).unwrap();
        let resolver = PathResolver::Sandboxed(guard);

        let valid = json!([
            { "format": "pdf", "out": "out/a.pdf", "pdf_version": "1.4", "ttf_font": "fonts/custom.ttf" },
            { "format": "pdf", "out": "out/b.pdf" }
        ]);
        let parsed = parse_manifest_exports(Some(&valid), &resolver).unwrap();
        assert_eq!(parsed.len(), 2);
        assert_eq!(parsed[0].pdf_version, PdfVersion::Pdf14);
        assert!(parsed[0].ttf_font_path.as_ref().is_some_and(|p| p.ends_with("fonts/custom.ttf")));
        assert_eq!(parsed[1].pdf_version, PdfVersion::Pdf17);
        assert!(parsed[1].ttf_font_path.is_none());

        let escape = json!([
            { "format": "pdf", "out": "out/esc.pdf", "ttf_font": "../outside.ttf" }
        ]);
        assert!(matches!(parse_manifest_exports(Some(&escape), &resolver), Err(CliError::PathEscape(_))));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_manifest_rejects_unknown_fields_with_schema_error() {
        let dir = std::env::temp_dir().join(format!("cb_batch_strict_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

        let stale_export_kind = json!({
            "schema": "curvebook.batch.v1",
            "exports": [{ "kind": "results_csv", "sheet": "4PL Fit", "out": "out/params.txt" }]
        });
        let err = parse_batch_manifest(&stale_export_kind.to_string(), &resolver).err().unwrap();
        assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("`kind`") && msg.contains("`format`")));

        let stale_input_mode = json!({
            "schema": "curvebook.batch.v1",
            "inputs": [{ "sheet": "Dose Response", "csv": "plates/plate_01.csv", "mode": "replace_data" }]
        });
        let err = parse_batch_manifest(&stale_input_mode.to_string(), &resolver).err().unwrap();
        assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("`mode`")));

        let unknown_root = json!({
            "schema": "curvebook.batch.v1",
            "unexpected": true
        });
        assert!(matches!(parse_batch_manifest(&unknown_root.to_string(), &resolver), Err(CliError::Schema(_))));

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_manifest_rejects_legacy_and_future_schema_versions() {
        let dir = std::env::temp_dir().join(format!("cb_batch_legacy_{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());

        for bad_schema in ["lumencraft.batch.v1", "curvebook.batch.v2", "curvebook.batch.v0", ""] {
            let manifest = json!({
                "schema": bad_schema,
                "exports": []
            });
            let err = parse_batch_manifest(&manifest.to_string(), &resolver).err().unwrap();
            assert!(matches!(err, CliError::Schema(ref msg) if msg.contains("curvebook.batch.v1")), "unexpected error for `{bad_schema}`: {err:?}");
        }

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn batch_manifest_executes_project_merge_and_clear_origin_under_workdir() {
        let dir = std::env::temp_dir().join(format!("cb_batch_merge_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let make_proj = |title: &str, val: f64| {
            let mut doc = curvebook_doc::ProjectDocument::new(title).unwrap();
            let mut col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::UnpairedReplicates, 1, 2).unwrap();
            col.data_sets[0].cells = vec![vec![curvebook_doc::Cell::number(val)], vec![curvebook_doc::Cell::number(val + 1.0)]];
            doc.add_data_sheet(curvebook_doc::DataSheet::new("d1", title, curvebook_doc::TableArchetype::Column(col)).unwrap()).unwrap();
            doc
        };
        let base_path = dir.join("base.curvebook");
        let extra_path = dir.join("extra.curvebook");
        curvebook_format::save_project_file(&base_path, &make_proj("Base", 10.0)).unwrap();
        curvebook_format::save_project_file(&extra_path, &make_proj("Extra", 40.0)).unwrap();

        let resolver = PathResolver::Sandboxed(WorkdirGuard::new(&dir).unwrap());
        let manifest_json = json!({
            "schema": "curvebook.batch.v1",
            "project": "base.curvebook",
            "commands": [
                { "cmd": "project.merge", "params": { "path": "extra.curvebook", "merged_at": "unix:1700005000" } },
                { "cmd": "sheet.clearOrigin", "params": { "source_label": "extra.curvebook" } }
            ],
            "exports": []
        });
        let manifest = parse_batch_manifest(&manifest_json.to_string(), &resolver).unwrap();
        let (mut session, _) = super::open_manifest_base_session(&manifest, &resolver).unwrap();
        session.set_path_policy(curvebook_engine::ExternalPathPolicy::workdir(&dir).unwrap());
        let executed = super::execute_commands(&mut session, &manifest.commands).unwrap();
        assert_eq!(executed.results.len(), 2);
        assert_eq!(session.document().data_sheets.len(), 2);
        assert_eq!(session.document().data_sheets[1].title, "Extra");
        assert!(session.document().data_sheets.iter().all(|s| s.origin.is_none()));

        let escape_manifest = json!({
            "schema": "curvebook.batch.v1",
            "commands": [{ "cmd": "project.merge", "params": { "path": "../outside.curvebook" } }],
            "exports": []
        });
        assert!(matches!(parse_batch_manifest(&escape_manifest.to_string(), &resolver), Err(CliError::PathEscape(_))));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
