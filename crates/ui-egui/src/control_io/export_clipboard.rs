//! Publication print spooling, scene geometry transforms, and render/export control handlers.

use std::path::Path;

use curvebook_doc::{ErrorCode, ProjectDocument, SheetId, SheetSection};
use curvebook_engine::services::{
    DEFAULT_EXPORT_DPI, DEFAULT_PREVIEW_DPI, DocumentExportFormat, ExportArtifactFormat, ExportArtifactRequest, ExportOptionApplicability,
    ExportOptionsSpec, ExportTarget, RasterSizingPolicy, compile_visual_scene_for_sheet_with_typography, export_document_artifact,
    load_validated_ttf_font, parse_csv_delimiter_opt, parse_dpi, parse_dpi_opt, parse_pdf_color_space, parse_pdf_version, parse_tiff_compression,
    resolve_csv_export_target, resolve_tidy_flag,
};
use curvebook_engine::{EngineError, Session, WriteTargetKind};
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, PdfVersion};
use curvebook_render::{
    MAX_CAPPED_RASTER_DIM_PX, MAX_RASTER_DIM_PX, RenderOptions, RenderTargetSpec, TiffCompression, encode_png,
    render_scene_with_options_and_typography,
};
use curvebook_svg::SvgExportOptions;
use curvebook_text::ExportTypography;
use serde_json::{Value, json};

use crate::UiApp;

use super::params::{
    bad_input_pointer_err, has_non_null_key, opt_bool_param, opt_non_empty_str_param, opt_str_param, opt_u16_bounded_param, opt_u32_bounded_param,
    reject_conflicting_alias_pair, reject_unknown_keys, resolve_renderable_sheet_id, resolve_sheet_id_param,
};
use super::transport::MAX_CONTROL_LINE_BYTES;
use super::{ControlCallError, engine_error_detail};

pub use curvebook_ui_os::PrintSpoolOutput;

pub use curvebook_ui_state::{PrintJobSpec, collect_all_renderable_ids};

fn visual_sheet_title(doc: &ProjectDocument, sheet_id: &SheetId) -> String {
    if let Some(graph) = doc.graph_sheet(sheet_id) {
        return if graph.spec.title.is_empty() { graph.title.clone() } else { graph.spec.title.clone() };
    }
    doc.layout_sheet(sheet_id).map(|layout| layout.title.clone()).unwrap_or_default()
}

const RENDER_SVG_ALLOWED_KEYS: &[&str] = &["sheet_id", "sheetId", "pretty", "outline_text", "transparent_bg"];
const RENDER_PDF_ALLOWED_KEYS: &[&str] = &["sheet_id", "sheetId", "path", "all", "color_space"];
const RENDER_PREVIEW_ALLOWED_KEYS: &[&str] = &["sheet_id", "sheetId", "dpi", "width_px", "height_px"];

pub(super) fn handle_render_svg(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "render.svg", RENDER_SVG_ALLOWED_KEYS)?;
    reject_conflicting_alias_pair(params, "render.svg", "sheet_id", "sheetId")?;
    let sheet_id = resolve_renderable_sheet_id(app.document(), params)?;
    let options = SvgExportOptions {
        pretty: opt_bool_param(params, &["pretty"])?.unwrap_or(true),
        outline_text: opt_bool_param(params, &["outline_text"])?.unwrap_or(false),
        transparent_bg: opt_bool_param(params, &["transparent_bg"])?.unwrap_or(false),
        ..SvgExportOptions::default()
    };
    let artifact = export_document_artifact(
        app.document(),
        &ExportArtifactRequest { target: ExportTarget::Explicit(sheet_id.clone()), format: ExportArtifactFormat::Svg { options }, strict: false },
        None,
        "render.svg",
    )?;
    let title = visual_sheet_title(app.document(), &sheet_id);
    let width_pt = artifact.width_pt.unwrap_or(0.0);
    let height_pt = artifact.height_pt.unwrap_or(0.0);
    let warnings = figure_warnings_json(&artifact.warnings);
    let svg = artifact.into_utf8_string()?;
    if svg.len() > MAX_CONTROL_LINE_BYTES.saturating_sub(4096) {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("rendered SVG ({} bytes) exceeds control frame limit", svg.len()))
            .with_remediation("Export to a file path via `doc.export` or simplify the figure.")
            .into());
    }
    Ok(
        json!({ "sheet_id": sheet_id.as_str(), "title": title, "width_px": Value::Null, "width_pt": width_pt, "height_pt": height_pt, "svg": svg, "warnings": warnings }),
    )
}

