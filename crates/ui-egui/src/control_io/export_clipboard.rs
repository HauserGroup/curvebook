//! Publication print spooling, scene geometry transforms, and render/export control handlers.

use std::path::{Path, PathBuf};

use curvebook_chart::{ChartScene, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};
use curvebook_doc::{ErrorCode, ProjectDocument, SheetId, SheetSection};
use curvebook_engine::services::{
    DEFAULT_PREVIEW_DPI, DocumentExportFormat, ExportArtifactFormat, ExportArtifactRequest, ExportOptionsSpec, ExportTarget, RasterSizingPolicy,
    compile_visual_scene_for_sheet, export_document_artifact, load_validated_ttf_font, parse_csv_delimiter_opt, parse_dpi, parse_pdf_color_space,
    parse_pdf_version, parse_tiff_compression, resolve_tidy_flag,
};
use curvebook_engine::{EngineError, Session};
use curvebook_format::zip::ZipArchive;
use curvebook_format::{
    ArchiveManifest, FormatError, MAX_ARCHIVE_FILE_BYTES, ensure_existing_archive_not_newer, is_unpacked_project_dir, native_archive_zip_limits,
};
use curvebook_palette::Rgba8;
use curvebook_pdf::{PdfColorSpace, PdfExportOptions, PdfVersion, render_pdf_pages};
use curvebook_render::{MAX_CAPPED_RASTER_DIM_PX, TiffCompression};
use curvebook_svg::SvgExportOptions;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::UiApp;

use super::params::{
    opt_bool_param, opt_non_empty_str_param, opt_str_param, opt_u16_bounded_param, opt_u32_bounded_param, require_params_object_or_null,
    resolve_renderable_sheet_id,
};
use super::transport::MAX_CONTROL_LINE_BYTES;
use super::{ControlCallError, engine_error_detail};

const CROP_MARGIN_PT: f64 = 18.0;

/// Physical-size print spool specification (`docs/implementation/graphing-and-layouts.md`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintJobSpec {
    pub sheet_ids: Vec<SheetId>,
    pub scale_percent: f64,
    pub crop_marks: bool,
    pub bleed_pt: f64,
    pub color_space: PdfColorSpace,
    pub title: Option<String>,
}

impl Default for PrintJobSpec {
    fn default() -> Self {
        Self { sheet_ids: Vec::new(), scale_percent: 100.0, crop_marks: false, bleed_pt: 0.0, color_space: PdfColorSpace::Srgb, title: None }
    }
}

/// Generated print spool artifact returned by [`PrintJobSpec::spool_pdf`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PrintSpoolOutput {
    pub pdf_bytes: Vec<u8>,
    pub page_count: usize,
    pub page_sizes_pt: Vec<(f64, f64)>,
    pub scale_percent: f64,
}

impl PrintJobSpec {
    /// Exact `100%` physical-size publication print preset.
    #[must_use]
    pub fn publication_100_percent() -> Self {
        Self::default()
    }

    /// Enable corner crop marks and symmetric bleed border (in PostScript points) around each printed page.
    #[must_use]
    pub fn with_crop_and_bleed(mut self, bleed_pt: f64) -> Self {
        self.crop_marks = true;
        self.bleed_pt = bleed_pt.max(0.0);
        self
    }

