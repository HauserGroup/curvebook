//! Bounded decoding and scene emission for embedded PNG, JPEG, and TIFF raster images.

use std::collections::BTreeMap;
use std::io::Cursor;

use curvebook_doc::{
    CropInsetsPt, ImageBorderSpec, ImageMimeKind, MAX_IMAGE_ASSET_BYTES, MAX_IMAGE_DECODED_BYTES, MAX_IMAGE_DECODER_SCRATCH_BYTES, MAX_IMAGE_DIM_PX,
    MAX_IMAGE_PIXELS, MAX_STORED_IMAGE_WORKING_BYTES, ProjectDocument, ProjectImageAsset, RectPt as DocRectPt, SharedVec,
    validate_encoded_image_headers,
};
use curvebook_text::parse_markup;
use image::{ImageDecoder, ImageFormat, ImageReader, Limits, metadata::Orientation};

use crate::scene::{
    ChartScene, ChartWarning, Path2D, PathCmd, PointPt, PositionedText, RectPt, ScenePrimitive, SceneRasterImage, StrokePaint, TextAnchor,
};

const fn image_format_for_mime(kind: ImageMimeKind) -> ImageFormat {
    match kind {
        ImageMimeKind::Png => ImageFormat::Png,
        ImageMimeKind::Jpeg => ImageFormat::Jpeg,
        ImageMimeKind::Tiff => ImageFormat::Tiff,
    }
}

fn bounded_reader(bytes: &[u8], kind: ImageMimeKind) -> ImageReader<Cursor<&[u8]>> {
    let mut limits = Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_DIM_PX);
    limits.max_image_height = Some(MAX_IMAGE_DIM_PX);
    limits.max_alloc = Some(MAX_IMAGE_DECODED_BYTES.saturating_add(MAX_IMAGE_DECODER_SCRATCH_BYTES));
    let mut reader = ImageReader::with_format(Cursor::new(bytes), image_format_for_mime(kind));
    reader.limits(limits);
    reader
}

/// Decode a stored [`ProjectImageAsset`] into straight-alpha RGBA8 pixels under strict dimension
/// and allocation bounds.
///
/// Image frames are sized from `asset.pixel_size`, so the returned pixels keep that shape: a camera
/// orientation tag that swaps width and height is applied only when `pixel_size` is the upright size.
/// A photo recorded at its unrotated size is drawn as stored, never squeezed into the wrong frame.
pub fn decode_asset_rgba8(asset: &ProjectImageAsset) -> Result<((u32, u32), Vec<u8>), String> {
    if asset.bytes.is_empty() {
        return Err(format!("embedded image asset `{}` has empty payload", asset.asset_id));
    }
    if asset.bytes.len() > MAX_IMAGE_ASSET_BYTES {
        return Err(format!("embedded image asset `{}` byte length {} exceeds limit {MAX_IMAGE_ASSET_BYTES}", asset.asset_id, asset.bytes.len()));
    }
    let Some(sniffed) = ImageMimeKind::sniff_header(&asset.bytes) else {
        return Err(format!("embedded image asset `{}` has unrecognized magic bytes", asset.asset_id));
    };
    if sniffed != asset.media_type {
        return Err(format!("embedded image asset `{}` declares {:?} but magic bytes indicate {:?}", asset.asset_id, asset.media_type, sniffed));
    }
    validate_encoded_image_headers(&asset.bytes, asset.media_type, MAX_STORED_IMAGE_WORKING_BYTES)
        .map_err(|err| format!("embedded image asset `{}` failed header pre-check: {err}", asset.asset_id))?;
    let mut decoder = bounded_reader(&asset.bytes, asset.media_type)
        .into_decoder()
        .map_err(|err| format!("failed to probe image asset `{}` dimensions: {err}", asset.asset_id))?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let (w, h) = decoder.dimensions();
    if w == 0 || h == 0 || w > MAX_IMAGE_DIM_PX || h > MAX_IMAGE_DIM_PX {
        return Err(format!("embedded image `{}` dimensions {w}x{h} exceed limit {MAX_IMAGE_DIM_PX}", asset.asset_id));
    }
    let pixels = u64::from(w).saturating_mul(u64::from(h));
    if pixels > MAX_IMAGE_PIXELS {
        return Err(format!("embedded image `{}` pixel count {pixels} exceeds limit {MAX_IMAGE_PIXELS}", asset.asset_id));
    }
    let decoder_bytes = decoder.total_bytes();
    if decoder_bytes > MAX_IMAGE_DECODED_BYTES {
        return Err(format!("embedded image `{}` decoded byte size {decoder_bytes} exceeds limit {MAX_IMAGE_DECODED_BYTES}", asset.asset_id));
    }
    let rgba_bytes = pixels.saturating_mul(4);
    if rgba_bytes > MAX_IMAGE_DECODED_BYTES {
        return Err(format!("embedded image `{}` RGBA8 byte size {rgba_bytes} exceeds limit {MAX_IMAGE_DECODED_BYTES}", asset.asset_id));
    }
    let mut decoded =
        image::DynamicImage::from_decoder(decoder).map_err(|err| format!("failed to decode embedded image `{}`: {err}", asset.asset_id))?;
    let swaps_sides =
        matches!(orientation, Orientation::Rotate90 | Orientation::Rotate270 | Orientation::Rotate90FlipH | Orientation::Rotate270FlipH);
    if !swaps_sides || asset.pixel_size == (h, w) {
        decoded.apply_orientation(orientation);
    }
    let rgba = decoded.into_rgba8();
    Ok(((rgba.width(), rgba.height()), rgba.into_raw()))
}

