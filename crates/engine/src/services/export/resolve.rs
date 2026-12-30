//! Target sheet resolution, chart/layout scene compilation, and raster sizing guards.

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_chart::scene::preflight_check_scene_with_typography;
use curvebook_chart::{
    ChartScene, ChartWarning, CompileOptions, ScenePrimitive, compile_graph_for_export, compile_graph_with_typography, compile_layout_for_export,
    compile_layout_with_typography,
};
use curvebook_doc::{ErrorCode, ProjectDocument, ResultSheet, ResultStatus, SheetId};
use curvebook_render::{MAX_RASTER_DIM_PX, MAX_RASTER_PIXELS, RenderTargetSpec};
use curvebook_text::{ExportFallbackEvent, ExportTypography, FontFallbackSource};

use serde_json::json;

use crate::EngineError;

use super::{DEFAULT_EXPORT_DPI, ExportTarget};

/// Find a sheet ID by exact ID, exact title, or case-insensitive title match.
pub fn find_sheet_id_by_name<T>(items: &[T], needle: &str, id_of: impl Fn(&T) -> &SheetId, title_of: impl Fn(&T) -> &str) -> Option<SheetId> {
    items
        .iter()
        .find(|item| id_of(item).as_str() == needle)
        .or_else(|| items.iter().find(|item| title_of(item) == needle))
        .or_else(|| items.iter().find(|item| title_of(item).eq_ignore_ascii_case(needle)))
        .map(id_of)
        .cloned()
}

/// Resolve a graph or layout sheet by ID or title, or fall back to the primary figure in `doc`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the target or any figure is missing.
pub fn resolve_visual_sheet_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<SheetId, EngineError> {
    if let Some(needle) = sheet {
        if let Some(id) = find_sheet_id_by_name(&doc.graph_sheets, needle, |g| &g.id, |g| &g.title) {
            return Ok(id);
        }
        if let Some(id) = find_sheet_id_by_name(&doc.layout_sheets, needle, |l| &l.id, |l| &l.title) {
            return Ok(id);
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("visual sheet `{needle}` was not found among graphs or layouts")));
    }

    if doc.graph_sheets.is_empty()
        && let [only_layout] = doc.layout_sheets.as_slice()
    {
        return Ok(only_layout.id.clone());
    }
    if let Some(g) = doc.graph_sheets.iter().find(|g| g.initialized).or_else(|| doc.graph_sheets.first()) {
        return Ok(g.id.clone());
    }
    if let Some(l) = doc.layout_sheets.first() {
        return Ok(l.id.clone());
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "project contains no graph or layout sheets to render"))
}

/// Resolve a data or result sheet by ID or title, or fall back to the first tabular sheet in `doc`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if the target or any tabular sheet is missing.
pub fn resolve_tabular_sheet_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<SheetId, EngineError> {
    if let Some(needle) = sheet {
        if let Some(id) = find_sheet_id_by_name(&doc.data_sheets, needle, |d| &d.id, |d| &d.title) {
            return Ok(id);
        }
        if let Some(id) = find_sheet_id_by_name(&doc.result_sheets, needle, |r| &r.id, |r| r.title()) {
            return Ok(id);
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("tabular sheet `{needle}` was not found")));
    }
    if let Some(d) = doc.data_sheets.first() {
        return Ok(d.id.clone());
    }
    if let Some(r) = doc.result_sheets.first() {
        return Ok(r.id.clone());
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "project contains no data or result sheets to export"))
}

