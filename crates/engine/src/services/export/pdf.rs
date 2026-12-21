//! Single- and multi-page PDF document export.

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;

use curvebook_chart::{ChartScene, ChartWarning};
use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
use curvebook_pdf::{
    MAX_PDF_PAGES, MAX_PDF_TOTAL_PRIMITIVES, PdfExportOptions, render_pdf_page_refs_with_typography, render_pdf_pages_with_typography,
    render_pdf_with_typography,
};
use curvebook_text::{ExportFallbackEvent, ExportTypography};

use serde_json::json;

use crate::EngineError;

use super::{
    ExportTarget, ExportedArtifact, append_fallback_warnings, append_strict_preflight_warnings, check_cancelled,
    compile_visual_scene_for_export_with_typography, resolve_visual_scene,
};

pub(super) struct PdfExportParams<'a> {
    pub(super) options: &'a PdfExportOptions,
    pub(super) all_graphs: bool,
    pub(super) sheet_ids: Option<&'a [SheetId]>,
    pub(super) strict: bool,
}

pub(super) fn export_pdf_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    params: &PdfExportParams<'_>,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let PdfExportParams { options, all_graphs, sheet_ids, strict } = *params;
    if let Some(ids) = sheet_ids {
        if ids.is_empty() {
            return Err(EngineError::with_code(ErrorCode::BadInput, "PDF export `sheet_ids` must not be empty")
                .with_remediation("Provide at least one GraphSheet or LayoutSheet ID in `sheet_ids`."));
        }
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
            check_cancelled(cancelled, context)?;
            if !compiled_by_id.contains_key(sid) {
                let scene = compile_visual_scene_for_export_with_typography(doc, sid, typography)?;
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
            let scene = compiled_by_id
                .get(sid)
                .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("compiled scene missing for `{sid}`")))?;
            page_refs.push(scene);
        }
        let w = page_refs.first().map(|s| s.width_pt);
        let h = page_refs.first().map(|s| s.height_pt);
        let mut warnings: Vec<ChartWarning> = page_refs.iter().flat_map(|s| s.warnings.iter().cloned()).collect();
        if strict {
            for scene in &page_refs {
                append_strict_preflight_warnings(&mut warnings, scene, typography);
            }
        }
        let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
        let bytes = render_pdf_page_refs_with_typography(&page_refs, options, typography, Some(&mut fallbacks))?;
        append_fallback_warnings(&mut warnings, &fallbacks);
        return Ok(ExportedArtifact {
            target_id: String::from("multi-page"),
            bytes,
            page_count: page_refs.len(),
            width_pt: w,
            height_pt: h,
            warnings,
            raster: None,
        });
    }

    if all_graphs && matches!(target, ExportTarget::AutoOrExplicit(None)) {
        let total_sheets = doc.graph_sheets.len().saturating_add(doc.layout_sheets.len());
        if total_sheets == 0 {
            return Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet available to export")
                .with_remediation("Create at least one graph or layout sheet before exporting PDF."));
        }
        if total_sheets > MAX_PDF_PAGES {
            return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("PDF page count {total_sheets} exceeds maximum {MAX_PDF_PAGES}"))
                .with_remediation("Export fewer pages or split into multiple PDF files.")
                .with_details(json!({ "page_count": total_sheets, "max_pages": MAX_PDF_PAGES })));
        }
        let mut scenes = Vec::with_capacity(total_sheets);
        let mut total_primitives: usize = 0;
        let all_ids = doc.graph_sheets.iter().map(|gs| &gs.id).chain(doc.layout_sheets.iter().map(|ls| &ls.id));
        for sid in all_ids {
            check_cancelled(cancelled, context)?;
            let scene = compile_visual_scene_for_export_with_typography(doc, sid, typography)?;
            total_primitives = total_primitives.saturating_add(scene.primitives.len());
            if total_primitives > MAX_PDF_TOTAL_PRIMITIVES {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("PDF primitive count {total_primitives} exceeds maximum {MAX_PDF_TOTAL_PRIMITIVES}"),
                )
                .with_remediation("Reduce chart complexity or split the PDF export into fewer pages.")
                .with_details(json!({
                    "primitive_count": total_primitives,
                    "max_primitives": MAX_PDF_TOTAL_PRIMITIVES,
                    "page_count": total_sheets,
                })));
            }
            scenes.push(scene);
        }
        let mut opts = options.clone();
        if opts.title.is_none() {
            opts.title = Some(doc.title.clone());
        }
        let w = scenes.first().map(|s| s.width_pt);
        let h = scenes.first().map(|s| s.height_pt);
        let mut warnings: Vec<ChartWarning> = scenes.iter().flat_map(|s| s.warnings.iter().cloned()).collect();
        if strict {
            for scene in &scenes {
                append_strict_preflight_warnings(&mut warnings, scene, typography);
            }
        }
        let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
        let bytes = render_pdf_pages_with_typography(&scenes, &opts, typography, Some(&mut fallbacks))?;
        append_fallback_warnings(&mut warnings, &fallbacks);
        return Ok(ExportedArtifact {
            target_id: String::from("all"),
            bytes,
            page_count: scenes.len(),
            width_pt: w,
            height_pt: h,
            warnings,
            raster: None,
        });
    }

    let (id, scene) = resolve_visual_scene(doc, target, typography)?;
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
