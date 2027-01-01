//! Single- and multi-page PDF document export.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use curvebook_chart::{ChartScene, ChartWarning};
use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_pdf::{MAX_PDF_PAGES, MAX_PDF_TOTAL_PRIMITIVES, PdfExportOptions, render_pdf_page_refs_with_typography, render_pdf_with_typography};
use curvebook_text::{ExportFallbackEvent, ExportTypography};

use serde_json::json;

use crate::EngineError;

use super::{
    ExportSceneOptions, ExportTarget, ExportedArtifact, append_fallback_warnings, append_strict_preflight_warnings, check_cancelled,
    compile_visual_scene_for_export_with_options, resolve_visual_scene_with_options,
};

pub(super) struct PdfExportParams<'a> {
    pub(super) options: &'a PdfExportOptions,
    pub(super) all_graphs: bool,
    pub(super) sheet_ids: Option<&'a [SheetId]>,
    pub(super) strict: bool,
    pub(super) scene_opts: &'a ExportSceneOptions,
}

struct PdfPageRenderCtx<'a> {
    options: &'a PdfExportOptions,
    strict: bool,
    typography: &'a ExportTypography,
    scene_opts: &'a ExportSceneOptions,
    cancelled: Option<&'a AtomicBool>,
    context: &'a str,
}

fn export_pdf_pages_for_ids(
    doc: &ProjectDocument,
    ids: &[SheetId],
    target_id: &str,
    ctx: &PdfPageRenderCtx<'_>,
) -> Result<ExportedArtifact, EngineError> {
    if ids.len() > MAX_PDF_PAGES {
        return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("PDF page count {} exceeds maximum {MAX_PDF_PAGES}", ids.len()))
            .with_remediation("Export fewer pages or split into multiple PDF files.")
            .with_details(json!({ "page_count": ids.len(), "max_pages": MAX_PDF_PAGES })));
    }
    let mut occurrence_counts: BTreeMap<&SheetId, usize> = BTreeMap::new();
    for sid in ids {
        let entry = occurrence_counts.entry(sid).or_insert(0);
        *entry = entry.saturating_add(1);
    }
    let mut compiled_by_id: BTreeMap<SheetId, ChartScene> = BTreeMap::new();
    let mut total_primitives: usize = 0;
    for sid in ids {
        check_cancelled(ctx.cancelled, ctx.context)?;
        if !compiled_by_id.contains_key(sid) {
            let scene = compile_visual_scene_for_export_with_options(doc, sid, ctx.typography, ctx.scene_opts)?;
            let count = occurrence_counts.get(sid).copied().unwrap_or(1);
            total_primitives = total_primitives.saturating_add(scene.primitives.len().saturating_mul(count));
            if total_primitives > MAX_PDF_TOTAL_PRIMITIVES {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("PDF primitive count {total_primitives} exceeds maximum {MAX_PDF_TOTAL_PRIMITIVES}"),
                )
                .with_remediation("Reduce chart complexity or split the PDF export into fewer pages.")
                .with_details(json!({
                    "primitive_count": total_primitives,
                    "max_primitives": MAX_PDF_TOTAL_PRIMITIVES,
                    "page_count": ids.len(),
                })));
            }
            compiled_by_id.insert(sid.clone(), scene);
        }
    }
    let mut page_refs: Vec<&ChartScene> = Vec::with_capacity(ids.len());
    for sid in ids {
        let scene =
            compiled_by_id.get(sid).ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
        page_refs.push(scene);
    }
    let mut opts = ctx.options.clone();
    if opts.title.is_none() {
        opts.title = Some(doc.title.clone());
    }
    let w = page_refs.first().map(|s| s.width_pt);
    let h = page_refs.first().map(|s| s.height_pt);
    let mut warnings: Vec<ChartWarning> = page_refs.iter().flat_map(|s| s.warnings.iter().cloned()).collect();
    if ctx.strict {
        for scene in &page_refs {
            append_strict_preflight_warnings(&mut warnings, scene, ctx.typography);
        }
    }
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let bytes = render_pdf_page_refs_with_typography(&page_refs, &opts, ctx.typography, Some(&mut fallbacks))?;
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact { target_id: target_id.to_owned(), bytes, page_count: page_refs.len(), width_pt: w, height_pt: h, warnings, raster: None })
}

pub(super) fn export_pdf_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    params: &PdfExportParams<'_>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let PdfExportParams { options, all_graphs, sheet_ids, strict, scene_opts } = *params;
    if all_graphs && (sheet_ids.is_some() || !matches!(target, ExportTarget::AutoOrExplicit(None))) {
        return Err(EngineError::with_code(ErrorCode::BadInput, "PDF export `all_graphs: true` cannot be combined with `sheet_id` or `sheet_ids`")
            .with_remediation("Omit `sheet_id` and `sheet_ids` when exporting all graphs, or set `all_graphs: false`.")
            .with_details(json!({ "pointer": "/all_graphs" })));
    }
    let render_ctx = PdfPageRenderCtx { options, strict, typography, scene_opts, cancelled, context };
    if let Some(ids) = sheet_ids {
        if ids.is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "PDF export `sheet_ids` must not be empty")
                .with_remediation("Provide at least one GraphSheet or LayoutSheet ID in `sheet_ids`."));
        }
        return export_pdf_pages_for_ids(doc, ids, "multi-page", &render_ctx);
    }

    if all_graphs && matches!(target, ExportTarget::AutoOrExplicit(None)) {
        let all_ids: Vec<SheetId> = doc.graph_sheets.iter().map(|gs| gs.id.clone()).chain(doc.layout_sheets.iter().map(|ls| ls.id.clone())).collect();
        if all_ids.is_empty() {
            return Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet available to export")
                .with_remediation("Create at least one graph or layout sheet before exporting PDF."));
        }
        return export_pdf_pages_for_ids(doc, &all_ids, "all", &render_ctx);
    }

    let (id, scene) = resolve_visual_scene_with_options(doc, target, typography, scene_opts)?;
    check_cancelled(cancelled, context)?;
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let bytes = render_pdf_with_typography(&scene, options, typography, Some(&mut fallbacks))?;
    let mut warnings = scene.warnings.clone();
    if strict {
        append_strict_preflight_warnings(&mut warnings, &scene, typography);
    }
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: None,
    })
}