fn guard_export_destination(session: &Session, raw_dest: &str, format_str: &'static str) -> Result<(), ControlCallError> {
    let dest = Path::new(raw_dest);
    let ext = dest.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase);
    let ext_matches = match (format_str, ext.as_deref()) {
        ("jpg", Some("jpg" | "jpeg")) => true,
        ("tiff", Some("tiff" | "tif")) => true,
        ("csv", Some("csv" | "txt")) => true,
        ("tsv", Some("tsv" | "txt")) => true,
        (fmt, Some(e)) => e == fmt,
        (_, None) => false,
    };
    if !ext_matches {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("export destination path '{}' extension does not match format '{format_str}'", dest.display()),
        )
        .into());
    }
    session.path_policy().guard_non_project_write_target(raw_dest, WriteTargetKind::Export(format_str), session.file_path())?;
    Ok(())
}

pub(super) fn handle_render_pdf(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "render.pdf", RENDER_PDF_ALLOWED_KEYS)?;
    reject_conflicting_alias_pair(params, "render.pdf", "sheet_id", "sheetId")?;
    let opt_path = opt_str_param(params, &["path"])?.map(str::trim).filter(|p| !p.is_empty());
    if let Some(path) = opt_path {
        let _resolved = app.session().validate_host_write_path(path)?;
        guard_export_destination(app.session(), path, "pdf")?;
    }

    let doc = app.document();
    let all = opt_bool_param(params, &["all"])?.unwrap_or(false);
    let explicit_sheet = resolve_sheet_id_param(params)?;
    if all && explicit_sheet.is_some() {
        let ptr = if has_non_null_key(params, "sheet_id") { "/sheet_id" } else { "/sheetId" };
        return Err(bad_input_pointer_err(ptr, "render.pdf cannot combine `all: true` with `sheet_id`").into());
    }
    let sheet_ids = if all { collect_all_renderable_ids(doc)? } else { vec![resolve_renderable_sheet_id(doc, params)?] };
    let color_space = opt_non_empty_str_param(params, &["color_space"])?.map(parse_pdf_color_space).transpose()?.unwrap_or(PdfColorSpace::Srgb);
    let options = PdfExportOptions { color_space, title: Some(doc.title.clone()), ..PdfExportOptions::default() };
    let target = match sheet_ids.as_slice() {
        [only] => ExportTarget::Explicit(only.clone()),
        _ => ExportTarget::AutoOrExplicit(None),
    };
    let request = ExportArtifactRequest {
        target,
        format: ExportArtifactFormat::Pdf { options, all_graphs: false, sheet_ids: (sheet_ids.len() > 1).then(|| sheet_ids.clone()) },
        strict: false,
    };
    let artifact = export_document_artifact(doc, &request, None, "render.pdf")?;
    let id_strings: Vec<&str> = sheet_ids.iter().map(SheetId::as_str).collect();
    let warnings = figure_warnings_json(&artifact.warnings);
    if let Some(path) = opt_path {
        app.session().write_host_file_atomic(path, &artifact.bytes)?;
        return Ok(json!({
            "sheet_id": id_strings.first().copied(),
            "sheet_ids": id_strings,
            "page_count": artifact.page_count,
            "bytes_len": artifact.bytes.len(),
            "path": path,
            "written_path": path,
            "warnings": warnings,
        }));
    }

    enforce_control_payload_budget(artifact.bytes.len())?;
    Ok(json!({
        "sheet_id": id_strings.first().copied(),
        "sheet_ids": id_strings,
        "page_count": artifact.page_count,
        "encoding": "base64",
        "bytes_len": artifact.bytes.len(),
        "data_base64": curvebook_platform::base64::encode(&artifact.bytes),
        "warnings": warnings,
    }))
}