/// Resolve a JSON export target by ID or title, or fall back to a sole result sheet / whole project.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] when `sheet` is supplied but cannot be found.
pub fn resolve_json_target_by_name_or_id(doc: &ProjectDocument, sheet: Option<&str>) -> Result<(ExportTarget, Option<String>), EngineError> {
    if let Some(needle) = sheet {
        let found = find_sheet_id_by_name(&doc.result_sheets, needle, |r| &r.id, |r| r.title())
            .or_else(|| find_sheet_id_by_name(&doc.data_sheets, needle, |d| &d.id, |d| &d.title))
            .or_else(|| find_sheet_id_by_name(&doc.info_sheets, needle, |s| &s.id, |s| &s.title))
            .or_else(|| find_sheet_id_by_name(&doc.graph_sheets, needle, |g| &g.id, |g| &g.title))
            .or_else(|| find_sheet_id_by_name(&doc.layout_sheets, needle, |l| &l.id, |l| &l.title));
        let id = found.ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("sheet `{needle}` not found for JSON export")))?;
        let label = id.as_str().to_owned();
        return Ok((ExportTarget::Explicit(id), Some(label)));
    }
    if doc.data_sheets.is_empty()
        && doc.graph_sheets.is_empty()
        && doc.layout_sheets.is_empty()
        && let [res] = doc.result_sheets.as_slice()
    {
        return Ok((ExportTarget::Explicit(res.id.clone()), Some(res.id.as_str().to_owned())));
    }
    Ok((ExportTarget::AutoOrExplicit(None), None))
}

/// Resolve a graph or layout sheet ID and `"graph"` / `"layout"` kind label for preview rendering.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `sheet_id` or any visual sheet is absent.
pub fn resolve_preview_sheet_id(doc: &ProjectDocument, sheet_id: Option<&str>) -> Result<(SheetId, &'static str), EngineError> {
    if let Some(id_str) = sheet_id {
        let id = SheetId::new(id_str);
        if doc.graph_sheet(&id).is_some() {
            return Ok((id, "graph"));
        }
        if doc.layout_sheet(&id).is_some() {
            return Ok((id, "layout"));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("graph or layout sheet '{id_str}' not found")));
    }
    if let Some(active) = &doc.active_sheet_id {
        if doc.graph_sheet(active).is_some() {
            return Ok((active.clone(), "graph"));
        }
        if doc.layout_sheet(active).is_some() {
            return Ok((active.clone(), "layout"));
        }
    }
    if let Some(gs) = doc.graph_sheets.first() {
        return Ok((gs.id.clone(), "graph"));
    }
    if let Some(ls) = doc.layout_sheets.first() {
        return Ok((ls.id.clone(), "layout"));
    }
    Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet exists in the current document"))
}

/// Resolve the [`ExportTarget`] for CSV/TSV export given optional `sheet_id` and `tab_id`.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `tab_id` is given and no result sheet owns it.
pub fn resolve_csv_export_target(
    doc: &ProjectDocument,
    sheet_id: Option<&SheetId>,
    tab_id: Option<&str>,
    prefer_result_when_active_non_tabular: bool,
) -> Result<ExportTarget, EngineError> {
    resolve_csv_export_target_with_tab_index(doc, sheet_id, tab_id, None, prefer_result_when_active_non_tabular)
}

