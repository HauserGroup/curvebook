//! `render_preview` and `export` MCP tool handlers, inline byte budgets, and figure warnings.

use std::path::Path;

use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_engine::EngineError;
use curvebook_engine::services::{
    DEFAULT_EXPORT_DPI, DEFAULT_PREVIEW_DPI, DocumentExportFormat, ExportArtifactFormat, ExportArtifactRequest, ExportOptionApplicability,
    ExportOptionsSpec, ExportTarget, RasterMetadata, RasterSizingPolicy, compile_visual_scene_for_sheet, export_document_artifact,
    load_validated_ttf_font, parse_csv_delimiter_opt, parse_dpi, parse_dpi_opt, parse_pdf_color_space, parse_pdf_version, parse_tiff_compression,
    pdf_color_space_str, pdf_version_str, resolve_csv_export_target, resolve_preview_sheet_id, resolve_tidy_flag, serialized_json_len_bounded,
    tiff_compression_str,
};
use curvebook_pdf::{PdfColorSpace, PdfVersion};
use curvebook_platform::base64::{decode_allowing_empty as decode_base64, encode as encode_base64};
use curvebook_render::{MAX_CAPPED_RASTER_DIM_PX, TiffCompression};
use serde_json::{Map, Value, json};

use super::save::{detect_foreign_export_format, handle_foreign_project_export};
use super::{
    MAX_INLINE_EXPORT_BYTES, check_not_cancelled, emit_warning_log_from_result, guard_non_project_write_target, resolve_mcp_read_path,
    resolve_mcp_write_path, validate_extension_matches_format,
};
use crate::errors::{self, StructuredErrorPayload};
use crate::gui_tools::reject_unknown_args;
use crate::tools::{
    ContentBlock, MAX_TOOL_RESULT_WIRE_BYTES, McpServerState, ToolCallError, ToolCallResult, optional_bool, optional_non_empty_str,
    optional_u32_bounded, required_non_empty_str,
};

/// Reject a PNG preview whose raw size would overflow the inline MCP response budget (`CB-1071`).
fn preview_over_inline_budget(raw_png_bytes: usize) -> Option<ToolCallResult> {
    if raw_png_bytes <= MAX_INLINE_EXPORT_BYTES {
        return None;
    }
    let payload = StructuredErrorPayload::new(
        ErrorCode::ResourceLimit,
        format!("render_preview PNG ({raw_png_bytes} bytes) exceeds maximum inline budget of {MAX_INLINE_EXPORT_BYTES} bytes"),
    )
    .with_remediation("Lower `dpi`, `width_px`, or `height_px`, or use the `export_file` tool with `output_path` to write the figure to disk.");
    Some(errors::result_from_payload(&payload))
}

