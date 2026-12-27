//! Shared image ingestion, placement, crop, border, and aspect-ratio helpers for embedded
//! PNG/JPEG/TIFF commands (`graph.insertImage`, `graph.updateImage`, `layout.insertImage`,
//! `layout.updateImage`, `edit.pasteImage`).

use curvebook_doc::{CropInsetsPt, ErrorCode, ImageBorderSpec, ImageMimeKind, MAX_IMAGE_ASSET_BYTES, ProjectDocument, RectPt};
use curvebook_format::{FormatError, ingest_image_asset};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use schemars::JsonSchema;
use serde::Deserialize;
use serde_json::{Value, json};

use super::graph::{parse_line_dash_style, parse_rect_pt, parse_rgba8};
use super::helpers::{bad_input, bad_input_ptr, decode_base64_capped};
use crate::EngineError;

/// Resolved image asset metadata after ingestion or project-store lookup.
#[derive(Debug, Clone)]
pub(super) struct ResolvedImageAsset {
    pub asset_id: String,
    pub media_type: ImageMimeKind,
    pub pixel_size: (u32, u32),
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct CropInsetsPatchParams {
    /// Left crop inset in points (>= 0).
    #[schemars(range(min = 0.0))]
    left_pt: Option<f64>,
    /// Right crop inset in points (>= 0).
    #[schemars(range(min = 0.0))]
    right_pt: Option<f64>,
    /// Top crop inset in points (>= 0).
    #[schemars(range(min = 0.0))]
    top_pt: Option<f64>,
    /// Bottom crop inset in points (>= 0).
    #[schemars(range(min = 0.0))]
    bottom_pt: Option<f64>,
}

#[derive(Debug, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub(super) struct ImageBorderParams {
    /// Border stroke width in points (>= 0).
    #[schemars(range(min = 0.0))]
    width_pt: Option<f64>,
    /// Border stroke color (`#RRGGBB` / `#RRGGBBAA` or `[r, g, b, a]`).
    color: Option<Value>,
    /// Border dash style (`solid`, `dashed`, `dotted`, `dash_dot`, etc.).
    dash: Option<Value>,
}

fn reject_uri_scheme(raw_path: &str) -> Result<(), EngineError> {
    let lower = raw_path.trim().to_ascii_lowercase();
    for prefix in ["http://", "https://", "file://", "ftp://", "data:"] {
        if lower.starts_with(prefix) {
            return Err(EngineError::with_code(
                ErrorCode::BadInput,
                "remote URLs and URI schemes are disabled for image import; provide a regular file `path`, `bytes_base64`, or `asset_id`",
            )
            .with_details(json!({ "pointer": "/path" })));
        }
    }
    Ok(())
}

fn map_format_ingest_error(err: FormatError, pointer: &str) -> EngineError {
    let code = match err {
        FormatError::FileTooLarge { .. } | FormatError::ZipBomb { .. } => ErrorCode::ResourceLimit,
        FormatError::Io(_) => ErrorCode::IoError,
        _ => ErrorCode::BadInput,
    };
    EngineError::with_code(code, err.to_string()).with_details(json!({ "pointer": pointer }))
}

fn read_image_file_bytes(policy: &crate::ExternalPathPolicy, raw_path: &str) -> Result<Vec<u8>, EngineError> {
    policy.read_binary_file(raw_path, "image file", MAX_IMAGE_ASSET_BYTES).map_err(|mut err| {
        if err.details.is_none() {
            err = err.with_details(json!({ "pointer": "/path" }));
        }
        err
    })
}

/// Resolve and ingest an image from exactly one of `path`, `bytes_base64`, or `asset_id`.
pub(super) fn resolve_image_source(
    doc: &mut ProjectDocument,
    policy: &crate::ExternalPathPolicy,
    path: Option<&str>,
    bytes_base64: Option<&str>,
    asset_id: Option<&str>,
) -> Result<ResolvedImageAsset, EngineError> {
    let source_count = usize::from(path.is_some()) + usize::from(bytes_base64.is_some()) + usize::from(asset_id.is_some());
    if source_count == 0 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "provide exactly one of `path`, `bytes_base64`, or `asset_id`"));
    }
    if source_count > 1 {
        return Err(EngineError::with_code(ErrorCode::BadInput, "`path`, `bytes_base64`, and `asset_id` are mutually exclusive"));
    }

    if let Some(existing_id) = asset_id {
        let Some(asset) = doc.image_asset(existing_id) else {
            return Err(EngineError::with_code(ErrorCode::NotFound, format!("image asset `{existing_id}` not found in project"))
                .with_details(json!({ "pointer": "/asset_id" })));
        };
        return Ok(ResolvedImageAsset { asset_id: asset.asset_id.clone(), media_type: asset.media_type, pixel_size: asset.pixel_size });
    }

    let (raw_bytes, pointer) = if let Some(b64) = bytes_base64 {
        (decode_base64_capped(b64, MAX_IMAGE_ASSET_BYTES, "/bytes_base64")?, "/bytes_base64")
    } else if let Some(raw_path) = path {
        reject_uri_scheme(raw_path)?;
        (read_image_file_bytes(policy, raw_path)?, "/path")
    } else {
        return Err(bad_input("missing image source"));
    };

    let asset = ingest_image_asset(&raw_bytes).map_err(|err| map_format_ingest_error(err, pointer))?;
    let media_type = asset.media_type;
    let pixel_size = asset.pixel_size;
    let canonical_id = doc.upsert_image_asset(asset)?;
    Ok(ResolvedImageAsset { asset_id: canonical_id, media_type, pixel_size })
}

