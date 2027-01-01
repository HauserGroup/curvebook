//! MCP `resources/list`, `resources/templates/list`, and `resources/read` handlers exposing active `Session` sheets and results.

use std::borrow::Cow;
use std::fmt::Write as _;

use curvebook_doc::{
    AnalysisKind, ChecklistItem, DataSheet, ErrorCode, FitMethod, FittedCurveOverlay, PairwiseComparisonRecord, ProjectDocument, ResultCellDetail,
    ResultScalarEntry, ResultSheet, ResultStatus, ResultTab, SheetId, SheetSection,
};
pub(crate) use curvebook_engine::services::{
    BoundedVecWriter, DocumentExportFormat, ExportOptionsSpec, MAX_CSV_PREVIEW_ROWS, MAX_RESULT_PREVIEW_CHECKLIST, MAX_RESULT_PREVIEW_ROWS,
    MAX_RESULT_PREVIEW_SCALARS, export_document_artifact, serialized_json_len_bounded, slice_preview_vec, slice_result_tabs_preview_with_opts,
};
use curvebook_format::export_result_sheet_json;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Resource entry returned inside MCP `resources/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceDescriptor {
    pub uri: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// Resource template entry returned inside MCP `resources/templates/list`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceTemplateDescriptor {
    #[serde(rename = "uriTemplate")]
    pub uri_template: String,
    pub name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    pub description: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
}

/// Enumerate canonical MCP resource URI templates supported by `resources/read`.
#[must_use]
pub fn list_resource_templates() -> Vec<ResourceTemplateDescriptor> {
    vec![
        ResourceTemplateDescriptor {
            uri_template: String::from("sheet://{id}"),
            name: String::from("Sheet summary"),
            title: Some(String::from("Sheet Summary")),
            description: String::from("Active project sheet summary/preview (supports optional `?max_rows=N&tab_id=<id>&detail=summary|full`)."),
            mime_type: String::from("application/json"),
        },
        ResourceTemplateDescriptor {
            uri_template: String::from("result://{id}"),
            name: String::from("Result sheet JSON"),
            title: Some(String::from("Result Sheet JSON")),
            description: String::from(
                "Canonical computed ResultSheet JSON export (supports `?include_curves=false` or `?detail=summary` to omit dense curve sample arrays).",
            ),
            mime_type: String::from("application/json"),
        },
        ResourceTemplateDescriptor {
            uri_template: String::from("graph://{id}"),
            name: String::from("Graph / layout image"),
            title: Some(String::from("Rendered Graph / Layout Image")),
            description: String::from(
                "Rendered GraphSheet or LayoutSheet image (supports optional `?format=png|svg&dpi=18..600`, default PNG at 144 DPI).",
            ),
            mime_type: String::from("image/png"),
        },
    ]
}

/// Content entry returned inside MCP `resources/read`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResourceContent {
    pub uri: String,
    #[serde(rename = "mimeType")]
    pub mime_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub blob: Option<String>,
}

/// Failure modes for MCP resource discovery and lookup.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ResourceError {
    /// URI or request parameter syntax was invalid (`-32602`).
    InvalidUri(String),
    /// Requested sheet or result resource does not exist (`-32002`).
    NotFound(String),
    /// Resource payload exceeded the inline MCP transport byte budget (`ErrorCode::ResourceLimit`).
    ResourceLimit { message: String, remediation: String },
    /// Serialization error while formatting resource contents (`-32603`).
    Internal(String),
}

impl std::fmt::Display for ResourceError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::InvalidUri(msg) | Self::NotFound(msg) | Self::Internal(msg) | Self::ResourceLimit { message: msg, .. } => f.write_str(msg),
        }
    }
}

/// Maximum wire-serialized byte size permitted for a single resource `text` field inside
/// `resources/read` (leaving headroom below `MAX_RESPONSE_BYTES` (`16 MiB`) for JSON-RPC framing).
pub(crate) const MAX_RESOURCE_TEXT_WIRE_BYTES: usize = crate::protocol::MAX_RESPONSE_BYTES - 64 * 1024;

pub(crate) const SHEET_RESOURCE_REMEDIATION: &str = "Pass query parameters such as `?detail=summary`, `?include_curves=false`, `?tab_id=<id>`, or `?max_rows=<N>` on `sheet://`, or export to disk via the `export_file` tool with `output_path`.";

pub(crate) const RESULT_RESOURCE_REMEDIATION: &str = "Pass query parameters such as `?include_curves=false`, `?detail=summary`, `?tab_id=<id>`, or `?max_rows=<N>` on `result://`, or export to disk via the `export_file` tool with `output_path`.";

pub(crate) const GRAPH_RESOURCE_REMEDIATION: &str =
    "Use a lower `?dpi=<18..600>` or `?format=svg`, or call the `export_file` tool with `output_path` to write large figures to disk.";

