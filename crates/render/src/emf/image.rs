use curvebook_chart::{RectPt, SceneRasterImage};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;

use crate::rasterizer::{RasterImage, RenderError};

use super::{
    BI_RGB, BLENDFUNCTION_SRC_ALPHA, BoundsRect, DIB_RGB_COLORS, EMR_ALPHABLEND, EMR_STRETCHDIBITS, EmfWriter, REF_DPI, SRCCOPY, blend_over_bg,
    pt_to_dev_px, push_rect_bytes, rect_is_finite, rect_to_logical,
};

impl EmfWriter {
    pub(super) fn emit_stretch_dibits(&mut self, image: &RasterImage, dest_rect: RectPt) -> Result<(), RenderError> {
        let rgba = image.validated_rgba("EMF")?;
        let expected_len = rgba.len();
        if !rect_is_finite(dest_rect) || dest_rect.width <= 0.0 || dest_rect.height <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("EMF raster destination rectangle must be positive and finite") });
        }

        let [x0, y0, x1, y1] = rect_to_logical(dest_rect);
        let cx_dest = x1.saturating_sub(x0).max(1);
        let cy_dest = y1.saturating_sub(y0).max(1);
        let cx_src = i32::try_from(image.width_px).map_err(|_| RenderError::InvalidTarget { message: String::from("raster width exceeds i32") })?;
        let cy_src = i32::try_from(image.height_px).map_err(|_| RenderError::InvalidTarget { message: String::from("raster height exceeds i32") })?;
        let cb_bits = u32::try_from(expected_len)
            .map_err(|_| RenderError::InvalidTarget { message: String::from("raster byte size exceeds EMF 32-bit DIB") })?;

        let mut dev_bounds = BoundsRect::empty();
        dev_bounds.include_pt(pt_to_dev_px(dest_rect.x), pt_to_dev_px(dest_rect.y));
        dev_bounds.include_pt(pt_to_dev_px(dest_rect.x + dest_rect.width), pt_to_dev_px(dest_rect.y + dest_rect.height));
        self.bounds.include_rect(dev_bounds);

        let off_bmi: u32 = 80;
        let cb_bmi: u32 = 40;
        let off_bits: u32 = off_bmi + cb_bmi;
        let ppm = ((f64::from(image.dpi) / 25.4) * 1000.0).round() as i32;

        let payload_len = 72usize
            .checked_add(40)
            .and_then(|n| n.checked_add(expected_len))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF DIB payload size overflow") })?;
        self.ensure_budget(8usize.saturating_add((payload_len + 3) & !3))?;
        let mut payload = Vec::with_capacity(payload_len);
        push_rect_bytes(&mut payload, dev_bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h));
        payload.extend_from_slice(&x0.to_le_bytes()); // xDest
        payload.extend_from_slice(&y0.to_le_bytes()); // yDest
        payload.extend_from_slice(&0i32.to_le_bytes()); // xSrc
        payload.extend_from_slice(&0i32.to_le_bytes()); // ySrc
        payload.extend_from_slice(&cx_src.to_le_bytes()); // cxSrc
        payload.extend_from_slice(&cy_src.to_le_bytes()); // cySrc
        payload.extend_from_slice(&off_bmi.to_le_bytes());
        payload.extend_from_slice(&cb_bmi.to_le_bytes());
        payload.extend_from_slice(&off_bits.to_le_bytes());
        payload.extend_from_slice(&cb_bits.to_le_bytes());
        payload.extend_from_slice(&DIB_RGB_COLORS.to_le_bytes());
        payload.extend_from_slice(&SRCCOPY.to_le_bytes());
        payload.extend_from_slice(&cx_dest.to_le_bytes());
        payload.extend_from_slice(&cy_dest.to_le_bytes());

        // BITMAPINFOHEADER (40 bytes): positive biHeight encodes bottom-up BGRA scanlines.
        payload.extend_from_slice(&cb_bmi.to_le_bytes()); // biSize
        payload.extend_from_slice(&cx_src.to_le_bytes()); // biWidth
        payload.extend_from_slice(&cy_src.to_le_bytes()); // biHeight (+ = bottom-up)
        payload.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        payload.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        payload.extend_from_slice(&BI_RGB.to_le_bytes()); // biCompression
        payload.extend_from_slice(&cb_bits.to_le_bytes()); // biSizeImage
        payload.extend_from_slice(&ppm.to_le_bytes()); // biXPelsPerMeter
        payload.extend_from_slice(&ppm.to_le_bytes()); // biYPelsPerMeter
        payload.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        payload.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        let opaque_bg = if self.bg_color.a == u8::MAX {
            self.bg_color
        } else if self.bg_color.a > 0 {
            Rgba8::rgb(self.bg_color.r, self.bg_color.g, self.bg_color.b)
        } else {
            Rgba8::WHITE
        };
        let row_bytes = (image.width_px as usize) * 4;
        for row in (0..image.height_px as usize).rev() {
            let start = row * row_bytes;
            let row_slice = image
                .rgba
                .get(start..start + row_bytes)
                .ok_or(RenderError::BufferSizeMismatch { expected: expected_len, actual: image.rgba.len() })?;
            for &[r, g, b, a] in row_slice.as_chunks::<4>().0 {
                let px = if a == u8::MAX { Rgba8::rgba(r, g, b, u8::MAX) } else { blend_over_bg(Rgba8::rgba(r, g, b, a), opaque_bg) };
                payload.extend_from_slice(&[px.b, px.g, px.r, u8::MAX]);
            }
        }
        self.emit_record(EMR_STRETCHDIBITS, &payload)
    }

    pub(super) fn emit_alpha_blend(&mut self, image: &RasterImage, dest_rect: RectPt) -> Result<(), RenderError> {
        let rgba = image.validated_rgba("EMF")?;
        let expected_len = rgba.len();
        if !rect_is_finite(dest_rect) || dest_rect.width <= 0.0 || dest_rect.height <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("EMF raster destination rectangle must be positive and finite") });
        }

        let [x0, y0, x1, y1] = rect_to_logical(dest_rect);
        let cx_dest = x1.saturating_sub(x0).max(1);
        let cy_dest = y1.saturating_sub(y0).max(1);
        let cx_src = i32::try_from(image.width_px).map_err(|_| RenderError::InvalidTarget { message: String::from("raster width exceeds i32") })?;
        let cy_src = i32::try_from(image.height_px).map_err(|_| RenderError::InvalidTarget { message: String::from("raster height exceeds i32") })?;
        let cb_bits = u32::try_from(expected_len)
            .map_err(|_| RenderError::InvalidTarget { message: String::from("raster byte size exceeds EMF 32-bit DIB") })?;

        let mut dev_bounds = BoundsRect::empty();
        dev_bounds.include_pt(pt_to_dev_px(dest_rect.x), pt_to_dev_px(dest_rect.y));
        dev_bounds.include_pt(pt_to_dev_px(dest_rect.x + dest_rect.width), pt_to_dev_px(dest_rect.y + dest_rect.height));
        self.bounds.include_rect(dev_bounds);

        // MS-EMF §2.3.1.1 EMR_ALPHABLEND fixed header = 108 bytes (8-byte EMR header + 100-byte payload).
        let off_bmi: u32 = 108;
        let cb_bmi: u32 = 40;
        let off_bits: u32 = off_bmi + cb_bmi;
        let ppm = ((f64::from(image.dpi) / 25.4) * 1000.0).round() as i32;

        let payload_len = 100usize
            .checked_add(40)
            .and_then(|n| n.checked_add(expected_len))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF AlphaBlend payload size overflow") })?;
        self.ensure_budget(8usize.saturating_add((payload_len + 3) & !3))?;
        let mut payload = Vec::with_capacity(payload_len);
        push_rect_bytes(&mut payload, dev_bounds.as_ltrb(self.metrics.vp_w, self.metrics.vp_h));
        payload.extend_from_slice(&x0.to_le_bytes()); // xDest
        payload.extend_from_slice(&y0.to_le_bytes()); // yDest
        payload.extend_from_slice(&cx_dest.to_le_bytes()); // cxDest
        payload.extend_from_slice(&cy_dest.to_le_bytes()); // cyDest
        payload.extend_from_slice(&BLENDFUNCTION_SRC_ALPHA.to_le_bytes()); // dwRop / BlendFunction
        payload.extend_from_slice(&0i32.to_le_bytes()); // xSrc
        payload.extend_from_slice(&0i32.to_le_bytes()); // ySrc
        // XformSrc: identity 2x3 affine matrix [eM11, eM12, eM21, eM22, eDx, eDy].
        for coeff in [1.0_f32, 0.0, 0.0, 1.0, 0.0, 0.0] {
            payload.extend_from_slice(&coeff.to_le_bytes());
        }
        payload.extend_from_slice(&0u32.to_le_bytes()); // crBkColorSrc
        payload.extend_from_slice(&DIB_RGB_COLORS.to_le_bytes()); // iUsageSrc
        payload.extend_from_slice(&off_bmi.to_le_bytes());
        payload.extend_from_slice(&cb_bmi.to_le_bytes());
        payload.extend_from_slice(&off_bits.to_le_bytes());
        payload.extend_from_slice(&cb_bits.to_le_bytes());
        payload.extend_from_slice(&cx_src.to_le_bytes());
        payload.extend_from_slice(&cy_src.to_le_bytes());

        // BITMAPINFOHEADER (40 bytes): positive biHeight encodes bottom-up premultiplied BGRA scanlines.
        payload.extend_from_slice(&cb_bmi.to_le_bytes()); // biSize
        payload.extend_from_slice(&cx_src.to_le_bytes()); // biWidth
        payload.extend_from_slice(&cy_src.to_le_bytes()); // biHeight (+ = bottom-up)
        payload.extend_from_slice(&1u16.to_le_bytes()); // biPlanes
        payload.extend_from_slice(&32u16.to_le_bytes()); // biBitCount
        payload.extend_from_slice(&BI_RGB.to_le_bytes()); // biCompression
        payload.extend_from_slice(&cb_bits.to_le_bytes()); // biSizeImage
        payload.extend_from_slice(&ppm.to_le_bytes()); // biXPelsPerMeter
        payload.extend_from_slice(&ppm.to_le_bytes()); // biYPelsPerMeter
        payload.extend_from_slice(&0u32.to_le_bytes()); // biClrUsed
        payload.extend_from_slice(&0u32.to_le_bytes()); // biClrImportant

        let row_bytes = (image.width_px as usize) * 4;
        for row in (0..image.height_px as usize).rev() {
            let start = row * row_bytes;
            let row_slice = image
                .rgba
                .get(start..start + row_bytes)
                .ok_or(RenderError::BufferSizeMismatch { expected: expected_len, actual: image.rgba.len() })?;
            for &[r, g, b, a] in row_slice.as_chunks::<4>().0 {
                if a == 0 {
                    payload.extend_from_slice(&[0, 0, 0, 0]);
                } else if a == u8::MAX {
                    payload.extend_from_slice(&[b, g, r, u8::MAX]);
                } else {
                    let alpha = u16::from(a);
                    let pb = ((u16::from(b) * alpha + 127) / 255) as u8;
                    let pg = ((u16::from(g) * alpha + 127) / 255) as u8;
                    let pr = ((u16::from(r) * alpha + 127) / 255) as u8;
                    payload.extend_from_slice(&[pb, pg, pr, a]);
                }
            }
        }
        self.emit_record(EMR_ALPHABLEND, &payload)
    }

    pub(super) fn emit_raster_image(&mut self, prim: &SceneRasterImage) -> Result<(), RenderError> {
        let (src_w, src_h) = prim.pixel_size;
        let expected_len = (src_w as usize).checked_mul(src_h as usize).and_then(|p| p.checked_mul(4));
        if src_w == 0
            || src_h == 0
            || expected_len != Some(prim.rgba.len())
            || !rect_is_finite(prim.bounds_pt)
            || prim.bounds_pt.width <= 0.0
            || prim.bounds_pt.height <= 0.0
            || !prim.rotation_deg.is_finite()
        {
            return Ok(());
        }
        let Some(vis_doc) = prim.crop.visible_rect(curvebook_doc::RectPt::from(prim.bounds_pt)) else {
            return Ok(());
        };
        let vis = RectPt::from(vis_doc);
        let bounds = prim.bounds_pt;
        let cx = bounds.x + 0.5 * bounds.width;
        let cy = bounds.y + 0.5 * bounds.height;
        let (sin_t, cos_t) = prim.rotation_deg.to_radians().sin_cos();

        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        for vx in [vis.x, vis.right()] {
            for vy in [vis.y, vis.bottom()] {
                let dx = vx - cx;
                let dy = vy - cy;
                let wx = cx + dx * cos_t - dy * sin_t;
                let wy = cy + dx * sin_t + dy * cos_t;
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                min_y = min_y.min(wy);
                max_y = max_y.max(wy);
            }
        }
        let aabb = RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0));
        if !rect_is_finite(aabb) || aabb.width <= 0.0 || aabb.height <= 0.0 {
            return Ok(());
        }

        let nat_scale = (f64::from(src_w) / bounds.width).max(f64::from(src_h) / bounds.height).max(REF_DPI / 72.0);
        let max_scale = (2048.0 / aabb.width.max(1e-3)).min(2048.0 / aabb.height.max(1e-3));
        let scale = nat_scale.min(max_scale).max(1e-3);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bw = (aabb.width * scale).ceil().clamp_or_lo(1.0, 2048.0) as u32;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let bh = (aabb.height * scale).ceil().clamp_or_lo(1.0, 2048.0) as u32;
        let sx = f64::from(bw) / aabb.width;
        let sy = f64::from(bh) / aabb.height;

        let projected_dib_bytes = (bw as usize)
            .checked_mul(bh as usize)
            .and_then(|p| p.checked_mul(4))
            .and_then(|b| b.checked_add(148))
            .ok_or_else(|| RenderError::EncodingFailed { message: String::from("EMF baked raster size overflow") })?;
        self.ensure_budget(projected_dib_bytes)?;

        let mut baked = RasterImage::new(bw, bh, 96, Rgba8::TRANSPARENT)?;
        let mut shifted = prim.clone();
        shifted.bounds_pt.x -= aabb.x;
        shifted.bounds_pt.y -= aabb.y;
        shifted.clip = None;
        crate::rasterizer::render_raster_image(&mut baked, &shifted, sx, sy, crate::rasterizer::ClipRectPx::from_canvas(bw, bh));

        let mut any_nonzero_alpha = false;
        let mut all_opaque = true;
        for &[_, _, _, a] in baked.rgba.as_chunks::<4>().0 {
            if a > 0 {
                any_nonzero_alpha = true;
            }
            if a < u8::MAX {
                all_opaque = false;
            }
        }
        if !any_nonzero_alpha {
            return Ok(());
        }

        let mut pushed_clip = false;
        if let Some(clip_rect) = prim.clip
            && rect_is_finite(clip_rect)
        {
            self.push_clip(clip_rect)?;
            pushed_clip = true;
        }
        let res = if all_opaque { self.emit_stretch_dibits(&baked, aabb) } else { self.emit_alpha_blend(&baked, aabb) };
        if pushed_clip {
            self.pop_clip()?;
        }
        res
    }
}