    /// Generate a physical-scale multi-page PDF spool payload from `session`.
    ///
    /// # Errors
    /// Returns an error if `scale_percent`/`bleed_pt` are invalid, no printable graph/layout sheets exist,
    /// or PDF encoding fails.
    pub fn spool_pdf(&self, session: &Session) -> Result<PrintSpoolOutput, String> {
        if !self.scale_percent.is_finite() || !(1.0..=1000.0).contains(&self.scale_percent) {
            return Err(format!("print scale_percent {} out of valid range 1.0..=1000.0", self.scale_percent));
        }
        if !self.bleed_pt.is_finite() || self.bleed_pt < 0.0 || self.bleed_pt > 144.0 {
            return Err(format!("print bleed_pt {} out of valid range 0.0..=144.0", self.bleed_pt));
        }

        let target_ids = resolve_print_sheet_ids(&self.sheet_ids, session.document())?;
        let scale_factor = self.scale_percent / 100.0;
        let outer_margin = if self.crop_marks { CROP_MARGIN_PT.max(self.bleed_pt + 4.0) } else { self.bleed_pt };

        let mut pages = Vec::with_capacity(target_ids.len());
        let mut trim_sizes = Vec::with_capacity(target_ids.len());
        for sheet_id in &target_ids {
            let compiled = session.render_sheet_scene(sheet_id).map_err(|err| err.to_string())?;
            let scaled = scale_scene_for_print(&compiled, scale_factor);
            trim_sizes.push((scaled.width_pt, scaled.height_pt));
            let decorated =
                if self.crop_marks || self.bleed_pt > 0.0 { decorate_scene_for_print(&scaled, outer_margin, self.crop_marks) } else { scaled };
            pages.push(decorated);
        }

        let page_sizes_pt: Vec<(f64, f64)> = pages.iter().map(|p| (p.width_pt, p.height_pt)).collect();
        let (trim_pt, bleed_pt) = compute_uniform_pdf_boxes(&trim_sizes, outer_margin, self.bleed_pt, self.crop_marks);
        let title = self.title.clone().or_else(|| Some(session.document().title.clone()));
        let pdf_opts = PdfExportOptions {
            color_space: self.color_space,
            compress_streams: true,
            title,
            creator: String::from("CurveBook Print Spooler"),
            outline_text: false,
            trim_pt,
            bleed_pt,
            ..PdfExportOptions::default()
        };
        let pdf_bytes = render_pdf_pages(&pages, &pdf_opts).map_err(|err| format!("print PDF spool failed: {err}"))?;

        Ok(PrintSpoolOutput { pdf_bytes, page_count: pages.len(), page_sizes_pt, scale_percent: self.scale_percent })
    }
}

fn visual_sheet_title(doc: &ProjectDocument, sheet_id: &SheetId) -> String {
    if let Some(graph) = doc.graph_sheet(sheet_id) {
        return if graph.spec.title.is_empty() { graph.title.clone() } else { graph.spec.title.clone() };
    }
    doc.layout_sheet(sheet_id).map(|layout| layout.title.clone()).unwrap_or_default()
}

pub(super) fn handle_render_svg(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    require_params_object_or_null(params, "render.svg")?;
    let sheet_id = resolve_renderable_sheet_id(app.document(), params)?;
    let options = SvgExportOptions {
        pretty: opt_bool_param(params, &["pretty"])?.unwrap_or(true),
        outline_text: opt_bool_param(params, &["outline_text"])?.unwrap_or(false),
        transparent_bg: opt_bool_param(params, &["transparent_bg"])?.unwrap_or(false),
        ..SvgExportOptions::default()
    };
    let artifact = export_document_artifact(
        app.document(),
        &ExportArtifactRequest { target: ExportTarget::Explicit(sheet_id.clone()), format: ExportArtifactFormat::Svg { options } },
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

fn normalized_path_for_compare(path: &Path) -> PathBuf {
    if let Ok(canon) = std::fs::canonicalize(path) {
        return canon;
    }
    if let (Some(parent), Some(name)) = (path.parent(), path.file_name())
        && let Ok(canon_parent) = std::fs::canonicalize(parent)
    {
        return canon_parent.join(name);
    }
    path.to_path_buf()
}

fn guard_export_destination(session: &Session, raw_dest: &str, format_str: &str) -> Result<(), ControlCallError> {
    let dest = Path::new(raw_dest);
    let ext = dest.extension().and_then(std::ffi::OsStr::to_str).map(str::to_ascii_lowercase);
    let ext_matches = match (format_str, ext.as_deref()) {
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
    if let Some(active) = session.file_path()
        && normalized_path_for_compare(dest) == normalized_path_for_compare(active)
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("export cannot overwrite active project file '{}' with '{format_str}' output", active.display()),
        )
        .into());
    }
    if dest.file_name().and_then(std::ffi::OsStr::to_str).is_some_and(|n| n.to_ascii_lowercase().ends_with(".curvebook.d"))
        || is_unpacked_project_dir(dest)
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("export cannot overwrite native project directory '{}' with '{format_str}' output", dest.display()),
        )
        .into());
    }
    if matches!(ext.as_deref(), Some("curvebook" | "cbtemplate")) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("export cannot overwrite native archive path '{}' with '{format_str}' output", dest.display()),
        )
        .into());
    }
    match ensure_existing_archive_not_newer(dest) {
        Ok(()) => {
            if let Ok(Some(bytes)) = curvebook_platform::fs::read_regular_file_bytes_if_exists(dest, MAX_ARCHIVE_FILE_BYTES)
                && let Ok(archive) = ZipArchive::from_bytes_with_limits(&bytes, native_archive_zip_limits())
                && let Some(manifest_bytes) = archive.get("manifest.json")
                && serde_json::from_slice::<ArchiveManifest>(manifest_bytes).is_ok()
            {
                return Err(EngineError::with_code(
                    ErrorCode::BadInput,
                    format!("export refused to overwrite existing CurveBook archive '{}' with '{format_str}' output", dest.display()),
                )
                .into());
            }
        }
        Err(err @ FormatError::UnsupportedSchemaVersion { .. }) => {
            return Err(EngineError::from(err).into());
        }
        Err(_) => {}
    }
    Ok(())
}