pub(crate) fn check_resource_inline_bytes(uri: &str, raw_bytes_len: usize, remediation: &str) -> Result<(), ResourceError> {
    let limit = crate::formats::MAX_INLINE_EXPORT_BYTES;
    if raw_bytes_len > limit {
        return Err(ResourceError::ResourceLimit {
            message: format!("resource `{uri}` ({raw_bytes_len} bytes) exceeds maximum inline resource budget of {limit} bytes"),
            remediation: remediation.to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn check_resource_base64_budget(uri: &str, b64: &str, remediation: &str) -> Result<(), ResourceError> {
    let limit = crate::formats::MAX_INLINE_EXPORT_BYTES;
    let max_b64_len = (limit / 3 + 2) * 4;
    let trimmed_len = b64.trim().len();
    if trimmed_len > max_b64_len {
        return Err(ResourceError::ResourceLimit {
            message: format!("resource `{uri}` base64 payload ({trimmed_len} chars) exceeds maximum inline resource budget of {limit} raw bytes"),
            remediation: remediation.to_owned(),
        });
    }
    Ok(())
}

pub(crate) fn serialize_sheet_resource_json(uri: &str, value: &Value) -> Result<String, ResourceError> {
    let mut writer = BoundedVecWriter::new(crate::formats::MAX_INLINE_EXPORT_BYTES);
    if let Err(err) = serde_json::to_writer(&mut writer, value) {
        if writer.exceeded() {
            return Err(ResourceError::ResourceLimit {
                message: format!("resource `{uri}` exceeds maximum inline resource budget of {} bytes", crate::formats::MAX_INLINE_EXPORT_BYTES),
                remediation: SHEET_RESOURCE_REMEDIATION.to_owned(),
            });
        }
        return Err(ResourceError::Internal(format!("JSON serialization failed: {err}")));
    }
    let compact = String::from_utf8(writer.into_inner()).map_err(|err| ResourceError::Internal(format!("JSON UTF-8 error: {err}")))?;
    check_resource_text_budget(uri, &compact, SHEET_RESOURCE_REMEDIATION)?;
    Ok(compact)
}

pub(crate) fn check_resource_text_budget(uri: &str, text: &str, remediation: &str) -> Result<(), ResourceError> {
    check_resource_inline_bytes(uri, text.len(), remediation)?;
    if serialized_json_len_bounded(&text, MAX_RESOURCE_TEXT_WIRE_BYTES).is_none() {
        return Err(ResourceError::ResourceLimit {
            message: format!("resource `{uri}` wire-escaped text exceeds maximum {MAX_RESOURCE_TEXT_WIRE_BYTES} byte budget"),
            remediation: remediation.to_owned(),
        });
    }
    Ok(())
}

/// Enumerate all `sheet://<id>`, `result://<id>`, and `graph://<id>` resources in `doc`.
#[must_use]
pub fn list_resources(doc: &ProjectDocument) -> Vec<ResourceDescriptor> {
    let mut out = Vec::with_capacity(doc.total_sheet_count() + doc.result_sheets.len() + doc.graph_sheets.len() + doc.layout_sheets.len());

    for ds in &doc.data_sheets {
        out.push(ResourceDescriptor {
            uri: resource_uri("sheet", ds.id.as_str()),
            name: ds.title.clone(),
            title: Some(ds.title.clone()),
            description: format!("{} data sheet ({} rows x {} cols)", ds.kind().label(), ds.archetype.row_count(), ds.archetype.column_count()),
            mime_type: String::from("application/json"),
        });
    }
    for info in &doc.info_sheets {
        out.push(ResourceDescriptor {
            uri: resource_uri("sheet", info.id.as_str()),
            name: info.title.clone(),
            title: Some(info.title.clone()),
            description: format!("Info sheet ({} constants)", info.constants.len()),
            mime_type: String::from("application/json"),
        });
    }
    for rs in &doc.result_sheets {
        out.push(ResourceDescriptor {
            uri: resource_uri("sheet", rs.id.as_str()),
            name: rs.title().to_owned(),
            title: Some(rs.title().to_owned()),
            description: format!("Result sheet summary ({} tabs, {} scalars)", rs.tabs.len(), rs.scalars.len()),
            mime_type: String::from("application/json"),
        });
        out.push(ResourceDescriptor {
            uri: resource_uri("result", rs.id.as_str()),
            name: format!("{} (Result)", rs.title()),
            title: Some(format!("{} (Result JSON)", rs.title())),
            description: format!("Canonical statistical/regression JSON output for '{}'", rs.id.as_str()),
            mime_type: String::from("application/json"),
        });
    }
    for gs in &doc.graph_sheets {
        out.push(ResourceDescriptor {
            uri: resource_uri("sheet", gs.id.as_str()),
            name: gs.title.clone(),
            title: Some(gs.title.clone()),
            description: format!("Graph sheet ({} series)", gs.spec.series.len()),
            mime_type: String::from("application/json"),
        });
        out.push(ResourceDescriptor {
            uri: resource_uri("graph", gs.id.as_str()),
            name: format!("{} (Graph)", gs.title),
            title: Some(format!("{} (Rendered Image)", gs.title)),
            description: format!(
                "Rendered graph image for '{}' ({} series; supports ?format=png|svg&dpi=18..600)",
                gs.id.as_str(),
                gs.spec.series.len()
            ),
            mime_type: String::from("image/png"),
        });
    }
    for ls in &doc.layout_sheets {
        out.push(ResourceDescriptor {
            uri: resource_uri("sheet", ls.id.as_str()),
            name: ls.title.clone(),
            title: Some(ls.title.clone()),
            description: format!("Layout sheet ({} items)", ls.spec.items.len()),
            mime_type: String::from("application/json"),
        });
        out.push(ResourceDescriptor {
            uri: resource_uri("graph", ls.id.as_str()),
            name: format!("{} (Layout)", ls.title),
            title: Some(format!("{} (Rendered Image)", ls.title)),
            description: format!(
                "Rendered layout image for '{}' ({} items; supports ?format=png|svg&dpi=18..600)",
                ls.id.as_str(),
                ls.spec.items.len()
            ),
            mime_type: String::from("image/png"),
        });
    }

    out
}

/// Read a single `sheet://<id>`, `result://<id>`, or `graph://<id>` resource from `doc`.
pub fn read_resource(doc: &ProjectDocument, uri: &str) -> Result<Vec<ResourceContent>, ResourceError> {
    let trimmed = uri.trim();
    if let Some(sheet_raw) = trimmed.strip_prefix("sheet://") {
        let (id_str, query) = split_resource_query(sheet_raw)?;
        if id_str.trim().is_empty() {
            return Err(ResourceError::InvalidUri(String::from("sheet:// URI requires a non-empty sheet id")));
        }
        return read_sheet_resource(doc, trimmed, &id_str, &query);
    }
    if let Some(result_raw) = trimmed.strip_prefix("result://") {
        let (id_str, query) = split_resource_query(result_raw)?;
        if id_str.trim().is_empty() {
            return Err(ResourceError::InvalidUri(String::from("result:// URI requires a non-empty result sheet id")));
        }
        return read_result_resource(doc, trimmed, &id_str, &query);
    }
    if let Some(graph_raw) = trimmed.strip_prefix("graph://") {
        let (id_str, query) = split_resource_query(graph_raw)?;
        if id_str.trim().is_empty() {
            return Err(ResourceError::InvalidUri(String::from("graph:// URI requires a non-empty graph or layout sheet id")));
        }
        return read_graph_resource(doc, trimmed, &id_str, &query);
    }
    Err(ResourceError::InvalidUri(format!("unsupported resource URI scheme '{trimmed}'; expected sheet://<id>, result://<id>, or graph://<id>")))
}

/// Supported image output formats for `graph://<id>` resources.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum GraphResourceFormat {
    #[default]
    Png,
    Svg,
}

/// Default raster DPI for `graph://<id>` PNG exports.
pub(crate) const DEFAULT_GRAPH_RESOURCE_DPI: u16 = 144;
/// Minimum allowed raster DPI for `graph://<id>?dpi=<N>`.
pub(crate) const MIN_GRAPH_RESOURCE_DPI: u16 = 18;
/// Maximum allowed raster DPI for `graph://<id>?dpi=<N>`.
pub(crate) const MAX_GRAPH_RESOURCE_DPI: u16 = 600;

#[derive(Default)]
pub(crate) struct ResourceQuery {
    pub(crate) include_curves: Option<bool>,
    pub(crate) detail_summary: bool,
    pub(crate) detail_explicit: bool,
    pub(crate) max_rows: Option<usize>,
    pub(crate) tab_id: Option<String>,
    pub(crate) format: Option<GraphResourceFormat>,
    pub(crate) dpi: Option<u16>,
}

/// Build the `<scheme>://<id>` URI advertised for a sheet, percent-encoding the id.
///
/// Sheet ids may contain `?`, `#`, `%`, `&` and other characters that are delimiters in a URI,
/// so the id is percent-encoded as an RFC 3986 path segment and decoded again by
/// [`split_resource_query`]; ids made of ordinary characters are unchanged (`CB-1127`).
#[must_use]
pub(crate) fn resource_uri(scheme: &str, id: &str) -> String {
    let mut out = String::with_capacity(scheme.len() + 3 + id.len());
    out.push_str(scheme);
    out.push_str("://");
    for ch in id.chars() {
        // Encode ASCII characters outside RFC 3986 `pchar` (minus `&` / `=`, harmless before the
        // `?`) plus `%` itself. Non-ASCII characters stay as-is (RFC 3987 IRI).
        if ch.is_ascii() && !(ch.is_ascii_alphanumeric() || "-._~!$&'()*+,;=:@".contains(ch)) {
            let _ = write!(out, "%{:02X}", u32::from(ch));
        } else {
            out.push(ch);
        }
    }
    out
}

/// Percent-decode one resource URI component. Only well-formed `%XX` escapes are decoded, so a
/// hand-written URI with a literal `%` that is not followed by two hex digits still resolves.
fn percent_decode_component(raw: &str) -> Result<Cow<'_, str>, ResourceError> {
    if !raw.contains('%') {
        return Ok(Cow::Borrowed(raw));
    }
    let bytes = raw.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut idx = 0;
    while let Some(&byte) = bytes.get(idx) {
        let escaped = (byte == b'%')
            .then(|| bytes.get(idx + 1..idx + 3))
            .flatten()
            .and_then(|hex| std::str::from_utf8(hex).ok())
            .and_then(|hex| u8::from_str_radix(hex, 16).ok());
        if let Some(decoded) = escaped {
            out.push(decoded);
            idx += 3;
        } else {
            out.push(byte);
            idx += 1;
        }
    }
    String::from_utf8(out)
        .map(Cow::Owned)
        .map_err(|_| ResourceError::InvalidUri(format!("resource URI component '{raw}' does not percent-decode to UTF-8")))
}

/// Split a resource URI body into its percent-decoded id and parsed query.
pub(crate) fn split_resource_query(raw: &str) -> Result<(Cow<'_, str>, ResourceQuery), ResourceError> {
    let Some((id, query_str)) = raw.split_once('?') else {
        return Ok((percent_decode_component(raw)?, ResourceQuery::default()));
    };
    let id = percent_decode_component(id)?;
    let mut query = ResourceQuery::default();
    for pair in query_str.split('&').filter(|s| !s.is_empty()) {
        let (key, val) = pair
            .split_once('=')
            .ok_or_else(|| ResourceError::InvalidUri(format!("invalid query parameter '{pair}' in resource URI; expected key=value")))?;
        let key = percent_decode_component(key)?;
        let val = percent_decode_component(val)?;
        let val = val.as_ref();
        match key.as_ref() {
            "include_curves" => match val.to_ascii_lowercase().as_str() {
                "true" | "1" => query.include_curves = Some(true),
                "false" | "0" => query.include_curves = Some(false),
                _ => {
                    return Err(ResourceError::InvalidUri(format!("invalid `include_curves` value '{val}'; expected true or false")));
                }
            },
            "detail" => match val.to_ascii_lowercase().as_str() {
                "summary" | "compact" => {
                    query.detail_summary = true;
                    query.detail_explicit = true;
                }
                "full" => {
                    query.detail_summary = false;
                    query.detail_explicit = true;
                }
                _ => {
                    return Err(ResourceError::InvalidUri(format!("invalid `detail` value '{val}'; expected summary, compact, or full")));
                }
            },
            "max_rows" => {
                let parsed = val
                    .parse::<usize>()
                    .map_err(|_| ResourceError::InvalidUri(format!("invalid `max_rows` value '{val}'; expected positive integer")))?;
                if parsed == 0 || parsed > MAX_CSV_PREVIEW_ROWS {
                    return Err(ResourceError::InvalidUri(format!("`max_rows` must be in 1..={MAX_CSV_PREVIEW_ROWS}, got {parsed}")));
                }
                query.max_rows = Some(parsed);
            }
            "tab_id" => {
                if val.trim().is_empty() {
                    return Err(ResourceError::InvalidUri(String::from("`tab_id` query parameter must not be empty")));
                }
                query.tab_id = Some(val.to_owned());
            }
            "format" => match val.to_ascii_lowercase().as_str() {
                "png" => query.format = Some(GraphResourceFormat::Png),
                "svg" => query.format = Some(GraphResourceFormat::Svg),
                _ => {
                    return Err(ResourceError::InvalidUri(format!("invalid `format` value '{val}'; expected png or svg")));
                }
            },
            "dpi" => {
                let parsed = val.parse::<u16>().map_err(|_| {
                    ResourceError::InvalidUri(format!(
                        "invalid `dpi` value '{val}'; expected integer in {MIN_GRAPH_RESOURCE_DPI}..={MAX_GRAPH_RESOURCE_DPI}"
                    ))
                })?;
                if !(MIN_GRAPH_RESOURCE_DPI..=MAX_GRAPH_RESOURCE_DPI).contains(&parsed) {
                    return Err(ResourceError::InvalidUri(format!(
                        "`dpi` must be in {MIN_GRAPH_RESOURCE_DPI}..={MAX_GRAPH_RESOURCE_DPI}, got {parsed}"
                    )));
                }
                query.dpi = Some(parsed);
            }
            other => {
                return Err(ResourceError::InvalidUri(format!(
                    "unsupported resource query parameter '{other}'; supported: detail, dpi, format, include_curves, max_rows, tab_id"
                )));
            }
        }
    }
    Ok((id, query))
}

pub(crate) fn validate_sheet_query_for_section(section: &str, query: &ResourceQuery) -> Result<(), ResourceError> {
    if query.format.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`format` query parameter applies only to `graph://` resources")));
    }
    if query.dpi.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`dpi` query parameter applies only to `graph://` resources")));
    }
    if section != "analyses" {
        if query.tab_id.is_some() {
            return Err(ResourceError::InvalidUri(format!(
                "`tab_id` query parameter applies only to ResultSheet (`analyses`) resources, not `{section}`"
            )));
        }
        if query.include_curves.is_some() {
            return Err(ResourceError::InvalidUri(format!(
                "`include_curves` query parameter applies only to ResultSheet (`analyses`) resources, not `{section}`"
            )));
        }
        if query.detail_explicit {
            return Err(ResourceError::InvalidUri(format!(
                "`detail` query parameter applies only to ResultSheet (`analyses`) resources, not `{section}`"
            )));
        }
    }
    if !matches!(section, "data" | "analyses") && query.max_rows.is_some() {
        return Err(ResourceError::InvalidUri(format!(
            "`max_rows` query parameter applies only to `data` and `analyses` sheet resources, not `{section}`"
        )));
    }
    Ok(())
}