fn enforce_control_payload_budget(bytes_len: usize) -> Result<(), ControlCallError> {
    let max_raw_bytes = (MAX_CONTROL_LINE_BYTES.saturating_mul(3)) / 4 - 4096;
    if bytes_len > max_raw_bytes {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("encoded payload ({bytes_len} bytes) exceeds control frame limit"))
            .with_remediation("Specify a lower DPI/resolution or export smaller targets.")
            .into());
    }
    Ok(())
}

pub(super) fn handle_render_preview(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "render.preview", RENDER_PREVIEW_ALLOWED_KEYS)?;
    reject_conflicting_alias_pair(params, "render.preview", "sheet_id", "sheetId")?;
    let doc = app.document();
    let sheet_id = resolve_renderable_sheet_id(doc, params)?;
    let dpi = parse_dpi(params.get("dpi"), DEFAULT_PREVIEW_DPI)?;
    let width_px = opt_u32_bounded_param(params, "width_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    let height_px = opt_u32_bounded_param(params, "height_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;

    let sheet_kind = if doc.graph_sheet(&sheet_id).is_some() { "graph" } else { "layout" };
    let typography = ExportTypography::global_default();
    let scene = compile_visual_scene_for_sheet_with_typography(doc, &sheet_id, typography)?;
    let spec = RenderTargetSpec::from_scene_capped(&scene, width_px, height_px, dpi);
    let raster = render_scene_with_options_and_typography(
        &scene,
        spec,
        RenderOptions { transparent_bg: false, precise: true, supersample: true, ..RenderOptions::default() },
        typography,
        None,
    )
    .map_err(EngineError::from)?;
    let png_bytes = encode_png(&raster).map_err(EngineError::from)?;
    enforce_control_payload_budget(png_bytes.len())?;

    Ok(json!({
        "sheet_id": sheet_id.as_str(),
        "sheet_kind": sheet_kind,
        "title": scene.title,
        "width_px": raster.width_px,
        "height_px": raster.height_px,
        "dpi": spec.dpi,
        "width_pt": scene.width_pt,
        "height_pt": scene.height_pt,
        "png_bytes": png_bytes.len(),
        "primitives_count": scene.primitives.len(),
        "warnings": scene.warnings,
        "encoding": "base64",
        "data_base64": curvebook_platform::base64::encode(&png_bytes),
    }))
}

const DOC_EXPORT_ALLOWED_KEYS: &[&str] = &[
    "format",
    "path",
    "output_path",
    "ttf_font",
    "tab_id",
    "tabId",
    "require_section",
    "sheet_id",
    "sheetId",
    "pretty",
    "tidy",
    "csv_delimiter",
    "svg_precision",
    "svg_outline_text",
    "pdf_color_space",
    "color_space",
    "pdf_version",
    "pdf_outline_text",
    "all_graphs",
    "all",
    "dpi",
    "width_px",
    "height_px",
    "tiff_compression",
    "transparent_bg",
    "grayscale",
    "jpeg_quality",
];