/// Draw specification for an embedded graph or layout image primitive.
#[derive(Debug, Clone, Copy)]
pub struct EmbeddedImageDrawSpec<'a> {
    pub asset_id: &'a str,
    pub bounds_pt: DocRectPt,
    pub rotation_deg: f64,
    pub crop: CropInsetsPt,
    pub border: Option<ImageBorderSpec>,
    pub clip: Option<RectPt>,
    pub badge_override: Option<&'a str>,
}

/// Outline of the visible part of an image turned about the centre of its full `bounds`, optionally
/// with both diagonals.
fn rotated_frame_path(bounds: RectPt, vis: RectPt, rotation_deg: f64, crossed: bool) -> Path2D {
    let cx = bounds.x + 0.5 * bounds.width;
    let cy = bounds.y + 0.5 * bounds.height;
    let (sin_t, cos_t) = rotation_deg.to_radians().sin_cos();
    let rot = |x: f64, y: f64| -> PointPt {
        let dx = x - cx;
        let dy = y - cy;
        PointPt::new(cx + dx * cos_t - dy * sin_t, cy + dx * sin_t + dy * cos_t)
    };
    let mut commands = vec![
        PathCmd::MoveTo(rot(vis.x, vis.y)),
        PathCmd::LineTo(rot(vis.right(), vis.y)),
        PathCmd::LineTo(rot(vis.right(), vis.bottom())),
        PathCmd::LineTo(rot(vis.x, vis.bottom())),
        PathCmd::Close,
    ];
    if crossed {
        commands.extend([
            PathCmd::MoveTo(rot(vis.x, vis.y)),
            PathCmd::LineTo(rot(vis.right(), vis.bottom())),
            PathCmd::MoveTo(rot(vis.right(), vis.y)),
            PathCmd::LineTo(rot(vis.x, vis.bottom())),
        ]);
    }
    Path2D { commands }
}

type CachedImageDecode = Result<((u32, u32), SharedVec<u8>), String>;

/// Per-scene decoded RGBA cache keyed by `asset_id` so repeated references decode once.
#[derive(Debug, Default)]
#[doc(hidden)]
pub struct DecodedImageCache {
    entries: BTreeMap<String, CachedImageDecode>,
    decode_calls: usize,
}

impl DecodedImageCache {
    #[cfg(test)]
    pub(crate) fn decode_calls(&self) -> usize {
        self.decode_calls
    }
}