pub(crate) fn validate_graph_query(query: &ResourceQuery) -> Result<(), ResourceError> {
    if query.include_curves.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`include_curves` query parameter does not apply to `graph://` resources")));
    }
    if query.detail_explicit {
        return Err(ResourceError::InvalidUri(String::from("`detail` query parameter does not apply to `graph://` resources")));
    }
    if query.max_rows.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`max_rows` query parameter does not apply to `graph://` resources")));
    }
    if query.tab_id.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`tab_id` query parameter does not apply to `graph://` resources")));
    }
    if query.format == Some(GraphResourceFormat::Svg) && query.dpi.is_some() {
        return Err(ResourceError::InvalidUri(String::from(
            "`dpi` query parameter applies only to raster `format=png` graph resources, not `format=svg`",
        )));
    }
    Ok(())
}

/// Build `doc.export` JSON-RPC parameters for a live-attached `graph://<id>` resource read.
#[must_use]
pub(crate) fn read_live_graph_resource_params(id_str: &str, query: &ResourceQuery) -> Value {
    match query.format.unwrap_or(GraphResourceFormat::Png) {
        GraphResourceFormat::Png => json!({
            "format": "png",
            "sheet_id": id_str,
            "dpi": query.dpi.unwrap_or(DEFAULT_GRAPH_RESOURCE_DPI),
        }),
        GraphResourceFormat::Svg => json!({
            "format": "svg",
            "sheet_id": id_str,
        }),
    }
}

