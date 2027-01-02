//! Script NDJSON/JSON and batch manifest JSON schema parsing and validation.

use std::path::PathBuf;

use curvebook_format::schemas::{BATCH_MANIFEST_COMMAND_KEYS, BATCH_MANIFEST_EXPORT_KEYS, BATCH_MANIFEST_INPUT_KEYS, BATCH_MANIFEST_ROOT_KEYS};
use curvebook_format::{BATCH_SCHEMA_V1, FormatError, validate_batch_manifest_version};
use curvebook_pdf::{PdfColorSpace, PdfVersion};
use curvebook_render::{MAX_RASTER_DIM_PX, TiffCompression};
use serde_json::{Map, Value};

use super::{
    BatchExportSpec, BatchInputSpec, MAX_BATCH_EXPORTS, MAX_BATCH_INPUTS, MAX_SCRIPT_COMMANDS, ParsedCommand, ParsedManifest, resource_limit_error,
};
use crate::cmd_convert::{
    AdvancedExportOptions, CliExportApplicabilityInput, ExportFormat, MAX_RASTER_DPI, MIN_RASTER_DPI, detect_export_format_from_path_with_policy,
    parse_export_format, parse_pdf_color_space, parse_pdf_version, parse_tiff_compression, validate_cli_export_option_applicability,
    validate_export_extension_matches_format,
};
use crate::error::CliError;
use crate::sandbox::PathResolver;

pub(super) fn parse_script_commands(raw_text: &str, resolver: &PathResolver) -> Result<Vec<ParsedCommand>, CliError> {
    let trimmed = raw_text.trim();
    if trimmed.is_empty() {
        return Ok(Vec::new());
    }
    if trimmed.starts_with('[') {
        let arr: Vec<Value> = serde_json::from_str(trimmed).map_err(|err| CliError::Schema(format!("invalid JSON command array: {err}")))?;
        if arr.len() > MAX_SCRIPT_COMMANDS {
            return Err(resource_limit_error(
                format!("script contains {} commands, exceeding limit of {MAX_SCRIPT_COMMANDS}", arr.len()),
                format!("Split the script into batches of at most {MAX_SCRIPT_COMMANDS} commands."),
            ));
        }
        return arr.into_iter().enumerate().map(|(idx, val)| parse_command_value(idx, val, resolver)).collect();
    }

    let mut out = Vec::new();
    for (line_idx, raw_line) in raw_text.lines().enumerate() {
        let line = raw_line.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        if out.len() >= MAX_SCRIPT_COMMANDS {
            return Err(resource_limit_error(
                format!("script exceeds limit of {MAX_SCRIPT_COMMANDS} commands (at line {})", line_idx + 1),
                format!("Split the script into batches of at most {MAX_SCRIPT_COMMANDS} commands."),
            ));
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
    let mut found: Option<(&str, String)> = None;
    for key in ["cmd", "command", "method"] {
        if let Some(val) = map.get(key) {
            if val.is_null() {
                continue;
            }
            let Some(name) = val.as_str().map(str::trim).filter(|s| !s.is_empty()) else {
                return Err(CliError::Schema(format!("command #{line_label} `{key}` must be a non-empty string")));
            };
            if let Some((first_key, _)) = &found {
                return Err(CliError::Schema(format!("command #{line_label} cannot specify both `{first_key}` and `{key}`")));
            }
            found = Some((key, name.to_owned()));
        }
    }
    found.map(|(_, name)| name).ok_or_else(|| CliError::Schema(format!("command #{line_label} must contain `cmd`, `command`, or `method`")))
}

pub(super) fn parse_batch_manifest(raw_text: &str, resolver: &PathResolver) -> Result<ParsedManifest, CliError> {
    let mut val: Value = serde_json::from_str(raw_text).map_err(|err| CliError::Schema(format!("invalid manifest JSON: {err}")))?;
    if !val.is_object() {
        return Err(CliError::Schema(String::from("batch manifest root must be a JSON object")));
    }

    validate_batch_manifest_version(&val).map_err(|err| match err {
        FormatError::UnsupportedSchemaVersion { version, max_supported } => {
            let guidance = if version > max_supported {
                format!("; schema v{version} requires a newer CurveBook — visit https://curvebook.org to find the newest version for your platform")
            } else {
                String::new()
            };
            CliError::Schema(format!(
                "unsupported batch manifest schema version {version} (max supported: {max_supported}; expected `{BATCH_SCHEMA_V1}`{guidance})"
            ))
        }
        FormatError::UnsupportedFormat { reason } | FormatError::Json(reason) => CliError::Schema(reason),
        other => CliError::Schema(other.to_string()),
    })?;

    let warnings = curvebook_format::normalize_batch_manifest_v1_with_warnings(&mut val).map_err(|err| CliError::Schema(err.to_string()))?;
    let Value::Object(mut obj) = val else {
        return Err(CliError::Schema(String::from("batch manifest root must be a JSON object")));
    };
    reject_unknown_keys(&obj, BATCH_MANIFEST_ROOT_KEYS, "manifest")?;

    let template_path = parse_optional_resolved_path(&obj, "template", resolver)?;
    let project_path = parse_optional_resolved_path(&obj, "project", resolver)?;
    if template_path.is_some() && project_path.is_some() {
        return Err(CliError::Schema(String::from("manifest cannot specify both `template` and `project`")));
    }

    let inputs = parse_manifest_inputs(obj.get("inputs"), resolver)?;
    let commands = parse_manifest_commands(obj.remove("commands"), resolver)?;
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

pub(super) fn parse_manifest_inputs(val: Option<&Value>, resolver: &PathResolver) -> Result<Vec<BatchInputSpec>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(CliError::Schema(String::from("manifest `inputs` must be an array")));
    };
    if arr.len() > MAX_BATCH_INPUTS {
        return Err(resource_limit_error(
            format!("manifest `inputs` contains {} entries, exceeding limit of {MAX_BATCH_INPUTS}", arr.len()),
            format!("Split the batch manifest into runs with at most {MAX_BATCH_INPUTS} inputs."),
        ));
    }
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
        let is_tsv_hint = obj.get("tsv").is_some_and(|v| !v.is_null())
            || csv_path.extension().and_then(std::ffi::OsStr::to_str).is_some_and(|ext| ext.eq_ignore_ascii_case("tsv"));
        out.push(BatchInputSpec {
            csv_path,
            is_tsv_hint,
            sheet: opt_obj_str(obj, &["sheet", "sheet_id", "sheetId"], &context)?.map(str::to_owned),
            kind: opt_obj_str(obj, &["kind", "table_kind", "tableKind"], &context)?.map(str::to_owned),
            subcolumn_mode: opt_obj_str(obj, &["subcolumn_mode", "subcolumnMode"], &context)?.map(str::to_owned),
            replicates: parse_input_replicates(&context, obj.get("replicates"))?,
            delimiter: opt_obj_str(obj, &["delimiter"], &context)?.map(str::to_owned),
            decimal_separator: opt_obj_str(obj, &["decimal_separator", "decimalSeparator"], &context)?.map(str::to_owned),
        });
    }
    Ok(out)
}