/// Resolve, bounded-decode, and push a [`ScenePrimitive::RasterImage`] (plus optional rotated
/// border [`ScenePrimitive::Path`] and optional badge [`ScenePrimitive::Text`]) onto `scene`.
pub fn emit_embedded_image_primitive(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    spec: &EmbeddedImageDrawSpec<'_>,
    pixel_budget: Option<&mut u64>,
) {
    emit_embedded_image_primitive_cached(scene, doc, spec, pixel_budget, None);
}

/// Same as [`emit_embedded_image_primitive`], reusing a per-scene [`DecodedImageCache`] when provided
/// while still counting every materialized raster against `pixel_budget`.
#[doc(hidden)]
pub fn emit_embedded_image_primitive_cached(
    scene: &mut ChartScene,
    doc: &ProjectDocument,
    spec: &EmbeddedImageDrawSpec<'_>,
    pixel_budget: Option<&mut u64>,
    cache: Option<&mut DecodedImageCache>,
) {
    if !spec.bounds_pt.x.is_finite()
        || !spec.bounds_pt.y.is_finite()
        || !spec.bounds_pt.width.is_finite()
        || !spec.bounds_pt.height.is_finite()
        || spec.bounds_pt.width <= 0.0
        || spec.bounds_pt.height <= 0.0
        || !spec.rotation_deg.is_finite()
    {
        return;
    }
    let Some(vis_doc) = spec.crop.visible_rect(spec.bounds_pt) else {
        return;
    };
    let Some(asset) = doc.image_asset(spec.asset_id) else {
        scene.warnings.push(ChartWarning::new("missing_embedded_image", format!("embedded image asset `{}` not found", spec.asset_id)));
        return;
    };
    let declared_px = u64::from(asset.pixel_size.0).saturating_mul(u64::from(asset.pixel_size.1));
    if let Some(used) = pixel_budget.as_deref()
        && used.saturating_add(declared_px) > MAX_IMAGE_PIXELS
    {
        scene.warnings.push(ChartWarning::new(
            "embedded_image_budget_exceeded",
            format!("embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}", spec.asset_id),
        ));
        return;
    }

    let decoded_res: CachedImageDecode = match cache {
        Some(c) => {
            if let Some(existing) = c.entries.get(&asset.asset_id) {
                match existing {
                    Ok(((w, h), bytes)) => {
                        let actual_px = u64::from(*w).saturating_mul(u64::from(*h));
                        if let Some(used) = pixel_budget.as_deref()
                            && used.saturating_add(actual_px) > MAX_IMAGE_PIXELS
                        {
                            scene.warnings.push(ChartWarning::new(
                                "embedded_image_budget_exceeded",
                                format!("embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}", spec.asset_id),
                            ));
                            return;
                        }
                        Ok(((*w, *h), bytes.clone()))
                    }
                    Err(msg) => Err(msg.clone()),
                }
            } else {
                c.decode_calls += 1;
                let res: CachedImageDecode = decode_asset_rgba8(asset).map(|(dims, raw)| (dims, SharedVec::from_vec(raw)));
                let out = res.clone();
                c.entries.insert(asset.asset_id.clone(), res);
                out
            }
        }
        None => decode_asset_rgba8(asset).map(|(dims, raw)| (dims, SharedVec::from_vec(raw))),
    };

    let ((w, h), rgba) = match decoded_res {
        Ok(decoded) => decoded,
        Err(msg) => {
            scene.warnings.push(ChartWarning::new("invalid_embedded_image", msg));
            // A crossed box keeps the gap visible in the figure instead of silently closing it up.
            scene.primitives.push(ScenePrimitive::Path {
                path: rotated_frame_path(RectPt::from(spec.bounds_pt), RectPt::from(vis_doc), spec.rotation_deg, true),
                fill: None,
                stroke: Some(StrokePaint { color: curvebook_palette::Rgba8::rgb(128, 128, 128), width_pt: 0.75, ..StrokePaint::default() }),
                clip: spec.clip,
            });
            return;
        }
    };
    let actual_px = u64::from(w).saturating_mul(u64::from(h));
    if let Some(used) = pixel_budget {
        let next = used.saturating_add(actual_px);
        if next > MAX_IMAGE_PIXELS {
            scene.warnings.push(ChartWarning::new(
                "embedded_image_budget_exceeded",
                format!("embedded image `{}` exceeds cumulative pixel budget {MAX_IMAGE_PIXELS}", spec.asset_id),
            ));
            return;
        }
        *used = next;
    }

    let bounds = RectPt::from(spec.bounds_pt);
    scene.primitives.push(ScenePrimitive::RasterImage(SceneRasterImage {
        asset_id: asset.asset_id.clone(),
        media_type: asset.media_type,
        pixel_size: (w, h),
        rgba,
        bounds_pt: bounds,
        crop: spec.crop,
        rotation_deg: spec.rotation_deg,
        clip: spec.clip,
        content_hash: Default::default(),
    }));

    if let Some(border) = spec.border
        && border.width_pt.is_finite()
        && border.width_pt > 0.0
        && border.color.a > 0
    {
        let path = rotated_frame_path(bounds, RectPt::from(vis_doc), spec.rotation_deg, false);
        scene.primitives.push(ScenePrimitive::Path {
            path,
            fill: None,
            stroke: Some(StrokePaint { color: border.color, width_pt: border.width_pt, dash: border.dash, ..StrokePaint::default() }),
            clip: spec.clip,
        });
    }

    if let Some(badge) = spec.badge_override
        && !badge.trim().is_empty()
    {
        scene.primitives.push(ScenePrimitive::Text(PositionedText {
            rich: parse_markup(&format!("<b>{badge}</b>")),
            anchor_pt: PointPt::new(bounds.x + 4.0, bounds.y + 12.0),
            anchor: TextAnchor::Start,
            font_size_pt: 11.5,
            rotation_deg: 0.0,
            color: curvebook_palette::Rgba8::BLACK,
        }));
    }
}