fn read_graph_resource(doc: &ProjectDocument, uri: &str, id_str: &str, query: &ResourceQuery) -> Result<Vec<ResourceContent>, ResourceError> {
    validate_graph_query(query)?;
    let target = SheetId::new(id_str);
    if !matches!(doc.sheet_section(&target), Some(SheetSection::Graphs | SheetSection::Layouts)) {
        return Err(ResourceError::NotFound(format!("resource not found: {uri}")));
    }

    let format = query.format.unwrap_or(GraphResourceFormat::Png);
    let mut spec = match format {
        GraphResourceFormat::Png => {
            let mut s = ExportOptionsSpec::new(DocumentExportFormat::Png);
            s.dpi = Some(query.dpi.unwrap_or(DEFAULT_GRAPH_RESOURCE_DPI));
            s
        }
        GraphResourceFormat::Svg => ExportOptionsSpec::new(DocumentExportFormat::Svg),
    };
    spec.sheet_id = Some(target);

    let req = spec.into_artifact_request(doc, false).map_err(|err| {
        if err.code == ErrorCode::NotFound {
            ResourceError::NotFound(format!("resource not found: {uri}"))
        } else {
            ResourceError::Internal(err.message().to_owned())
        }
    })?;
    let artifact = export_document_artifact(doc, &req, None, "resources/read").map_err(|err| {
        if err.code == ErrorCode::NotFound {
            ResourceError::NotFound(format!("resource not found: {uri}"))
        } else {
            ResourceError::Internal(err.message().to_owned())
        }
    })?;

    check_resource_inline_bytes(uri, artifact.bytes.len(), GRAPH_RESOURCE_REMEDIATION)?;
    match format {
        GraphResourceFormat::Png => Ok(vec![ResourceContent {
            uri: uri.to_owned(),
            mime_type: String::from("image/png"),
            text: None,
            blob: Some(curvebook_platform::base64::encode(&artifact.bytes)),
        }]),
        GraphResourceFormat::Svg => {
            let svg = String::from_utf8(artifact.bytes).map_err(|err| ResourceError::Internal(format!("SVG UTF-8 decode failed: {err}")))?;
            check_resource_text_budget(uri, &svg, GRAPH_RESOURCE_REMEDIATION)?;
            Ok(vec![ResourceContent { uri: uri.to_owned(), mime_type: String::from("image/svg+xml"), text: Some(svg), blob: None }])
        }
    }
}

pub(crate) fn build_csv_preview_with_limit(ds: &DataSheet, max_rows: usize) -> Result<(String, bool), ResourceError> {
    curvebook_engine::services::build_csv_preview_with_limit(ds, max_rows).map_err(|err| ResourceError::Internal(err.message().to_owned()))
}

/// Deserialized representation of `doc.export { format: "json" }` for a [`ResultSheet`].
#[derive(Debug, Clone, Deserialize)]
pub(crate) struct ExportedResultSheet {
    pub(crate) id: SheetId,
    #[serde(default)]
    pub(crate) title: String,
    pub(crate) status: ResultStatus,
    pub(crate) analysis: curvebook_doc::AnalysisSpec,
    #[serde(default)]
    pub(crate) scalars: Vec<ResultScalarEntry>,
    #[serde(default)]
    pub(crate) tabs: Vec<ResultTab>,
    #[serde(default)]
    pub(crate) pairwise_comparisons: Vec<PairwiseComparisonRecord>,
    #[serde(default)]
    pub(crate) fitted_curves: Vec<FittedCurveOverlay>,
    #[serde(default)]
    pub(crate) analyzable_data: Option<DataSheet>,
    #[serde(default)]
    pub(crate) checklist: Vec<ChecklistItem>,
    #[serde(default)]
    pub(crate) cell_details: Vec<ResultCellDetail>,
}

/// Borrowed view over either a headless [`ResultSheet`] or a live-exported [`ExportedResultSheet`],
/// ensuring headless and live-attach MCP endpoints share a single serializer (`CB-091`).
pub(crate) struct ResultSheetView<'a> {
    pub(crate) id: &'a SheetId,
    pub(crate) title: &'a str,
    pub(crate) source_sheet_id: Option<&'a SheetId>,
    pub(crate) selected_data_sets: &'a [usize],
    pub(crate) status: &'a ResultStatus,
    pub(crate) has_analyzable_data: bool,
    pub(crate) is_robust_cauchy: bool,
    pub(crate) tabs: &'a [ResultTab],
    pub(crate) scalars: &'a [ResultScalarEntry],
    pub(crate) pairwise_comparisons: &'a [PairwiseComparisonRecord],
    pub(crate) fitted_curves: &'a [FittedCurveOverlay],
    pub(crate) checklist: &'a [ChecklistItem],
    pub(crate) cell_details: &'a [ResultCellDetail],
}

impl<'a> ResultSheetView<'a> {
    pub(crate) fn from_sheet(rs: &'a ResultSheet) -> Self {
        Self {
            id: &rs.id,
            title: rs.title(),
            source_sheet_id: rs.analysis.source_sheet_id.as_ref(),
            selected_data_sets: &rs.analysis.selected_data_sets,
            status: &rs.status,
            has_analyzable_data: rs.analyzable_data.is_some(),
            is_robust_cauchy: matches!(&rs.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.method == FitMethod::RobustCauchy),
            tabs: &rs.tabs,
            scalars: &rs.scalars,
            pairwise_comparisons: &rs.pairwise_comparisons,
            fitted_curves: &rs.fitted_curves,
            checklist: &rs.checklist,
            cell_details: &rs.cell_details,
        }
    }

