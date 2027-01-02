//! Office Open XML (`.pptx` and `.docx`) publication export.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use curvebook_chart::{ChartScene, ChartWarning};
use curvebook_doc::{
    CiBound, ErrorCode, PValueFormat, ProjectDocument, ResultCell, ResultSheet, ResultStatus, ResultTabSeContext, SheetId, format_significant_digits,
    format_with_decimal_places,
};
use curvebook_format::{
    DocxDocumentInput, DocxExportOptions, DocxItem, DocxTable, DocxTextRun, OoxmlFigure, OoxmlFigureImage, OoxmlVectorFormat, PptxExportOptions,
    PptxSlide, ensure_result_sheet_csv_exportable, export_docx_bytes, export_pptx_bytes, result_sheet_export_warning,
};
use curvebook_math::{format_exact_float, format_sig_figs_trimmed};
use curvebook_render::{RenderOptions, encode_emf_with_typography, encode_png, render_scene_with_options_and_typography};
use curvebook_svg::{SvgExportOptions, render_svg_with_typography};
use curvebook_text::{ExportFallbackEvent, ExportTypography};

use crate::methods_report::{ReportBlock, ReportScope, SoftwareAttribution, TextRun, build_methods_report_blocks};
use serde_json::json;

use crate::EngineError;

use super::{
    DocxExportRequest, ExportSceneOptions, ExportedArtifact, MAX_DOCX_FIGURES, MAX_DOCX_RESULT_TABLES, MAX_OOXML_TOTAL_PRIMITIVES, MAX_PPTX_SLIDES,
    PptxExportRequest, append_emf_transparency_warning, append_fallback_warnings, append_strict_preflight_warnings, check_cancelled,
    compile_visual_scene_for_export_with_options, pending_result_sheet_warning, resolve_strict_raster_target, validate_dpi,
};

fn sheet_exists_in_document(doc: &ProjectDocument, id: &SheetId) -> bool {
    doc.data_sheet(id).is_some()
        || doc.info_sheet(id).is_some()
        || doc.result_sheet(id).is_some()
        || doc.graph_sheet(id).is_some()
        || doc.layout_sheet(id).is_some()
}