/// Resolve the [`ExportTarget`] for CSV/TSV export given optional `sheet_id`, `tab_id`, and `tab_index`.
///
/// When `tab_index` is supplied without an explicit `sheet_id`, prefers a [`curvebook_doc::ResultSheet`]
/// over an active [`curvebook_doc::DataSheet`] because data sheets do not contain named result tabs.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `tab_id` is given and no result sheet owns it.
pub fn resolve_csv_export_target_with_tab_index(
    doc: &ProjectDocument,
    sheet_id: Option<&SheetId>,
    tab_id: Option<&str>,
    tab_index: Option<usize>,
    prefer_result_when_active_non_tabular: bool,
) -> Result<ExportTarget, EngineError> {
    if let Some(id) = sheet_id {
        return Ok(ExportTarget::Explicit(id.clone()));
    }
    if let Some(tid) = tab_id {
        if let Some(active) = &doc.active_sheet_id
            && let Some(rs) = doc.result_sheet(active)
            && rs.tabs.iter().any(|t| t.id == tid)
        {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        if let Some(rs) = doc.result_sheets.iter().find(|rs| rs.tabs.iter().any(|t| t.id == tid)) {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("tab '{tid}' not found on any result sheet")));
    }
    if tab_index.is_some() {
        if let Some(active) = &doc.active_sheet_id
            && doc.result_sheet(active).is_some()
        {
            return Ok(ExportTarget::Explicit(active.clone()));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Ok(ExportTarget::AutoOrExplicit(None));
    }
    if prefer_result_when_active_non_tabular {
        if let Some(active) = &doc.active_sheet_id
            && (doc.result_sheet(active).is_some() || doc.data_sheet(active).is_some())
        {
            return Ok(ExportTarget::Explicit(active.clone()));
        }
        if let Some(rs) = doc.result_sheets.first() {
            return Ok(ExportTarget::Explicit(rs.id.clone()));
        }
        return Ok(ExportTarget::AutoOrExplicit(None));
    }
    if doc.active_sheet_id.is_none()
        && let Some(rs) = doc.result_sheets.first()
    {
        return Ok(ExportTarget::Explicit(rs.id.clone()));
    }
    Ok(ExportTarget::AutoOrExplicit(None))
}

pub(super) fn check_cancelled(cancelled: Option<&AtomicBool>, context: &str) -> Result<(), EngineError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{context}` cancelled"))
            .with_retryable(true)
            .with_details(json!({ "command_id": context })));
    }
    Ok(())
}

fn format_fallback_samples(chars: &[char]) -> String {
    let mut out = String::new();
    for (idx, ch) in chars.iter().enumerate() {
        if idx > 0 {
            out.push_str(", ");
        }
        let code = u32::from(*ch);
        if ch.is_control() {
            out.push_str(&format!("U+{code:04X}"));
        } else {
            out.push_str(&format!("'{ch}' (U+{code:04X})"));
        }
    }
    out
}

pub(super) fn append_fallback_warnings(warnings: &mut Vec<ChartWarning>, fallbacks: &[ExportFallbackEvent]) {
    for event in fallbacks {
        let samples = format_fallback_samples(&event.sample_chars);
        let sample_clause = if samples.is_empty() { String::new() } else { format!(" (e.g. {samples})") };
        let (code, message) = match &event.source {
            FontFallbackSource::MissingExportFont => (
                "missing_export_font",
                format!(
                    "no bundled export font or custom --ttf-font was available; fell back to host/cleanroom metrics or outlines for {} character(s){sample_clause}",
                    event.char_count
                ),
            ),
            FontFallbackSource::RuntimeFontsDir { face_name } => (
                "font_fallback_runtime_dir",
                format!("export font did not cover {} character(s){sample_clause}; fell back to runtime font '{face_name}'", event.char_count),
            ),
            FontFallbackSource::HostSystemFont { face_name } => (
                "font_fallback_host_system",
                if face_name == "viewer-substituted" {
                    format!(
                        "embedded SVG font faces did not cover {} character(s){sample_clause}; viewers may substitute a system font (use outline_text for portable glyph shapes)",
                        event.char_count
                    )
                } else {
                    format!("export font did not cover {} character(s){sample_clause}; fell back to host system font '{face_name}'", event.char_count)
                },
            ),
            FontFallbackSource::CleanroomStrokeOutline => (
                "font_fallback_cleanroom_outline",
                format!(
                    "export font did not cover {} character(s){sample_clause}; fell back to built-in cleanroom stroke outlines",
                    event.char_count
                ),
            ),
            FontFallbackSource::RejectedEmbeddedFont => {
                ("rejected_embedded_font", String::from("the embedded TrueType font could not be read; the export used its normal fonts instead"))
            }
        };
        if !warnings.iter().any(|w| w.code == code && w.message == message) {
            warnings.push(ChartWarning::new(code, message));
        }
    }
}

pub(super) fn append_strict_preflight_warnings(warnings: &mut Vec<ChartWarning>, scene: &ChartScene, typography: &ExportTypography) {
    for issue in preflight_check_scene_with_typography(scene, typography) {
        if issue.severity == "info" {
            continue;
        }
        if !warnings.iter().any(|w| w.code == issue.code) {
            warnings.push(ChartWarning::new(issue.code, issue.message));
        }
    }
}

/// Return a `pending_result_sheet` warning when `rs` is awaiting recalculation (`CB-1694`).
pub(crate) fn pending_result_sheet_warning(rs: &ResultSheet) -> Option<ChartWarning> {
    matches!(rs.status, ResultStatus::Dirty)
        .then(|| ChartWarning::new("pending_result_sheet", format!("result sheet `{}` is pending recalculation; exported table may be stale", rs.id)))
}

/// Shared transparency detector for EMF exports across standalone EMF and OOXML figures (`CB-1703`, `CB-1781`).
pub(super) fn append_emf_transparency_warning(warnings: &mut Vec<ChartWarning>, scene: &ChartScene) {
    let has_translucent = scene.primitives.iter().any(|p| match p {
        ScenePrimitive::Path { fill, stroke, .. } => {
            fill.as_ref().is_some_and(|f| f.color.a > 0 && f.color.a < 255) || stroke.as_ref().is_some_and(|s| s.color.a > 0 && s.color.a < 255)
        }
        ScenePrimitive::Text(t) => t.color.a > 0 && t.color.a < 255,
        _ => false,
    });
    if has_translucent && !warnings.iter().any(|w| w.code == "emf_translucent_fill_flattened") {
        warnings.push(ChartWarning::new(
            "emf_translucent_fill_flattened",
            "EMF vector export flattens translucent fills, strokes, and text against underlying colors; export SVG, PDF, or PNG to preserve alpha transparency",
        ));
    }
}

/// Compile a specific graph or layout sheet into a [`ChartScene`] using the global default [`ExportTypography`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `id` is not a graph or layout sheet,
/// or propagates chart compilation errors.
pub fn compile_visual_scene_for_sheet(doc: &ProjectDocument, id: &SheetId) -> Result<ChartScene, EngineError> {
    compile_visual_scene_for_sheet_with_typography(doc, id, ExportTypography::global_default())
}

/// Compile a specific graph or layout sheet into a [`ChartScene`] using an explicit [`ExportTypography`].
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::NotFound`] if `id` is not a graph or layout sheet,
/// or propagates chart compilation errors.
pub fn compile_visual_scene_for_sheet_with_typography(
    doc: &ProjectDocument,
    id: &SheetId,
    typography: &ExportTypography,
) -> Result<ChartScene, EngineError> {
    if let Some(graph) = doc.graph_sheet(id) {
        return Ok(compile_graph_with_typography(graph, doc, &CompileOptions::default(), typography)?);
    }
    if let Some(layout) = doc.layout_sheet(id) {
        let mut scene = compile_layout_with_typography(layout, doc, typography)?;
        for issue in preflight_check_scene_with_typography(&scene, typography) {
            if !scene.warnings.iter().any(|w| w.code == issue.code) {
                scene.warnings.push(ChartWarning::new(issue.code, issue.message));
            }
        }
        return Ok(scene);
    }
    Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{id}` is not a graph or layout sheet"))
        .with_remediation("Supply an existing graph or layout `sheet_id`.")
        .with_details(json!({ "sheet_id": id.as_str() })))
}

/// Non-destructive scene compilation & crop options applied prior to rendering (`FIG-A11`, `R38.42`).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ExportSceneOptions {
    /// When `true`, crop the compiled [`ChartScene`] to its exact ink bounding box plus `crop_margin_pt`.
    pub crop_to_content: bool,
    /// Minimal margin in PostScript points around ink bounds (`None` uses [`curvebook_chart::DEFAULT_CROP_MARGIN_PT`]).
    pub crop_margin_pt: Option<f64>,
    /// Optional target physical exported width in PostScript points. Recompiles the figure at this
    /// width while preserving aspect ratio and never mutating the source `GraphSpec` or `LayoutSheet`.
    pub target_width_pt: Option<f64>,
}

/// Minimum allowed `target_width_pt` for vector width scaling.
pub const MIN_EXPORT_TARGET_WIDTH_PT: f64 = 18.0;
/// Maximum allowed `target_width_pt` for vector width scaling.
pub const MAX_EXPORT_TARGET_WIDTH_PT: f64 = 14_400.0;

fn scale_layout_sheet_to_width_pt(layout: &curvebook_doc::LayoutSheet, target_w_pt: f64) -> Result<curvebook_doc::LayoutSheet, EngineError> {
    let orig = layout.spec.page_size_pt();
    if !orig.width.is_finite() || orig.width <= 0.0 || !orig.height.is_finite() || orig.height <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "layout page dimensions must be positive and finite"));
    }
    let scale = target_w_pt / orig.width;
    if !scale.is_finite() || scale <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "invalid layout width scale factor"));
    }
    let mut scaled = layout.clone();
    scaled.spec.width *= scale;
    scaled.spec.height *= scale;
    scaled.spec.row_gutter_pt *= scale;
    scaled.spec.col_gutter_pt *= scale;
    for item in &mut scaled.spec.items {
        match item {
            curvebook_doc::LayoutItem::LiveGraph { bounds_pt, .. }
            | curvebook_doc::LayoutItem::LiveTable { bounds_pt, .. }
            | curvebook_doc::LayoutItem::TextCallout { bounds_pt, .. } => {
                bounds_pt.x *= scale;
                bounds_pt.y *= scale;
                bounds_pt.width *= scale;
                bounds_pt.height *= scale;
            }
            curvebook_doc::LayoutItem::EmbeddedImage { bounds_pt, crop, .. } => {
                bounds_pt.x *= scale;
                bounds_pt.y *= scale;
                bounds_pt.width *= scale;
                bounds_pt.height *= scale;
                crop.left_pt *= scale;
                crop.right_pt *= scale;
                crop.top_pt *= scale;
                crop.bottom_pt *= scale;
            }
        }
    }
    Ok(scaled)
}

/// Compile a graph or layout sheet for export using explicit scaling and crop options without
/// mutating `doc` (`FIG-A11`, `R38.42`).
///
/// # Errors
/// Returns [`EngineError`] for invalid `target_width_pt` / `crop_margin_pt`, missing sheets, or
/// chart compilation errors.
pub fn compile_visual_scene_for_export_with_options(
    doc: &ProjectDocument,
    id: &SheetId,
    typography: &ExportTypography,
    scene_opts: &ExportSceneOptions,
) -> Result<ChartScene, EngineError> {
    if let Some(tw) = scene_opts.target_width_pt
        && (!tw.is_finite() || !(MIN_EXPORT_TARGET_WIDTH_PT..=MAX_EXPORT_TARGET_WIDTH_PT).contains(&tw))
    {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("`target_width_pt` must lie in {MIN_EXPORT_TARGET_WIDTH_PT}..={MAX_EXPORT_TARGET_WIDTH_PT}"),
        )
        .with_details(json!({ "pointer": "/target_width_pt", "target_width_pt": tw })));
    }
    if let Some(m) = scene_opts.crop_margin_pt
        && (!m.is_finite() || !(0.0..=curvebook_chart::MAX_CROP_MARGIN_PT).contains(&m))
    {
        return Err(EngineError::with_code(ErrorCode::BadInput, format!("`crop_margin_pt` must lie in 0..={}", curvebook_chart::MAX_CROP_MARGIN_PT))
            .with_details(json!({ "pointer": "/crop_margin_pt", "crop_margin_pt": m })));
    }

    let mut scene = if let Some(graph) = doc.graph_sheet(id) {
        let mut owned;
        let target_graph = if let Some(tw) = scene_opts.target_width_pt {
            let orig_w = graph.spec.canvas_size_pt.width;
            let orig_h = graph.spec.canvas_size_pt.height;
            if !orig_w.is_finite() || orig_w <= 0.0 || !orig_h.is_finite() || orig_h <= 0.0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "graph canvas dimensions must be positive and finite"));
            }
            let target_h = (tw * (orig_h / orig_w)).max(1.0);
            owned = graph.clone();
            owned.spec.canvas_size_pt = curvebook_doc::SizePt::new(tw, target_h);
            &owned
        } else {
            graph
        };
        compile_graph_for_export(target_graph, doc, &CompileOptions::default(), typography)?
    } else if let Some(layout) = doc.layout_sheet(id) {
        let owned;
        let target_layout = if let Some(tw) = scene_opts.target_width_pt {
            owned = scale_layout_sheet_to_width_pt(layout, tw)?;
            &owned
        } else {
            layout
        };
        let mut compiled = compile_layout_for_export(target_layout, doc, typography)?;
        for issue in preflight_check_scene_with_typography(&compiled, typography) {
            if !compiled.warnings.iter().any(|w| w.code == issue.code) {
                compiled.warnings.push(ChartWarning::new(issue.code, issue.message));
            }
        }
        compiled
    } else {
        return Err(EngineError::with_code(ErrorCode::NotFound, format!("sheet `{id}` is not a graph or layout sheet"))
            .with_remediation("Supply an existing graph or layout `sheet_id`.")
            .with_details(json!({ "sheet_id": id.as_str() })));
    };

    if scene_opts.crop_to_content {
        let margin = scene_opts.crop_margin_pt.unwrap_or(curvebook_chart::DEFAULT_CROP_MARGIN_PT);
        scene = curvebook_chart::crop_scene_to_content_with_typography(&scene, margin, typography);
    }
    Ok(scene)
}

/// Compile a graph or layout sheet for headless export, omitting hover metadata (`CB-1157`).
#[allow(dead_code)]
pub(super) fn compile_visual_scene_for_export_with_typography(
    doc: &ProjectDocument,
    id: &SheetId,
    typography: &ExportTypography,
) -> Result<ChartScene, EngineError> {
    compile_visual_scene_for_export_with_options(doc, id, typography, &ExportSceneOptions::default())
}

pub(super) fn resolve_visual_scene_with_options(
    doc: &ProjectDocument,
    target: &ExportTarget,
    typography: &ExportTypography,
    scene_opts: &ExportSceneOptions,
) -> Result<(SheetId, ChartScene), EngineError> {
    match target {
        ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id)) => {
            Ok((id.clone(), compile_visual_scene_for_export_with_options(doc, id, typography, scene_opts)?))
        }
        ExportTarget::AutoOrExplicit(None) => {
            if let Some(active) = &doc.active_sheet_id
                && (doc.graph_sheet(active).is_some() || doc.layout_sheet(active).is_some())
            {
                return Ok((active.clone(), compile_visual_scene_for_export_with_options(doc, active, typography, scene_opts)?));
            }
            if let Some(gs) = doc.graph_sheets.first() {
                return Ok((gs.id.clone(), compile_visual_scene_for_export_with_options(doc, &gs.id, typography, scene_opts)?));
            }
            if let Some(ls) = doc.layout_sheets.first() {
                return Ok((ls.id.clone(), compile_visual_scene_for_export_with_options(doc, &ls.id, typography, scene_opts)?));
            }
            Err(EngineError::with_code(ErrorCode::NotFound, "no GraphSheet or LayoutSheet exists in the current document")
                .with_remediation("Create a graph or layout sheet before exporting a figure."))
        }
    }
}

#[allow(dead_code)]
pub(super) fn resolve_visual_scene(
    doc: &ProjectDocument,
    target: &ExportTarget,
    typography: &ExportTypography,
) -> Result<(SheetId, ChartScene), EngineError> {
    resolve_visual_scene_with_options(doc, target, typography, &ExportSceneOptions::default())
}

pub(super) fn check_raster_dim_bounds(w_f: f64, h_f: f64, dpi_val: u16, max_dim: u32) -> Result<(u32, u32), EngineError> {
    if !w_f.is_finite() || !h_f.is_finite() {
        return Err(EngineError::with_code(ErrorCode::ResourceLimit, format!("raster dimensions at {dpi_val} DPI overflow numeric bounds"))
            .with_remediation("Reduce `dpi`, `width_px`, or `height_px`.")
            .with_details(json!({ "dpi": dpi_val, "max_dim_px": max_dim })));
    }
    if w_f < 1.0 || h_f < 1.0 {
        return Err(EngineError::with_code(
            ErrorCode::BadInput,
            format!("scaled raster dimensions ({w_f}x{h_f}) at {dpi_val} DPI are smaller than 1 pixel"),
        )
        .with_remediation("Increase `dpi` or specify explicit `width_px` and `height_px`.")
        .with_details(json!({ "dpi": dpi_val, "width_px": w_f, "height_px": h_f })));
    }
    let max_dim_f = f64::from(max_dim);
    if w_f > max_dim_f || h_f > max_dim_f {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("raster dimensions {w_f}x{h_f} at {dpi_val} DPI exceed maximum {max_dim}x{max_dim}"),
        )
        .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
        .with_details(json!({ "width_px": w_f, "height_px": h_f, "dpi": dpi_val, "max_dim_px": max_dim })));
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok((w_f as u32, h_f as u32))
}

/// Resolve strict raster dimensions from scene point size, explicit pixel overrides, or DPI.
///
/// # Errors
/// Returns [`EngineError`] with [`ErrorCode::BadInput`] for non-positive dimensions/DPI, or
/// [`ErrorCode::ResourceLimit`] when [`MAX_RASTER_DIM_PX`] or [`MAX_RASTER_PIXELS`] is exceeded.
pub fn resolve_strict_raster_target(
    scene: &ChartScene,
    width_px: Option<u32>,
    height_px: Option<u32>,
    dpi: Option<u16>,
) -> Result<RenderTargetSpec, EngineError> {
    if !scene.width_pt.is_finite() || scene.width_pt <= 0.0 || !scene.height_pt.is_finite() || scene.height_pt <= 0.0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "scene canvas dimensions must be positive and finite"));
    }
    let dpi_val = dpi.unwrap_or(DEFAULT_EXPORT_DPI);
    if dpi_val == 0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`dpi` must be greater than 0").with_details(json!({ "pointer": "/dpi" })));
    }
    let max_dim = MAX_RASTER_DIM_PX;
    let (w, h) = match (width_px, height_px) {
        (Some(w), Some(h)) => {
            if w == 0 || h == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": if w == 0 { "/width_px" } else { "/height_px" } })));
            }
            if w > max_dim || h > max_dim {
                return Err(EngineError::with_code(
                    ErrorCode::ResourceLimit,
                    format!("raster dimensions {w}x{h} exceed maximum {max_dim}x{max_dim}"),
                )
                .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
                .with_details(json!({ "width_px": w, "height_px": h, "max_dim_px": max_dim })));
            }
            (w, h)
        }
        (Some(w), None) => {
            if w == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": "/width_px" })));
            }
            let w_f = f64::from(w);
            let h_f = (w_f * (scene.height_pt / scene.width_pt)).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
        (None, Some(h)) => {
            if h == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": "/height_px" })));
            }
            let h_f = f64::from(h);
            let w_f = (h_f * (scene.width_pt / scene.height_pt)).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
        (None, None) => {
            let scale = f64::from(dpi_val) / 72.0;
            let w_f = (scene.width_pt * scale).round();
            let h_f = (scene.height_pt * scale).round();
            check_raster_dim_bounds(w_f, h_f, dpi_val, max_dim)?
        }
    };
    let total_pixels = u64::from(w).saturating_mul(u64::from(h));
    if total_pixels > MAX_RASTER_PIXELS {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("raster pixel count {total_pixels} ({w}x{h}) exceeds budget {MAX_RASTER_PIXELS}"),
        )
        .with_remediation("Reduce `width_px`, `height_px`, or `dpi`.")
        .with_details(json!({ "total_pixels": total_pixels, "max_pixels": MAX_RASTER_PIXELS, "width_px": w, "height_px": h, "dpi": dpi_val })));
    }
    let resolved_dpi = match (dpi, width_px, height_px) {
        (Some(explicit), _, _) => explicit,
        (None, Some(_), None) | (None, None, Some(_)) | (None, Some(_), Some(_)) => RenderTargetSpec::effective_dpi_for_pixels(scene, w, h, dpi_val),
        (None, None, None) => dpi_val,
    };
    Ok(RenderTargetSpec { width_px: w, height_px: h, dpi: resolved_dpi })
}