fn parse_manifest_commands(val: Option<Value>, resolver: &PathResolver) -> Result<Vec<ParsedCommand>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Value::Array(arr) = val else {
        return Err(CliError::Schema(String::from("manifest `commands` must be an array")));
    };
    if arr.len() > MAX_SCRIPT_COMMANDS {
        return Err(resource_limit_error(
            format!("manifest `commands` contains {} entries, exceeding limit of {MAX_SCRIPT_COMMANDS}", arr.len()),
            format!("Split the batch manifest into runs with at most {MAX_SCRIPT_COMMANDS} commands."),
        ));
    }
    let mut out = Vec::with_capacity(arr.len());
    for (idx, item) in arr.into_iter().enumerate() {
        let Some(obj) = item.as_object() else {
            return Err(CliError::Schema(format!("command #{} must be a JSON object", idx + 1)));
        };
        reject_unknown_keys(obj, BATCH_MANIFEST_COMMAND_KEYS, &format!("manifest `commands[{idx}]`"))?;
        out.push(parse_command_value(idx, item, resolver)?);
    }
    Ok(out)
}

pub(super) fn parse_manifest_exports(val: Option<&Value>, resolver: &PathResolver) -> Result<Vec<BatchExportSpec>, CliError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    if val.is_null() {
        return Ok(Vec::new());
    }
    let Some(arr) = val.as_array() else {
        return Err(CliError::Schema(String::from("manifest `exports` must be an array")));
    };
    if arr.len() > MAX_BATCH_EXPORTS {
        return Err(resource_limit_error(
            format!("manifest `exports` contains {} entries, exceeding limit of {MAX_BATCH_EXPORTS}", arr.len()),
            format!("Split the batch manifest into runs with at most {MAX_BATCH_EXPORTS} exports."),
        ));
    }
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
    let policy = resolver.to_engine_policy();
    let out_str = out_path.to_string_lossy();
    let (format, explicit_format) = match obj.get("format") {
        Some(Value::String(s)) => (parse_export_format(s).map_err(cli_error_as_schema)?, true),
        None | Some(Value::Null) => (detect_export_format_from_path_with_policy(&policy, &out_str).map_err(cli_error_as_schema)?, false),
        Some(_) => return Err(CliError::Schema(format!("manifest `exports[{idx}].format` must be a string"))),
    };
    if explicit_format {
        validate_export_extension_matches_format(&out_path, format).map_err(cli_error_as_schema)?;
    }
    let sheet = opt_obj_str(obj, &["sheet", "sheet_id", "sheetId"], &context)?.map(str::to_owned);
    if sheet.is_some()
        && matches!(
            format,
            ExportFormat::CurveBook | ExportFormat::CurveBookDir | ExportFormat::Cbtemplate | ExportFormat::Pzfx | ExportFormat::ExternalArchive
        )
    {
        return Err(CliError::Schema(format!(
            "{context} `sheet` is not supported for whole-project `{}` exports (only single-sheet or report formats support `sheet`)",
            format.as_str()
        )));
    }
    let dpi = parse_export_dpi(idx, obj.get("dpi"))?;
    let pretty = parse_export_pretty(idx, obj.get("pretty"))?;
    let experimental = parse_export_experimental(idx, obj.get("experimental"))?;
    let tab_index_val = opt_obj_alias_val(obj, "tab_index", "tabIndex", &context)?;
    let tab_index = parse_export_tab_index(idx, tab_index_val)?;
    let pdf_version_val = opt_obj_alias_val(obj, "pdf_version", "pdfVersion", &context)?;
    let pdf_version = parse_export_pdf_version(idx, pdf_version_val)?;
    let ttf_font_val = opt_obj_alias_val(obj, "ttf_font", "ttfFont", &context)?;
    let ttf_font_path = parse_export_ttf_font(idx, ttf_font_val, resolver)?;
    let transparent_bg_opt = parse_export_opt_bool(idx, "transparent_bg", obj.get("transparent_bg"))?;
    let grayscale_opt = parse_export_opt_bool(idx, "grayscale", obj.get("grayscale"))?;
    let svg_outline_text_opt = parse_export_opt_bool(idx, "svg_outline_text", obj.get("svg_outline_text"))?;
    let pdf_outline_text_opt = parse_export_opt_bool(idx, "pdf_outline_text", obj.get("pdf_outline_text"))?;
    let advanced = AdvancedExportOptions {
        transparent_bg: transparent_bg_opt.unwrap_or(false),
        grayscale: grayscale_opt.unwrap_or(false),
        jpeg_quality: parse_export_u8_bounded(idx, "jpeg_quality", obj.get("jpeg_quality"), 1, 100)?,
        tiff_compression: parse_export_tiff_compression(idx, obj.get("tiff_compression"))?,
        width_px: parse_export_u32_bounded(idx, "width_px", obj.get("width_px"), 1, MAX_RASTER_DIM_PX)?,
        height_px: parse_export_u32_bounded(idx, "height_px", obj.get("height_px"), 1, MAX_RASTER_DIM_PX)?,
        pdf_color_space: parse_export_pdf_color_space(idx, obj.get("pdf_color_space"))?,
        svg_precision: parse_export_u8_bounded(idx, "svg_precision", obj.get("svg_precision"), 1, 8)?,
        svg_outline_text: svg_outline_text_opt.unwrap_or(false),
        pdf_outline_text: pdf_outline_text_opt.unwrap_or(false),
        tidy: parse_export_opt_bool(idx, "tidy", obj.get("tidy"))?,
        excluded_mode: match obj.get("excluded_mode").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => {
                let raw = v
                    .as_str()
                    .ok_or_else(|| CliError::Schema(format!("export[{idx}].excluded_mode must be a string (`marked`, `blank`, or `plain_value`)")))?;
                Some(curvebook_format::ExcludedExportMode::parse_str(raw).ok_or_else(|| {
                    CliError::Schema(format!("export[{idx}].excluded_mode `{raw}` is invalid (expected `marked`, `blank`, or `plain_value`)"))
                })?)
            }
        },
        include_column_titles: parse_export_opt_bool(idx, "include_column_titles", obj.get("include_column_titles"))?,
        strict: parse_export_bool_default(idx, "strict", obj.get("strict"), false)?,
        pdf_version_explicit: pdf_version_val.is_some_and(|v| !v.is_null()),
        pretty_explicit: obj.get("pretty").is_some_and(|v| !v.is_null()),
    };
    let experimental_explicit = obj.get("experimental").is_some_and(|v| !v.is_null());
    validate_cli_export_option_applicability(CliExportApplicabilityInput {
        format,
        dpi,
        pretty,
        tab_index,
        pdf_version,
        has_ttf_font: ttf_font_path.is_some(),
        experimental: experimental_explicit,
        transparent_bg_explicit: transparent_bg_opt.is_some(),
        grayscale_explicit: grayscale_opt.is_some(),
        svg_outline_text_explicit: svg_outline_text_opt.is_some(),
        pdf_outline_text_explicit: pdf_outline_text_opt.is_some(),
        advanced: &advanced,
    })
    .map_err(cli_error_as_schema)?;

    Ok(BatchExportSpec { out_path, format, sheet, dpi, pretty, experimental, tab_index, pdf_version, ttf_font_path, advanced })
}

