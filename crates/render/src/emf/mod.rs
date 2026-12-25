//! Pure-Rust Enhanced Metafile (EMF, `[MS-EMF]`) vector serializer for clipboard and Windows
//! Office / PowerPoint / CorelDRAW / Illustrator paste interoperability.

mod handles;
mod image;
mod path;
#[cfg(test)]
mod tests;
mod text;

use std::collections::{HashMap, VecDeque};

use curvebook_math::SafeClamp;

use curvebook_chart::{ChartScene, FillPaint, Path2D, PointPt, RectPt, ScenePrimitive};
use curvebook_palette::Rgba8;
use curvebook_text::{ExportFallbackEvent, ExportTypography};

use crate::rasterizer::{RasterImage, RenderError};

use self::handles::{FontKey, HandlePool, PenKey};

/// Hard ceiling on scene primitives encoded into a single EMF output.
pub const MAX_EMF_PRIMITIVES: usize = 500_000;

/// Hard ceiling on emitted EMF byte length (320 MiB, accommodating a full `MAX_RASTER_PIXELS` DIB).
pub const MAX_EMF_OUTPUT_BYTES: usize = 320 * 1024 * 1024;

/// Hard ceiling on nested `PushClip` depth in EMF output (shared with raster `MAX_RASTER_CLIP_DEPTH`; `CB-1787`).
pub const MAX_EMF_CLIP_DEPTH: usize = crate::rasterizer::MAX_RASTER_CLIP_DEPTH;

/// Maximum number of most-recent filled shape layers retained for translucent color flattening (`CB-1786`).
const MAX_EMF_FILLED_LAYERS: usize = 512;

/// Maximum buffered cubic control points before flushing an `EMR_POLYBEZIERTO` chunk
/// (3,072 points = 1,024 cubic segments = ~24 KiB record), keeping pre-budget memory bounded.
const MAX_EMF_BEZIER_CHUNK_POINTS: usize = 3 * 1024;

/// Scale factor from PostScript points (`1/72` in) into integer EMF logical twips (`1/20` pt).
const LOGICAL_SCALE: f64 = 20.0;

/// Reference display resolution in dots per inch used for EMF device metrics.
const REF_DPI: f64 = 96.0;

/// Exact device pixels along each axis of the 100-inch reference device (`100 * 96`).
const REF_DEVICE_PX: i32 = 9_600;

/// Exact millimeters along each axis of the 100-inch reference device (`100 * 25.4`).
const REF_DEVICE_MM: i32 = 2_540;

// ECMA-234 / Enhanced Metafile record identifiers (`iType`).
const EMR_HEADER: u32 = 1;
const EMR_POLYBEZIERTO: u32 = 5;
const EMR_SETWINDOWEXTEX: u32 = 9;
const EMR_SETWINDOWORGEX: u32 = 10;
const EMR_SETVIEWPORTEXTEX: u32 = 11;
const EMR_SETVIEWPORTORGEX: u32 = 12;
const EMR_EOF: u32 = 14;
const EMR_SETMAPMODE: u32 = 17;
const EMR_SETBKMODE: u32 = 18;
const EMR_SETPOLYFILLMODE: u32 = 19;
const EMR_SETSTRETCHBLTMODE: u32 = 21;
const EMR_SETTEXTALIGN: u32 = 22;
const EMR_SETTEXTCOLOR: u32 = 24;
const EMR_MOVETOEX: u32 = 27;
const EMR_INTERSECTCLIPRECT: u32 = 30;
const EMR_SAVEDC: u32 = 33;
const EMR_RESTOREDC: u32 = 34;
const EMR_SELECTOBJECT: u32 = 37;
const EMR_CREATEPEN: u32 = 38;
const EMR_CREATEBRUSHINDIRECT: u32 = 39;
const EMR_DELETEOBJECT: u32 = 40;
const EMR_LINETO: u32 = 54;
const EMR_SETMITERLIMIT: u32 = 58;
const EMR_BEGINPATH: u32 = 59;
const EMR_ENDPATH: u32 = 60;
const EMR_CLOSEFIGURE: u32 = 61;
const EMR_FILLPATH: u32 = 62;
const EMR_STROKEANDFILLPATH: u32 = 63;
const EMR_STROKEPATH: u32 = 64;
const EMR_STRETCHDIBITS: u32 = 81;
const EMR_EXTCREATEFONTINDIRECTW: u32 = 82;
const EMR_EXTTEXTOUTW: u32 = 84;
const EMR_EXTCREATEPEN: u32 = 95;
const EMR_ALPHABLEND: u32 = 114;