    pub(crate) fn from_exported(rs: &'a ExportedResultSheet) -> Self {
        let title = if rs.title.trim().is_empty() { rs.analysis.effective_title() } else { rs.title.as_str() };
        Self {
            id: &rs.id,
            title,
            source_sheet_id: rs.analysis.source_sheet_id.as_ref(),
            selected_data_sets: &rs.analysis.selected_data_sets,
            status: &rs.status,
            has_analyzable_data: rs.analyzable_data.is_some(),
            is_robust_cauchy: matches!(&rs.analysis.kind, AnalysisKind::NonlinearRegression(nl) if nl.method == FitMethod::RobustCauchy),
            tabs: &rs.tabs,
            scalars: &rs.scalars,
            pairwise_comparisons: &rs.pairwise_comparisons,
            fitted_curves: &rs.fitted_curves,
            checklist: &rs.checklist,
            cell_details: &rs.cell_details,
        }
    }
}

pub(crate) fn format_result_sheet_as_sheet_resource(uri: &str, view: &ResultSheetView<'_>, deps: &[SheetId], query: &ResourceQuery) -> Value {
    let row_cap = query.max_rows.unwrap_or(MAX_RESULT_PREVIEW_ROWS);
    let (tabs_preview, tabs_truncated) = slice_result_tabs_preview_with_opts(view.tabs, row_cap, query.tab_id.as_deref());
    let (scalars_preview, scalars_truncated) = slice_preview_vec(view.scalars, MAX_RESULT_PREVIEW_SCALARS);
    let (checklist_preview, checklist_truncated) = slice_preview_vec(view.checklist, MAX_RESULT_PREVIEW_CHECKLIST);
    let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
    let curves_val = if include_curves {
        serde_json::to_value(view.fitted_curves).unwrap_or_else(|_| json!([]))
    } else {
        Value::Array(view.fitted_curves.iter().map(summarize_fitted_curve_meta).collect())
    };
    let mut payload = json!({
        "uri": uri,
        "section": "analyses",
        "id": view.id,
        "title": view.title,
        "source_sheet_id": view.source_sheet_id,
        "selected_data_sets": view.selected_data_sets,
        "status": view.status,
        "has_analyzable_data": view.has_analyzable_data,
        "tabs": tabs_preview,
        "tabs_truncated": tabs_truncated,
        "scalars": scalars_preview,
        "scalars_truncated": scalars_truncated,
        "pairwise_comparisons": view.pairwise_comparisons,
        "fitted_curves": curves_val,
        "checklist": checklist_preview,
        "checklist_truncated": checklist_truncated,
        "upstream_dependencies": deps,
    });
    if view.is_robust_cauchy
        && let Some(obj) = payload.as_object_mut()
    {
        obj.insert(String::from("inference_availability"), Value::String(String::from("NotApplicableInRobustMode")));
    }
    payload
}

fn read_sheet_resource(doc: &ProjectDocument, uri: &str, id_str: &str, query: &ResourceQuery) -> Result<Vec<ResourceContent>, ResourceError> {
    let target = SheetId::new(id_str);
    let deps = doc.upstream_dependencies(&target);
    let Some(section) = doc.sheet_section(&target) else {
        return Err(ResourceError::NotFound(format!("resource not found: {uri}")));
    };

    let section_name = match section {
        SheetSection::Data => "data",
        SheetSection::Info => "info",
        SheetSection::Analyses => "analyses",
        SheetSection::Graphs => "graphs",
        SheetSection::Layouts => "layouts",
    };
    validate_sheet_query_for_section(section_name, query)?;

    let payload: Option<Value> = match section {
        SheetSection::Data => match doc.data_sheet(&target) {
            Some(ds) => {
                let row_cap = query.max_rows.unwrap_or(MAX_CSV_PREVIEW_ROWS);
                let (csv_preview, csv_preview_truncated) = build_csv_preview_with_limit(ds, row_cap)?;
                Some(json!({
                    "uri": uri,
                    "section": "data",
                    "id": ds.id,
                    "title": ds.title,
                    "kind": ds.kind().label(),
                    "frozen": ds.frozen,
                    "info_sheet_id": ds.info_sheet_id,
                    "rows": ds.archetype.row_count(),
                    "columns": ds.archetype.column_count(),
                    "csv_preview": csv_preview,
                    "csv_preview_truncated": csv_preview_truncated,
                    "linked_regions": ds.linked_regions,
                    "upstream_dependencies": deps,
                }))
            }
            None => None,
        },
        SheetSection::Info => doc.info_sheet(&target).map(|info| {
            json!({
                "uri": uri,
                "section": "info",
                "id": info.id,
                "title": info.title,
                "linked_data_sheets": info.linked_data_sheets,
                "constants": info.constants,
                "notes_markdown": info.notes_markdown,
                "upstream_dependencies": deps,
            })
        }),
        SheetSection::Analyses => match doc.result_sheet(&target) {
            Some(rs) => {
                if let Some(target_tab) = query.tab_id.as_deref()
                    && !rs.tabs.iter().any(|t| t.id == target_tab)
                {
                    let available: Vec<&str> = rs.tabs.iter().map(|t| t.id.as_str()).collect();
                    return Err(ResourceError::NotFound(format!(
                        "tab_id '{target_tab}' not found on '{}'; available tab_ids: {}",
                        rs.id.as_str(),
                        available.join(", ")
                    )));
                }
                let view = ResultSheetView::from_sheet(rs);
                Some(format_result_sheet_as_sheet_resource(uri, &view, &deps, query))
            }
            None => None,
        },
        SheetSection::Graphs => doc.graph_sheet(&target).map(|gs| {
            json!({
                "uri": uri,
                "section": "graphs",
                "id": gs.id,
                "title": gs.title,
                "initialized": gs.initialized,
                "spec": gs.spec,
                "upstream_dependencies": deps,
            })
        }),
        SheetSection::Layouts => doc.layout_sheet(&target).map(|ls| {
            json!({
                "uri": uri,
                "section": "layouts",
                "id": ls.id,
                "title": ls.title,
                "spec": ls.spec,
                "upstream_dependencies": deps,
            })
        }),
    };

    let Some(val) = payload else {
        return Err(ResourceError::NotFound(format!("resource not found: {uri}")));
    };
    let text = serialize_sheet_resource_json(uri, &val)?;
    Ok(vec![ResourceContent { uri: uri.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }])
}

fn summarize_fitted_curve_meta(curve: &curvebook_doc::FittedCurveOverlay) -> Value {
    json!({
        "data_set_index": curve.data_set_index,
        "equation_id": curve.equation_id,
        "converged": curve.converged,
        "ambiguous": curve.ambiguous,
        "points_count": curve.points.len(),
        "points_omitted": true,
    })
}