fn parse_export_bool_default(idx: usize, field: &str, val: Option<&Value>, default: bool) -> Result<bool, CliError> {
    Ok(parse_export_opt_bool(idx, field, val)?.unwrap_or(default))
}

fn parse_export_opt_bool(idx: usize, field: &str, val: Option<&Value>) -> Result<Option<bool>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].{field}` must be a boolean"))),
    }
}

fn parse_export_u8_bounded(idx: usize, field: &str, val: Option<&Value>, min: u8, max: u8) -> Result<Option<u8>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let raw = n.as_u64().ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].{field}` must be a positive integer")))?;
            let parsed = u8::try_from(raw)
                .ok()
                .filter(|&v| (min..=max).contains(&v))
                .ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].{field}` out of range ({min}..={max})")))?;
            Ok(Some(parsed))
        }
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].{field}` must be an integer"))),
    }
}

fn parse_export_u32_bounded(idx: usize, field: &str, val: Option<&Value>, min: u32, max: u32) -> Result<Option<u32>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Number(n)) => {
            let raw = n.as_u64().ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].{field}` must be a positive integer")))?;
            let parsed = u32::try_from(raw)
                .ok()
                .filter(|&v| (min..=max).contains(&v))
                .ok_or_else(|| CliError::Schema(format!("manifest `exports[{idx}].{field}` out of range ({min}..={max})")))?;
            Ok(Some(parsed))
        }
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].{field}` must be an integer"))),
    }
}