/// Maximum cached GDI handles per object category (deleted once before `EMR_EOF`).
const MAX_CACHED_BRUSHES: usize = 256;
const MAX_CACHED_PENS: usize = 256;
const MAX_CACHED_FONTS: usize = 128;

// Header / mapping / drawing mode constants.
const ENHMETA_SIGNATURE: u32 = 0x464D_4520;
const ENHMETA_VERSION: u32 = 0x0001_0000;
const EMR_HEADER_BASE_BYTES: usize = 88;
const MM_ANISOTROPIC: u32 = 8;
const BKMODE_TRANSPARENT: u32 = 1;
const POLYFILL_ALTERNATE: u32 = 1;
const POLYFILL_WINDING: u32 = 2;
const STRETCH_HALFTONE: u32 = 4;
const EMF_MITER_LIMIT: f32 = 4.0;
const TA_LEFT_BASELINE: u32 = 24; // TA_LEFT (0) | TA_BASELINE (24)
const GM_COMPATIBLE: u32 = 1;

// Stock object indices (MS-EMF / GDI `ENHMETA_STOCK_OBJECT` flag `0x8000_0000`).
const STOCK_NULL_BRUSH: u32 = 0x8000_0005;
const STOCK_BLACK_PEN: u32 = 0x8000_0007;
const STOCK_NULL_PEN: u32 = 0x8000_0008;
const STOCK_ANSI_VAR_FONT: u32 = 0x8000_000C;

// Pen / brush / DIB constants.
const PS_SOLID: u32 = 0;
const PS_USERSTYLE: u32 = 7;
const PS_ENDCAP_ROUND: u32 = 0x0000_0000;
const PS_ENDCAP_SQUARE: u32 = 0x0000_0100;
const PS_ENDCAP_FLAT: u32 = 0x0000_0200;
const PS_JOIN_ROUND: u32 = 0x0000_0000;
const PS_JOIN_BEVEL: u32 = 0x0000_1000;
const PS_JOIN_MITER: u32 = 0x0000_2000;
const PS_GEOMETRIC: u32 = 0x0001_0000;
const BS_SOLID: u32 = 0;
const DIB_RGB_COLORS: u32 = 0;
const SRCCOPY: u32 = 0x00CC_0020;
const BI_RGB: u32 = 0;
/// `BLENDFUNCTION { BlendOp: AC_SRC_OVER (0), BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: AC_SRC_ALPHA (1) }`.
const BLENDFUNCTION_SRC_ALPHA: u32 = 0x01FF_0000;

/// Encode a compiled [`ChartScene`] into an ECMA-234 Enhanced Metafile (`.emf`) byte stream.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when scene dimensions are non-positive or non-finite, or
/// if encoded size exceeds the 32-bit EMF `nBytes` limit.
pub fn encode_emf(scene: &ChartScene) -> Result<Vec<u8>, RenderError> {
    encode_emf_with_raster_and_typography(scene, None, ExportTypography::global_default(), None)
}