fn is_false(v: &bool) -> bool {
    !*v
}

#[derive(Serialize)]
struct FilteredResultTabJson<'a> {
    id: &'a str,
    title: &'a str,
    kind: curvebook_doc::ResultTabKind,
    column_headers: &'a [String],
    row_labels: &'a [String],
    rows: &'a [Vec<curvebook_doc::ResultCell>],
    footnotes: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    total_rows: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    truncated: Option<bool>,
}

#[derive(Serialize)]
struct FittedCurveMetaSummary<'a> {
    data_set_index: usize,
    equation_id: &'a str,
    converged: bool,
    ambiguous: bool,
    points_count: usize,
    points_omitted: bool,
}

#[derive(Serialize)]
#[serde(untagged)]
enum FilteredFittedCurves<'a> {
    Full(&'a [curvebook_doc::FittedCurveOverlay]),
    Summary(Vec<FittedCurveMetaSummary<'a>>),
}

#[derive(Serialize)]
struct FilteredResultSheetJson<'a> {
    id: &'a SheetId,
    title: &'a str,
    status: &'a curvebook_doc::ResultStatus,
    provenance: &'a curvebook_doc::ResultProvenance,
    analysis: &'a curvebook_doc::AnalysisSpec,
    scalars: &'a [curvebook_doc::ResultScalarEntry],
    tabs: Vec<FilteredResultTabJson<'a>>,
    #[serde(skip_serializing_if = "is_false")]
    tabs_truncated: bool,
    pairwise_comparisons: &'a [curvebook_doc::PairwiseComparisonRecord],
    fitted_curves: FilteredFittedCurves<'a>,
    eliminated_outliers: &'a [curvebook_doc::SourceCellId],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    fit_precision_classes: &'a [curvebook_doc::DatasetFitPrecision],
    #[serde(skip_serializing_if = "Option::is_none")]
    analyzable_data: Option<&'a DataSheet>,
    checklist: &'a [curvebook_doc::ChecklistItem],
    #[serde(skip_serializing_if = "<[_]>::is_empty")]
    cell_details: &'a [curvebook_doc::ResultCellDetail],
    #[serde(skip_serializing_if = "Option::is_none")]
    observation_accounting: Option<&'a curvebook_doc::ObservationAccounting>,
}

fn validate_filtered_result_floats(sheet: &curvebook_doc::ResultSheet) -> Result<(), ResourceError> {
    let non_finite = |loc: String| ResourceError::Internal(format!("result JSON export failed: non-finite floating-point value at `{loc}`"));
    if let Some(field) = sheet.analysis.first_non_finite_float() {
        return Err(non_finite(format!("{}.{field}", sheet.id)));
    }
    for (idx, s) in sheet.scalars.iter().enumerate() {
        if !s.value.is_finite() {
            return Err(non_finite(format!("{}.scalars[{idx}]", sheet.id)));
        }
    }
    for tab in &sheet.tabs {
        for (r, row) in tab.rows.iter().enumerate() {
            for (c, cell) in row.iter().enumerate() {
                let bad = match cell {
                    curvebook_doc::ResultCell::Number { value, .. } => !value.is_finite(),
                    curvebook_doc::ResultCell::ConfidenceInterval { lower, upper } => {
                        matches!(lower, curvebook_doc::CiBound::Finite(v) if !v.is_finite())
                            || matches!(upper, curvebook_doc::CiBound::Finite(v) if !v.is_finite())
                    }
                    curvebook_doc::ResultCell::PValue { raw, .. } => !raw.is_finite(),
                    _ => false,
                };
                if bad {
                    return Err(non_finite(format!("tab[{}][{r}][{c}]", tab.id)));
                }
            }
        }
    }
    for (idx, cmp) in sheet.pairwise_comparisons.iter().enumerate() {
        if !cmp.raw_p_or_q.is_finite() || cmp.estimate_diff.is_some_and(|v| !v.is_finite()) {
            return Err(non_finite(format!("{}.pairwise_comparisons[{idx}]", sheet.id)));
        }
    }
    for (c_idx, curve) in sheet.fitted_curves.iter().enumerate() {
        for (p_idx, pt) in curve.points.iter().enumerate() {
            if !pt.x.is_finite()
                || !pt.y.is_finite()
                || pt.ci_lower.is_some_and(|v| !v.is_finite())
                || pt.ci_upper.is_some_and(|v| !v.is_finite())
                || pt.pred_lower.is_some_and(|v| !v.is_finite())
                || pt.pred_upper.is_some_and(|v| !v.is_finite())
            {
                return Err(non_finite(format!("{}.fitted_curves[{c_idx}].points[{p_idx}]", sheet.id)));
            }
        }
    }
    for (idx, detail) in sheet.cell_details.iter().enumerate() {
        if detail.raw_value.is_some_and(|v| !v.is_finite()) {
            return Err(non_finite(format!("{}.cell_details[{idx}].raw_value", sheet.id)));
        }
    }
    if let Some(ds) = sheet.analyzable_data.as_ref() {
        ds.validate().map_err(|err| ResourceError::Internal(format!("result JSON export failed: {err}")))?;
        ds.validate_finite_metadata().map_err(|err| ResourceError::Internal(format!("result JSON export failed: {err}")))?;
        if let Some(location) = ProjectDocument::first_non_finite_data_sheet_float(ds) {
            return Err(non_finite(location));
        }
    }
    Ok(())
}