/// Compute aspect-preserving default bounds inside `canvas_w x canvas_h` points.
pub(super) fn default_image_bounds(pixel_size: (u32, u32), canvas_w: f64, canvas_h: f64) -> RectPt {
    let pw = f64::from(pixel_size.0.max(1));
    let ph = f64::from(pixel_size.1.max(1));
    let aspect = ph / pw;
    let mut w = (canvas_w * 0.45).clamp_or_lo(40.0, 200.0);
    let mut h = w * aspect;
    let max_w = (canvas_w * 0.65).max(40.0);
    let max_h = (canvas_h * 0.65).max(40.0);
    if h > max_h && h > 0.0 {
        let scale = max_h / h;
        w = (w * scale).max(16.0);
        h = (h * scale).max(16.0);
    }
    if w > max_w && w > 0.0 {
        let scale = max_w / w;
        w = (w * scale).max(16.0);
        h = (h * scale).max(16.0);
    }
    RectPt::new(24.0, 24.0, w, h)
}

/// Parse and validate explicit or default placement bounds for an inserted image.
pub(super) fn parse_image_insert_bounds(val: Option<&Value>, pixel_size: (u32, u32), canvas_w: f64, canvas_h: f64) -> Result<RectPt, EngineError> {
    let fallback = default_image_bounds(pixel_size, canvas_w, canvas_h);
    let rect = parse_rect_pt(val, fallback)?;
    validate_positive_rect(rect, "/bounds_pt")?;
    Ok(rect)
}

/// Validate finite positive width/height for an image placement rectangle.
pub(super) fn validate_positive_rect(rect: RectPt, pointer: &str) -> Result<(), EngineError> {
    if !rect.x.is_finite() || !rect.y.is_finite() || !rect.width.is_finite() || !rect.height.is_finite() || rect.width <= 0.0 || rect.height <= 0.0 {
        return Err(bad_input_ptr(pointer, "image `bounds_pt` must be finite with width > 0 and height > 0"));
    }
    Ok(())
}

/// Proportionally scale existing crop insets when an image's `bounds_pt` changes (`CB-1727`).
pub(super) fn scale_crop_for_bounds_change(crop: CropInsetsPt, old_bounds: RectPt, new_bounds: RectPt) -> CropInsetsPt {
    let sx = if old_bounds.width.is_finite() && old_bounds.width > 0.0 && new_bounds.width.is_finite() && new_bounds.width > 0.0 {
        new_bounds.width / old_bounds.width
    } else {
        1.0
    };
    let sy = if old_bounds.height.is_finite() && old_bounds.height > 0.0 && new_bounds.height.is_finite() && new_bounds.height > 0.0 {
        new_bounds.height / old_bounds.height
    } else {
        1.0
    };
    CropInsetsPt {
        left_pt: (crop.left_pt * sx).max(0.0),
        right_pt: (crop.right_pt * sx).max(0.0),
        top_pt: (crop.top_pt * sy).max(0.0),
        bottom_pt: (crop.bottom_pt * sy).max(0.0),
    }
}

/// Apply optional `crop` patch onto `base` and verify the visible region does not collapse.
pub(super) fn apply_crop_patch(val: Option<&Value>, bounds: RectPt, base: CropInsetsPt) -> Result<CropInsetsPt, EngineError> {
    let mut next = base;
    if let Some(v) = val {
        let patch: CropInsetsPatchParams =
            serde_json::from_value(v.clone()).map_err(|err| bad_input_ptr("/crop", format!("invalid `crop`: {err}")))?;
        if let Some(l) = patch.left_pt {
            next.left_pt = l;
        }
        if let Some(r) = patch.right_pt {
            next.right_pt = r;
        }
        if let Some(t) = patch.top_pt {
            next.top_pt = t;
        }
        if let Some(b) = patch.bottom_pt {
            next.bottom_pt = b;
        }
    }
    next.validate()?;
    if next.visible_rect(bounds).is_none() {
        return Err(bad_input_ptr("/crop", "image crop insets exceed `bounds_pt` dimensions"));
    }
    Ok(next)
}