#[cfg(test)]
mod tests {
    use std::io::Cursor;

    use curvebook_doc::{
        CropInsetsPt, ImageMimeKind, MAX_IMAGE_PIXELS, ProjectDocument, ProjectImageAsset, RectPt as DocRectPt, content_addressed_asset_id,
    };
    use image::{ImageEncoder, RgbaImage, codecs::png::PngEncoder};

    use super::{DecodedImageCache, EmbeddedImageDrawSpec, decode_asset_rgba8, emit_embedded_image_primitive_cached};
    use crate::scene::{ChartScene, ScenePrimitive};

    #[test]
    fn an_image_that_cannot_be_decoded_leaves_a_crossed_box_and_a_warning() {
        let bytes = b"\x89PNG\r\n\x1a\nnot really".to_vec();
        let mut doc = ProjectDocument::new("Broken picture").unwrap();
        let asset_id = content_addressed_asset_id(&bytes);
        doc.image_assets.push(ProjectImageAsset { asset_id: asset_id.clone(), media_type: ImageMimeKind::Png, pixel_size: (8, 8), bytes });
        let mut scene = ChartScene::new("s", "t", 100.0, 100.0, None);
        let spec = EmbeddedImageDrawSpec {
            asset_id: &asset_id,
            bounds_pt: DocRectPt { x: 10.0, y: 20.0, width: 40.0, height: 30.0 },
            rotation_deg: 0.0,
            crop: CropInsetsPt::default(),
            border: None,
            clip: None,
            badge_override: None,
        };
        emit_embedded_image_primitive_cached(&mut scene, &doc, &spec, None, None);
        assert!(matches!(scene.warnings.as_slice(), [w] if w.code == "invalid_embedded_image"), "{:?}", scene.warnings);
        let [ScenePrimitive::Path { path, stroke: Some(_), .. }] = scene.primitives.as_slice() else {
            panic!("expected one stroked path, got {:?}", scene.primitives);
        };
        assert_eq!(path.commands.iter().filter(|c| matches!(c, crate::scene::PathCmd::MoveTo(_))).count(), 3, "outline plus two diagonals");
    }