fn read_result_resource(doc: &ProjectDocument, uri: &str, id_str: &str, query: &ResourceQuery) -> Result<Vec<ResourceContent>, ResourceError> {
    if query.format.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`format` query parameter applies only to `graph://` resources")));
    }
    if query.dpi.is_some() {
        return Err(ResourceError::InvalidUri(String::from("`dpi` query parameter applies only to `graph://` resources")));
    }
    let target = SheetId::new(id_str);
    let Some(rs) = doc.result_sheet(&target) else {
        return Err(ResourceError::NotFound(format!("resource not found: {uri}")));
    };
    let include_curves = query.include_curves.unwrap_or(!query.detail_summary);
    if include_curves && query.tab_id.is_none() && query.max_rows.is_none() {
        let text = export_result_sheet_json(rs, false).map_err(|err| ResourceError::Internal(format!("result JSON export failed: {err}")))?;
        check_resource_text_budget(uri, &text, RESULT_RESOURCE_REMEDIATION)?;
        return Ok(vec![ResourceContent { uri: uri.to_owned(), mime_type: String::from("application/json"), text: Some(text), blob: None }]);
    }

    // Validate float finiteness and `tab_id`, then serialize directly from borrowed slices
    // without building a full JSON string + `serde_json::Value` DOM round-trip (`AUD-06-16`).
    validate_filtered_result_floats(rs)?;
    if let Some(target_tab) = query.tab_id.as_deref()
        && !rs.tabs.iter().any(|t| t.id == target_tab)
    {
        let available: Vec<&str> = rs.tabs.iter().map(|t| t.id.as_str()).collect();
        return Err(ResourceError::NotFound(format!(
            "tab_id '{target_tab}' not found on '{}'; available tab_ids: {}",
            rs.id.as_str(),
            available.join(", ")
        )));
    }

    let tabs: Vec<FilteredResultTabJson<'_>> = rs
        .tabs
        .iter()
        .filter(|t| query.tab_id.as_deref().is_none_or(|want| t.id == want))
        .map(|t| {
            let row_slice = match query.max_rows {
                Some(cap) => t.rows.get(..cap.min(t.rows.len())).unwrap_or(&t.rows),
                None => t.rows.as_slice(),
            };
            let label_slice = match query.max_rows {
                Some(cap) => t.row_labels.get(..cap.min(t.row_labels.len())).unwrap_or(&t.row_labels),
                None => t.row_labels.as_slice(),
            };
            let is_truncated = row_slice.len() < t.rows.len();
            FilteredResultTabJson {
                id: &t.id,
                title: &t.title,
                kind: t.kind,
                column_headers: &t.column_headers,
                row_labels: label_slice,
                rows: row_slice,
                footnotes: &t.footnotes,
                total_rows: is_truncated.then_some(t.rows.len()),
                truncated: is_truncated.then_some(true),
            }
        })
        .collect();
    let tabs_truncated = tabs.iter().any(|t| t.truncated.unwrap_or(false));

    let fitted_curves = if include_curves {
        FilteredFittedCurves::Full(&rs.fitted_curves)
    } else {
        FilteredFittedCurves::Summary(
            rs.fitted_curves
                .iter()
                .map(|c| FittedCurveMetaSummary {
                    data_set_index: c.data_set_index,
                    equation_id: &c.equation_id,
                    converged: c.converged,
                    ambiguous: c.ambiguous,
                    points_count: c.points.len(),
                    points_omitted: true,
                })
                .collect(),
        )
    };

    let view = FilteredResultSheetJson {
        id: &rs.id,
        title: rs.title(),
        status: &rs.status,
        provenance: &rs.provenance,
        analysis: &rs.analysis,
        scalars: &rs.scalars,
        tabs,
        tabs_truncated,
        pairwise_comparisons: &rs.pairwise_comparisons,
        fitted_curves,
        eliminated_outliers: &rs.eliminated_outliers,
        fit_precision_classes: &rs.fit_precision_classes,
        analyzable_data: rs.analyzable_data.as_ref(),
        checklist: &rs.checklist,
        cell_details: &rs.cell_details,
        observation_accounting: rs.observation_accounting(),
    };

    let mut writer = BoundedVecWriter::new(crate::formats::MAX_INLINE_EXPORT_BYTES);
    if let Err(err) = serde_json::to_writer(&mut writer, &view) {
        if writer.exceeded() {
            return Err(ResourceError::ResourceLimit {
                message: format!("resource `{uri}` exceeds maximum inline resource budget of {} bytes", crate::formats::MAX_INLINE_EXPORT_BYTES),
                remediation: RESULT_RESOURCE_REMEDIATION.to_owned(),
            });
        }
        return Err(ResourceError::Internal(format!("JSON serialization failed: {err}")));
    }
    let compact = String::from_utf8(writer.into_inner()).map_err(|err| ResourceError::Internal(format!("JSON UTF-8 error: {err}")))?;
    check_resource_text_budget(uri, &compact, RESULT_RESOURCE_REMEDIATION)?;
    Ok(vec![ResourceContent { uri: uri.to_owned(), mime_type: String::from("application/json"), text: Some(compact), blob: None }])
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AnalysisKind, AnalysisSpec, Cell, DataSheet, DescriptiveSpec, GraphSheet, LayoutSheet, LayoutSpec, ProjectDocument, ResultSheet,
        SubcolumnMode, TableArchetype, XyTable,
    };
    use serde_json::json;

    use super::{ResourceError, list_resource_templates, list_resources, read_live_graph_resource_params, read_resource, split_resource_query};
    use curvebook_platform::base64::decode_allowing_empty;

    fn sample_doc_with_graph_and_layout() -> ProjectDocument {
        let mut doc = ProjectDocument::new("Graph Resource Test").expect("project");
        let mut xy = XyTable::new(SubcolumnMode::Single, 1, 3).expect("xy");
        for i in 0..3 {
            if let Some(x_row) = xy.x_cells.get_mut(i)
                && let Some(cell) = x_row.first_mut()
            {
                *cell = Cell::number(f64::from((i + 1) as u32));
            }
            if let Some(ds_col) = xy.data_sets.first_mut()
                && let Some(y_row) = ds_col.cells.get_mut(i)
                && let Some(cell) = y_row.first_mut()
            {
                *cell = Cell::number(f64::from((i + 1) as u32) * 2.0);
            }
        }
        let ds = DataSheet::new("xy-1", "XY Data", TableArchetype::Xy(xy)).expect("ds");
        let mut gs = GraphSheet::new_uninitialized_for_data("graph-1", &ds).expect("gs");
        gs.title = String::from("Dose Response");
        gs.initialized = true;
        doc.add_data_sheet(ds).expect("add ds");

        let spec = AnalysisSpec::new("res-1", "xy-1", AnalysisKind::DescriptiveStats(DescriptiveSpec::default())).expect("spec");
        let rs = ResultSheet::new(spec).expect("rs");
        doc.add_result_sheet(rs).expect("add rs");

        doc.add_graph_sheet(gs).expect("add gs");

        let ls = LayoutSheet::new("layout-1", "Figure 1", LayoutSpec::default()).expect("ls");
        doc.add_layout_sheet(ls).expect("add ls");

        doc
    }

    #[test]
    fn listed_resource_uris_round_trip_sheet_ids_with_uri_delimiters() {
        // CB-1127: ids containing `?`, `&`, `#` or `%` used to be advertised raw, so the listed
        // URI failed to parse or resolved to a different sheet (`x?detail=full` -> `x`).
        let mut doc = ProjectDocument::new("Delimited Ids").expect("project");
        let ids = ["x", "x?detail=full", "dose?resp", "a&b#c", "50%", "plain-id"];
        for id in ids {
            let xy = XyTable::new(SubcolumnMode::Single, 1, 2).expect("xy");
            doc.add_data_sheet(DataSheet::new(id, id, TableArchetype::Xy(xy)).expect("ds")).expect("add ds");
        }
        let listed = list_resources(&doc);
        assert!(listed.iter().any(|r| r.uri == "sheet://plain-id"), "ordinary ids must stay unchanged");
        assert!(listed.iter().any(|r| r.uri == "sheet://dose%3Fresp"));
        for id in ids {
            let descriptor = listed.iter().find(|r| r.name == id).expect("listed sheet");
            let contents = read_resource(&doc, &descriptor.uri).unwrap_or_else(|err| panic!("read {}: {err:?}", descriptor.uri));
            let text = contents.first().and_then(|c| c.text.as_deref()).expect("text");
            let value: serde_json::Value = serde_json::from_str(text).expect("json");
            assert_eq!(value["id"], json!(id), "{} must resolve to sheet `{id}`: {value}", descriptor.uri);
        }
        let (id, query) = split_resource_query("x%3Fdetail%3Dfull?max_rows=5").expect("query");
        assert_eq!((&*id, query.max_rows), ("x?detail=full", Some(5)));
        assert_eq!(&*split_resource_query("50%").expect("literal percent").0, "50%");
    }

    #[test]
    fn templates_and_list_resources_include_graph_scheme_and_titles() {
        let templates = list_resource_templates();
        let graph_tpl = templates.iter().find(|t| t.uri_template == "graph://{id}").expect("graph://{id} template");
        assert_eq!(graph_tpl.mime_type, "image/png");
        assert!(templates.iter().all(|t| t.title.as_deref().is_some_and(|s| !s.is_empty())));

        let doc = sample_doc_with_graph_and_layout();
        let listed = list_resources(&doc);
        assert!(listed.iter().all(|r| r.title.as_deref().is_some_and(|s| !s.is_empty())));
        let g = listed.iter().find(|r| r.uri == "graph://graph-1").expect("graph://graph-1 descriptor");
        assert_eq!(g.mime_type, "image/png");
        let l = listed.iter().find(|r| r.uri == "graph://layout-1").expect("graph://layout-1 descriptor");
        assert_eq!(l.mime_type, "image/png");
    }

    #[test]
    fn read_graph_resource_returns_png_blob_and_svg_text() {
        let doc = sample_doc_with_graph_and_layout();

        let png_items = read_resource(&doc, "graph://graph-1").expect("default PNG read");
        assert_eq!(png_items.len(), 1);
        let png = png_items.first().expect("png item");
        assert_eq!(png.mime_type, "image/png");
        assert!(png.text.is_none());
        let b64 = png.blob.as_deref().expect("PNG blob");
        let bytes = decode_allowing_empty(b64).expect("valid base64");
        assert!(bytes.starts_with(b"\x89PNG\r\n\x1a\n"), "decoded blob must be PNG");
        let png_json = serde_json::to_value(png).expect("serialize png content");
        assert!(png_json.get("text").is_none() && png_json.get("blob").is_some());

        let dpi_items = read_resource(&doc, "graph://graph-1?format=png&dpi=72").expect("72 DPI PNG read");
        let dpi_bytes = decode_allowing_empty(dpi_items.first().expect("item").blob.as_deref().expect("blob")).expect("valid base64");
        assert!(dpi_bytes.starts_with(b"\x89PNG\r\n\x1a\n"));

        let svg_items = read_resource(&doc, "graph://graph-1?format=svg").expect("SVG read");
        assert_eq!(svg_items.len(), 1);
        let svg = svg_items.first().expect("svg item");
        assert_eq!(svg.mime_type, "image/svg+xml");
        assert!(svg.blob.is_none());
        let svg_text = svg.text.as_deref().expect("SVG text");
        assert!(svg_text.contains("<svg"), "expected SVG markup");
        let svg_json = serde_json::to_value(svg).expect("serialize svg content");
        assert!(svg_json.get("blob").is_none() && svg_json.get("text").is_some());

        let layout_items = read_resource(&doc, "graph://layout-1?format=svg").expect("Layout SVG read");
        assert!(layout_items.first().expect("layout item").text.as_deref().is_some_and(|s| s.contains("<svg")));
    }

    #[test]
    fn read_graph_resource_rejects_invalid_queries_and_missing_targets() {
        let doc = sample_doc_with_graph_and_layout();

        for bad_uri in [
            "graph://",
            "graph://graph-1?format=gif",
            "graph://graph-1?dpi=17",
            "graph://graph-1?dpi=601",
            "graph://graph-1?dpi=notanumber",
            "graph://graph-1?max_rows=5",
            "graph://graph-1?include_curves=false",
            "graph://graph-1?tab_id=summary",
            "graph://graph-1?detail=summary",
            "sheet://xy-1?format=png",
            "sheet://xy-1?dpi=144",
            "result://res-1?format=svg",
            "result://res-1?dpi=144",
        ] {
            assert!(matches!(read_resource(&doc, bad_uri), Err(ResourceError::InvalidUri(_))), "expected InvalidUri for {bad_uri}");
        }

        assert!(matches!(read_resource(&doc, "graph://missing"), Err(ResourceError::NotFound(_))));
        assert!(matches!(read_resource(&doc, "graph://xy-1"), Err(ResourceError::NotFound(_))));
    }

    #[test]
    fn live_graph_resource_params_helper_matches_format_and_dpi() {
        let (_, q_default) = split_resource_query("graph-1").expect("default query");
        assert_eq!(read_live_graph_resource_params("graph-1", &q_default), json!({ "format": "png", "sheet_id": "graph-1", "dpi": 144 }));

        let (_, q_dpi) = split_resource_query("graph-1?format=png&dpi=300").expect("dpi query");
        assert_eq!(read_live_graph_resource_params("graph-1", &q_dpi), json!({ "format": "png", "sheet_id": "graph-1", "dpi": 300 }));

        let (_, q_svg) = split_resource_query("graph-1?format=svg").expect("svg query");
        assert_eq!(read_live_graph_resource_params("graph-1", &q_svg), json!({ "format": "svg", "sheet_id": "graph-1" }));
    }

    #[test]
    fn read_sheet_resource_enforces_inline_byte_budget_with_compact_json() {
        let mut doc = sample_doc_with_graph_and_layout();
        let mut big_info =
            curvebook_doc::InfoSheet::new_preseeded(curvebook_doc::SheetId::new("info-big"), "Oversized Info").expect("valid info sheet");
        big_info.notes_markdown = "x".repeat(crate::formats::MAX_INLINE_EXPORT_BYTES + 1024);
        doc.info_sheets.push(big_info);

        let err = read_resource(&doc, "sheet://info-big").expect_err("oversized sheet:// must fail with ResourceLimit");
        assert!(matches!(err, ResourceError::ResourceLimit { .. }), "expected ResourceLimit, got {err:?}");

        let small_items = read_resource(&doc, "sheet://xy-1").expect("small sheet:// read");
        let text = small_items.first().and_then(|c| c.text.as_deref()).expect("text payload");
        assert!(!text.contains("\n  "), "sheet:// JSON must be compact: {text}");
    }
}

#[cfg(test)]
#[path = "resources_tests.rs"]
mod float_validation_tests;