pub(super) fn handle_render_pdf(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    require_params_object_or_null(params, "render.pdf")?;
    let opt_path = opt_str_param(params, &["path"])?.map(str::trim).filter(|p| !p.is_empty());
    if let Some(path) = opt_path {
        let resolved = app.session().validate_host_write_path(path)?;
        guard_export_destination(app.session(), &resolved, "pdf")?;
    }

    let doc = app.document();
    let all = opt_bool_param(params, &["all"])?.unwrap_or(false);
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
    require_params_object_or_null(params, "render.preview")?;
    let doc = app.document();
    let sheet_id = resolve_renderable_sheet_id(doc, params)?;
    let dpi = parse_dpi(params.get("dpi"), DEFAULT_PREVIEW_DPI)?;
    let width_px = opt_u32_bounded_param(params, "width_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    let height_px = opt_u32_bounded_param(params, "height_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;

    let sheet_kind = if doc.graph_sheet(&sheet_id).is_some() { "graph" } else { "layout" };
    let scene = compile_visual_scene_for_sheet(doc, &sheet_id)?;
    let artifact = export_document_artifact(
        doc,
        &ExportArtifactRequest {
            target: ExportTarget::Explicit(sheet_id.clone()),
            format: ExportArtifactFormat::Png {
                width_px,
                height_px,
                dpi: Some(dpi),
                sizing: RasterSizingPolicy::CapToLimits { default_dpi: DEFAULT_PREVIEW_DPI },
                transparent_bg: false,
                grayscale: false,
            },
        },
        None,
        "render.preview",
    )?;
    enforce_control_payload_budget(artifact.bytes.len())?;
    let raster = artifact.raster.ok_or_else(|| ControlCallError::from("missing raster metadata for preview"))?;

    Ok(json!({
        "sheet_id": sheet_id.as_str(),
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
        "encoding": "base64",
        "data_base64": curvebook_platform::base64::encode(&artifact.bytes),
    }))
}

pub(super) fn handle_doc_export(app: &UiApp, params: &Value) -> Result<Value, ControlCallError> {
    require_params_object_or_null(params, "doc.export")?;
    let raw_format =
        opt_non_empty_str_param(params, &["format"])?.ok_or_else(|| ControlCallError::from("doc.export requires a non-empty string 'format'"))?;
    let format = DocumentExportFormat::parse(raw_format)?;

    let validated_out_path = opt_non_empty_str_param(params, &["path", "output_path"])?
        .map(|raw| {
            let resolved = app.session().validate_host_write_path(raw)?;
            guard_export_destination(app.session(), &resolved, format.as_str())?;
            Ok::<_, ControlCallError>(resolved)
        })
        .transpose()?;

    let opt_ttf_font = opt_non_empty_str_param(params, &["ttf_font"])?;
    if let Some(raw) = opt_ttf_font
        && format != DocumentExportFormat::Pdf
    {
        let _ = app.session().validate_host_write_path(raw)?;
    }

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
    spec.pretty = opt_bool_param(params, &["pretty"])?.unwrap_or(true);
    spec.tidy = resolve_tidy_flag(opt_bool_param(params, &["tidy"])?, tab_id)?;
    spec.tab_id = tab_id.map(str::to_owned);
    spec.csv_options = parse_csv_delimiter_opt(opt_str_param(params, &["csv_delimiter"])?, "csv_delimiter")?;
    spec.svg_precision = opt_u16_bounded_param(params, "svg_precision", 1, 8)?
        .map(|p| u8::try_from(p).map_err(|_| ControlCallError::from("svg_precision out of range")))
        .transpose()?;
    spec.svg_outline_text = opt_bool_param(params, &["svg_outline_text"])?.unwrap_or(false);
    spec.pdf_color_space =
        opt_non_empty_str_param(params, &["pdf_color_space", "color_space"])?.map(parse_pdf_color_space).transpose()?.unwrap_or(PdfColorSpace::Srgb);
    spec.pdf_version = opt_non_empty_str_param(params, &["pdf_version"])?.map(parse_pdf_version).transpose()?.unwrap_or(PdfVersion::Pdf17);
    spec.pdf_outline_text = opt_bool_param(params, &["pdf_outline_text"])?.unwrap_or(false);
    spec.all_graphs = opt_bool_param(params, &["all_graphs", "all"])?.unwrap_or(false);
    spec.dpi = Some(parse_dpi(params.get("dpi"), DEFAULT_PREVIEW_DPI)?);
    spec.width_px = opt_u32_bounded_param(params, "width_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    spec.height_px = opt_u32_bounded_param(params, "height_px", 1, MAX_CAPPED_RASTER_DIM_PX)?;
    spec.tiff_compression =
        opt_non_empty_str_param(params, &["tiff_compression"])?.map(parse_tiff_compression).transpose()?.unwrap_or(TiffCompression::Lzw);
    let transparent_bg = opt_bool_param(params, &["transparent_bg"])?.unwrap_or(false);
    if transparent_bg && !matches!(format, DocumentExportFormat::Svg | DocumentExportFormat::Png | DocumentExportFormat::Tiff) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!(
                "`transparent_bg: true` is not supported for `{}` exports; only `svg`, `png`, and `tiff` support transparent canvas backgrounds",
                format.as_str()
            ),
        )
        .with_details(json!({ "pointer": "/transparent_bg", "format": format.as_str() }))
        .with_remediation("Omit `transparent_bg`, pass `transparent_bg: false`, or export as `svg`, `png`, or `tiff`.")
        .into());
    }
    spec.transparent_bg = transparent_bg;
    let grayscale = opt_bool_param(params, &["grayscale"])?.unwrap_or(false);
    if grayscale && !matches!(format, DocumentExportFormat::Png | DocumentExportFormat::Tiff | DocumentExportFormat::Jpg) {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`grayscale: true` is not supported for `{}` exports; only `png`, `tiff`, and `jpg` support raster grayscale", format.as_str()),
        )
        .with_details(json!({ "pointer": "/grayscale", "format": format.as_str() }))
        .with_remediation("Omit `grayscale`, pass `grayscale: false`, or export as `png`, `tiff`, or `jpg`.")
        .into());
    }
    spec.grayscale = grayscale;
    spec.jpeg_quality = opt_u16_bounded_param(params, "jpeg_quality", 1, 100)?
        .map(|q| u8::try_from(q).map_err(|_| ControlCallError::from("jpeg_quality out of range")))
        .transpose()?;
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

