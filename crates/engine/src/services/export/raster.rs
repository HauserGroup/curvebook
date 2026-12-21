//! Raster (PNG, JPEG, TIFF) and EMF vector-image export.

use std::sync::atomic::AtomicBool;

use curvebook_chart::scene::{preflight_check_scene_for_raster, preflight_check_scene_with_typography};
use curvebook_chart::{ChartWarning, CompileOptions, ScenePrimitive, compile_graph_for_export, compile_layout_for_export};
use curvebook_doc::{ErrorCode, ProjectDocument};
use curvebook_render::{
    RenderOptions, RenderTargetSpec, TiffCompression, convert_raster_to_grayscale, encode_emf_with_typography, encode_jpeg, encode_png, encode_tiff,
    render_scene_with_options_and_typography,
};
use curvebook_text::{ExportFallbackEvent, ExportTypography};

use serde_json::json;

use crate::EngineError;

use super::{
    EmfSheetKind, ExportTarget, ExportedArtifact, RasterMetadata, RasterSizingPolicy, append_fallback_warnings, append_strict_preflight_warnings,
    check_cancelled, resolve_strict_raster_target, resolve_visual_scene,
};

pub(super) enum RasterCodec {
    Png,
    Tiff(TiffCompression),
    Jpg { quality: u8 },
}

pub(super) struct RasterExportParams {
    pub(super) width_px: Option<u32>,
    pub(super) height_px: Option<u32>,
    pub(super) dpi: Option<u16>,
    pub(super) sizing: RasterSizingPolicy,
    pub(super) codec: RasterCodec,
    pub(super) transparent_bg: bool,
    pub(super) grayscale: bool,
}

pub(super) fn export_raster_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    params: RasterExportParams,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let (id, scene) = resolve_visual_scene(doc, target, typography)?;
    check_cancelled(cancelled, context)?;
    let spec = match params.sizing {
        RasterSizingPolicy::StrictLimits => resolve_strict_raster_target(&scene, params.width_px, params.height_px, params.dpi)?,
        RasterSizingPolicy::CapToLimits { default_dpi } => {
            if params.width_px == Some(0) || params.height_px == Some(0) {
                return Err(EngineError::with_code(ErrorCode::BadInput, "raster width and height must be greater than 0")
                    .with_details(json!({ "pointer": if params.width_px == Some(0) { "/width_px" } else { "/height_px" } })));
            }
            let eff_dpi = params.dpi.unwrap_or(default_dpi);
            if eff_dpi == 0 {
                return Err(EngineError::with_code(ErrorCode::BadInput, "`dpi` must be greater than 0").with_details(json!({ "pointer": "/dpi" })));
            }
            RenderTargetSpec::from_scene_capped(&scene, params.width_px, params.height_px, eff_dpi)
        }
    };
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let mut raster = render_scene_with_options_and_typography(
        &scene,
        spec,
        RenderOptions { transparent_bg: params.transparent_bg, precise: true, supersample: true, ..RenderOptions::default() },
        typography,
        Some(&mut fallbacks),
    )?;
    if params.grayscale && !matches!(params.codec, RasterCodec::Jpg { .. }) {
        convert_raster_to_grayscale(&mut raster);
    }
    let bytes = match params.codec {
        RasterCodec::Tiff(compression) => encode_tiff(&raster, compression)?,
        RasterCodec::Png => encode_png(&raster)?,
        RasterCodec::Jpg { quality } => encode_jpeg(&raster, quality, params.grayscale)?,
    };
    let mut warnings = scene.warnings.clone();
    for issue in preflight_check_scene_for_raster(&scene, typography, spec.width_px, spec.height_px, spec.dpi) {
        if !warnings.iter().any(|w| w.code == issue.code) {
            warnings.push(ChartWarning::new(issue.code, issue.message));
        }
    }
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: Some(RasterMetadata { width_px: raster.width_px, height_px: raster.height_px, dpi: spec.dpi }),
    })
}

pub(super) fn export_emf_artifact(
    doc: &ProjectDocument,
    target: &ExportTarget,
    require_kind: Option<EmfSheetKind>,
    strict: bool,
    typography: &ExportTypography,
    cancelled: Option<&AtomicBool>,
    context: &str,
) -> Result<ExportedArtifact, EngineError> {
    let (id, scene) = match require_kind {
        Some(EmfSheetKind::Graph) => {
            let (ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id))) = target else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "EMF graph export requires `sheet_id`"));
            };
            let graph = doc.graph_sheet(id).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("graph sheet `{}` not found", id.as_str()))
                    .with_remediation("Inspect available graph sheet IDs before retrying.")
                    .with_details(json!({ "sheet_id": id.as_str() }))
            })?;
            (id.clone(), compile_graph_for_export(graph, doc, &CompileOptions::default(), typography)?)
        }
        Some(EmfSheetKind::Layout) => {
            let (ExportTarget::Explicit(id) | ExportTarget::AutoOrExplicit(Some(id))) = target else {
                return Err(EngineError::with_code(ErrorCode::BadInput, "EMF layout export requires `sheet_id`"));
            };
            let layout = doc.layout_sheet(id).ok_or_else(|| {
                EngineError::with_code(ErrorCode::NotFound, format!("layout sheet `{}` not found", id.as_str()))
                    .with_remediation("Inspect available layout sheet IDs before retrying.")
                    .with_details(json!({ "sheet_id": id.as_str() }))
            })?;
            let mut scene = compile_layout_for_export(layout, doc, typography)?;
            for issue in preflight_check_scene_with_typography(&scene, typography) {
                if !scene.warnings.iter().any(|w| w.code == issue.code) {
                    scene.warnings.push(ChartWarning::new(issue.code, issue.message));
                }
            }
            (id.clone(), scene)
        }
        None => resolve_visual_scene(doc, target, typography)?,
    };
    check_cancelled(cancelled, context)?;
    let mut fallbacks: Vec<ExportFallbackEvent> = Vec::new();
    let emf = encode_emf_with_typography(&scene, typography, Some(&mut fallbacks))?;
    let mut warnings = scene.warnings.clone();
    if strict {
        append_strict_preflight_warnings(&mut warnings, &scene, typography);
    }
    let has_translucent_fill =
        scene.primitives.iter().any(|p| matches!(p, ScenePrimitive::Path { fill: Some(fill), .. } if fill.color.a > 0 && fill.color.a < 255));
    if has_translucent_fill {
        warnings.push(ChartWarning::new(
            "emf_translucent_fill_flattened",
            "EMF vector export flattens translucent fills against underlying colors; export SVG, PDF, or PNG to preserve alpha transparency",
        ));
    }
    append_fallback_warnings(&mut warnings, &fallbacks);
    Ok(ExportedArtifact {
        target_id: id.as_str().to_owned(),
        bytes: emf,
        page_count: 1,
        width_pt: Some(scene.width_pt),
        height_pt: Some(scene.height_pt),
        warnings,
        raster: None,
    })
}