/// Parse optional border specification (supporting explicit `null` to clear an existing border).
pub(super) fn apply_border_patch(
    border_arg: Option<&Option<Value>>,
    current: Option<ImageBorderSpec>,
) -> Result<Option<ImageBorderSpec>, EngineError> {
    let Some(opt_val) = border_arg else {
        return Ok(current);
    };
    let Some(raw_obj) = opt_val else {
        return Ok(None);
    };
    let patch: ImageBorderParams =
        serde_json::from_value(raw_obj.clone()).map_err(|err| bad_input_ptr("/border", format!("invalid `border`: {err}")))?;
    let mut next = current.unwrap_or(ImageBorderSpec { width_pt: 0.75, color: Rgba8::BLACK, dash: LineDashStyle::Solid });
    if let Some(w) = patch.width_pt {
        next.width_pt = w;
    }
    if let Some(ref c) = patch.color {
        next.color = parse_rgba8(c)?;
    }
    if let Some(ref d) = patch.dash {
        next.dash = parse_line_dash_style(d)?;
    }
    next.validate()?;
    Ok(Some(next))
}

/// Update `bounds` given optional `bounds_pt`, `width_pt`, `height_pt`, and `lock_aspect_ratio`.
pub(super) fn apply_image_bounds_update(
    bounds: &mut RectPt,
    bounds_pt_arg: Option<&Value>,
    width_pt_arg: Option<f64>,
    height_pt_arg: Option<f64>,
    lock_aspect_ratio: bool,
    intrinsic_px: Option<(u32, u32)>,
) -> Result<(), EngineError> {
    if bounds_pt_arg.is_some() && (width_pt_arg.is_some() || height_pt_arg.is_some()) {
        return Err(bad_input("cannot combine `bounds_pt` with `width_pt` or `height_pt`"));
    }
    if let Some(raw_rect) = bounds_pt_arg {
        let next = parse_rect_pt(Some(raw_rect), *bounds)?;
        validate_positive_rect(next, "/bounds_pt")?;
        *bounds = next;
        return Ok(());
    }
    let aspect_h_over_w = intrinsic_px
        .filter(|&(w, h)| w > 0 && h > 0)
        .map(|(w, h)| f64::from(h) / f64::from(w))
        .unwrap_or_else(|| if bounds.width > 0.0 { bounds.height / bounds.width } else { 1.0 });

    match (width_pt_arg, height_pt_arg) {
        (Some(w), Some(h)) => {
            if !w.is_finite() || w <= 0.0 || !h.is_finite() || h <= 0.0 {
                return Err(bad_input("`width_pt` and `height_pt` must be finite and > 0"));
            }
            bounds.width = w;
            bounds.height = h;
        }
        (Some(w), None) => {
            if !w.is_finite() || w <= 0.0 {
                return Err(bad_input_ptr("/width_pt", "`width_pt` must be finite and > 0"));
            }
            bounds.width = w;
            if lock_aspect_ratio {
                bounds.height = (w * aspect_h_over_w).max(1e-3);
            }
        }
        (None, Some(h)) => {
            if !h.is_finite() || h <= 0.0 {
                return Err(bad_input_ptr("/height_pt", "`height_pt` must be finite and > 0"));
            }
            bounds.height = h;
            if lock_aspect_ratio {
                bounds.width = (h / aspect_h_over_w.max(1e-9)).max(1e-3);
            }
        }
        (None, None) => {}
    }
    Ok(())
}