fn collect_all_renderable_ids(doc: &ProjectDocument) -> Result<Vec<SheetId>, String> {
    let mut ids: Vec<SheetId> = doc.graph_sheets.iter().map(|g| g.id.clone()).collect();
    ids.extend(doc.layout_sheets.iter().map(|l| l.id.clone()));
    if ids.is_empty() {
        return Err(String::from("no graph or layout sheets exist in project to render"));
    }
    Ok(ids)
}

fn resolve_print_sheet_ids(requested: &[SheetId], doc: &ProjectDocument) -> Result<Vec<SheetId>, String> {
    if !requested.is_empty() {
        return Ok(requested.to_vec());
    }
    collect_all_renderable_ids(doc)
}

fn map_scene_geometry(
    scene: &ChartScene,
    width_pt: f64,
    height_pt: f64,
    scalar: f64,
    map_pt: impl Fn(PointPt) -> PointPt,
    map_rect: impl Fn(RectPt) -> RectPt,
) -> ChartScene {
    let primitives = scene.primitives.iter().map(|prim| transform_primitive(prim, scalar, &map_pt, &map_rect)).collect();
    let plotted_points = scene
        .plotted_points
        .iter()
        .map(|p| {
            let mut next = p.clone();
            next.center_pt = map_pt(p.center_pt);
            next.radius_pt *= scalar;
            next
        })
        .collect();
    let text_hit_targets = scene
        .text_hit_targets
        .iter()
        .map(|t| {
            let mut next = t.clone();
            next.bounds_pt = map_rect(t.bounds_pt);
            next.font_size_pt *= scalar;
            next
        })
        .collect();
    ChartScene {
        sheet_id: scene.sheet_id.clone(),
        title: scene.title.clone(),
        width_pt,
        height_pt,
        background: scene.background,
        plot_rect_pt: map_rect(scene.plot_rect_pt),
        primitives,
        warnings: scene.warnings.clone(),
        plotted_points,
        text_hit_targets,
        resolved_x_domain: scene.resolved_x_domain,
        resolved_y_domain: scene.resolved_y_domain,
        custom_bracket_labels: scene.custom_bracket_labels.clone(),
        direct_labels: scene
            .direct_labels
            .iter()
            .map(|dl| {
                let mut next = dl.clone();
                next.default_anchor_pt = map_pt(dl.default_anchor_pt);
                next.anchor_pt = map_pt(dl.anchor_pt);
                next.bounds_pt = map_rect(dl.bounds_pt);
                next
            })
            .collect(),
    }
}