    fn make_png_bytes(w: u32, h: u32) -> Vec<u8> {
        let img = RgbaImage::from_pixel(w, h, image::Rgba([10, 120, 200, 255]));
        let mut buf = Vec::new();
        PngEncoder::new(Cursor::new(&mut buf)).write_image(img.as_raw(), w, h, image::ExtendedColorType::Rgba8).expect("encode png");
        buf
    }

    fn png_crc32(bytes: &[u8]) -> u32 {
        let mut crc: u32 = 0xffff_ffff;
        for &byte in bytes {
            crc ^= u32::from(byte);
            for _ in 0..8 {
                let mask = (crc & 1).wrapping_neg();
                crc = (crc >> 1) ^ (0xedb8_8320 & mask);
            }
        }
        !crc
    }

    fn push_png_chunk(out: &mut Vec<u8>, chunk_type: [u8; 4], data: &[u8]) {
        out.extend_from_slice(&(data.len() as u32).to_be_bytes());
        let start = out.len();
        out.extend_from_slice(&chunk_type);
        out.extend_from_slice(data);
        let crc = png_crc32(out.get(start..).expect("chunk slice"));
        out.extend_from_slice(&crc.to_be_bytes());
    }

    fn make_header_only_png(w: u32, h: u32, color_type: u8) -> Vec<u8> {
        let mut out = vec![0x89, b'P', b'N', b'G', b'\r', b'\n', 0x1a, b'\n'];
        let mut ihdr = Vec::with_capacity(13);
        ihdr.extend_from_slice(&w.to_be_bytes());
        ihdr.extend_from_slice(&h.to_be_bytes());
        ihdr.push(8); // bit depth
        ihdr.push(color_type);
        ihdr.push(0); // compression
        ihdr.push(0); // filter
        ihdr.push(0); // interlace
        push_png_chunk(&mut out, *b"IHDR", &ihdr);
        push_png_chunk(&mut out, *b"IEND", &[]);
        out
    }

    #[test]
    fn decode_asset_rgba8_rejects_oversized_8192x8192_png_before_allocation_and_accepts_normal_png() {
        for color_type in [6u8, 0u8] {
            let bytes = make_header_only_png(8192, 8192, color_type);
            let asset =
                ProjectImageAsset { asset_id: content_addressed_asset_id(&bytes), media_type: ImageMimeKind::Png, pixel_size: (8192, 8192), bytes };
            let err = decode_asset_rgba8(&asset).expect_err("8192x8192 PNG must be rejected before pixel buffer allocation");
            assert!(
                err.contains("exceeds limit") || err.contains("Memory limit exceeded") || err.contains("failed to probe"),
                "unexpected error for 8192x8192 PNG (color_type={color_type}): {err}"
            );
        }

        let normal_bytes = make_png_bytes(64, 48);
        let normal_asset = ProjectImageAsset {
            asset_id: content_addressed_asset_id(&normal_bytes),
            media_type: ImageMimeKind::Png,
            pixel_size: (64, 48),
            bytes: normal_bytes,
        };
        let ((w, h), rgba) = decode_asset_rgba8(&normal_asset).expect("ordinary 64x48 PNG must decode");
        assert_eq!((w, h), (64, 48));
        assert_eq!(rgba.len(), 64 * 48 * 4);
    }