/// Encode a compiled [`ChartScene`] into an ECMA-234 Enhanced Metafile (`.emf`) byte stream using
/// an explicit [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when scene dimensions are non-positive or non-finite, or
/// if encoded size exceeds the 32-bit EMF `nBytes` limit.
pub fn encode_emf_with_typography(
    scene: &ChartScene,
    typography: &ExportTypography,
    fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<Vec<u8>, RenderError> {
    encode_emf_with_raster_and_typography(scene, None, typography, fallbacks)
}

/// Encode a [`RasterImage`] into an ECMA-234 `.emf` wrapper containing a bottom-up BGRA
/// `EMR_STRETCHDIBITS` bitmap record.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] on invalid target geometry or
/// [`RenderError::BufferSizeMismatch`] if `image.rgba` length does not match `width * height * 4`.
pub fn encode_raster_emf(image: &RasterImage) -> Result<Vec<u8>, RenderError> {
    let _ = image.validated_rgba("EMF")?;
    let dpi = f64::from(image.dpi);
    let width_pt = f64::from(image.width_px) * 72.0 / dpi;
    let height_pt = f64::from(image.height_px) * 72.0 / dpi;
    let scene = ChartScene::new(String::from("raster"), String::from("raster"), width_pt, height_pt, None);
    let dest_rect = RectPt::new(0.0, 0.0, width_pt, height_pt);
    encode_emf_with_raster(&scene, Some((image, dest_rect)))
}

/// Encode a [`ChartScene`] together with an optional raster layer emitted as a bottom-up BGRA
/// `EMR_STRETCHDIBITS` record.
///
/// # Errors
/// Returns [`RenderError`] if dimensions/coordinates are invalid, buffer sizes mismatch, or output
/// size or primitive count exceeds EMF bounds.
pub fn encode_emf_with_raster(scene: &ChartScene, raster: Option<(&RasterImage, RectPt)>) -> Result<Vec<u8>, RenderError> {
    encode_emf_with_raster_and_typography(scene, raster, ExportTypography::global_default(), None)
}

/// Encode a [`ChartScene`] together with an optional raster layer using an explicit
/// [`ExportTypography`] and optional fallback event recorder (`R32.1`).
///
/// # Errors
/// Returns [`RenderError`] if dimensions/coordinates are invalid, buffer sizes mismatch, or output
/// size or primitive count exceeds EMF bounds.
pub fn encode_emf_with_raster_and_typography(
    scene: &ChartScene,
    raster: Option<(&RasterImage, RectPt)>,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
) -> Result<Vec<u8>, RenderError> {
    if scene.primitives.len() > MAX_EMF_PRIMITIVES {
        return Err(RenderError::EncodingFailed {
            message: format!("EMF scene primitive count {} exceeds maximum {MAX_EMF_PRIMITIVES}", scene.primitives.len()),
        });
    }
    let metrics = SceneMetrics::from_scene(scene)?;
    let mut writer = EmfWriter::new(metrics, scene.background.unwrap_or(Rgba8::WHITE))?;

    writer.emit_setup_records()?;
    if let Some(bg) = scene.background
        && bg.a > 0
        && !scene.has_matching_full_bg_rect(bg)
    {
        let bg_rect = Path2D::rect(RectPt::new(0.0, 0.0, scene.width_pt, scene.height_pt));
        writer.emit_path(&bg_rect, Some(FillPaint::solid(bg)), None, None)?;
    }
    if let Some((image, dest_rect)) = raster {
        writer.emit_stretch_dibits(image, dest_rect)?;
    }

    for primitive in &scene.primitives {
        writer.emit_primitive(primitive, typography, fallbacks.as_deref_mut())?;
    }
    writer.restore_unclosed_clips()?;
    writer.cleanup_cached_handles()?;
    writer.emit_eof()?;
    writer.finalize()
}

#[derive(Debug, Clone, Copy)]
struct SceneMetrics {
    win_w: i32,
    win_h: i32,
    vp_w: i32,
    vp_h: i32,
    frame_w_hmm: i32,
    frame_h_hmm: i32,
}

impl SceneMetrics {
    fn from_scene(scene: &ChartScene) -> Result<Self, RenderError> {
        if !scene.width_pt.is_finite() || !scene.height_pt.is_finite() || scene.width_pt <= 0.0 || scene.height_pt <= 0.0 {
            return Err(RenderError::InvalidTarget {
                message: format!("EMF scene dimensions must be positive and finite (got {}x{})", scene.width_pt, scene.height_pt),
            });
        }
        let max_pt = (i32::MAX as f64) / (LOGICAL_SCALE * 2.0);
        if scene.width_pt > max_pt || scene.height_pt > max_pt {
            return Err(RenderError::InvalidTarget {
                message: format!("EMF scene dimensions {}x{} pt exceed coordinate range", scene.width_pt, scene.height_pt),
            });
        }
        let win_w = scale_logical(scene.width_pt).max(1);
        let win_h = scale_logical(scene.height_pt).max(1);
        let vp_w = pt_to_dev_px(scene.width_pt).max(1);
        let vp_h = pt_to_dev_px(scene.height_pt).max(1);
        let frame_w_hmm = pt_to_himetric(scene.width_pt).max(1);
        let frame_h_hmm = pt_to_himetric(scene.height_pt).max(1);
        Ok(Self { win_w, win_h, vp_w, vp_h, frame_w_hmm, frame_h_hmm })
    }
}

#[derive(Debug, Clone, Copy)]
struct BoundsRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
    empty: bool,
}