fn scale_scene_for_print(scene: &ChartScene, factor: f64) -> ChartScene {
    if (factor - 1.0).abs() <= f64::EPSILON {
        return scene.clone();
    }
    map_scene_geometry(
        scene,
        (scene.width_pt * factor).max(1.0),
        (scene.height_pt * factor).max(1.0),
        factor,
        |pt| PointPt::new(pt.x * factor, pt.y * factor),
        |r| RectPt::new(r.x * factor, r.y * factor, r.width * factor, r.height * factor),
    )
}

fn decorate_scene_for_print(scene: &ChartScene, margin_pt: f64, crop_marks: bool) -> ChartScene {
    let mut out = map_scene_geometry(
        scene,
        scene.width_pt + 2.0 * margin_pt,
        scene.height_pt + 2.0 * margin_pt,
        1.0,
        |pt| PointPt::new(pt.x + margin_pt, pt.y + margin_pt),
        |r| RectPt::new(r.x + margin_pt, r.y + margin_pt, r.width, r.height),
    );
    if crop_marks {
        push_corner_crop_marks(&mut out.primitives, margin_pt, scene.width_pt, scene.height_pt);
    }
    out
}

fn transform_primitive<FP, FR>(prim: &ScenePrimitive, scalar: f64, map_pt: &FP, map_rect: &FR) -> ScenePrimitive
where
    FP: Fn(PointPt) -> PointPt,
    FR: Fn(RectPt) -> RectPt,
{
    match prim {
        ScenePrimitive::Path { path, fill, stroke, clip } => {
            let commands = path
                .commands
                .iter()
                .map(|cmd| match *cmd {
                    PathCmd::MoveTo(pt) => PathCmd::MoveTo(map_pt(pt)),
                    PathCmd::LineTo(pt) => PathCmd::LineTo(map_pt(pt)),
                    PathCmd::QuadTo { control, to } => PathCmd::QuadTo { control: map_pt(control), to: map_pt(to) },
                    PathCmd::CubicTo { c1, c2, to } => PathCmd::CubicTo { c1: map_pt(c1), c2: map_pt(c2), to: map_pt(to) },
                    PathCmd::Close => PathCmd::Close,
                })
                .collect();
            let scaled_stroke = stroke.map(|mut s| {
                s.width_pt *= scalar;
                s
            });
            ScenePrimitive::Path { path: Path2D { commands }, fill: *fill, stroke: scaled_stroke, clip: clip.map(map_rect) }
        }
        ScenePrimitive::Text(text) => {
            let mut next = text.clone();
            next.anchor_pt = map_pt(text.anchor_pt);
            next.font_size_pt *= scalar;
            ScenePrimitive::Text(next)
        }
        ScenePrimitive::RasterImage(img) => {
            let mut next = img.clone();
            next.bounds_pt = map_rect(img.bounds_pt);
            next.crop = curvebook_doc::CropInsetsPt {
                left_pt: img.crop.left_pt * scalar,
                right_pt: img.crop.right_pt * scalar,
                top_pt: img.crop.top_pt * scalar,
                bottom_pt: img.crop.bottom_pt * scalar,
            };
            next.clip = img.clip.map(map_rect);
            ScenePrimitive::RasterImage(next)
        }
        ScenePrimitive::PushClip { rect } => ScenePrimitive::PushClip { rect: map_rect(*rect) },
        ScenePrimitive::PopClip => ScenePrimitive::PopClip,
    }
}