    #[test]
    fn decoded_image_cache_decodes_repeated_asset_id_once_while_enforcing_pixel_budget() {
        let bytes = make_png_bytes(32, 32);
        let asset_id = content_addressed_asset_id(&bytes);
        let asset = ProjectImageAsset { asset_id: asset_id.clone(), media_type: ImageMimeKind::Png, pixel_size: (32, 32), bytes };
        let mut doc = ProjectDocument::default();
        let inserted_id = doc.upsert_image_asset(asset).expect("add asset");

        let mut scene = ChartScene::new("cache-test", "Cache Test", 400.0, 300.0, None);
        let mut budget: u64 = 0;
        let mut cache = DecodedImageCache::default();
        let spec = EmbeddedImageDrawSpec {
            asset_id: &inserted_id,
            bounds_pt: DocRectPt::new(10.0, 10.0, 50.0, 50.0),
            rotation_deg: 0.0,
            crop: CropInsetsPt::default(),
            border: None,
            clip: None,
            badge_override: None,
        };
        for _ in 0..4 {
            emit_embedded_image_primitive_cached(&mut scene, &doc, &spec, Some(&mut budget), Some(&mut cache));
        }
        assert_eq!(cache.decode_calls(), 1, "repeated asset_id should decode exactly once per scene");
        let rasters: Vec<_> =
            scene.primitives.iter().filter_map(|p| if let ScenePrimitive::RasterImage(img) = p { Some(img) } else { None }).collect();
        assert_eq!(rasters.len(), 4);
        assert!(rasters.windows(2).all(|w| w[0].rgba.ptr_eq(&w[1].rgba)), "cached rasters must share RGBA buffer in O(1)");
        assert_eq!(budget, 4 * 32 * 32);
        assert!(budget <= MAX_IMAGE_PIXELS);
    }

    #[test]
    fn decode_asset_rgba8_rejects_tiff_jpeg_strip_and_oversized_progressive_jpeg_pre_decode() {
        let mut tiff_comp7 = vec![b'I', b'I', 42, 0, 8, 0, 0, 0, 1, 0];
        tiff_comp7.extend_from_slice(&259u16.to_le_bytes());
        tiff_comp7.extend_from_slice(&3u16.to_le_bytes());
        tiff_comp7.extend_from_slice(&1u32.to_le_bytes());
        tiff_comp7.extend_from_slice(&7u16.to_le_bytes());
        tiff_comp7.extend_from_slice(&[0, 0, 0, 0, 0, 0]);
        let tiff_asset = ProjectImageAsset {
            asset_id: content_addressed_asset_id(&tiff_comp7),
            media_type: ImageMimeKind::Tiff,
            pixel_size: (32, 32),
            bytes: tiff_comp7,
        };
        let err = decode_asset_rgba8(&tiff_asset).expect_err("TIFF compression=7 must fail pre-check");
        assert!(err.contains("compression code 7"), "unexpected error: {err}");

        let mut prog_jpeg = vec![0xFF, 0xD8, 0xFF, 0xC2];
        // Four full-resolution components at the largest drawable size need 256 MiB to decode.
        prog_jpeg.extend_from_slice(&20u16.to_be_bytes());
        prog_jpeg.push(8);
        prog_jpeg.extend_from_slice(&4096u16.to_be_bytes());
        prog_jpeg.extend_from_slice(&4096u16.to_be_bytes());
        prog_jpeg.push(4);
        prog_jpeg.extend_from_slice(&[1, 0x11, 0, 2, 0x11, 0, 3, 0x11, 0, 4, 0x11, 0]);
        prog_jpeg.extend_from_slice(&[0xFF, 0xDA, 0x00, 0x02, 0xFF, 0xD9]);
        let jpeg_asset = ProjectImageAsset {
            asset_id: content_addressed_asset_id(&prog_jpeg),
            media_type: ImageMimeKind::Jpeg,
            pixel_size: (4096, 4096),
            bytes: prog_jpeg,
        };
        let err = decode_asset_rgba8(&jpeg_asset).expect_err("oversized progressive JPEG must fail pre-check");
        assert!(err.contains("exceeds limit"), "unexpected error: {err}");
    }