pub(super) fn handle_doc_export(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    reject_unknown_keys(params, "doc.export", DOC_EXPORT_ALLOWED_KEYS)?;
    reject_conflicting_alias_pair(params, "doc.export", "path", "output_path")?;
    reject_conflicting_alias_pair(params, "doc.export", "tab_id", "tabId")?;
    reject_conflicting_alias_pair(params, "doc.export", "sheet_id", "sheetId")?;
    reject_conflicting_alias_pair(params, "doc.export", "pdf_color_space", "color_space")?;
    reject_conflicting_alias_pair(params, "doc.export", "all_graphs", "all")?;
    let raw_format =
        opt_non_empty_str_param(params, &["format"])?.ok_or_else(|| ControlCallError::from("doc.export requires a non-empty string 'format'"))?;
    let format = DocumentExportFormat::parse(raw_format)?;

    let validated_out_path = opt_non_empty_str_param(params, &["path", "output_path"])?
        .map(|raw| {
            let resolved = app.session().validate_host_write_path(raw)?;
            guard_export_destination(app.session(), raw, format.as_str())?;
            Ok::<_, ControlCallError>(resolved)
        })
        .transpose()?;

    let opt_ttf_font = opt_non_empty_str_param(params, &["ttf_font"])?;
    let tab_id = opt_non_empty_str_param(params, &["tab_id", "tabId"])?;
    let require_section = opt_non_empty_str_param(params, &["require_section"])?;
    let mut spec = ExportOptionsSpec::new(format);
    spec.sheet_id = opt_non_empty_str_param(params, &["sheet_id", "sheetId"])?.map(SheetId::new);
    if let Some(req_sec) = require_section {
        // Validate the requested section name even if `sheet_id` was omitted.
        let _ = match_export_require_section(req_sec, SheetSection::Data)?;
        if let Some(ref target_id) = spec.sheet_id {
            let actual = app.document().sheet_section(target_id);
            let ok = match actual {
                Some(sec) => match_export_require_section(req_sec, sec)?,
                None => false,
            };
            if !ok {
                return Err(
                    EngineError::with_code(ErrorCode::NotFound, format!("sheet '{}' not found in section '{req_sec}'", target_id.as_str())).into()
                );
            }
        }
    }
    let pretty_opt = opt_bool_param(params, &["pretty"])?;
    let tidy_opt = opt_bool_param(params, &["tidy"])?;
    let csv_delim_opt = opt_str_param(params, &["csv_delimiter"])?;
    let csv_options = parse_csv_delimiter_opt(csv_delim_opt, "csv_delimiter")?;
    let svg_precision = opt_u16_bounded_param(params, "svg_precision", 1, 8)?
        .map(|p| u8::try_from(p).map_err(|_| ControlCallError::from("svg_precision out of range")))
        .transpose()?;
    let svg_outline_text_opt = opt_bool_param(params, &["svg_outline_text"])?;
    let pdf_color_space_opt = opt_non_empty_str_param(params, &["pdf_color_space", "color_space"])?.map(parse_pdf_color_space).transpose()?;
    let pdf_version_opt = opt_non_empty_str_param(params, &["pdf_version"])?.map(parse_pdf_version).transpose()?;
    let pdf_outline_text_opt = opt_bool_param(params, &["pdf_outline_text"])?;
    let all_graphs_opt = opt_bool_param(params, &["all_graphs", "all"])?;
    let dpi_opt = parse_dpi_opt(params.get("dpi"))?;
    let width_px = opt_u32_bounded_param(params, "width_px", 1, MAX_RASTER_DIM_PX)?;
    let height_px = opt_u32_bounded_param(params, "height_px", 1, MAX_RASTER_DIM_PX)?;
    let tiff_compression_opt = opt_non_empty_str_param(params, &["tiff_compression"])?.map(parse_tiff_compression).transpose()?;
    let transparent_bg_opt = opt_bool_param(params, &["transparent_bg"])?;
    let grayscale_opt = opt_bool_param(params, &["grayscale"])?;
    let jpeg_quality = opt_u16_bounded_param(params, "jpeg_quality", 1, 100)?
        .map(|q| u8::try_from(q).map_err(|_| ControlCallError::from("jpeg_quality out of range")))
        .transpose()?;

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
        ttf_font: opt_ttf_font.is_some(),
        all_graphs: all_graphs_opt.is_some(),
        csv_delimiter: csv_delim_opt.is_some(),
        excluded_mode: false,
        include_column_titles: false,
        tidy: tidy_opt.is_some(),
        tab_id: tab_id.is_some(),
        tab_index: false,
        pretty: pretty_opt.is_some(),
    }
    .validate(Some(format), format.as_str())?;

    spec.pretty = pretty_opt.unwrap_or(true);
    let target_is_data_sheet = if matches!(format, DocumentExportFormat::Csv | DocumentExportFormat::Tsv) && tidy_opt.is_none() {
        match resolve_csv_export_target(app.document(), spec.sheet_id.as_ref(), tab_id, true)? {
            ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => app.document().data_sheet(&id).is_some(),
            ExportTarget::AutoOrExplicit(None) => app.document().result_sheets.is_empty() && !app.document().data_sheets.is_empty(),
        }
    } else {
        false
    };
    spec.tidy = match tidy_opt {
        Some(explicit) => resolve_tidy_flag(Some(explicit), tab_id)?,
        None if target_is_data_sheet => false,
        None => resolve_tidy_flag(None, tab_id)?,
    };
    spec.tab_id = tab_id.map(str::to_owned);
    spec.csv_options = csv_options;
    spec.svg_precision = svg_precision;
    spec.svg_outline_text = svg_outline_text_opt.unwrap_or(false);
    spec.pdf_color_space = pdf_color_space_opt.unwrap_or(PdfColorSpace::Srgb);
    spec.pdf_version = pdf_version_opt.unwrap_or(PdfVersion::Pdf17);
    spec.pdf_outline_text = pdf_outline_text_opt.unwrap_or(false);
    spec.all_graphs = all_graphs_opt.unwrap_or(false);
    spec.dpi = Some(dpi_opt.unwrap_or(DEFAULT_EXPORT_DPI));
    spec.width_px = width_px;
    spec.height_px = height_px;
    spec.tiff_compression = tiff_compression_opt.unwrap_or(TiffCompression::Deflate);
    spec.sizing = RasterSizingPolicy::StrictLimits;
    spec.transparent_bg = transparent_bg_opt.unwrap_or(false);
    spec.grayscale = grayscale_opt.unwrap_or(false);
    spec.jpeg_quality = jpeg_quality;
    spec.embedded_ttf_font = if format == DocumentExportFormat::Pdf {
        opt_ttf_font.map(|raw| load_validated_ttf_font(app.session().path_policy(), raw)).transpose()?
    } else {
        None
    };

    let is_all_graphs = spec.all_graphs;
    let request = spec.into_artifact_request(app.document(), true)?;
    let is_delimited = matches!(format, DocumentExportFormat::Csv | DocumentExportFormat::Tsv);
    let artifact = export_document_artifact(app.document(), &request, None, "doc.export").map_err(|err| {
        if is_delimited {
            ControlCallError { message: format!("CSV export failed: {err}"), detail: Some(engine_error_detail(&err)) }
        } else {
            ControlCallError::from(err)
        }
    })?;

    let resolved_section = if is_all_graphs { Some(SheetSection::Graphs) } else { app.document().sheet_section(&SheetId::new(&artifact.target_id)) };
    // `CB-604`: Enforce `require_section` on the resolved target sheet even when `sheet_id` was omitted.
    if let Some(req_sec) = require_section {
        let ok = match resolved_section {
            Some(sec) => match_export_require_section(req_sec, sec)?,
            None => false,
        };
        if !ok {
            return Err(
                EngineError::with_code(ErrorCode::NotFound, format!("sheet '{}' not found in section '{req_sec}'", artifact.target_id)).into()
            );
        }
    }

    let section_label = resolved_section.map(|sec| match sec {
        SheetSection::Data => "data",
        SheetSection::Info => "info",
        SheetSection::Analyses => "results",
        SheetSection::Graphs => "graphs",
        SheetSection::Layouts => "layouts",
    });

    if let Some(dest_path) = validated_out_path {
        app.session().write_host_file_atomic(&dest_path, &artifact.bytes)?;
        return Ok(json!({
            "exported": true,
            "format": format.as_str(),
            "sheet_id": artifact.target_id,
            "section": section_label,
            "path": dest_path,
            "bytes_written": artifact.bytes.len(),
            "width_px": artifact.raster.map(|r| r.width_px),
            "height_px": artifact.raster.map(|r| r.height_px),
            "dpi": artifact.raster.map(|r| r.dpi),
            "warnings": figure_warnings_json(&artifact.warnings),
        }));
    }

    enforce_control_payload_budget(artifact.bytes.len())?;
    Ok(json!({
        "format": format.as_str(),
        "sheet_id": artifact.target_id,
        "section": section_label,
        "width_px": artifact.raster.map(|r| r.width_px),
        "height_px": artifact.raster.map(|r| r.height_px),
        "dpi": artifact.raster.map(|r| r.dpi),
        "bytes_len": artifact.bytes.len(),
        "encoding": "base64",
        "data_base64": curvebook_platform::base64::encode(&artifact.bytes),
        "warnings": figure_warnings_json(&artifact.warnings),
    }))
}