fn push_corner_crop_marks(primitives: &mut Vec<ScenePrimitive>, margin_pt: f64, trim_w: f64, trim_h: f64) {
    let x0 = margin_pt;
    let y0 = margin_pt;
    let x1 = margin_pt + trim_w;
    let y1 = margin_pt + trim_h;
    let gap = 3.0;
    let len = (margin_pt - gap - 2.0).max(6.0);
    let mark_stroke = Some(StrokePaint::solid(Rgba8::BLACK, 0.5));

    let segments = [
        (PointPt::new(x0 - gap - len, y0), PointPt::new(x0 - gap, y0)),
        (PointPt::new(x0, y0 - gap - len), PointPt::new(x0, y0 - gap)),
        (PointPt::new(x1 + gap, y0), PointPt::new(x1 + gap + len, y0)),
        (PointPt::new(x1, y0 - gap - len), PointPt::new(x1, y0 - gap)),
        (PointPt::new(x0 - gap - len, y1), PointPt::new(x0 - gap, y1)),
        (PointPt::new(x0, y1 + gap), PointPt::new(x0, y1 + gap + len)),
        (PointPt::new(x1 + gap, y1), PointPt::new(x1 + gap + len, y1)),
        (PointPt::new(x1, y1 + gap), PointPt::new(x1, y1 + gap + len)),
    ];
    for (from, to) in segments {
        primitives.push(ScenePrimitive::Path { path: Path2D::line(from, to), fill: None, stroke: mark_stroke, clip: None });
    }
}

fn compute_uniform_pdf_boxes(trim_sizes: &[(f64, f64)], outer_margin: f64, bleed_pt: f64, crop_marks: bool) -> (Option<RectPt>, Option<RectPt>) {
    if !crop_marks && bleed_pt <= 0.0 {
        return (None, None);
    }
    let Some(&(first_w, first_h)) = trim_sizes.first() else {
        return (None, None);
    };
    let all_same = trim_sizes.iter().all(|&(w, h)| (w - first_w).abs() < 1e-6 && (h - first_h).abs() < 1e-6);
    if !all_same {
        return (None, None);
    }
    let trim_box = RectPt::new(outer_margin, outer_margin, first_w, first_h);
    let bleed_box = if bleed_pt > 0.0 {
        let inset = (outer_margin - bleed_pt).max(0.0);
        RectPt::new(inset, inset, first_w + 2.0 * bleed_pt, first_h + 2.0 * bleed_pt)
    } else {
        trim_box
    };
    (Some(trim_box), Some(bleed_box))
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
}