fn parse_export_tiff_compression(idx: usize, val: Option<&Value>) -> Result<Option<TiffCompression>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => parse_tiff_compression(s).map(Some).map_err(cli_error_as_schema),
        Some(_) => Err(CliError::Schema(format!("manifest `exports[{idx}].tiff_compression` must be a string (`none`, `deflate`, or `lzw`)"))),
    }
}

fn parse_export_pdf_color_space(idx: usize, val: Option<&Value>) -> Result<Option<PdfColorSpace>, CliError> {
    match val {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => parse_pdf_color_space(s).map(Some).map_err(cli_error_as_schema),
        Some(_) => Err(CliError::Schema(format!(
            "manifest `exports[{idx}].pdf_color_space` must be a string (`srgb`, `rgb`, `cmyk`, `grayscale`, or `gray`)"
        ))),
    }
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

fn parse_input_replicates(context: &str, val: Option<&Value>) -> Result<Option<usize>, CliError> {
    let Some(val) = val.filter(|v| !v.is_null()) else {
        return Ok(None);
    };
    val.as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| (1..=curvebook_doc::MAX_SUBCOLUMNS).contains(n))
        .map(Some)
        .ok_or_else(|| CliError::Schema(format!("{context}.replicates must be a whole number from 1 to {}", curvebook_doc::MAX_SUBCOLUMNS)))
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

fn opt_obj_alias_val<'a>(obj: &'a Map<String, Value>, canonical: &str, alias: &str, context: &str) -> Result<Option<&'a Value>, CliError> {
    let a = obj.get(canonical).filter(|v| !v.is_null());
    let b = obj.get(alias).filter(|v| !v.is_null());
    if a.is_some() && b.is_some() {
        return Err(CliError::Schema(format!("{context} cannot specify both `{canonical}` and `{alias}`")));
    }
    Ok(a.or(b))
}

fn opt_obj_str<'a>(obj: &'a Map<String, Value>, keys: &[&str], context: &str) -> Result<Option<&'a str>, CliError> {
    let mut found: Option<(&str, &'a str)> = None;
    for key in keys {
        if let Some(val) = obj.get(*key) {
            match val {
                Value::String(s) => {
                    if let Some((first_key, _)) = found {
                        return Err(CliError::Schema(format!("{context} cannot specify both `{first_key}` and `{key}`")));
                    }
                    found = Some((*key, s.as_str()));
                }
                Value::Null => continue,
                _ => return Err(CliError::Schema(format!("{context} field `{key}` must be a string"))),
            }
        }
    }
    Ok(found.map(|(_, s)| s))
}