impl BoundsRect {
    const fn empty() -> Self {
        Self { left: 0, top: 0, right: 0, bottom: 0, empty: true }
    }

    fn include_pt(&mut self, x_dev: i32, y_dev: i32) {
        if self.empty {
            self.left = x_dev;
            self.top = y_dev;
            self.right = x_dev;
            self.bottom = y_dev;
            self.empty = false;
        } else {
            self.left = self.left.min(x_dev);
            self.top = self.top.min(y_dev);
            self.right = self.right.max(x_dev);
            self.bottom = self.bottom.max(y_dev);
        }
    }

    fn include_rect(&mut self, other: Self) {
        if !other.empty {
            self.include_pt(other.left, other.top);
            self.include_pt(other.right, other.bottom);
        }
    }

    const fn as_ltrb(self, fallback_w: i32, fallback_h: i32) -> [i32; 4] {
        if self.empty { [0, 0, fallback_w, fallback_h] } else { [self.left, self.top, self.right, self.bottom] }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct ActiveDcState {
    brush: u32,
    pen: u32,
    font: u32,
    text_color: Option<u32>,
    polyfill_mode: u32,
}

impl Default for ActiveDcState {
    fn default() -> Self {
        Self { brush: 0, pen: 0, font: 0, text_color: None, polyfill_mode: POLYFILL_WINDING }
    }
}

struct EmfWriter {
    buf: Vec<u8>,
    n_records: u32,
    metrics: SceneMetrics,
    bg_color: Rgba8,
    filled_layers: VecDeque<(RectPt, Rgba8)>,
    handles: HandlePool,
    brush_cache: HashMap<u32, u32>,
    pen_cache: HashMap<PenKey, u32>,
    font_cache: HashMap<FontKey, u32>,
    active_dc: ActiveDcState,
    saved_dc_states: Vec<ActiveDcState>,
    bounds: BoundsRect,
    clip_depth: usize,
    max_output_bytes: usize,
}

impl EmfWriter {
    fn new(metrics: SceneMetrics, bg_color: Rgba8) -> Result<Self, RenderError> {
        let mut buf = Vec::with_capacity(4096);
        buf.resize(EMR_HEADER_BASE_BYTES, 0);
        // Header counts as record #1; finalized once all records and bounds are known.
        let effective_bg = if bg_color.a == 255 {
            bg_color
        } else if bg_color.a == 0 {
            Rgba8::WHITE
        } else {
            blend_over_bg(bg_color, Rgba8::WHITE)
        };
        let mut writer = Self {
            buf,
            n_records: 1,
            metrics,
            bg_color: effective_bg,
            filled_layers: VecDeque::new(),
            handles: HandlePool::new(),
            brush_cache: HashMap::new(),
            pen_cache: HashMap::new(),
            font_cache: HashMap::new(),
            active_dc: ActiveDcState::default(),
            saved_dc_states: Vec::new(),
            bounds: BoundsRect::empty(),
            clip_depth: 0,
            max_output_bytes: MAX_EMF_OUTPUT_BYTES,
        };
        writer.patch_header(EMR_HEADER_BASE_BYTES as u32, 1, 1)?;
        Ok(writer)
    }

    fn emit_setup_records(&mut self) -> Result<(), RenderError> {
        self.emit_u32_record(EMR_SETMAPMODE, &[MM_ANISOTROPIC])?;
        self.emit_i32_pair_record(EMR_SETWINDOWORGEX, 0, 0)?;
        self.emit_i32_pair_record(EMR_SETWINDOWEXTEX, self.metrics.win_w, self.metrics.win_h)?;
        self.emit_i32_pair_record(EMR_SETVIEWPORTORGEX, 0, 0)?;
        self.emit_i32_pair_record(EMR_SETVIEWPORTEXTEX, self.metrics.vp_w, self.metrics.vp_h)?;
        self.emit_u32_record(EMR_SETBKMODE, &[BKMODE_TRANSPARENT])?;
        self.emit_u32_record(EMR_SETPOLYFILLMODE, &[POLYFILL_WINDING])?;
        // Use halftone image scaling instead of GDI's default `BLACKONWHITE` (`CB-1785`).
        self.emit_u32_record(EMR_SETSTRETCHBLTMODE, &[STRETCH_HALFTONE])?;
        // Align miter limit with SVG and raster (`4.0`, instead of GDI's default `10.0`; `CB-1783`).
        self.emit_record(EMR_SETMITERLIMIT, &EMF_MITER_LIMIT.to_le_bytes())?;
        self.emit_u32_record(EMR_SETTEXTALIGN, &[TA_LEFT_BASELINE])?;
        Ok(())
    }

    fn emit_primitive(
        &mut self,
        primitive: &ScenePrimitive,
        typography: &ExportTypography,
        fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    ) -> Result<(), RenderError> {
        match primitive {
            ScenePrimitive::Path { path, fill, stroke, clip } => self.emit_path(path, *fill, *stroke, *clip),
            ScenePrimitive::Text(text) => self.emit_text(text, typography, fallbacks),
            ScenePrimitive::RasterImage(raster) => self.emit_raster_image(raster),
            ScenePrimitive::PushClip { rect } => self.push_clip(*rect),
            ScenePrimitive::PopClip => self.pop_clip(),
            ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => Ok(()),
        }
    }

    pub(super) fn record_filled_layer(&mut self, rect: RectPt, color: Rgba8) {
        if self.filled_layers.len() >= MAX_EMF_FILLED_LAYERS {
            let _ = self.filled_layers.pop_front();
        }
        self.filled_layers.push_back((rect, color));
    }

    pub(super) fn effective_under_color(&self, target_box: Option<RectPt>) -> Rgba8 {
        let mut under = self.bg_color;
        let Some(b) = target_box else {
            return under;
        };
        let cx = b.x + 0.5 * b.width;
        let cy = b.y + 0.5 * b.height;
        for &(layer_rect, layer_color) in &self.filled_layers {
            let contains_center = cx >= layer_rect.x && cx <= layer_rect.right() && cy >= layer_rect.y && cy <= layer_rect.bottom();
            let contained_within = b.x >= layer_rect.x && b.y >= layer_rect.y && b.right() <= layer_rect.right() && b.bottom() <= layer_rect.bottom();
            if contains_center || contained_within {
                under = layer_color;
            }
        }
        under
    }

    pub(super) fn set_polyfill_mode(&mut self, mode: u32) -> Result<(), RenderError> {
        if self.active_dc.polyfill_mode != mode {
            self.emit_u32_record(EMR_SETPOLYFILLMODE, &[mode])?;
            self.active_dc.polyfill_mode = mode;
        }
        Ok(())
    }

    fn push_clip(&mut self, rect: RectPt) -> Result<(), RenderError> {
        if self.clip_depth >= MAX_EMF_CLIP_DEPTH {
            return Err(RenderError::InvalidTarget { message: format!("EMF clip nesting depth exceeds maximum {MAX_EMF_CLIP_DEPTH}") });
        }
        let logical_rect = if rect_is_finite(rect) { rect_to_logical(rect) } else { [0, 0, 0, 0] };
        self.emit_empty_record(EMR_SAVEDC)?;
        self.saved_dc_states.push(self.active_dc);
        self.emit_rect_record(EMR_INTERSECTCLIPRECT, logical_rect)?;
        self.clip_depth += 1;
        Ok(())
    }

    fn pop_clip(&mut self) -> Result<(), RenderError> {
        if self.clip_depth > 0 {
            self.emit_i32_record(EMR_RESTOREDC, -1)?;
            self.clip_depth -= 1;
            self.active_dc = self.saved_dc_states.pop().unwrap_or_default();
        }
        Ok(())
    }

    fn restore_unclosed_clips(&mut self) -> Result<(), RenderError> {
        while self.clip_depth > 0 {
            self.pop_clip()?;
        }
        Ok(())
    }

    fn emit_eof(&mut self) -> Result<(), RenderError> {
        // EMR_EOF (20 bytes): iType=14, nSize=20, nPalEntries=0, offPalEntries=16, nSizeLast=20.
        let mut payload = Vec::with_capacity(12);
        payload.extend_from_slice(&0u32.to_le_bytes());
        payload.extend_from_slice(&16u32.to_le_bytes());
        payload.extend_from_slice(&20u32.to_le_bytes());
        self.emit_record(EMR_EOF, &payload)
    }

    fn finalize(mut self) -> Result<Vec<u8>, RenderError> {
        let n_bytes =
            u32::try_from(self.buf.len()).map_err(|_| RenderError::EncodingFailed { message: String::from("EMF stream exceeds 4 GiB limit") })?;
        self.patch_header(n_bytes, self.n_records, self.handles.n_handles())?;
        Ok(self.buf)
    }

    fn patch_header(&mut self, n_bytes: u32, n_records: u32, n_handles: u16) -> Result<(), RenderError> {
        let rcl_bounds = self.bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h);
        let rcl_frame = [0, 0, self.metrics.frame_w_hmm, self.metrics.frame_h_hmm];
        let mut hdr = Vec::with_capacity(EMR_HEADER_BASE_BYTES);
        hdr.extend_from_slice(&EMR_HEADER.to_le_bytes());
        hdr.extend_from_slice(&(EMR_HEADER_BASE_BYTES as u32).to_le_bytes());
        push_rect_bytes(&mut hdr, rcl_bounds);
        push_rect_bytes(&mut hdr, rcl_frame);
        hdr.extend_from_slice(&ENHMETA_SIGNATURE.to_le_bytes());
        hdr.extend_from_slice(&ENHMETA_VERSION.to_le_bytes());
        hdr.extend_from_slice(&n_bytes.to_le_bytes());
        hdr.extend_from_slice(&n_records.to_le_bytes());
        hdr.extend_from_slice(&n_handles.to_le_bytes());
        hdr.extend_from_slice(&0u16.to_le_bytes()); // sReserved
        hdr.extend_from_slice(&0u32.to_le_bytes()); // nDescription
        hdr.extend_from_slice(&0u32.to_le_bytes()); // offDescription
        hdr.extend_from_slice(&0u32.to_le_bytes()); // nPalEntries
        hdr.extend_from_slice(&REF_DEVICE_PX.to_le_bytes());
        hdr.extend_from_slice(&REF_DEVICE_PX.to_le_bytes());
        hdr.extend_from_slice(&REF_DEVICE_MM.to_le_bytes());
        hdr.extend_from_slice(&REF_DEVICE_MM.to_le_bytes());

        let dst = self
            .buf
            .get_mut(..EMR_HEADER_BASE_BYTES)
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF header buffer truncated") })?;
        dst.copy_from_slice(&hdr);
        Ok(())
    }

    fn emit_empty_record(&mut self, i_type: u32) -> Result<(), RenderError> {
        self.emit_record(i_type, &[])
    }

    fn emit_u32_record(&mut self, i_type: u32, words: &[u32]) -> Result<(), RenderError> {
        let mut payload = Vec::with_capacity(words.len() * 4);
        for word in words {
            payload.extend_from_slice(&word.to_le_bytes());
        }
        self.emit_record(i_type, &payload)
    }

    fn emit_i32_record(&mut self, i_type: u32, val: i32) -> Result<(), RenderError> {
        self.emit_record(i_type, &val.to_le_bytes())
    }

    fn emit_i32_pair_record(&mut self, i_type: u32, a: i32, b: i32) -> Result<(), RenderError> {
        let mut payload = Vec::with_capacity(8);
        payload.extend_from_slice(&a.to_le_bytes());
        payload.extend_from_slice(&b.to_le_bytes());
        self.emit_record(i_type, &payload)
    }

    fn emit_rect_record(&mut self, i_type: u32, rect: [i32; 4]) -> Result<(), RenderError> {
        let mut payload = Vec::with_capacity(16);
        push_rect_bytes(&mut payload, rect);
        self.emit_record(i_type, &payload)
    }

    fn ensure_budget(&self, additional_bytes: usize) -> Result<(), RenderError> {
        let projected = self
            .buf
            .len()
            .checked_add(additional_bytes)
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF stream byte length overflows usize") })?;
        if projected > self.max_output_bytes {
            return Err(RenderError::EncodingFailed {
                message: format!("EMF output size {projected} bytes exceeds maximum {} bytes", self.max_output_bytes),
            });
        }
        Ok(())
    }

    fn emit_record(&mut self, i_type: u32, payload: &[u8]) -> Result<(), RenderError> {
        let padded_payload = (payload.len() + 3) & !3;
        let record_len = 8usize.saturating_add(padded_payload);
        self.ensure_budget(record_len)?;
        let n_size = u32::try_from(record_len).map_err(|_| RenderError::EncodingFailed { message: String::from("EMF record exceeds u32 length") })?;
        self.buf.extend_from_slice(&i_type.to_le_bytes());
        self.buf.extend_from_slice(&n_size.to_le_bytes());
        self.buf.extend_from_slice(payload);
        self.buf.resize(self.buf.len() + (padded_payload - payload.len()), 0);
        self.n_records =
            self.n_records.checked_add(1).ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF record count overflow") })?;
        Ok(())
    }
}

fn push_rect_bytes(out: &mut Vec<u8>, ltrb: [i32; 4]) {
    for coord in ltrb {
        out.extend_from_slice(&coord.to_le_bytes());
    }
}

fn scale_logical(val_pt: f64) -> i32 {
    if !val_pt.is_finite() {
        return 0;
    }
    let scaled = (val_pt * LOGICAL_SCALE).round();
    scaled.clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32
}

fn point_to_logical(pt: PointPt) -> (i32, i32) {
    (scale_logical(pt.x), scale_logical(pt.y))
}

fn rect_to_logical(rect: RectPt) -> [i32; 4] {
    let x0 = rect.x.min(rect.x + rect.width);
    let y0 = rect.y.min(rect.y + rect.height);
    let x1 = rect.x.max(rect.x + rect.width);
    let y1 = rect.y.max(rect.y + rect.height);
    [scale_logical(x0), scale_logical(y0), scale_logical(x1), scale_logical(y1)]
}

fn pt_to_dev_px(pt: f64) -> i32 {
    if !pt.is_finite() {
        return 0;
    }
    let dev = (pt * REF_DPI / 72.0).round();
    dev.clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32
}

fn pt_to_himetric(pt: f64) -> i32 {
    if !pt.is_finite() {
        return 0;
    }
    let hmm = (pt * 2540.0 / 72.0).round();
    hmm.clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32
}

const fn point_is_finite(pt: PointPt) -> bool {
    pt.x.is_finite() && pt.y.is_finite()
}

const fn rect_is_finite(rect: RectPt) -> bool {
    rect.x.is_finite() && rect.y.is_finite() && rect.width.is_finite() && rect.height.is_finite()
}

const fn colorref(c: Rgba8) -> u32 {
    ((c.b as u32) << 16) | ((c.g as u32) << 8) | (c.r as u32)
}

fn blend_over_opaque(fg: Rgba8, opaque_bg: Rgba8) -> Rgba8 {
    let alpha = u16::from(fg.a);
    let inv = 255 - alpha;
    let r = ((u16::from(fg.r) * alpha + u16::from(opaque_bg.r) * inv + 127) / 255) as u8;
    let g = ((u16::from(fg.g) * alpha + u16::from(opaque_bg.g) * inv + 127) / 255) as u8;
    let b = ((u16::from(fg.b) * alpha + u16::from(opaque_bg.b) * inv + 127) / 255) as u8;
    Rgba8 { r, g, b, a: 255 }
}

fn blend_over_bg(fg: Rgba8, bg: Rgba8) -> Rgba8 {
    if fg.a == 255 {
        return fg;
    }
    let opaque_bg = if bg.a == 0 {
        Rgba8::WHITE
    } else if bg.a < 255 {
        blend_over_opaque(bg, Rgba8::WHITE)
    } else {
        bg
    };
    blend_over_opaque(fg, opaque_bg)
}