/// Serialize figure scene warnings as `[{code, message}]` for export responses.
fn figure_warnings_json(warnings: &[curvebook_chart::ChartWarning]) -> Value {
    Value::Array(warnings.iter().map(|w| json!({ "code": w.code, "message": w.message })).collect())
}

fn match_export_require_section(req_sec: &str, sec: SheetSection) -> Result<bool, ControlCallError> {
    match req_sec.to_ascii_lowercase().as_str() {
        "results" | "analyses" => Ok(sec == SheetSection::Analyses),
        "graphs" => Ok(sec == SheetSection::Graphs),
        "layouts" => Ok(sec == SheetSection::Layouts),
        "visual" => Ok(matches!(sec, SheetSection::Graphs | SheetSection::Layouts)),
        "data" => Ok(sec == SheetSection::Data),
        "info" => Ok(sec == SheetSection::Info),
        _ => Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("unsupported doc.export `require_section` '{req_sec}'; expected 'results', 'analyses', 'graphs', 'layouts', 'visual', 'data', or 'info'"),
        )
        .into()),
    }
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ErrorCode;
    use serde_json::json;

    use super::handle_doc_export;
    use crate::UiApp;

    #[test]
    fn doc_export_require_section_enforces_result_vs_data_in_single_call() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 3, "cols": 1 }))
            .expect("create data");
        app.execute_command("table.setCells", json!({ "sheet_id": "d1", "rows": [[1.0], [2.0], [3.0]] })).expect("set cells");
        app.execute_command("stats.run", json!({ "sheet_id": "r1", "source_sheet_id": "d1", "kind": "descriptive" })).expect("run stats");

        let ok_res = handle_doc_export(&app, &json!({ "format": "json", "sheet_id": "r1", "require_section": "results" }))
            .map_err(|e| e.message)
            .expect("result sheet export with require_section=results must succeed");
        assert_eq!(ok_res["section"], json!("results"));
        assert_eq!(ok_res["sheet_id"], json!("r1"));

        let err_data = match handle_doc_export(&app, &json!({ "format": "json", "sheet_id": "d1", "require_section": "results" })) {
            Err(e) => e,
            Ok(v) => panic!("data sheet with require_section=results must return NotFound, got {v}"),
        };
        assert_eq!(err_data.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::NotFound)));

        let err_bad = match handle_doc_export(&app, &json!({ "format": "json", "sheet_id": "r1", "require_section": "bogus" })) {
            Err(e) => e,
            Ok(v) => panic!("unknown require_section must return BadInput, got {v}"),
        };
        assert_eq!(err_bad.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::BadInput)));

        // CB-604: omitted sheet_id resolves active sheet (d1, Data), so require_section="results" must fail.
        app.execute_command("sheet.select", json!({ "sheet_id": "d1" })).expect("select data");
        let err_omitted = match handle_doc_export(&app, &json!({ "format": "json", "require_section": "results" })) {
            Err(e) => e,
            Ok(v) => panic!("omitted sheet_id resolving to data with require_section=results must return NotFound, got {v}"),
        };
        assert_eq!(err_omitted.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::NotFound)));

        // CB-604: "graphs" and "layouts" must be matched distinctly (while "visual" accepts either).
        app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" })).expect("create graph");
        app.execute_command("layout.create", json!({ "sheet_id": "l1", "title": "L1" })).expect("create layout");
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "g1", "require_section": "graphs" })).is_ok());
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "l1", "require_section": "layouts" })).is_ok());
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "g1", "require_section": "visual" })).is_ok());
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "l1", "require_section": "visual" })).is_ok());
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "l1", "require_section": "graphs" })).is_err());
        assert!(handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "g1", "require_section": "layouts" })).is_err());
    }

    #[test]
    fn guard_export_destination_allows_jpeg_extension_for_jpg_format() {
        let session = curvebook_engine::Session::new();
        assert!(super::guard_export_destination(&session, "figure.jpg", "jpg").is_ok());
        assert!(super::guard_export_destination(&session, "figure.jpeg", "jpg").is_ok());
        assert!(super::guard_export_destination(&session, "figure.JPEG", "jpg").is_ok());
        assert!(super::guard_export_destination(&session, "figure.png", "jpg").is_err());
    }

    #[test]
    fn doc_export_rejects_ttf_font_on_non_pdf_formats() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "xy", "rows": 2, "cols": 1 })).expect("create data");
        app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" })).expect("create graph");
        let err = handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "g1", "ttf_font": "/tmp/custom.ttf" }))
            .expect_err("ttf_font on svg must fail with BadInput");
        assert_eq!(err.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::BadInput)));
        assert_eq!(err.detail.as_ref().and_then(|d| d.get("details")).and_then(|d| d.get("pointer")), Some(&json!("/ttf_font")));
    }

    #[test]
    fn doc_export_refuses_inapplicable_format_options_with_bad_input() {
        let mut app = UiApp::new();
        app.execute_command("sheet.createData", json!({ "sheet_id": "d1", "title": "D1", "kind": "xy", "rows": 2, "cols": 1 })).expect("create data");
        app.execute_command("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1", "title": "G1" })).expect("create graph");

        let cases = [
            ("svg", "g1", "jpeg_quality", json!(85)),
            ("svg", "g1", "dpi", json!(300)),
            ("svg", "g1", "tiff_compression", json!("deflate")),
            ("svg", "g1", "pdf_color_space", json!("cmyk")),
            ("svg", "g1", "csv_delimiter", json!(";")),
            ("png", "g1", "svg_precision", json!(4)),
            ("png", "g1", "svg_outline_text", json!(true)),
            ("png", "g1", "pdf_version", json!("1.4")),
            ("png", "g1", "all_graphs", json!(true)),
            ("png", "g1", "pretty", json!(false)),
            ("pdf", "g1", "width_px", json!(640)),
            ("pdf", "g1", "height_px", json!(480)),
            ("pdf", "g1", "tidy", json!(true)),
            ("csv", "d1", "pdf_outline_text", json!(true)),
            ("json", "d1", "tab_id", json!("summary")),
        ];
        for (fmt, sheet_id, opt, val) in cases {
            let mut params = json!({ "format": fmt, "sheet_id": sheet_id });
            if let Some(obj) = params.as_object_mut() {
                obj.insert(opt.to_owned(), val);
            }
            let err = match handle_doc_export(&app, &params) {
                Err(e) => e,
                Ok(v) => panic!("{opt} on {fmt} must fail with BadInput, got {v}"),
            };
            assert_eq!(err.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::BadInput)), "{fmt}/{opt}: {}", err.message);
            assert_eq!(
                err.detail.as_ref().and_then(|d| d.get("details")).and_then(|d| d.get("pointer")),
                Some(&json!(format!("/{opt}"))),
                "{fmt}/{opt}: {}",
                err.message
            );
        }

        // F11: unknown top-level parameter keys must be rejected with BadInput.
        let unknown_err = match handle_doc_export(&app, &json!({ "format": "svg", "sheet_id": "g1", "bogus_flag": true })) {
            Err(e) => e,
            Ok(v) => panic!("unknown doc.export parameter must fail with BadInput, got {v}"),
        };
        assert_eq!(unknown_err.detail.as_ref().and_then(|d| d.get("code")), Some(&json!(ErrorCode::BadInput)));
        assert_eq!(unknown_err.detail.as_ref().and_then(|d| d.get("details")).and_then(|d| d.get("pointer")), Some(&json!("/bogus_flag")));
    }
}