    /// A stored 4x2 JPEG tagged with EXIF Orientation = 6 (shown upright as 2x4).
    fn quarter_turned_jpeg_bytes() -> Vec<u8> {
        use image::codecs::jpeg::JpegEncoder;

        // Encode a 4x2 JPEG (width=4, height=2) then inject an APP1 EXIF segment with Orientation = 6 (90° CW).
        let mut raw_img = RgbaImage::new(4, 2);
        for y in 0..2 {
            for x in 0..4 {
                raw_img.put_pixel(x, y, image::Rgba([255, 0, 0, 255]));
            }
        }
        let mut base_jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut base_jpeg, 100)
            .encode(&image::DynamicImage::ImageRgba8(raw_img).into_rgb8(), 4, 2, image::ExtendedColorType::Rgb8)
            .expect("encode jpeg");
        assert_eq!(&base_jpeg[..2], &[0xFF, 0xD8]);

        // Minimal little-endian TIFF/EXIF APP1 payload with 1 IFD entry: tag 0x0112 (Orientation) = 6 (Rotate 90 CW).
        let mut exif_payload = Vec::new();
        exif_payload.extend_from_slice(b"Exif\0\0");
        exif_payload.extend_from_slice(b"II");
        exif_payload.extend_from_slice(&42u16.to_le_bytes());
        exif_payload.extend_from_slice(&8u32.to_le_bytes());
        exif_payload.extend_from_slice(&1u16.to_le_bytes());
        exif_payload.extend_from_slice(&0x0112u16.to_le_bytes());
        exif_payload.extend_from_slice(&3u16.to_le_bytes()); // SHORT
        exif_payload.extend_from_slice(&1u32.to_le_bytes()); // count = 1
        exif_payload.extend_from_slice(&6u16.to_le_bytes()); // Orientation = 6 (Rotate90)
        exif_payload.extend_from_slice(&0u16.to_le_bytes());
        exif_payload.extend_from_slice(&0u32.to_le_bytes()); // next IFD = 0

        let mut oriented_jpeg = vec![0xFF, 0xD8, 0xFF, 0xE1];
        let seg_len = (exif_payload.len() + 2) as u16;
        oriented_jpeg.extend_from_slice(&seg_len.to_be_bytes());
        oriented_jpeg.extend_from_slice(&exif_payload);
        oriented_jpeg.extend_from_slice(&base_jpeg[2..]);
        oriented_jpeg
    }

    #[test]
    fn cb_1718_decode_asset_rgba8_applies_jpeg_exif_orientation() {
        let bytes = quarter_turned_jpeg_bytes();
        let asset = ProjectImageAsset { asset_id: content_addressed_asset_id(&bytes), media_type: ImageMimeKind::Jpeg, pixel_size: (2, 4), bytes };
        let ((w, h), rgba) = decode_asset_rgba8(&asset).expect("decode oriented JPEG");
        assert_eq!((w, h), (2, 4), "EXIF Orientation=6 must rotate 4x2 image to 2x4");
        assert_eq!(rgba.len(), 2 * 4 * 4);
    }

    #[test]
    fn photo_placed_at_its_unrotated_size_is_drawn_without_stretching() {
        let bytes = quarter_turned_jpeg_bytes();
        let asset_id = content_addressed_asset_id(&bytes);
        let mut doc = ProjectDocument::new("Phone photo").unwrap();
        doc.image_assets.push(ProjectImageAsset { asset_id: asset_id.clone(), media_type: ImageMimeKind::Jpeg, pixel_size: (4, 2), bytes });
        let mut scene = ChartScene::new("s", "t", 100.0, 100.0, None);
        let spec = EmbeddedImageDrawSpec {
            asset_id: &asset_id,
            bounds_pt: DocRectPt { x: 0.0, y: 0.0, width: 80.0, height: 40.0 },
            rotation_deg: 0.0,
            crop: CropInsetsPt::default(),
            border: None,
            clip: None,
            badge_override: None,
        };
        emit_embedded_image_primitive_cached(&mut scene, &doc, &spec, None, None);
        let [ScenePrimitive::RasterImage(img)] = scene.primitives.as_slice() else {
            panic!("expected one raster, got {:?}", scene.primitives);
        };
        let (w, h) = img.pixel_size;
        assert_eq!((w, h), (4, 2), "pixels must keep the shape of the {}x{} pt frame", img.bounds_pt.width, img.bounds_pt.height);
    }
}