/// Validate and normalize `rotation_deg` if provided.
pub(super) fn parse_rotation_deg(val: Option<f64>, current: f64) -> Result<f64, EngineError> {
    let Some(deg) = val else {
        return Ok(current);
    };
    if !deg.is_finite() || !(-3600.0..=3600.0).contains(&deg) {
        return Err(bad_input_ptr("/rotation_deg", "`rotation_deg` must be a finite number in [-3600, 3600]"));
    }
    Ok(deg)
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{GraphAnnotation, LayoutItem, SheetId};
    use curvebook_format::{open_project_bytes_with_warnings, save_project_bytes};
    use curvebook_platform::base64::encode as encode_base64;
    use serde_json::json;

    use crate::Session;

    fn sideways_phone_jpeg_4x2() -> Vec<u8> {
        use image::{ExtendedColorType, Rgb, RgbImage, codecs::jpeg::JpegEncoder};

        let mut img = RgbImage::from_pixel(4, 2, Rgb([10, 20, 240]));
        img.put_pixel(0, 0, Rgb([250, 10, 10]));
        let mut base = Vec::new();
        JpegEncoder::new_with_quality(&mut base, 100).encode(img.as_raw(), 4, 2, ExtendedColorType::Rgb8).expect("encode jpeg");
        let mut exif = Vec::new();
        exif.extend_from_slice(b"Exif\0\0II");
        exif.extend_from_slice(&42u16.to_le_bytes());
        exif.extend_from_slice(&8u32.to_le_bytes());
        exif.extend_from_slice(&1u16.to_le_bytes());
        exif.extend_from_slice(&0x0112u16.to_le_bytes());
        exif.extend_from_slice(&3u16.to_le_bytes());
        exif.extend_from_slice(&1u32.to_le_bytes());
        exif.extend_from_slice(&6u16.to_le_bytes()); // Orientation = 6 (Rotate 90 CW)
        exif.extend_from_slice(&0u16.to_le_bytes());
        exif.extend_from_slice(&0u32.to_le_bytes());
        let mut out = vec![0xFF, 0xD8, 0xFF, 0xE1];
        out.extend_from_slice(&((exif.len() + 2) as u16).to_be_bytes());
        out.extend_from_slice(&exif);
        out.extend_from_slice(&base[2..]);
        out
    }

    #[test]
    fn issue_647_image_import_commands_store_upright_rotated_pixels_and_bounds() {
        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "kind": "xy", "rows": 2, "cols": 1 })).unwrap();
        session.execute("graph.create", json!({ "sheet_id": "g1", "data_sheet_id": "d1" })).unwrap();
        session.execute("layout.create", json!({ "sheet_id": "l1", "title": "Layout" })).unwrap();

        let b64 = encode_base64(&sideways_phone_jpeg_4x2());
        let g_out = session.execute("graph.insertImage", json!({ "sheet_id": "g1", "bytes_base64": b64 })).unwrap();
        let l_out = session.execute("layout.insertImage", json!({ "sheet_id": "l1", "bytes_base64": b64 })).unwrap();
        let p_out = session.execute("edit.pasteImage", json!({ "target_sheet_id": "g1", "bytes_base64": b64 })).unwrap();

        for (label, out) in [("graph.insertImage", g_out), ("layout.insertImage", l_out), ("edit.pasteImage", p_out)] {
            assert_eq!(out.payload["pixel_size"], json!([2, 4]), "{label} must report upright pixel_size");
        }

        let gs = session.document().graph_sheet(&SheetId::new("g1")).unwrap();
        let GraphAnnotation::EmbeddedImage { asset_id, bounds_pt, .. } = &gs.spec.annotations[0] else {
            panic!("expected EmbeddedImage annotation");
        };
        assert!(bounds_pt.height > bounds_pt.width, "default bounds for upright 2x4 photo must be portrait, got {bounds_pt:?}");

        let ls = session.document().layout_sheet(&SheetId::new("l1")).unwrap();
        let LayoutItem::EmbeddedImage { bounds_pt: lay_bounds, .. } = &ls.spec.items[0] else {
            panic!("expected EmbeddedImage layout item");
        };
        assert!(lay_bounds.height > lay_bounds.width, "default layout bounds must be portrait, got {lay_bounds:?}");

        // Stored asset renders upright once (no double rotation) and survives archive save/reopen.
        let asset = session.document().image_asset(asset_id).unwrap();
        assert_eq!(asset.pixel_size, (2, 4));
        let scene = crate::cmd::export::compile_scene_for_sheet(session.document(), &SheetId::new("g1")).unwrap();
        let raster = scene
            .primitives
            .iter()
            .find_map(|p| match p {
                curvebook_chart::ScenePrimitive::RasterImage(img) if img.asset_id == *asset_id => Some(img),
                _ => None,
            })
            .expect("compiled scene must contain embedded RasterImage");
        assert_eq!(raster.pixel_size, (2, 4));
        // Red marker at (x=1, y=0) -> pixel index 1 -> bytes [4..8].
        let rgba = raster.rgba.as_slice();
        assert!(rgba[4] > 180 && rgba[6] < 80, "decoded pixel (1,0) must be red, got {:?}", &rgba[4..8]);

        let archive = save_project_bytes(session.document()).unwrap();
        let (reopened, warnings) = open_project_bytes_with_warnings(&archive).unwrap();
        assert!(warnings.is_empty(), "{warnings:?}");
        let reopened_asset = reopened.image_asset(asset_id).unwrap();
        assert_eq!(reopened_asset.pixel_size, (2, 4));
    }
}