/// Handle `render_preview`: compile GraphSheet/LayoutSheet and rasterize PNG preview with metadata.
pub(crate) fn handle_render_preview(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    if let Some(cancelled) = check_not_cancelled(state, "render_preview") {
        return Ok(cancelled);
    }
    reject_unknown_args("render_preview", args, &["sheet_id", "width_px", "height_px", "dpi"])?;
    let sheet_id = optional_non_empty_str(args, "sheet_id")?;
    let dpi = parse_dpi(args.get("dpi"), DEFAULT_PREVIEW_DPI).map_err(|err| ToolCallError::InvalidParams(err.message().to_owned()))?;
    let requested_w = optional_u32_bounded(args, "width_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    let requested_h = optional_u32_bounded(args, "height_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    state.emit_progress(0, Some(1), Some("render_preview:start"));

    let result = if let Some(port) = state.control_port() {
        let mut remote = match state.send_live_control(
            "render.preview",
            json!({
                "sheet_id": sheet_id,
                "dpi": dpi,
                "width_px": requested_w,
                "height_px": requested_h,
            }),
        ) {
            Ok(v) => v,
            Err(err) => return Ok(errors::result_from_payload(&err)),
        };
        let Some(b64) = remote.get("data_base64").and_then(Value::as_str).map(str::to_owned) else {
            return Ok(errors::result_from_code(ErrorCode::InternalError, "live render.preview response missing data_base64"));
        };
        if let Some(too_large) = preview_over_inline_budget(b64.trim().len().div_ceil(4) * 3) {
            return Ok(too_large);
        }
        if let Some(obj) = remote.as_object_mut() {
            obj.remove("data_base64");
            obj.remove("encoding");
            obj.insert(String::from("mode"), Value::String(String::from("live_attach")));
            obj.insert(String::from("control_port"), json!(port));
        }
        let metadata_text = serde_json::to_string_pretty(&remote).unwrap_or_default();
        ToolCallResult {
            content: vec![ContentBlock::Image { data: b64, mime_type: String::from("image/png") }, ContentBlock::Text { text: metadata_text }],
            is_error: false,
            structured_content: Some(remote),
        }
    } else {
        let doc = state.session().document();
        let (target_id, sheet_kind) = match resolve_preview_sheet_id(doc, sheet_id.as_deref()) {
            Ok(found) => found,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        let scene = match compile_visual_scene_for_sheet(doc, &target_id) {
            Ok(scene) => scene,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        let cancel = state.current_cancel_token();
        let mut spec = ExportOptionsSpec::new(DocumentExportFormat::Png);
        spec.sheet_id = Some(target_id.clone());
        spec.width_px = requested_w;
        spec.height_px = requested_h;
        spec.dpi = Some(dpi);
        let req = match spec.into_artifact_request(doc, true) {
            Ok(req) => req,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        let artifact = match export_document_artifact(doc, &req, Some(&cancel), "render_preview") {
            Ok(art) => art,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        if let Some(too_large) = preview_over_inline_budget(artifact.bytes.len()) {
            return Ok(too_large);
        }
        let raster = artifact.raster.unwrap_or(RasterMetadata { width_px: 0, height_px: 0, dpi });

        let metadata = json!({
            "sheet_id": target_id.as_str(),
            "sheet_kind": sheet_kind,
            "title": scene.title,
            "width_px": raster.width_px,
            "height_px": raster.height_px,
            "dpi": raster.dpi,
            "width_pt": scene.width_pt,
            "height_pt": scene.height_pt,
            "png_bytes": artifact.bytes.len(),
            "primitives_count": scene.primitives.len(),
            "warnings": scene.warnings,
        });
        let metadata_text = serde_json::to_string_pretty(&metadata).unwrap_or_default();

        ToolCallResult {
            content: vec![
                ContentBlock::Image { data: encode_base64(&artifact.bytes), mime_type: String::from("image/png") },
                ContentBlock::Text { text: metadata_text },
            ],
            is_error: false,
            structured_content: Some(metadata),
        }
    };

    emit_warning_log_from_result(state, "curvebook.export", "render_preview", Some("png"), &result);
    if !result.is_error {
        state.emit_progress(1, Some(1), Some("render_preview:done"));
    }
    Ok(result)
}

/// Handle `export` delegated to [`export_document_artifact`] with `WorkdirGuard` path checks
/// and atomic writes (`write_atomic`).
pub(crate) fn handle_export(state: &mut McpServerState, args: &Map<String, Value>) -> Result<ToolCallResult, ToolCallError> {
    if let Some(cancelled) = check_not_cancelled(state, "export") {
        return Ok(cancelled);
    }
    reject_unknown_args(
        "export",
        args,
        &[
            "format",
            "sheet_id",
            "output_path",
            "path",
            "experimental",
            "width_px",
            "height_px",
            "dpi",
            "tiff_compression",
            "transparent_bg",
            "grayscale",
            "jpeg_quality",
            "pdf_color_space",
            "pdf_version",
            "pdf_outline_text",
            "ttf_font",
            "all_graphs",
            "svg_precision",
            "svg_outline_text",
            "pretty",
            "tidy",
            "tab_id",
            "csv_delimiter",
        ],
    )?;
    let raw_format = required_non_empty_str(args, "format")?;
    let experimental_opt = optional_bool(args, "experimental")?;
    let experimental = experimental_opt.unwrap_or(false);
    let output_path = optional_non_empty_str(args, "output_path")?.or(optional_non_empty_str(args, "path")?);
    if let Some(foreign_fmt) = detect_foreign_export_format(Some(&raw_format), None) {
        if optional_non_empty_str(args, "sheet_id")?.is_some() {
            return Err(ToolCallError::InvalidParams(format!("`sheet_id` is not supported for whole-project `{foreign_fmt}` exports")));
        }
        if experimental_opt.is_some() && foreign_fmt != "prism" {
            return Err(ToolCallError::InvalidParams(format!("`experimental` is not supported for `{foreign_fmt}` exports")));
        }
        mcp_foreign_option_applicability(args)?.validate(None, foreign_fmt).map_err(invalid_params_from_engine)?;
        let resolved_path = match output_path.as_deref() {
            Some(raw) => match resolve_mcp_write_path(state, raw) {
                Ok(p) => Some(p),
                Err(err) => return Ok(errors::result_from_engine_error(&err)),
            },
            None => None,
        };
        if let Some(dest) = resolved_path.as_deref() {
            validate_extension_matches_format("export", dest, foreign_fmt)?;
        }
        state.emit_progress(0, Some(1), Some("export:start"));
        let result = handle_foreign_project_export(state, foreign_fmt, resolved_path.as_deref(), experimental, false)?;
        emit_warning_log_from_result(state, "curvebook.export", "export", Some(foreign_fmt), &result);
        if !result.is_error {
            state.emit_progress(1, Some(1), Some("export:done"));
        }
        return Ok(result);
    }
    let format = DocumentExportFormat::parse(&raw_format).map_err(|err| ToolCallError::InvalidParams(err.message().to_owned()))?;
    if experimental_opt.is_some() {
        return Err(ToolCallError::InvalidParams(format!("`experimental` is not supported for `{}` exports", format.as_str())));
    }

    let sheet_id = optional_non_empty_str(args, "sheet_id")?;
    let (mut spec, ttf_font, explicit_tidy) = parse_mcp_export_spec(args, format, sheet_id)?;

    let resolved_path = match output_path.as_deref() {
        Some(raw) => match resolve_mcp_write_path(state, raw) {
            Ok(p) => Some(p),
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        },
        None => None,
    };
    let format_str = format.as_str();
    if let Some(dest) = resolved_path.as_deref() {
        validate_extension_matches_format("export", dest, format_str)?;
        if let Err(err_res) = guard_non_project_write_target(state, dest, format_str, None) {
            return Ok(err_res);
        }
    }

    let resolved_ttf_font = match ttf_font.as_deref() {
        Some(raw) => match resolve_mcp_read_path(state, raw) {
            Ok(p) => Some(p),
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        },
        None => None,
    };

    state.emit_progress(0, Some(1), Some("export:start"));
    let result = if let Some(port) = state.control_port() {
        if resolved_path.is_none()
            && format == DocumentExportFormat::Tiff
            && let Err(err) = validate_inline_uncompressed_tiff_dimensions(
                spec.width_px,
                spec.height_px,
                spec.tiff_compression,
                spec.transparent_bg,
                spec.grayscale,
            )
        {
            return Ok(errors::result_from_payload(&err));
        }
        let mut live_params = build_live_doc_export_params(format, &spec, resolved_ttf_font.as_deref(), explicit_tidy);
        if let Some(dest) = resolved_path.as_ref()
            && let Some(obj) = live_params.as_object_mut()
        {
            obj.insert(String::from("path"), json!(dest.display().to_string()));
        }
        let remote = match state.send_live_control("doc.export", live_params) {
            Ok(v) => v,
            Err(err) => return Ok(errors::result_from_payload(&err)),
        };
        let target_id = remote.get("sheet_id").and_then(Value::as_str).unwrap_or("project").to_owned();
        if let Some(dest) = resolved_path {
            if remote.get("exported").and_then(Value::as_bool) == Some(true) {
                let written_path = remote.get("path").and_then(Value::as_str).map(ToOwned::to_owned).unwrap_or_else(|| dest.display().to_string());
                let bytes_written = remote.get("bytes_written").or_else(|| remote.get("bytes_len")).and_then(Value::as_u64).unwrap_or(0);
                attach_figure_warnings(
                    ToolCallResult::ok_json(&json!({
                        "exported": true,
                        "mode": "live_attach",
                        "control_port": port,
                        "format": format_str,
                        "sheet_id": target_id,
                        "path": written_path,
                        "bytes_written": bytes_written,
                    })),
                    remote.get("warnings"),
                )?
            } else {
                let Some(b64) = remote.get("data_base64").and_then(Value::as_str) else {
                    return Ok(errors::result_from_code(
                        ErrorCode::InternalError,
                        "live doc.export response missing exported confirmation or data_base64",
                    ));
                };
                let bytes = match decode_base64(b64) {
                    Ok(b) => b,
                    Err(err) => return Ok(errors::result_from_code(ErrorCode::InternalError, format!("invalid base64 from live doc.export: {err}"))),
                };
                attach_figure_warnings(write_guarded_export(state, &dest, format_str, &target_id, &bytes), remote.get("warnings"))?
            }
        } else {
            let Some(b64) = remote.get("data_base64").and_then(Value::as_str) else {
                return Ok(errors::result_from_code(ErrorCode::InternalError, "live doc.export response missing data_base64"));
            };
            let trimmed_b64_len = b64.trim().len();
            let max_inline_b64_len = (MAX_INLINE_EXPORT_BYTES / 3 + 2) * 4;
            if trimmed_b64_len > max_inline_b64_len {
                let payload = StructuredErrorPayload::new(
                    ErrorCode::ResourceLimit,
                    format!(
                        "inline `{format_str}` export base64 payload ({trimmed_b64_len} chars) exceeds maximum inline budget of {MAX_INLINE_EXPORT_BYTES} raw bytes"
                    ),
                )
                .with_remediation(
                    "Pass `output_path` to write the export to disk, or use `tiff_compression: \"lzw\"` or smaller dimensions for inline responses.",
                );
                return Ok(errors::result_from_payload(&payload));
            }
            let bytes = match decode_base64(b64) {
                Ok(b) => b,
                Err(err) => return Ok(errors::result_from_code(ErrorCode::InternalError, format!("invalid base64 from live doc.export: {err}"))),
            };
            let raster_meta = match (remote.get("width_px").and_then(Value::as_u64), remote.get("height_px").and_then(Value::as_u64)) {
                (Some(w), Some(h)) => {
                    let w32 = u32::try_from(w).unwrap_or(0);
                    let h32 = u32::try_from(h).unwrap_or(0);
                    let dpi_u16 = remote
                        .get("dpi")
                        .and_then(Value::as_u64)
                        .and_then(|d| u16::try_from(d).ok())
                        .unwrap_or(spec.dpi.unwrap_or(DEFAULT_EXPORT_DPI));
                    Some(RasterMetadata { width_px: w32, height_px: h32, dpi: dpi_u16 })
                }
                _ => None,
            };
            attach_figure_warnings(format_inline_export_result(format_str, &target_id, &bytes, raster_meta), remote.get("warnings"))?
        }
    } else {
        if format == DocumentExportFormat::Pdf
            && let Some(font_path) = resolved_ttf_font.as_deref()
        {
            let policy = state.effective_path_policy();
            let font_str = font_path.to_string_lossy();
            spec.embedded_ttf_font = match load_validated_ttf_font(&policy, &font_str) {
                Ok(bytes) => Some(bytes),
                Err(err) => return Ok(errors::result_from_engine_error(&err)),
            };
        }

        let doc = state.session().document();
        if matches!(format, DocumentExportFormat::Csv | DocumentExportFormat::Tsv)
            && explicit_tidy.is_none()
            && spec.tab_id.is_none()
            && let Ok(resolved_target) = resolve_csv_export_target(doc, spec.sheet_id.as_ref(), spec.tab_id.as_deref(), true)
        {
            let targets_data_sheet = match &resolved_target {
                ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => doc.data_sheet(id).is_some(),
                ExportTarget::AutoOrExplicit(None) => doc.result_sheets.is_empty() && !doc.data_sheets.is_empty(),
            };
            if targets_data_sheet {
                spec.tidy = false;
            }
        }
        let req = match spec.into_artifact_request(doc, true) {
            Ok(req) => req,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };
        if resolved_path.is_none()
            && let Err(err) = validate_inline_export_request_budget(doc, &req)
        {
            return Ok(errors::result_from_payload(&err));
        }
        let cancel = state.current_cancel_token();
        let artifact = match export_document_artifact(doc, &req, Some(&cancel), "export") {
            Ok(art) => art,
            Err(err) => return Ok(errors::result_from_engine_error(&err)),
        };

        let warnings = Value::Array(artifact.warnings.iter().map(|w| json!({ "code": w.code, "message": w.message })).collect());
        if let Some(dest) = resolved_path {
            attach_figure_warnings(write_guarded_export(state, &dest, format_str, &artifact.target_id, &artifact.bytes), Some(&warnings))?
        } else {
            attach_figure_warnings(format_inline_export_result(format_str, &artifact.target_id, &artifact.bytes, artifact.raster), Some(&warnings))?
        }
    };

    emit_warning_log_from_result(state, "curvebook.export", "export", Some(format_str), &result);
    if !result.is_error {
        state.emit_progress(1, Some(1), Some("export:done"));
    }
    Ok(result)
}

/// Report figure warnings (for example a fitted curve omitted because its fit failed or is pending
/// recalculation) alongside an export result: as a `warnings` array in the structured content and as
/// a trailing text block, so a client cannot mistake an incomplete figure for a complete one.
fn attach_figure_warnings(result: Result<ToolCallResult, ToolCallError>, warnings: Option<&Value>) -> Result<ToolCallResult, ToolCallError> {
    let mut result = result?;
    let Some(Value::Array(items)) = warnings else {
        return Ok(result);
    };
    if items.is_empty() || result.is_error {
        return Ok(result);
    }
    let lines: Vec<String> = items
        .iter()
        .map(|w| {
            let code = w.get("code").and_then(Value::as_str).unwrap_or("figure_warning");
            let message = w.get("message").and_then(Value::as_str).unwrap_or_default();
            format!("- {code}: {message}")
        })
        .collect();
    result.content.push(ContentBlock::Text { text: format!("Figure warnings ({}):\n{}", items.len(), lines.join("\n")) });
    match result.structured_content.as_mut() {
        Some(Value::Object(obj)) => {
            obj.insert(String::from("warnings"), Value::Array(items.clone()));
        }
        Some(_) => {}
        None => result.structured_content = Some(json!({ "warnings": items })),
    }
    Ok(result)
}

fn write_guarded_export(
    state: &McpServerState,
    dest: &Path,
    format: &'static str,
    target_id: &str,
    bytes: &[u8],
) -> Result<ToolCallResult, ToolCallError> {
    let dest_str = dest.display().to_string();
    if let Err(err) = state.session().write_guarded_export(&dest_str, bytes, format) {
        return Ok(errors::result_from_engine_error(&err));
    }
    ToolCallResult::ok_json(&json!({
        "exported": true,
        "format": format,
        "sheet_id": target_id,
        "path": dest_str,
        "bytes_written": bytes.len(),
    }))
}

pub(super) fn validate_inline_uncompressed_tiff_dimensions(
    width_px: Option<u32>,
    height_px: Option<u32>,
    compression: TiffCompression,
    transparent_bg: bool,
    grayscale: bool,
) -> Result<(), StructuredErrorPayload> {
    if compression != TiffCompression::None {
        return Ok(());
    }
    let (Some(w), Some(h)) = (width_px, height_px) else {
        return Ok(());
    };
    let bytes_per_pixel: u64 = if grayscale {
        1
    } else if transparent_bg {
        4
    } else {
        3
    };
    let estimated_bytes = u64::from(w).saturating_mul(u64::from(h)).saturating_mul(bytes_per_pixel);
    if estimated_bytes > MAX_INLINE_EXPORT_BYTES as u64 {
        return Err(StructuredErrorPayload::new(
            ErrorCode::ResourceLimit,
            format!(
                "inline uncompressed TIFF export ({w}x{h} px, estimated {estimated_bytes} bytes) exceeds inline budget of {MAX_INLINE_EXPORT_BYTES} bytes"
            ),
        )
        .with_remediation(
            "Pass `output_path` to write the TIFF to disk, or use `tiff_compression: \"lzw\"` or smaller `width_px`/`height_px` dimensions for inline responses.",
        ));
    }
    Ok(())
}

fn validate_inline_export_request_budget(doc: &ProjectDocument, req: &ExportArtifactRequest) -> Result<(), StructuredErrorPayload> {
    let ExportArtifactFormat::Tiff { width_px, height_px, dpi, compression, sizing, transparent_bg, grayscale } = req.format else {
        return Ok(());
    };
    if compression != TiffCompression::None {
        return Ok(());
    }
    if let (Some(w), Some(h)) = (width_px, height_px) {
        return validate_inline_uncompressed_tiff_dimensions(Some(w), Some(h), compression, transparent_bg, grayscale);
    }
    let sheet_id_opt = match &req.target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => Some(id.as_str()),
        ExportTarget::AutoOrExplicit(None) => None,
    };
    let Ok((target_id, _)) = resolve_preview_sheet_id(doc, sheet_id_opt) else {
        return Ok(());
    };
    let Ok(scene) = compile_visual_scene_for_sheet(doc, &target_id) else {
        return Ok(());
    };
    let default_dpi = match sizing {
        RasterSizingPolicy::CapToLimits { default_dpi } => default_dpi,
        RasterSizingPolicy::StrictLimits => DEFAULT_EXPORT_DPI,
    };
    let target = curvebook_render::RenderTargetSpec::from_scene_capped(&scene, width_px, height_px, dpi.unwrap_or(default_dpi));
    validate_inline_uncompressed_tiff_dimensions(Some(target.width_px), Some(target.height_px), compression, transparent_bg, grayscale)
}

pub(super) fn format_inline_export_result(
    format: &str,
    target_id: &str,
    bytes: &[u8],
    raster_meta: Option<RasterMetadata>,
) -> Result<ToolCallResult, ToolCallError> {
    if bytes.len() > MAX_INLINE_EXPORT_BYTES {
        let payload = StructuredErrorPayload::new(
            ErrorCode::ResourceLimit,
            format!("inline `{format}` export ({} bytes) exceeds maximum inline budget of {MAX_INLINE_EXPORT_BYTES} bytes", bytes.len()),
        )
        .with_remediation(
            "Pass `output_path` to write the export to disk, or use `tiff_compression: \"lzw\"` or smaller dimensions for inline responses.",
        );
        return Ok(errors::result_from_payload(&payload));
    }
    match format {
        "svg" | "csv" | "tsv" => {
            let text = String::from_utf8(bytes.to_vec()).map_err(|err| ToolCallError::Execution(format!("UTF-8 export decode failed: {err}")))?;
            let meta = json!({
                "format": format,
                "sheet_id": target_id,
                "bytes_len": bytes.len(),
            });
            let res = ToolCallResult { content: vec![ContentBlock::Text { text }], is_error: false, structured_content: Some(meta) };
            if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_none() {
                return Ok(inline_wire_limit_error(format));
            }
            Ok(res)
        }
        "json" => {
            let text = String::from_utf8(bytes.to_vec()).map_err(|err| ToolCallError::Execution(format!("UTF-8 export decode failed: {err}")))?;
            let structured = serde_json::from_str::<Value>(&text).ok();
            let res = ToolCallResult { content: vec![ContentBlock::Text { text }], is_error: false, structured_content: structured };
            if serialized_json_len_bounded(&res, MAX_TOOL_RESULT_WIRE_BYTES).is_none() {
                return Ok(inline_wire_limit_error(format));
            }
            Ok(res)
        }
        "png" | "jpg" => {
            let raster = raster_meta.unwrap_or(RasterMetadata { width_px: 0, height_px: 0, dpi: DEFAULT_EXPORT_DPI });
            let mime_type = if format == "jpg" { "image/jpeg" } else { "image/png" };
            let meta = json!({
                "format": format,
                "sheet_id": target_id,
                "width_px": raster.width_px,
                "height_px": raster.height_px,
                "dpi": raster.dpi,
                "bytes_len": bytes.len(),
            });
            let text = serde_json::to_string_pretty(&meta).unwrap_or_default();
            Ok(ToolCallResult {
                content: vec![ContentBlock::Image { data: encode_base64(bytes), mime_type: String::from(mime_type) }, ContentBlock::Text { text }],
                is_error: false,
                structured_content: Some(meta),
            })
        }
        "pdf" | "emf" | "pptx" | "docx" => {
            let out = json!({
                "format": format,
                "sheet_id": target_id,
                "encoding": "base64",
                "bytes_len": bytes.len(),
                "data": encode_base64(bytes),
            });
            match ToolCallResult::ok_json_bounded(out, MAX_TOOL_RESULT_WIRE_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
                Some(res) => Ok(res),
                None => Ok(errors::result_from_payload(
                    &StructuredErrorPayload::new(
                        ErrorCode::ResourceLimit,
                        format!("inline `{format}` export wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"),
                    )
                    .with_remediation("Pass `output_path` to write the export to disk instead of returning inline bytes."),
                )),
            }
        }
        "tiff" => {
            let raster = raster_meta.unwrap_or(RasterMetadata { width_px: 0, height_px: 0, dpi: DEFAULT_EXPORT_DPI });
            let out = json!({
                "format": "tiff",
                "sheet_id": target_id,
                "encoding": "base64",
                "width_px": raster.width_px,
                "height_px": raster.height_px,
                "dpi": raster.dpi,
                "bytes_len": bytes.len(),
                "data": encode_base64(bytes),
            });
            match ToolCallResult::ok_json_bounded(out, MAX_TOOL_RESULT_WIRE_BYTES, MAX_TOOL_RESULT_WIRE_BYTES)? {
                Some(res) => Ok(res),
                None => Ok(errors::result_from_payload(
                    &StructuredErrorPayload::new(
                        ErrorCode::ResourceLimit,
                        format!("inline `tiff` export wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"),
                    )
                    .with_remediation(
                        "Pass `output_path` to write the export to disk, or use `tiff_compression: \"lzw\"` or smaller dimensions for inline responses.",
                    ),
                )),
            }
        }
        _ => Err(ToolCallError::InvalidParams(format!("unsupported export format '{format}'"))),
    }
}

fn inline_wire_limit_error(format: &str) -> ToolCallResult {
    errors::result_from_payload(
        &StructuredErrorPayload::new(
            ErrorCode::ResourceLimit,
            format!("inline `{format}` export wire-serialized response exceeds maximum {MAX_TOOL_RESULT_WIRE_BYTES} byte budget"),
        )
        .with_remediation("Pass `output_path` to write the export to disk instead of returning inline bytes."),
    )
}

fn invalid_params_from_engine(err: EngineError) -> ToolCallError {
    ToolCallError::InvalidParams(err.message().to_owned())
}

fn mcp_foreign_option_applicability(args: &Map<String, Value>) -> Result<ExportOptionApplicability, ToolCallError> {
    let has_non_null = |key: &str| args.get(key).is_some_and(|v| !v.is_null());
    Ok(ExportOptionApplicability {
        transparent_bg: optional_bool(args, "transparent_bg")?.is_some(),
        grayscale: optional_bool(args, "grayscale")?.is_some(),
        jpeg_quality: has_non_null("jpeg_quality"),
        tiff_compression: has_non_null("tiff_compression"),
        dpi: has_non_null("dpi"),
        width_px: has_non_null("width_px"),
        height_px: has_non_null("height_px"),
        svg_precision: has_non_null("svg_precision"),
        svg_outline_text: optional_bool(args, "svg_outline_text")?.is_some(),
        pdf_color_space: has_non_null("pdf_color_space"),
        pdf_version: has_non_null("pdf_version"),
        pdf_outline_text: optional_bool(args, "pdf_outline_text")?.is_some(),
        ttf_font: has_non_null("ttf_font"),
        all_graphs: optional_bool(args, "all_graphs")?.is_some(),
        csv_delimiter: has_non_null("csv_delimiter"),
        excluded_mode: has_non_null("excluded_mode"),
        include_column_titles: has_non_null("include_column_titles"),
        tidy: has_non_null("tidy"),
        tab_id: has_non_null("tab_id"),
        tab_index: false,
        pretty: has_non_null("pretty"),
    })
}

fn build_live_doc_export_params(
    format: DocumentExportFormat,
    spec: &ExportOptionsSpec,
    resolved_ttf_font: Option<&Path>,
    explicit_tidy: Option<bool>,
) -> Value {
    let mut obj = Map::new();
    obj.insert(String::from("format"), json!(format.as_str()));
    if let Some(sheet_id) = spec.sheet_id.as_ref() {
        obj.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    }
    if matches!(format, DocumentExportFormat::Png | DocumentExportFormat::Tiff | DocumentExportFormat::Jpg) {
        let dpi = spec.dpi.or_else(|| (spec.width_px.is_none() && spec.height_px.is_none()).then_some(DEFAULT_EXPORT_DPI));
        if let Some(dpi) = dpi {
            obj.insert(String::from("dpi"), json!(dpi));
        }
    }
    match format {
        DocumentExportFormat::Svg => {
            obj.insert(String::from("pretty"), json!(spec.pretty));
            if let Some(p) = spec.svg_precision {
                obj.insert(String::from("svg_precision"), json!(p));
            }
            obj.insert(String::from("svg_outline_text"), json!(spec.svg_outline_text));
            obj.insert(String::from("transparent_bg"), json!(spec.transparent_bg));
        }
        DocumentExportFormat::Pdf => {
            obj.insert(String::from("pdf_color_space"), json!(pdf_color_space_str(spec.pdf_color_space)));
            obj.insert(String::from("pdf_version"), json!(pdf_version_str(spec.pdf_version)));
            obj.insert(String::from("pdf_outline_text"), json!(spec.pdf_outline_text));
            if let Some(font) = resolved_ttf_font {
                obj.insert(String::from("ttf_font"), json!(font.display().to_string()));
            }
            obj.insert(String::from("all_graphs"), json!(spec.all_graphs));
        }
        DocumentExportFormat::Emf => {}
        DocumentExportFormat::Png => {
            if let Some(w) = spec.width_px {
                obj.insert(String::from("width_px"), json!(w));
            }
            if let Some(h) = spec.height_px {
                obj.insert(String::from("height_px"), json!(h));
            }
            obj.insert(String::from("transparent_bg"), json!(spec.transparent_bg));
            obj.insert(String::from("grayscale"), json!(spec.grayscale));
        }
        DocumentExportFormat::Tiff => {
            if let Some(w) = spec.width_px {
                obj.insert(String::from("width_px"), json!(w));
            }
            if let Some(h) = spec.height_px {
                obj.insert(String::from("height_px"), json!(h));
            }
            obj.insert(String::from("tiff_compression"), json!(tiff_compression_str(spec.tiff_compression)));
            obj.insert(String::from("transparent_bg"), json!(spec.transparent_bg));
            obj.insert(String::from("grayscale"), json!(spec.grayscale));
        }
        DocumentExportFormat::Jpg => {
            if let Some(w) = spec.width_px {
                obj.insert(String::from("width_px"), json!(w));
            }
            if let Some(h) = spec.height_px {
                obj.insert(String::from("height_px"), json!(h));
            }
            obj.insert(String::from("grayscale"), json!(spec.grayscale));
            if let Some(q) = spec.jpeg_quality {
                obj.insert(String::from("jpeg_quality"), json!(q));
            }
        }
        DocumentExportFormat::Csv | DocumentExportFormat::Tsv => {
            if let Some(tidy_val) = explicit_tidy {
                obj.insert(String::from("tidy"), json!(tidy_val));
            }
            if let Some(tab_id) = spec.tab_id.as_ref() {
                obj.insert(String::from("tab_id"), json!(tab_id));
            }
            if let Some(csv_opts) = spec.csv_options.as_ref() {
                obj.insert(String::from("csv_delimiter"), json!(csv_opts.delimiter.to_string()));
            }
        }
        DocumentExportFormat::Json => {
            obj.insert(String::from("pretty"), json!(spec.pretty));
        }
        DocumentExportFormat::Pptx | DocumentExportFormat::Docx => {
            obj.insert(String::from("dpi"), json!(spec.dpi.unwrap_or(DEFAULT_EXPORT_DPI)));
        }
    }
    Value::Object(obj)
}

fn parse_mcp_export_spec(
    args: &Map<String, Value>,
    format: DocumentExportFormat,
    sheet_id: Option<String>,
) -> Result<(ExportOptionsSpec, Option<String>, Option<bool>), ToolCallError> {
    let pretty_opt = optional_bool(args, "pretty")?;
    let explicit_tidy = optional_bool(args, "tidy")?;
    let tab_id = optional_non_empty_str(args, "tab_id")?;
    let csv_delim = optional_non_empty_str(args, "csv_delimiter")?;
    let csv_options = parse_csv_delimiter_opt(csv_delim.as_deref(), "csv_delimiter").map_err(invalid_params_from_engine)?;
    let svg_precision = match optional_u32_bounded(args, "svg_precision", 1, 8)? {
        Some(p) => Some(u8::try_from(p).map_err(|_| ToolCallError::InvalidParams(String::from("svg_precision out of bounds")))?),
        None => None,
    };
    let svg_outline_text_opt = optional_bool(args, "svg_outline_text")?;
    let pdf_color_space_opt = match optional_non_empty_str(args, "pdf_color_space")? {
        Some(raw) => Some(parse_pdf_color_space(&raw).map_err(invalid_params_from_engine)?),
        None => None,
    };
    let pdf_version_opt = match optional_non_empty_str(args, "pdf_version")? {
        Some(raw) => Some(parse_pdf_version(&raw).map_err(invalid_params_from_engine)?),
        None => None,
    };
    let pdf_outline_text_opt = optional_bool(args, "pdf_outline_text")?;
    let ttf_font = optional_non_empty_str(args, "ttf_font")?;
    let all_graphs_opt = optional_bool(args, "all_graphs")?;
    let dpi_opt = parse_dpi_opt(args.get("dpi")).map_err(invalid_params_from_engine)?;
    let width_px = optional_u32_bounded(args, "width_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    let height_px = optional_u32_bounded(args, "height_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    let tiff_compression_opt = match optional_non_empty_str(args, "tiff_compression")? {
        Some(raw) => Some(parse_tiff_compression(&raw).map_err(invalid_params_from_engine)?),
        None => None,
    };
    let transparent_bg_opt = optional_bool(args, "transparent_bg")?;
    let grayscale_opt = optional_bool(args, "grayscale")?;
    let jpeg_quality = match optional_u32_bounded(args, "jpeg_quality", 1, 100)? {
        Some(q) => Some(u8::try_from(q).map_err(|_| ToolCallError::InvalidParams(String::from("jpeg_quality out of bounds")))?),
        None => None,
    };

    ExportOptionApplicability {
        transparent_bg: transparent_bg_opt.is_some(),
        grayscale: grayscale_opt.is_some(),
        jpeg_quality: jpeg_quality.is_some(),
        tiff_compression: tiff_compression_opt.is_some(),
        dpi: dpi_opt.is_some(),
        width_px: width_px.is_some(),
        height_px: height_px.is_some(),
        svg_precision: svg_precision.is_some(),
        svg_outline_text: svg_outline_text_opt.is_some(),
        pdf_color_space: pdf_color_space_opt.is_some(),
        pdf_version: pdf_version_opt.is_some(),
        pdf_outline_text: pdf_outline_text_opt.is_some(),
        ttf_font: ttf_font.is_some(),
        all_graphs: all_graphs_opt.is_some(),
        csv_delimiter: csv_delim.is_some(),
        excluded_mode: false,
        include_column_titles: false,
        tidy: explicit_tidy.is_some(),
        tab_id: tab_id.is_some(),
        tab_index: false,
        pretty: pretty_opt.is_some(),
    }
    .validate(Some(format), format.as_str())
    .map_err(invalid_params_from_engine)?;

    let svg_outline_text = svg_outline_text_opt.unwrap_or(false);
    let pdf_outline_text = pdf_outline_text_opt.unwrap_or(false);
    let all_graphs = all_graphs_opt.unwrap_or(false);
    let transparent_bg = transparent_bg_opt.unwrap_or(false);
    let grayscale = grayscale_opt.unwrap_or(false);

    let mut spec = ExportOptionsSpec::new(format);
    spec.sheet_id = sheet_id.map(SheetId::new);
    spec.pretty = pretty_opt.unwrap_or(true);
    spec.tidy = resolve_tidy_flag(explicit_tidy, tab_id.as_deref()).map_err(invalid_params_from_engine)?;
    spec.tab_id = tab_id;
    spec.csv_options = csv_options;
    spec.svg_precision = svg_precision;
    spec.svg_outline_text = svg_outline_text;
    spec.pdf_color_space = pdf_color_space_opt.unwrap_or(PdfColorSpace::Srgb);
    spec.pdf_version = pdf_version_opt.unwrap_or(PdfVersion::Pdf17);
    spec.pdf_outline_text = pdf_outline_text;
    spec.all_graphs = all_graphs;
    spec.dpi = dpi_opt;
    spec.width_px = width_px;
    spec.height_px = height_px;
    spec.tiff_compression = tiff_compression_opt.unwrap_or(TiffCompression::Deflate);
    spec.sizing = RasterSizingPolicy::StrictLimits;
    spec.transparent_bg = transparent_bg;
    spec.grayscale = grayscale;
    spec.jpeg_quality = jpeg_quality;
    Ok((spec, ttf_font, explicit_tidy))
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::{DocumentExportFormat, ExportOptionsSpec, build_live_doc_export_params, format_inline_export_result};

    #[test]
    fn width_only_raster_export_omits_unspecified_dpi_for_live_control() {
        for format in [DocumentExportFormat::Png, DocumentExportFormat::Tiff, DocumentExportFormat::Jpg] {
            let mut spec = ExportOptionsSpec::new(format);
            spec.width_px = Some(360);
            for dpi in [None, Some(120)] {
                spec.dpi = dpi;
                let params = build_live_doc_export_params(format, &spec, None, None);
                assert_eq!(params["width_px"], json!(360));
                assert_eq!(params.get("dpi"), dpi.map(|dpi| json!(dpi)).as_ref(), "{format:?}");
            }
        }
    }

    #[test]
    fn cb_609_inline_text_and_json_exports_enforce_wire_budget() {
        // 5 MiB of control bytes (< 6 MiB raw budget) expands 6x (\u0001) on JSON wire serialization,
        // exceeding MAX_TOOL_RESULT_WIRE_BYTES.
        let control_payload = "\x01".repeat(5 * 1024 * 1024);
        let csv_res = format_inline_export_result("csv", "sheet-1", control_payload.as_bytes(), None).expect("inline csv result");
        assert!(csv_res.is_error);
        assert_eq!(csv_res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));

        // 5.5 MiB JSON payload with quotes expands past MAX_TOOL_RESULT_WIRE_BYTES when emitted both
        // as structured_content and JSON-escaped content[0].text.
        let escaped_json = format!("{{\"s\":\"{}\"}}", "\\\"".repeat(2_800_000));
        let json_res = format_inline_export_result("json", "sheet-1", escaped_json.as_bytes(), None).expect("inline json result");
        assert!(json_res.is_error);
        assert_eq!(json_res.structured_content.as_ref().and_then(|v| v.get("code")), Some(&json!("resource_limit")));
        assert!(
            json_res
                .structured_content
                .as_ref()
                .and_then(|v| v.get("remediation"))
                .and_then(Value::as_str)
                .is_some_and(|r| r.contains("output_path"))
        );
    }

    #[test]
    fn validate_inline_export_request_budget_rejects_oversized_uncompressed_tiff() {
        use curvebook_doc::{ErrorCode, ProjectDocument};
        use curvebook_engine::services::{ExportArtifactFormat, ExportArtifactRequest, ExportTarget, RasterSizingPolicy};
        use curvebook_render::TiffCompression;

        use super::validate_inline_export_request_budget;

        let doc = ProjectDocument::new("budget-test").expect("valid doc");
        let base_req = |width_px, height_px, compression| ExportArtifactRequest {
            target: ExportTarget::AutoOrExplicit(None),
            format: ExportArtifactFormat::Tiff {
                width_px,
                height_px,
                dpi: None,
                compression,
                sizing: RasterSizingPolicy::StrictLimits,
                transparent_bg: false,
                grayscale: false,
            },
            strict: false,
        };

        validate_inline_export_request_budget(&doc, &base_req(Some(64), Some(64), TiffCompression::None)).expect("small uncompressed TIFF passes");
        validate_inline_export_request_budget(&doc, &base_req(Some(2000), Some(2000), TiffCompression::Lzw))
            .expect("compressed TIFF skips raw check");

        let err = validate_inline_export_request_budget(&doc, &base_req(Some(2000), Some(2000), TiffCompression::None))
            .expect_err("2000x2000 RGB uncompressed TIFF exceeds 6 MiB inline budget");
        assert_eq!(err.code, ErrorCode::ResourceLimit);
    }
}