fn compile_ooxml_visual_sheet(
    doc: &ProjectDocument,
    id: &SheetId,
    pointer: &str,
    typography: &ExportTypography,
    scene_opts: &ExportSceneOptions,
) -> Result<(String, ChartScene), EngineError> {
    if let Some(graph) = doc.graph_sheet(id) {
        return Ok((graph.title.clone(), compile_visual_scene_for_export_with_options(doc, id, typography, scene_opts)?));
    }
    if let Some(layout) = doc.layout_sheet(id) {
        return Ok((layout.title.clone(), compile_visual_scene_for_export_with_options(doc, id, typography, scene_opts)?));
    }
    if sheet_exists_in_document(doc, id) {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{id}` is not a graph or layout sheet"))
            .with_remediation("Supply only graph or layout sheet IDs for figure export.")
            .with_details(json!({ "pointer": pointer, "sheet_id": id.as_str() })));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, format!("graph or layout sheet `{id}` not found"))
        .with_remediation("Inspect available graph and layout sheet IDs before retrying.")
        .with_details(json!({ "pointer": pointer, "sheet_id": id.as_str() })))
}

fn render_ooxml_figure(
    name: String,
    description: Option<String>,
    scene: &ChartScene,
    opts: &OoxmlFigureBatchOpts<'_>,
    typography: &ExportTypography,
) -> Result<(OoxmlFigure, Vec<ChartWarning>), EngineError> {
    let mut warnings = scene.warnings.clone();
    if opts.strict {
        append_strict_preflight_warnings(&mut warnings, scene, typography);
    }
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let image = match opts.vector_format {
        OoxmlVectorFormat::PngWithSvg => {
            let spec = resolve_strict_raster_target(scene, None, None, Some(opts.dpi))?;
            let raster = render_scene_with_options_and_typography(
                scene,
                spec,
                RenderOptions { transparent_bg: false, precise: true, supersample: true, ..RenderOptions::default() },
                typography,
                Some(&mut fallbacks),
            )?;
            let png_bytes = encode_png(&raster)?;
            let svg_opts = SvgExportOptions { outline_text: opts.outline_text, ..SvgExportOptions::default() };
            let svg_bytes = render_svg_with_typography(scene, &svg_opts, typography, Some(&mut fallbacks))?.into_bytes();
            OoxmlFigureImage::PngWithSvg { png_bytes, svg_bytes }
        }
        OoxmlVectorFormat::Emf => {
            let emf_bytes = encode_emf_with_typography(scene, typography, Some(&mut fallbacks))?;
            append_emf_transparency_warning(&mut warnings, scene);
            OoxmlFigureImage::Emf { emf_bytes }
        }
        OoxmlVectorFormat::PngOnly => {
            let spec = resolve_strict_raster_target(scene, None, None, Some(opts.dpi))?;
            let raster = render_scene_with_options_and_typography(
                scene,
                spec,
                RenderOptions { transparent_bg: false, precise: true, supersample: true, ..RenderOptions::default() },
                typography,
                Some(&mut fallbacks),
            )?;
            let png_bytes = encode_png(&raster)?;
            OoxmlFigureImage::PngOnly { png_bytes }
        }
    };
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok((OoxmlFigure { name, description, width_pt: scene.width_pt, height_pt: scene.height_pt, image }, warnings))
}

fn map_report_runs_to_docx(runs: Vec<TextRun>) -> Vec<DocxTextRun> {
    runs.into_iter()
        .map(|run| match run {
            TextRun::Plain(s) => DocxTextRun::Plain(s),
            TextRun::Bold(s) => DocxTextRun::Bold(s),
            TextRun::Code(s) => DocxTextRun::Code(s),
            TextRun::Math { plain, .. } => DocxTextRun::Plain(plain),
        })
        .collect()
}

fn report_runs_to_plain_string(runs: &[TextRun]) -> String {
    let mut out = String::new();
    for run in runs {
        match run {
            TextRun::Plain(s) | TextRun::Bold(s) | TextRun::Code(s) => out.push_str(s),
            TextRun::Math { plain, .. } => out.push_str(plain),
        }
    }
    out
}

fn append_report_blocks_to_docx(blocks: Vec<ReportBlock>, items: &mut Vec<DocxItem>, skip_tables: bool) {
    let mut idx = 0;
    while idx < blocks.len() {
        let Some(block) = blocks.get(idx) else {
            break;
        };
        if skip_tables && matches!(block, ReportBlock::Table(_)) {
            idx += 1;
            continue;
        }
        // Avoid leaving an empty "Stored Results Summary" section heading when all its tables were skipped.
        if skip_tables
            && let ReportBlock::Section(runs) = block
            && report_runs_to_plain_string(runs) == "Stored Results Summary"
        {
            let has_non_table_body = blocks
                .iter()
                .skip(idx + 1)
                .take_while(|b| !matches!(b, ReportBlock::Section(_) | ReportBlock::Title(_)))
                .any(|b| !matches!(b, ReportBlock::Table(_)));
            if !has_non_table_body {
                idx += 1;
                continue;
            }
        }
        match block {
            ReportBlock::Title(runs) => {
                items.push(DocxItem::Heading { level: 1, text: report_runs_to_plain_string(runs) });
            }
            ReportBlock::Section(runs) => {
                items.push(DocxItem::Heading { level: 2, text: report_runs_to_plain_string(runs) });
            }
            ReportBlock::Paragraph(runs) => {
                items.push(DocxItem::Paragraph { runs: map_report_runs_to_docx(runs.clone()) });
            }
            ReportBlock::Bullets(bullets) => {
                items.push(DocxItem::BulletList { items: bullets.iter().cloned().map(map_report_runs_to_docx).collect() });
            }
            ReportBlock::Table(tbl) => {
                let headers: Vec<String> = tbl.headers.iter().map(|h| report_runs_to_plain_string(h)).collect();
                let rows: Vec<Vec<String>> = tbl.rows.iter().map(|row| row.iter().map(|cell| report_runs_to_plain_string(cell)).collect()).collect();
                items.push(DocxItem::ResultTable {
                    title: report_runs_to_plain_string(&tbl.caption),
                    tabs: vec![DocxTable { subtitle: None, headers, rows }],
                });
                for note in &tbl.footnotes {
                    let mut note_runs = vec![DocxTextRun::Italic(String::from("Note: "))];
                    note_runs.extend(map_report_runs_to_docx(note.clone()));
                    items.push(DocxItem::Paragraph { runs: note_runs });
                }
            }
        }
        idx += 1;
    }
}

/// Format numbers without ever rounding digits before the decimal point (`CB-1771`).
fn format_docx_number(value: f64, sig_figs: Option<u8>, se_decimals: Option<usize>) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    if let Some(d) = sig_figs {
        return format_significant_digits(clean, d);
    }
    if let Some(d) = se_decimals {
        return format_with_decimal_places(clean, d);
    }
    let abs = clean.abs();
    if clean.fract() == 0.0 && abs < 1e12 {
        format_exact_float(clean)
    } else if (1_000.0..1e12).contains(&abs) {
        // Keep all digits before the decimal point and up to 4 trimmed fractional digits.
        if (clean - clean.round()).abs() < 1e-9 {
            format!("{:.0}", clean.round())
        } else {
            format!("{clean:.4}").trim_end_matches('0').trim_end_matches('.').to_owned()
        }
    } else {
        format_sig_figs_trimmed(clean, 4)
    }
}

fn format_docx_result_cell(
    cell: &ResultCell,
    p_format: PValueFormat,
    show_stars: bool,
    sig_figs: Option<u8>,
    se_decimals: Option<usize>,
    is_imported: bool,
) -> String {
    match cell {
        ResultCell::Empty => String::new(),
        ResultCell::Number { value, prefix, units } => {
            let pre = prefix.as_deref().unwrap_or("");
            let suf = units.as_deref().map_or_else(String::new, |u| format!(" {u}"));
            format!("{pre}{}{suf}", format_docx_number(*value, sig_figs, se_decimals))
        }
        ResultCell::Integer(n) => n.to_string(),
        ResultCell::ConfidenceInterval { lower, upper } => {
            if matches!(lower, CiBound::Unavailable) && matches!(upper, CiBound::Unavailable) {
                String::from("Unavailable")
            } else {
                let fmt_bound = |bound: &CiBound, is_lower: bool| match bound {
                    CiBound::Finite(v) => format_docx_number(*v, sig_figs, se_decimals),
                    CiBound::Open => String::from(if is_lower { "-\u{221e}" } else { "+\u{221e}" }),
                    CiBound::Unavailable => String::from("Unavailable"),
                };
                format!("[{}, {}]", fmt_bound(lower, true), fmt_bound(upper, false))
            }
        }
        ResultCell::PValue { raw, formatted, stars } => {
            let base = if !is_imported && raw.is_finite() && (0.0..=1.0).contains(raw) {
                p_format.format_p(*raw)
            } else if !formatted.trim().is_empty() {
                formatted.trim().to_owned()
            } else if raw.is_finite() {
                p_format.format_p(*raw)
            } else {
                String::new()
            };
            if !show_stars {
                return base;
            }
            let trimmed_stars = stars.trim();
            if trimmed_stars.is_empty() {
                base
            } else if base.is_empty() {
                trimmed_stars.to_owned()
            } else {
                format!("{base} ({trimmed_stars})")
            }
        }
        ResultCell::Text(s) => s.clone(),
        ResultCell::Boolean(b) => String::from(if *b { "Yes" } else { "No" }),
    }
}

/// Convert a [`ResultSheet`] into ordered [`DocxItem`]s including per-tab footnotes below each table (`CB-1688`).
fn result_sheet_to_docx_items(sheet: &ResultSheet) -> Vec<DocxItem> {
    let p_format = sheet.analysis.p_value_format;
    let is_imported = sheet.is_imported();
    let show_stars =
        sheet.analysis.show_significance_stars || is_imported || matches!(sheet.analysis.kind, curvebook_doc::AnalysisKind::ImportedSnapshot(_));
    let sig_figs = sheet.analysis.kind.output_significant_digits();
    let multi_tab = sheet.tabs.len() > 1;
    let mut items = Vec::with_capacity(sheet.tabs.len());
    let mut emitted_title = false;
    for tab in &sheet.tabs {
        if tab.column_headers.is_empty() && tab.rows.is_empty() {
            continue;
        }
        let include_row_labels = !tab.row_labels.is_empty();
        let data_col_count = tab.column_headers.len().max(tab.rows.iter().map(Vec::len).max().unwrap_or(0));
        let total_cols = data_col_count + usize::from(include_row_labels);
        let mut headers = Vec::with_capacity(total_cols);
        if include_row_labels {
            headers.push(String::new());
        }
        headers.extend(tab.column_headers.iter().cloned());
        headers.resize_with(total_cols, String::new);

        let se_ctx = ResultTabSeContext::from_tab(tab);
        let mut rows = Vec::with_capacity(tab.rows.len());
        for (r_idx, row) in tab.rows.iter().enumerate() {
            let mut out_row = Vec::with_capacity(total_cols);
            if include_row_labels {
                out_row.push(tab.row_labels.get(r_idx).cloned().unwrap_or_default());
            }
            for c_idx in 0..data_col_count {
                let se_decimals = se_ctx.decimals_for_cell(r_idx, c_idx);
                let cell_text =
                    row.get(c_idx).map_or_else(String::new, |c| format_docx_result_cell(c, p_format, show_stars, sig_figs, se_decimals, is_imported));
                out_row.push(cell_text);
            }
            rows.push(out_row);
        }

        let subtitle = if multi_tab && !tab.title.trim().is_empty() { Some(tab.title.clone()) } else { None };
        let title = if !emitted_title {
            emitted_title = true;
            sheet.title().to_owned()
        } else {
            String::new()
        };
        items.push(DocxItem::ResultTable { title, tabs: vec![DocxTable { subtitle, headers, rows }] });
        for note in &tab.footnotes {
            let trimmed = note.trim();
            if !trimmed.is_empty() {
                items.push(DocxItem::Paragraph { runs: vec![DocxTextRun::Italic(String::from("Note: ")), DocxTextRun::Plain(trimmed.to_owned())] });
            }
        }
    }
    if items.is_empty() {
        items.push(DocxItem::ResultTable { title: sheet.title().to_owned(), tabs: Vec::new() });
    }
    items
}

struct OoxmlFigureBatchOpts<'a> {
    vector_format: OoxmlVectorFormat,
    outline_text: bool,
    dpi: u16,
    strict: bool,
    scene_opts: &'a ExportSceneOptions,
    pointer_prefix: &'a str,
    format_label: &'a str,
    context: &'a str,
}

struct RenderedOoxmlFigures {
    figures: Vec<(String, OoxmlFigure, Option<curvebook_chart::FigureCompanion>)>,
    warnings: Vec<ChartWarning>,
    first_dims: Option<(f64, f64)>,
}

fn compile_and_render_ooxml_figures(
    doc: &ProjectDocument,
    sheet_ids: &[SheetId],
    opts: &OoxmlFigureBatchOpts<'_>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
) -> Result<RenderedOoxmlFigures, EngineError> {
    let mut compiled_by_id: BTreeMap<SheetId, (String, ChartScene)> = BTreeMap::new();
    for (idx, sid) in sheet_ids.iter().enumerate() {
        check_cancelled(cancelled, opts.context)?;
        if !compiled_by_id.contains_key(sid) {
            let ptr = format!("{}/{idx}", opts.pointer_prefix);
            compiled_by_id.insert(sid.clone(), compile_ooxml_visual_sheet(doc, sid, &ptr, typography, opts.scene_opts)?);
        }
    }

    let mut total_primitives: usize = 0;
    for sid in sheet_ids {
        let (_, scene) =
            compiled_by_id.get(sid).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
        total_primitives = total_primitives.saturating_add(scene.primitives.len());
        if total_primitives > MAX_OOXML_TOTAL_PRIMITIVES {
            return Err(EngineError::with_code(
                ErrorCode::ResourceLimit,
                format!("{} primitive count {total_primitives} exceeds maximum {MAX_OOXML_TOTAL_PRIMITIVES}", opts.format_label),
            )
            .with_remediation("Reduce chart complexity or split the export into fewer figures.")
            .with_details(json!({
                "pointer": opts.pointer_prefix,
                "primitive_count": total_primitives,
                "max_primitives": MAX_OOXML_TOTAL_PRIMITIVES,
                "figure_count": sheet_ids.len(),
            })));
        }
    }

    let mut rendered_by_id: BTreeMap<SheetId, (OoxmlFigure, Option<curvebook_chart::FigureCompanion>, Vec<ChartWarning>)> = BTreeMap::new();
    let mut figures: Vec<(String, OoxmlFigure, Option<curvebook_chart::FigureCompanion>)> = Vec::with_capacity(sheet_ids.len());
    let mut warnings: Vec<ChartWarning> = Vec::new();
    let mut first_dims: Option<(f64, f64)> = None;

    for sid in sheet_ids {
        check_cancelled(cancelled, opts.context)?;
        let (sheet_title, scene) =
            compiled_by_id.get(sid).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
        if first_dims.is_none() {
            first_dims = Some((scene.width_pt, scene.height_pt));
        }
        if !rendered_by_id.contains_key(sid) {
            let companion = doc.graph_sheet(sid).map(|g| curvebook_chart::FigureCompanion::build(g, scene, doc, 0));
            let descr = companion.as_ref().map(|c| c.description.clone());
            let (figure, fig_warnings) = render_ooxml_figure(sheet_title.clone(), descr, scene, opts, typography)?;
            rendered_by_id.insert(sid.clone(), (figure, companion, fig_warnings));
        }
        let (figure, companion, fig_warnings) = rendered_by_id
            .get(sid)
            .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("rendered figure missing for `{sid}`")))?;
        warnings.extend(fig_warnings.iter().cloned());
        figures.push((sheet_title.clone(), figure.clone(), companion.clone()));
    }

    Ok(RenderedOoxmlFigures { figures, warnings, first_dims })
}

/// Export ordered graph/layout sheets to a PowerPoint (`.pptx`) presentation.
///
/// # Errors
/// Returns [`EngineError`] on empty selection, missing or non-visual sheets, invalid DPI,
/// slide or primitive resource-limit violations, cancellation, or OOXML packaging failure.
pub fn export_pptx_artifact(
    doc: &ProjectDocument,
    req: &PptxExportRequest,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    export_pptx_artifact_with_typography(doc, req, false, ExportTypography::global_default(), &ExportSceneOptions::default(), cancelled, context)
}

pub(super) fn export_pptx_artifact_with_typography(
    doc: &ProjectDocument,
    req: &PptxExportRequest,
    strict: bool,
    typography: &ExportTypography,
    scene_opts: &ExportSceneOptions,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    if req.sheet_ids.is_empty() {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`sheet_ids` must contain at least one graph or layout sheet ID")
            .with_remediation("Pass one or more graph or layout sheet IDs in `sheet_ids`.")
            .with_details(json!({ "pointer": "/sheet_ids" })));
    }
    if req.sheet_ids.len() > MAX_PPTX_SLIDES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("PowerPoint slide count {} exceeds maximum {MAX_PPTX_SLIDES}", req.sheet_ids.len()),
        )
        .with_remediation("Export fewer slides or split into multiple `.pptx` presentations.")
        .with_details(json!({
            "pointer": "/sheet_ids",
            "slide_count": req.sheet_ids.len(),
            "max_slides": MAX_PPTX_SLIDES,
        })));
    }
    let dpi = validate_dpi(req.dpi)?;
    let batch = compile_and_render_ooxml_figures(
        doc,
        &req.sheet_ids,
        &OoxmlFigureBatchOpts {
            vector_format: req.vector_format,
            outline_text: req.outline_text,
            dpi,
            strict,
            scene_opts,
            pointer_prefix: "/sheet_ids",
            format_label: "PowerPoint",
            context,
        },
        typography,
        cancelled,
    )?;
    let slides: Vec<PptxSlide> =
        batch.figures.into_iter().map(|(sheet_title, figure, _)| PptxSlide { title: req.include_titles.then_some(sheet_title), figure }).collect();

    let opts = PptxExportOptions {
        slide_size: req.slide_size,
        title: req.title.clone().or_else(|| Some(doc.title.clone())),
        ..PptxExportOptions::default()
    };
    let bytes = export_pptx_bytes(&slides, &opts)?;
    let target_id = if let [only] = req.sheet_ids.as_slice() { only.as_str().to_owned() } else { String::from("multi-slide") };
    Ok(ExportedArtifact {
        target_id,
        bytes,
        page_count: slides.len(),
        width_pt: batch.first_dims.map(|(w, _)| w),
        height_pt: batch.first_dims.map(|(_, h)| h),
        warnings: batch.warnings,
        raster: None,
    })
}

/// Export selected figures, result tables, and/or statistical methods report to a Word (`.docx`) document.
///
/// # Errors
/// Returns [`EngineError`] on empty selection, missing or wrong-kind sheets, failed result sheets,
/// invalid DPI, figure/table/primitive resource-limit violations, cancellation, or OOXML packaging failure.
pub fn export_docx_artifact(
    doc: &ProjectDocument,
    req: &DocxExportRequest,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    export_docx_artifact_with_typography(doc, req, false, ExportTypography::global_default(), &ExportSceneOptions::default(), cancelled, context)
}

pub(super) fn export_docx_artifact_with_typography(
    doc: &ProjectDocument,
    req: &DocxExportRequest,
    strict: bool,
    typography: &ExportTypography,
    scene_opts: &ExportSceneOptions,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    if req.figure_sheet_ids.is_empty() && req.result_sheet_ids.is_empty() && !req.include_methods {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "Word export requires at least one figure, result sheet, or `include_methods: true`",
        )
        .with_remediation("Specify `figure_sheet_ids`, `result_sheet_ids`, or set `include_methods: true`.")
        .with_details(json!({ "pointer": "/figure_sheet_ids" })));
    }
    if req.figure_sheet_ids.len() > MAX_DOCX_FIGURES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word figure count {} exceeds maximum {MAX_DOCX_FIGURES}", req.figure_sheet_ids.len()),
        )
        .with_remediation("Export fewer figures or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/figure_sheet_ids",
            "figure_count": req.figure_sheet_ids.len(),
            "max_figures": MAX_DOCX_FIGURES,
        })));
    }
    if req.result_sheet_ids.len() > MAX_DOCX_RESULT_TABLES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word result table count {} exceeds maximum {MAX_DOCX_RESULT_TABLES}", req.result_sheet_ids.len()),
        )
        .with_remediation("Export fewer result tables or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/result_sheet_ids",
            "result_table_count": req.result_sheet_ids.len(),
            "max_result_tables": MAX_DOCX_RESULT_TABLES,
        })));
    }
    let dpi = validate_dpi(req.dpi)?;

    let mut omitted_failed_warnings: Vec<ChartWarning> = Vec::new();
    let methods_target_ids: Vec<SheetId> = if req.include_methods {
        let raw_ids: Vec<SheetId> = if !req.result_sheet_ids.is_empty() {
            req.result_sheet_ids.clone()
        } else {
            let mut ok_ids = Vec::new();
            for r in &doc.result_sheets {
                if matches!(r.status, ResultStatus::Failed { .. }) {
                    omitted_failed_warnings.push(ChartWarning::new(
                        "failed_result_sheet_omitted",
                        format!("omitted failed result sheet `{}` ({}) from Word methods export", r.id.as_str(), r.title()),
                    ));
                } else {
                    ok_ids.push(r.id.clone());
                }
            }
            ok_ids
        };
        let mut seen_methods: std::collections::HashSet<SheetId> = std::collections::HashSet::with_capacity(raw_ids.len());
        let mut deduped = Vec::with_capacity(raw_ids.len());
        for sid in raw_ids {
            if seen_methods.insert(sid.clone()) {
                deduped.push(sid);
            }
        }
        deduped
    } else {
        Vec::new()
    };
    if methods_target_ids.len() > MAX_DOCX_RESULT_TABLES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("Word methods result sheet count {} exceeds maximum {MAX_DOCX_RESULT_TABLES}", methods_target_ids.len()),
        )
        .with_remediation("Select fewer result sheets in `result_sheet_ids` or split into multiple `.docx` documents.")
        .with_details(json!({
            "pointer": "/result_sheet_ids",
            "result_table_count": methods_target_ids.len(),
            "max_result_tables": MAX_DOCX_RESULT_TABLES,
        })));
    }
    if req.figure_sheet_ids.is_empty() && req.result_sheet_ids.is_empty() && methods_target_ids.is_empty() {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            "Word export selection is empty: no figures or result sheets available for methods report",
        )
        .with_remediation("Add a graph, layout, or result sheet before exporting to Word.")
        .with_details(json!({ "pointer": "/result_sheet_ids" })));
    }

    let fig_batch = compile_and_render_ooxml_figures(
        doc,
        &req.figure_sheet_ids,
        &OoxmlFigureBatchOpts {
            vector_format: req.vector_format,
            outline_text: req.outline_text,
            dpi,
            strict,
            scene_opts,
            pointer_prefix: "/figure_sheet_ids",
            format_label: "Word",
            context,
        },
        typography,
        cancelled,
    )?;

    let mut items = Vec::with_capacity(fig_batch.figures.len().saturating_add(req.result_sheet_ids.len()));
    let mut warnings = fig_batch.warnings;
    warnings.extend(omitted_failed_warnings);
    let first_dims = fig_batch.first_dims;
    let mut warned_result_ids: Vec<SheetId> = Vec::new();
    let mut warned_pending_ids: Vec<SheetId> = Vec::new();
    let mut cached_result_items: BTreeMap<SheetId, Vec<DocxItem>> = BTreeMap::new();

    for (sheet_title, figure, companion_opt) in fig_batch.figures {
        match companion_opt {
            Some(companion) => {
                // `03a-scientific-figure-contract.md` DOCX reading order:
                // 1) drawing (with meaningful `descr`) + visible caption,
                // 2) meaningful accessible description paragraph,
                // 3) associated exact-value table.
                items.push(DocxItem::Figure { caption: Some(companion.caption.clone()), figure });
                if !companion.description.trim().is_empty() {
                    items.push(DocxItem::Paragraph { runs: vec![DocxTextRun::Plain(companion.description.clone())] });
                }
                if !companion.exact_values.is_empty() {
                    let rows: Vec<Vec<String>> = companion
                        .exact_values
                        .iter()
                        .map(|v| {
                            vec![
                                v.series_label.clone(),
                                (v.row_index + 1).to_string(),
                                v.x.map(format_exact_float).unwrap_or_default(),
                                v.y.map(format_exact_float).unwrap_or_default(),
                                if v.excluded { String::from("yes") } else { String::from("no") },
                                if v.visible { String::from("yes") } else { String::from("no") },
                                v.omission_reason.map(curvebook_chart::omission_reason_label).unwrap_or("").to_owned(),
                            ]
                        })
                        .collect();
                    items.push(DocxItem::ResultTable {
                        title: format!("Exact values — {sheet_title}"),
                        tabs: vec![DocxTable {
                            subtitle: None,
                            headers: vec![
                                String::from("Series"),
                                String::from("Row"),
                                String::from("X"),
                                String::from("Y"),
                                String::from("Excluded"),
                                String::from("Visible"),
                                String::from("Omission"),
                            ],
                            rows,
                        }],
                    });
                }
            }
            None => {
                items.push(DocxItem::Figure { caption: Some(sheet_title), figure });
            }
        }
    }

    for (idx, sid) in req.result_sheet_ids.iter().enumerate() {
        check_cancelled(cancelled, context)?;
        if let Some(sheet_items) = cached_result_items.get(sid) {
            items.extend(sheet_items.iter().cloned());
            continue;
        }
        let ptr = format!("/result_sheet_ids/{idx}");
        let rs = match doc.result_sheet(sid) {
            Some(rs) => rs,
            None if sheet_exists_in_document(doc, sid) => {
                return Err(EngineError::with_code(ErrorCode::BadInput, format!("sheet `{sid}` is not a result sheet"))
                    .with_remediation("Supply only result sheet IDs in `result_sheet_ids`.")
                    .with_details(json!({ "pointer": ptr, "sheet_id": sid.as_str() })));
            }
            None => {
                return Err(EngineError::with_code(ErrorCode::NotFound, format!("result sheet `{sid}` not found"))
                    .with_remediation("Inspect available result sheet IDs before retrying.")
                    .with_details(json!({ "pointer": ptr, "sheet_id": sid.as_str() })));
            }
        };
        ensure_result_sheet_csv_exportable(rs)?;
        if let Some(msg) = result_sheet_export_warning(rs) {
            warnings.push(super::imported_result_warning(rs, msg));
            warned_result_ids.push(sid.clone());
        }
        if let Some(w) = pending_result_sheet_warning(rs) {
            warnings.push(w);
            warned_pending_ids.push(sid.clone());
        }
        let sheet_items = result_sheet_to_docx_items(rs);
        cached_result_items.insert(sid.clone(), sheet_items.clone());
        items.extend(sheet_items);
    }

    if req.include_methods && !methods_target_ids.is_empty() {
        if req.methods_scope == ReportScope::Methods {
            items.push(DocxItem::Heading { level: 1, text: String::from("Statistical Methods") });
        }
        let multi_methods = methods_target_ids.len() > 1;
        for sid in &methods_target_ids {
            check_cancelled(cancelled, context)?;
            if let Some(rs) = doc.result_sheet(sid) {
                if !warned_result_ids.contains(sid)
                    && let Some(msg) = result_sheet_export_warning(rs)
                {
                    warnings.push(super::imported_result_warning(rs, msg));
                    warned_result_ids.push(sid.clone());
                }
                if !warned_pending_ids.contains(sid)
                    && let Some(w) = pending_result_sheet_warning(rs)
                {
                    warnings.push(w);
                    warned_pending_ids.push(sid.clone());
                }
                if req.methods_scope == ReportScope::Methods && multi_methods {
                    items.push(DocxItem::Heading { level: 2, text: rs.title().to_owned() });
                }
            }
            let blocks = build_methods_report_blocks(doc, sid, req.methods_scope, SoftwareAttribution::running())?;
            let skip_duplicate_tables = req.methods_scope == ReportScope::FullReport && req.result_sheet_ids.contains(sid);
            append_report_blocks_to_docx(blocks, &mut items, skip_duplicate_tables);
        }
    }

    let doc_input = DocxDocumentInput { title: req.title.clone().or_else(|| Some(doc.title.clone())), items };
    let bytes = export_docx_bytes(&doc_input, &DocxExportOptions::default())?;
    let total_targets = req.figure_sheet_ids.len().saturating_add(req.result_sheet_ids.len());
    let target_id = if total_targets == 1 {
        req.figure_sheet_ids.first().or_else(|| req.result_sheet_ids.first()).map_or_else(|| String::from("document"), |id| id.as_str().to_owned())
    } else {
        String::from("document")
    };
    Ok(ExportedArtifact {
        target_id,
        bytes,
        page_count: 1,
        width_pt: first_dims.map(|(w, _)| w),
        height_pt: first_dims.map(|(_, h)| h),
        warnings,
        raster: None,
    })
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{AnalysisKind, AnalysisSpec, DescriptiveSpec, PValueFormat, ResultCell, ResultSheet, ResultTab, ResultTabKind};
    use curvebook_format::DocxItem;

    use super::result_sheet_to_docx_items;

    #[test]
    fn docx_export_shares_sig_figs_se_decimals_and_live_p_format() {
        let desc = DescriptiveSpec { significant_digits: Some(3), ..DescriptiveSpec::default() };
        let mut an = AnalysisSpec::new("an-desc", "s1", AnalysisKind::DescriptiveStats(desc)).unwrap();
        an.p_value_format = PValueFormat::Apa;
        let mut rs = ResultSheet::new(an).unwrap();
        rs.tabs.push(ResultTab {
            id: String::from("desc-summary"),
            title: String::from("Summary"),
            kind: ResultTabKind::DescriptiveSummary,
            column_headers: vec![String::from("Estimate"), String::from("P value")],
            row_labels: vec![String::from("Group A")],
            rows: vec![vec![
                ResultCell::Number { value: 12.3456, prefix: None, units: None },
                ResultCell::PValue { raw: 0.042, formatted: String::from("0.0420"), stars: String::new() },
            ]],
            footnotes: Vec::new(),
        });
        let items = result_sheet_to_docx_items(&rs);
        let DocxItem::ResultTable { tabs, .. } = &items[0] else {
            panic!("expected ResultTable");
        };
        assert_eq!(tabs[0].rows[0], vec!["Group A", "12.3", ".042"]);
        // Stored full-precision f64 remains untouched.
        assert_eq!(rs.tabs[0].rows[0][0], ResultCell::Number { value: 12.3456, prefix: None, units: None });
    }
}
