//! Pure-Rust (`#![forbid(unsafe_code)]`) CPU software rasterizer over `egui::Context::tessellate(...)`
//! (`ClippedPrimitive` triangles, scissor rects, premultiplied alpha blending, `TexturesDelta`).
//!
//! Powers `ui.screenshot` (`full_window`, `canvas`, `dialog` crops) on GPU-less CI runners and
//! `egui` backend snapshots without platform GPU dependencies.

use curvebook_math::SafeClamp;
use std::collections::BTreeMap;

use curvebook_render::{RasterImage, RenderError, RenderTargetSpec, encode_png};

use crate::inspect::ScreenshotRegionTarget;

/// Standard logical display DPI (`1.0x` scale factor = `96` DPI).
pub const BASE_SCREENSHOT_DPI: f32 = 96.0;

#[derive(Debug, Clone)]
struct TextureSurface {
    width: usize,
    height: usize,
    /// Premultiplied sRGBA pixels `[r, g, b, a]` matching `egui::Color32`.
    pixels: Vec<[u8; 4]>,
    all_opaque: bool,
    options: egui::TextureOptions,
}

impl TextureSurface {
    fn from_image_data(image: &egui::ImageData, options: egui::TextureOptions) -> Self {
        match image {
            egui::ImageData::Color(color_img) => {
                let [width, height] = color_img.resolution();
                let mut all_opaque = true;
                let pixels: Vec<[u8; 4]> = color_img
                    .pixels()
                    .iter()
                    .map(|c| {
                        let a = c.to_array();
                        if a[3] != 255 {
                            all_opaque = false;
                        }
                        a
                    })
                    .collect();
                Self { width, height, pixels, all_opaque, options }
            }
        }
    }

    fn blit_subrect(&mut self, pos: [usize; 2], patch: &Self) {
        self.options = patch.options;
        if !patch.all_opaque {
            self.all_opaque = false;
        }
        if patch.width == 0 || patch.height == 0 || self.width == 0 || self.height == 0 {
            return;
        }
        let max_y = patch.height.min(self.height.saturating_sub(pos[1]));
        let max_x = patch.width.min(self.width.saturating_sub(pos[0]));
        for row in 0..max_y {
            let dst_y = pos[1] + row;
            let src_start = row * patch.width;
            let dst_start = dst_y * self.width + pos[0];
            if let (Some(src_slice), Some(dst_slice)) =
                (patch.pixels.get(src_start..src_start + max_x), self.pixels.get_mut(dst_start..dst_start + max_x))
            {
                dst_slice.copy_from_slice(src_slice);
            }
        }
    }

    #[inline]
    fn texel(&self, ix: usize, iy: usize) -> [f32; 4] {
        const INV_255: f32 = 1.0 / 255.0;
        let idx = iy * self.width + ix;
        let [r, g, b, a] = self.pixels.get(idx).copied().unwrap_or([255, 255, 255, 255]);
        [f32::from(r) * INV_255, f32::from(g) * INV_255, f32::from(b) * INV_255, f32::from(a) * INV_255]
    }

    fn wrap_coord(coord: f32, mode: egui::TextureWrapMode) -> f32 {
        match mode {
            egui::TextureWrapMode::ClampToEdge => coord.clamp_or_lo(0.0, 1.0),
            egui::TextureWrapMode::Repeat => coord.rem_euclid(1.0),
            egui::TextureWrapMode::MirroredRepeat => {
                let m = coord.rem_euclid(2.0);
                if m > 1.0 { 2.0 - m } else { m }
            }
        }
    }

    fn wrap_index(coord: isize, len: usize, mode: egui::TextureWrapMode) -> usize {
        if len <= 1 {
            return 0;
        }
        let len_i = isize::try_from(len).unwrap_or(1);
        match mode {
            egui::TextureWrapMode::ClampToEdge => usize::try_from(coord.clamp_or_lo(0, len_i - 1)).unwrap_or(0),
            egui::TextureWrapMode::Repeat => usize::try_from(coord.rem_euclid(len_i)).unwrap_or(0),
            egui::TextureWrapMode::MirroredRepeat => {
                let period = len_i * 2;
                let m = coord.rem_euclid(period);
                let reflected = if m >= len_i { period - 1 - m } else { m };
                usize::try_from(reflected.clamp_or_lo(0, len_i - 1)).unwrap_or(0)
            }
        }
    }

    #[inline]
    fn sample(&self, u: f32, v: f32) -> [f32; 4] {
        if self.width == 0 || self.height == 0 || self.pixels.is_empty() {
            return [1.0, 1.0, 1.0, 1.0];
        }
        let wrap = self.options.wrap_mode;
        if matches!(wrap, egui::TextureWrapMode::ClampToEdge) {
            return self.sample_clamp(u, v);
        }
        let uw = Self::wrap_coord(if u.is_finite() { u } else { 0.0 }, wrap);
        let vw = Self::wrap_coord(if v.is_finite() { v } else { 0.0 }, wrap);

        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation)]
        let (fx, fy) = (uw * self.width as f32, vw * self.height as f32);

        if matches!(self.options.magnification, egui::TextureFilter::Nearest) {
            #[allow(clippy::cast_possible_truncation)]
            let ix = Self::wrap_index(fx.floor() as isize, self.width, wrap);
            #[allow(clippy::cast_possible_truncation)]
            let iy = Self::wrap_index(fy.floor() as isize, self.height, wrap);
            return self.texel(ix, iy);
        }

        let x_shifted = fx - 0.5;
        let y_shifted = fy - 0.5;
        #[allow(clippy::cast_possible_truncation)]
        let x0_i = x_shifted.floor() as isize;
        #[allow(clippy::cast_possible_truncation)]
        let y0_i = y_shifted.floor() as isize;
        #[allow(clippy::cast_precision_loss)]
        let tx = (x_shifted - x0_i as f32).clamp_or_lo(0.0, 1.0);
        #[allow(clippy::cast_precision_loss)]
        let ty = (y_shifted - y0_i as f32).clamp_or_lo(0.0, 1.0);

        let x0 = Self::wrap_index(x0_i, self.width, wrap);
        let x1 = Self::wrap_index(x0_i + 1, self.width, wrap);
        let y0 = Self::wrap_index(y0_i, self.height, wrap);
        let y1 = Self::wrap_index(y0_i + 1, self.height, wrap);

        let c00 = self.texel(x0, y0);
        let c10 = self.texel(x1, y0);
        let c01 = self.texel(x0, y1);
        let c11 = self.texel(x1, y1);

        let bilerp = |k00: f32, k10: f32, k01: f32, k11: f32| {
            let top = k00 + (k10 - k00) * tx;
            let bot = k01 + (k11 - k01) * tx;
            top + (bot - top) * ty
        };
        [
            bilerp(c00[0], c10[0], c01[0], c11[0]),
            bilerp(c00[1], c10[1], c01[1], c11[1]),
            bilerp(c00[2], c10[2], c01[2], c11[2]),
            bilerp(c00[3], c10[3], c01[3], c11[3]),
        ]
    }

    #[inline]
    fn sample_clamp(&self, u: f32, v: f32) -> [f32; 4] {
        let uw = (if u.is_finite() { u } else { 0.0 }).clamp_or_lo(0.0, 1.0);
        let vw = (if v.is_finite() { v } else { 0.0 }).clamp_or_lo(0.0, 1.0);
        let max_x = self.width - 1;
        let max_y = self.height - 1;
        #[allow(clippy::cast_precision_loss)]
        let (fx, fy) = (uw * self.width as f32, vw * self.height as f32);

        if matches!(self.options.magnification, egui::TextureFilter::Nearest) {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let ix = (fx.floor().max(0.0) as usize).min(max_x);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let iy = (fy.floor().max(0.0) as usize).min(max_y);
            return self.texel(ix, iy);
        }

        let x_shifted = (fx - 0.5).clamp_or_lo(0.0, max_x as f32);
        let y_shifted = (fy - 0.5).clamp_or_lo(0.0, max_y as f32);
        let x0_f = x_shifted.floor();
        let y0_f = y_shifted.floor();
        let tx = x_shifted - x0_f;
        let ty = y_shifted - y0_f;
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let x0 = (x0_f as usize).min(max_x);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let y0 = (y0_f as usize).min(max_y);
        let x1 = (x0 + 1).min(max_x);
        let y1 = (y0 + 1).min(max_y);

        let c00 = self.texel(x0, y0);
        let c10 = self.texel(x1, y0);
        let c01 = self.texel(x0, y1);
        let c11 = self.texel(x1, y1);

        let top0 = c00[0] + (c10[0] - c00[0]) * tx;
        let bot0 = c01[0] + (c11[0] - c01[0]) * tx;
        let top1 = c00[1] + (c10[1] - c00[1]) * tx;
        let bot1 = c01[1] + (c11[1] - c01[1]) * tx;
        let top2 = c00[2] + (c10[2] - c00[2]) * tx;
        let bot2 = c01[2] + (c11[2] - c01[2]) * tx;
        let top3 = c00[3] + (c10[3] - c00[3]) * tx;
        let bot3 = c01[3] + (c11[3] - c01[3]) * tx;
        [top0 + (bot0 - top0) * ty, top1 + (bot1 - top1) * ty, top2 + (bot2 - top2) * ty, top3 + (bot3 - top3) * ty]
    }
}

/// CPU software rasterizer for `egui` tessellated meshes and `TexturesDelta` updates.
#[derive(Debug, Clone, Default)]
pub struct EguiSoftwareRasterizer {
    textures: BTreeMap<egui::TextureId, TextureSurface>,
}

/// Convert a screenshot DPI integer (`96` = `1.0x`, `144` = `1.5x`, `192` = `2.0x`) into a clamped
/// `egui` `pixels_per_point` scale factor.
#[must_use]
pub fn pixels_per_point_for_dpi(dpi: u16) -> f32 {
    if dpi == 0 {
        return 1.0;
    }
    (f32::from(dpi.max(48)) / BASE_SCREENSHOT_DPI).clamp_or_lo(0.5, 8.0)
}

#[derive(Debug, Clone, Copy)]
struct ScissorBoxPx {
    min_x: i32,
    min_y: i32,
    max_x: i32,
    max_y: i32,
}

impl ScissorBoxPx {
    fn from_clip_rect(clip_rect: egui::Rect, ppp: f32, fb_w: i32, fb_h: i32) -> Option<Self> {
        if !clip_rect.is_positive() {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        let min_x = (clip_rect.min.x * ppp).floor().max(0.0) as i32;
        #[allow(clippy::cast_possible_truncation)]
        let min_y = (clip_rect.min.y * ppp).floor().max(0.0) as i32;
        #[allow(clippy::cast_possible_truncation)]
        let max_x = (clip_rect.max.x * ppp).ceil().min(fb_w as f32) as i32;
        #[allow(clippy::cast_possible_truncation)]
        let max_y = (clip_rect.max.y * ppp).ceil().min(fb_h as f32) as i32;
        if min_x >= max_x || min_y >= max_y {
            return None;
        }
        Some(Self { min_x, min_y, max_x, max_y })
    }
}

#[derive(Debug, Clone, Copy)]
struct TriangleVertex {
    pos_px: [f32; 2],
    uv: [f32; 2],
    color_pm: [f32; 4],
}

impl TriangleVertex {
    fn from_epaint(v: &egui::epaint::Vertex, ppp: f32) -> Self {
        let [r, g, b, a] = v.color.to_array();
        Self {
            pos_px: [v.pos.x * ppp, v.pos.y * ppp],
            uv: [v.uv.x, v.uv.y],
            color_pm: [f32::from(r) / 255.0, f32::from(g) / 255.0, f32::from(b) / 255.0, f32::from(a) / 255.0],
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct EdgeRasterContext<'a> {
    fb_w: usize,
    scissor: ScissorBoxPx,
    texture: Option<&'a TextureSurface>,
}

fn edge_fn_f64(a: [f32; 2], b: [f32; 2], p: [f64; 2]) -> f64 {
    (f64::from(b[0]) - f64::from(a[0])) * (p[1] - f64::from(a[1])) - (f64::from(b[1]) - f64::from(a[1])) * (p[0] - f64::from(a[0]))
}

#[inline]
fn is_top_left_edge(a: [f32; 2], b: [f32; 2]) -> bool {
    b[1] < a[1] || (b[1] == a[1] && b[0] > a[0])
}

#[inline]
fn clip_scanline_span(x0: i32, x1: i32, w: [f64; 3], dw_dx: [f64; 3], top_left: [bool; 3]) -> Option<(i32, i32)> {
    let mut lo = 0_i32;
    let mut hi = x1 - x0 - 1;
    for ((wi, dw), is_tl) in [(w[0], dw_dx[0]), (w[1], dw_dx[1]), (w[2], dw_dx[2])].into_iter().zip(top_left) {
        if dw > 1e-12 {
            // Left edge (`is_tl == true`): require `wi + t * dw >= 0` -> `t >= -wi / dw`.
            let bound = -wi / dw;
            #[allow(clippy::cast_possible_truncation)]
            let t_min = if is_tl { bound.ceil() as i32 } else { (bound.floor() as i32) + 1 };
            if t_min > lo {
                lo = t_min;
            }
        } else if dw < -1e-12 {
            // Right edge (`is_tl == false`): require `wi + t * dw > 0` -> `t < -wi / dw`.
            let bound = -wi / dw;
            #[allow(clippy::cast_possible_truncation)]
            let t_max = if is_tl { bound.floor() as i32 } else { (bound.ceil() as i32) - 1 };
            if t_max < hi {
                hi = t_max;
            }
        } else if (is_tl && wi < 0.0) || (!is_tl && wi <= 0.0) {
            return None;
        }
    }
    let sx0 = x0 + lo;
    let sx1 = x0 + hi + 1;
    (sx0 < sx1).then_some((sx0, sx1))
}

#[inline]
fn mul_div_255(a: u8, b: u8) -> u8 {
    let prod = u16::from(a) * u16::from(b) + 128;
    ((prod + (prod >> 8)) >> 8) as u8
}

#[inline]
fn f32_to_u8(v: f32) -> u8 {
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    {
        (v.clamp_or_lo(0.0, 1.0) * 255.0).round() as u8
    }
}

#[inline]
fn pm_f32_to_u8(c: [f32; 4]) -> [u8; 4] {
    [f32_to_u8(c[0]), f32_to_u8(c[1]), f32_to_u8(c[2]), f32_to_u8(c[3])]
}

#[inline]
fn blend_pm_over_u8(dst: &mut [u8; 4], src: [u8; 4]) {
    let sa = src[3];
    if sa == 0 {
        return;
    }
    if sa == 255 {
        *dst = src;
        return;
    }
    let inv_a = 255 - sa;
    dst[0] = src[0].saturating_add(mul_div_255(dst[0], inv_a));
    dst[1] = src[1].saturating_add(mul_div_255(dst[1], inv_a));
    dst[2] = src[2].saturating_add(mul_div_255(dst[2], inv_a));
    dst[3] = sa.saturating_add(mul_div_255(dst[3], inv_a));
}

#[inline]
fn rasterize_axis_aligned_white_tex_span(span: &mut [[u8; 4]], tex: &TextureSurface, mut u: f32, du_dx: f32, v: f32) {
    let w = tex.width;
    let max_x = w - 1;
    let max_y = tex.height - 1;
    let vw = (if v.is_finite() { v } else { 0.0 }).clamp_or_lo(0.0, 1.0);
    #[allow(clippy::cast_precision_loss)]
    let w_f = w as f32;
    #[allow(clippy::cast_precision_loss)]
    let max_x_f = max_x as f32;
    #[allow(clippy::cast_precision_loss)]
    let fy = vw * tex.height as f32;

    if matches!(tex.options.magnification, egui::TextureFilter::Nearest) {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let iy = (fy.floor().max(0.0) as usize).min(max_y);
        let Some(row) = tex.pixels.get(iy * w..(iy + 1) * w) else {
            return;
        };
        let mut fx = (if u.is_finite() { u } else { 0.0 }) * w_f;
        let dfx = if du_dx.is_finite() { du_dx * w_f } else { 0.0 };
        for dst in span {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let ix = (fx.clamp_or_lo(0.0, max_x_f) as usize).min(max_x);
            let px = row.get(ix).copied().unwrap_or([255, 255, 255, 255]);
            blend_pm_over_u8(dst, px);
            fx += dfx;
        }
        return;
    }

    #[allow(clippy::cast_precision_loss)]
    let y_shifted = (fy - 0.5).clamp_or_lo(0.0, max_y as f32);
    let y_round = y_shifted.round();
    let y_aligned = (y_shifted - y_round).abs() <= 1e-2;
    let y0_f = if y_aligned { y_round } else { y_shifted.floor() };
    let ty = if y_aligned { 0.0 } else { y_shifted - y0_f };
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let y0 = (y0_f as usize).min(max_y);
    let y1 = (y0 + 1).min(max_y);
    let (Some(row0), Some(row1)) = (tex.pixels.get(y0 * w..(y0 + 1) * w), tex.pixels.get(y1 * w..(y1 + 1) * w)) else {
        return;
    };

    let mut fx = (if u.is_finite() { u } else { 0.0 }) * w_f - 0.5;
    let dfx = if du_dx.is_finite() { du_dx * w_f } else { 0.0 };

    // Fast path for 1:1 pixel-aligned blits (canvas viewport textures, crisp icons).
    if y_aligned && (dfx - 1.0).abs() <= 1e-3 && fx >= -1e-2 && (fx - fx.round()).abs() <= 1e-2 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let start_x = fx.round().max(0.0) as usize;
        if let Some(src_slice) = row0.get(start_x..start_x.saturating_add(span.len())) {
            if tex.all_opaque {
                span.copy_from_slice(src_slice);
            } else {
                for (dst, &src) in span.iter_mut().zip(src_slice) {
                    blend_pm_over_u8(dst, src);
                }
            }
            return;
        }
    }

    if ty <= 1e-4 {
        for dst in span {
            let fx_c = fx.clamp_or_lo(0.0, max_x_f);
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let x0 = (fx_c as usize).min(max_x);
            #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let wx = ((fx_c - x0 as f32) * 256.0 + 0.5) as u32;
            let c0 = row0.get(x0).copied().unwrap_or([255, 255, 255, 255]);
            if wx == 0 {
                blend_pm_over_u8(dst, c0);
            } else {
                let c1 = row0.get((x0 + 1).min(max_x)).copied().unwrap_or([255, 255, 255, 255]);
                let iwx = 256 - wx;
                #[allow(clippy::cast_possible_truncation)]
                let src = [
                    ((u32::from(c0[0]) * iwx + u32::from(c1[0]) * wx + 128) >> 8).min(255) as u8,
                    ((u32::from(c0[1]) * iwx + u32::from(c1[1]) * wx + 128) >> 8).min(255) as u8,
                    ((u32::from(c0[2]) * iwx + u32::from(c1[2]) * wx + 128) >> 8).min(255) as u8,
                    ((u32::from(c0[3]) * iwx + u32::from(c1[3]) * wx + 128) >> 8).min(255) as u8,
                ];
                blend_pm_over_u8(dst, src);
            }
            fx += dfx;
        }
        return;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let wy = (ty * 256.0 + 0.5).clamp_or_lo(0.0, 256.0) as u32;
    let iwy = 256 - wy;
    for dst in span {
        let fx_c = fx.clamp_or_lo(0.0, max_x_f);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let x0 = (fx_c as usize).min(max_x);
        let x1 = (x0 + 1).min(max_x);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let wx = ((fx_c - x0 as f32) * 256.0 + 0.5).clamp_or_lo(0.0, 256.0) as u32;
        let iwx = 256 - wx;
        let c00 = row0.get(x0).copied().unwrap_or([255, 255, 255, 255]);
        let c10 = row0.get(x1).copied().unwrap_or([255, 255, 255, 255]);
        let c01 = row1.get(x0).copied().unwrap_or([255, 255, 255, 255]);
        let c11 = row1.get(x1).copied().unwrap_or([255, 255, 255, 255]);
        let t0 = u32::from(c00[0]) * iwx + u32::from(c10[0]) * wx;
        let b0 = u32::from(c01[0]) * iwx + u32::from(c11[0]) * wx;
        let t1 = u32::from(c00[1]) * iwx + u32::from(c10[1]) * wx;
        let b1 = u32::from(c01[1]) * iwx + u32::from(c11[1]) * wx;
        let t2 = u32::from(c00[2]) * iwx + u32::from(c10[2]) * wx;
        let b2 = u32::from(c01[2]) * iwx + u32::from(c11[2]) * wx;
        let t3 = u32::from(c00[3]) * iwx + u32::from(c10[3]) * wx;
        let b3 = u32::from(c01[3]) * iwx + u32::from(c11[3]) * wx;
        #[allow(clippy::cast_possible_truncation)]
        let src = [
            ((t0 * iwy + b0 * wy + 32768) >> 16).min(255) as u8,
            ((t1 * iwy + b1 * wy + 32768) >> 16).min(255) as u8,
            ((t2 * iwy + b2 * wy + 32768) >> 16).min(255) as u8,
            ((t3 * iwy + b3 * wy + 32768) >> 16).min(255) as u8,
        ];
        blend_pm_over_u8(dst, src);
        fx += dfx;
        let _ = &mut u;
    }
}

#[inline]
fn rasterize_axis_aligned_tinted_tex_span(span: &mut [[u8; 4]], tex: &TextureSurface, u: f32, du_dx: f32, v: f32, tint: [u8; 4]) {
    let w = tex.width;
    let max_x = w - 1;
    let max_y = tex.height - 1;
    let vw = (if v.is_finite() { v } else { 0.0 }).clamp_or_lo(0.0, 1.0);
    #[allow(clippy::cast_precision_loss)]
    let w_f = w as f32;
    #[allow(clippy::cast_precision_loss)]
    let max_x_f = max_x as f32;
    #[allow(clippy::cast_precision_loss)]
    let fy = vw * tex.height as f32;
    #[allow(clippy::cast_precision_loss)]
    let y_shifted = (fy - 0.5).clamp_or_lo(0.0, max_y as f32);
    let y0_f = y_shifted.floor();
    let ty = y_shifted - y0_f;
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let y0 = (y0_f as usize).min(max_y);
    let y1 = (y0 + 1).min(max_y);
    let (Some(row0), Some(row1)) = (tex.pixels.get(y0 * w..(y0 + 1) * w), tex.pixels.get(y1 * w..(y1 + 1) * w)) else {
        return;
    };

    let mut fx = (if u.is_finite() { u } else { 0.0 }) * w_f - 0.5;
    let dfx = if du_dx.is_finite() { du_dx * w_f } else { 0.0 };
    let nearest = matches!(tex.options.magnification, egui::TextureFilter::Nearest);
    if nearest {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let iy = (fy.floor().max(0.0) as usize).min(max_y);
        let Some(row) = tex.pixels.get(iy * w..(iy + 1) * w) else {
            return;
        };
        let mut nfx = (if u.is_finite() { u } else { 0.0 }) * w_f;
        for dst in span {
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let ix = (nfx.clamp_or_lo(0.0, max_x_f) as usize).min(max_x);
            let px = row.get(ix).copied().unwrap_or([255, 255, 255, 255]);
            if px[3] > 0 {
                blend_pm_over_u8(
                    dst,
                    [mul_div_255(tint[0], px[0]), mul_div_255(tint[1], px[1]), mul_div_255(tint[2], px[2]), mul_div_255(tint[3], px[3])],
                );
            }
            nfx += dfx;
        }
        return;
    }

    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let wy = (ty * 256.0 + 0.5).clamp_or_lo(0.0, 256.0) as u32;
    let iwy = 256 - wy;
    for dst in span {
        let fx_c = fx.clamp_or_lo(0.0, max_x_f);
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let x0 = (fx_c as usize).min(max_x);
        let x1 = (x0 + 1).min(max_x);
        #[allow(clippy::cast_precision_loss, clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let wx = ((fx_c - x0 as f32) * 256.0 + 0.5).clamp_or_lo(0.0, 256.0) as u32;
        let iwx = 256 - wx;
        let c00 = row0.get(x0).copied().unwrap_or([255, 255, 255, 255]);
        let c10 = row0.get(x1).copied().unwrap_or([255, 255, 255, 255]);
        let c01 = row1.get(x0).copied().unwrap_or([255, 255, 255, 255]);
        let c11 = row1.get(x1).copied().unwrap_or([255, 255, 255, 255]);
        let t3 = u32::from(c00[3]) * iwx + u32::from(c10[3]) * wx;
        let b3 = u32::from(c01[3]) * iwx + u32::from(c11[3]) * wx;
        #[allow(clippy::cast_possible_truncation)]
        let ta = ((t3 * iwy + b3 * wy + 32768) >> 16).min(255) as u8;
        if ta > 0 {
            let t0 = u32::from(c00[0]) * iwx + u32::from(c10[0]) * wx;
            let b0 = u32::from(c01[0]) * iwx + u32::from(c11[0]) * wx;
            let t1 = u32::from(c00[1]) * iwx + u32::from(c10[1]) * wx;
            let b1 = u32::from(c01[1]) * iwx + u32::from(c11[1]) * wx;
            let t2 = u32::from(c00[2]) * iwx + u32::from(c10[2]) * wx;
            let b2 = u32::from(c01[2]) * iwx + u32::from(c11[2]) * wx;
            #[allow(clippy::cast_possible_truncation)]
            let tr = ((t0 * iwy + b0 * wy + 32768) >> 16).min(255) as u8;
            #[allow(clippy::cast_possible_truncation)]
            let tg = ((t1 * iwy + b1 * wy + 32768) >> 16).min(255) as u8;
            #[allow(clippy::cast_possible_truncation)]
            let tb = ((t2 * iwy + b2 * wy + 32768) >> 16).min(255) as u8;
            blend_pm_over_u8(dst, [mul_div_255(tint[0], tr), mul_div_255(tint[1], tg), mul_div_255(tint[2], tb), mul_div_255(tint[3], ta)]);
        }
        fx += dfx;
    }
}

fn rasterize_triangle(buf: &mut [[u8; 4]], ctx: EdgeRasterContext<'_>, tri: [TriangleVertex; 3]) {
    let [tv0, mut tv1, mut tv2] = tri;
    let mut area = edge_fn_f64(tv0.pos_px, tv1.pos_px, [f64::from(tv2.pos_px[0]), f64::from(tv2.pos_px[1])]);
    if area.abs() < 1e-6 || !area.is_finite() {
        return;
    }
    // Canonicalize to clockwise screen winding (`area > 0`) so top-left edge ownership is
    // identical across adjacent triangles sharing a diagonal edge (zero double-blended seams).
    if area < 0.0 {
        std::mem::swap(&mut tv1, &mut tv2);
        area = -area;
    }
    let inv_area = 1.0 / area;

    let min_fx = tv0.pos_px[0].min(tv1.pos_px[0]).min(tv2.pos_px[0]).floor();
    let max_fx = tv0.pos_px[0].max(tv1.pos_px[0]).max(tv2.pos_px[0]).ceil();
    let min_fy = tv0.pos_px[1].min(tv1.pos_px[1]).min(tv2.pos_px[1]).floor();
    let max_fy = tv0.pos_px[1].max(tv1.pos_px[1]).max(tv2.pos_px[1]).ceil();

    #[allow(clippy::cast_possible_truncation)]
    let x0 = (min_fx as i32).max(ctx.scissor.min_x);
    #[allow(clippy::cast_possible_truncation)]
    let x1 = (max_fx as i32).min(ctx.scissor.max_x);
    #[allow(clippy::cast_possible_truncation)]
    let y0 = (min_fy as i32).max(ctx.scissor.min_y);
    #[allow(clippy::cast_possible_truncation)]
    let y1 = (max_fy as i32).min(ctx.scissor.max_y);

    if x0 >= x1 || y0 >= y1 {
        return;
    }

    let top_left = [is_top_left_edge(tv1.pos_px, tv2.pos_px), is_top_left_edge(tv2.pos_px, tv0.pos_px), is_top_left_edge(tv0.pos_px, tv1.pos_px)];

    // Linear edge-function increments per pixel in X and Y (`f64` avoids scanline drift).
    let dw0_dx = -(f64::from(tv2.pos_px[1]) - f64::from(tv1.pos_px[1])) * inv_area;
    let dw1_dx = -(f64::from(tv0.pos_px[1]) - f64::from(tv2.pos_px[1])) * inv_area;
    let dw2_dx = -(f64::from(tv1.pos_px[1]) - f64::from(tv0.pos_px[1])) * inv_area;
    let dw0_dy = (f64::from(tv2.pos_px[0]) - f64::from(tv1.pos_px[0])) * inv_area;
    let dw1_dy = (f64::from(tv0.pos_px[0]) - f64::from(tv2.pos_px[0])) * inv_area;
    let dw2_dy = (f64::from(tv1.pos_px[0]) - f64::from(tv0.pos_px[0])) * inv_area;

    let start_p = [f64::from(x0) + 0.5, f64::from(y0) + 0.5];
    let mut w0_row = edge_fn_f64(tv1.pos_px, tv2.pos_px, start_p) * inv_area;
    let mut w1_row = edge_fn_f64(tv2.pos_px, tv0.pos_px, start_p) * inv_area;
    let mut w2_row = edge_fn_f64(tv0.pos_px, tv1.pos_px, start_p) * inv_area;

    let const_color = tv0.color_pm == tv1.color_pm && tv1.color_pm == tv2.color_pm;
    let const_uv = ctx.texture.is_none() || (tv0.uv == tv1.uv && tv1.uv == tv2.uv);

    // Fast path 1: solid-color triangle (UI panels, backgrounds, borders, solid shapes).
    if const_color && const_uv {
        let tex_pm = ctx.texture.map_or([1.0, 1.0, 1.0, 1.0], |tex| tex.sample(tv0.uv[0], tv0.uv[1]));
        let src = pm_f32_to_u8([tv0.color_pm[0] * tex_pm[0], tv0.color_pm[1] * tex_pm[1], tv0.color_pm[2] * tex_pm[2], tv0.color_pm[3] * tex_pm[3]]);
        if src[3] == 0 {
            return;
        }
        let opaque = src[3] == 255;
        let inv_a = 255 - src[3];
        for py in y0..y1 {
            if let Some((sx0, sx1)) = clip_scanline_span(x0, x1, [w0_row, w1_row, w2_row], [dw0_dx, dw1_dx, dw2_dx], top_left)
                && let (Ok(uy), Ok(ux0), Ok(ux1)) = (usize::try_from(py), usize::try_from(sx0), usize::try_from(sx1))
            {
                let row_offset = uy * ctx.fb_w;
                if let Some(span) = buf.get_mut(row_offset + ux0..row_offset + ux1) {
                    if opaque {
                        span.fill(src);
                    } else {
                        for dst in span {
                            dst[0] = src[0].saturating_add(mul_div_255(dst[0], inv_a));
                            dst[1] = src[1].saturating_add(mul_div_255(dst[1], inv_a));
                            dst[2] = src[2].saturating_add(mul_div_255(dst[2], inv_a));
                            dst[3] = src[3].saturating_add(mul_div_255(dst[3], inv_a));
                        }
                    }
                }
            }
            w0_row += dw0_dy;
            w1_row += dw1_dy;
            w2_row += dw2_dy;
        }
        return;
    }

    #[allow(clippy::cast_possible_truncation)]
    let (dw0_dx_f, dw1_dx_f, dw2_dx_f) = (dw0_dx as f32, dw1_dx as f32, dw2_dx as f32);

    // Fast path 2: textured triangle with constant vertex color (canvas quads, font glyphs).
    if const_color && let Some(tex) = ctx.texture {
        let vc = tv0.color_pm;
        let white_tint = vc == [1.0, 1.0, 1.0, 1.0];
        let tint_u8 = pm_f32_to_u8(vc);
        let du_dx = dw0_dx_f * tv0.uv[0] + dw1_dx_f * tv1.uv[0] + dw2_dx_f * tv2.uv[0];
        let dv_dx = dw0_dx_f * tv0.uv[1] + dw1_dx_f * tv1.uv[1] + dw2_dx_f * tv2.uv[1];
        let axis_aligned_clamp = dv_dx.abs() < 1e-6
            && matches!(tex.options.wrap_mode, egui::TextureWrapMode::ClampToEdge)
            && tex.width > 0
            && tex.height > 0
            && !tex.pixels.is_empty();
        for py in y0..y1 {
            if let Some((sx0, sx1)) = clip_scanline_span(x0, x1, [w0_row, w1_row, w2_row], [dw0_dx, dw1_dx, dw2_dx], top_left)
                && let (Ok(uy), Ok(ux0), Ok(ux1)) = (usize::try_from(py), usize::try_from(sx0), usize::try_from(sx1))
            {
                let dx_start = f64::from(sx0 - x0);
                #[allow(clippy::cast_possible_truncation)]
                let w0 = (w0_row + dx_start * dw0_dx).max(0.0) as f32;
                #[allow(clippy::cast_possible_truncation)]
                let w1 = (w1_row + dx_start * dw1_dx).max(0.0) as f32;
                #[allow(clippy::cast_possible_truncation)]
                let w2 = (w2_row + dx_start * dw2_dx).max(0.0) as f32;
                let sum = (w0 + w1 + w2).max(1e-6);
                let inv_sum = 1.0 / sum;
                let mut u = (w0 * tv0.uv[0] + w1 * tv1.uv[0] + w2 * tv2.uv[0]) * inv_sum;
                let mut v = (w0 * tv0.uv[1] + w1 * tv1.uv[1] + w2 * tv2.uv[1]) * inv_sum;
                let row_offset = uy * ctx.fb_w;
                if let Some(span) = buf.get_mut(row_offset + ux0..row_offset + ux1) {
                    if axis_aligned_clamp && white_tint {
                        rasterize_axis_aligned_white_tex_span(span, tex, u, du_dx, v);
                    } else if axis_aligned_clamp {
                        rasterize_axis_aligned_tinted_tex_span(span, tex, u, du_dx, v, tint_u8);
                    } else if white_tint {
                        for dst in span {
                            let tex_pm = tex.sample(u, v);
                            blend_pm_over_u8(dst, pm_f32_to_u8(tex_pm));
                            u += du_dx;
                            v += dv_dx;
                        }
                    } else {
                        for dst in span {
                            let tex_pm = tex.sample(u, v);
                            if tex_pm[3] > 0.0 {
                                let src = pm_f32_to_u8([vc[0] * tex_pm[0], vc[1] * tex_pm[1], vc[2] * tex_pm[2], vc[3] * tex_pm[3]]);
                                blend_pm_over_u8(dst, src);
                            }
                            u += du_dx;
                            v += dv_dx;
                        }
                    }
                }
            }
            w0_row += dw0_dy;
            w1_row += dw1_dy;
            w2_row += dw2_dy;
        }
        return;
    }

    // Fast path 3: per-vertex color interpolation with constant UV (shadows, gradients, AA feathers).
    if const_uv {
        let tex_pm = ctx.texture.map_or([1.0, 1.0, 1.0, 1.0], |tex| tex.sample(tv0.uv[0], tv0.uv[1]));
        if tex_pm[3] <= 0.0 {
            return;
        }
        let c0 = [
            tv0.color_pm[0] * tex_pm[0] * 255.0,
            tv0.color_pm[1] * tex_pm[1] * 255.0,
            tv0.color_pm[2] * tex_pm[2] * 255.0,
            tv0.color_pm[3] * tex_pm[3] * 255.0,
        ];
        let c1 = [
            tv1.color_pm[0] * tex_pm[0] * 255.0,
            tv1.color_pm[1] * tex_pm[1] * 255.0,
            tv1.color_pm[2] * tex_pm[2] * 255.0,
            tv1.color_pm[3] * tex_pm[3] * 255.0,
        ];
        let c2 = [
            tv2.color_pm[0] * tex_pm[0] * 255.0,
            tv2.color_pm[1] * tex_pm[1] * 255.0,
            tv2.color_pm[2] * tex_pm[2] * 255.0,
            tv2.color_pm[3] * tex_pm[3] * 255.0,
        ];
        let dr_dx = dw0_dx_f * c0[0] + dw1_dx_f * c1[0] + dw2_dx_f * c2[0];
        let dg_dx = dw0_dx_f * c0[1] + dw1_dx_f * c1[1] + dw2_dx_f * c2[1];
        let db_dx = dw0_dx_f * c0[2] + dw1_dx_f * c1[2] + dw2_dx_f * c2[2];
        let da_dx = dw0_dx_f * c0[3] + dw1_dx_f * c1[3] + dw2_dx_f * c2[3];
        for py in y0..y1 {
            if let Some((sx0, sx1)) = clip_scanline_span(x0, x1, [w0_row, w1_row, w2_row], [dw0_dx, dw1_dx, dw2_dx], top_left)
                && let (Ok(uy), Ok(ux0), Ok(ux1)) = (usize::try_from(py), usize::try_from(sx0), usize::try_from(sx1))
            {
                let dx_start = f64::from(sx0 - x0);
                #[allow(clippy::cast_possible_truncation)]
                let w0 = (w0_row + dx_start * dw0_dx).max(0.0) as f32;
                #[allow(clippy::cast_possible_truncation)]
                let w1 = (w1_row + dx_start * dw1_dx).max(0.0) as f32;
                #[allow(clippy::cast_possible_truncation)]
                let w2 = (w2_row + dx_start * dw2_dx).max(0.0) as f32;
                let inv_sum = 1.0 / (w0 + w1 + w2).max(1e-6);
                let b0 = w0 * inv_sum;
                let b1 = w1 * inv_sum;
                let b2 = w2 * inv_sum;
                let mut r = b0 * c0[0] + b1 * c1[0] + b2 * c2[0];
                let mut g = b0 * c0[1] + b1 * c1[1] + b2 * c2[1];
                let mut b = b0 * c0[2] + b1 * c1[2] + b2 * c2[2];
                let mut a = b0 * c0[3] + b1 * c1[3] + b2 * c2[3];
                let row_offset = uy * ctx.fb_w;
                if let Some(span) = buf.get_mut(row_offset + ux0..row_offset + ux1) {
                    for dst in span {
                        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                        let sa = (a + 0.5).clamp_or_lo(0.0, 255.0) as u8;
                        if sa > 0 {
                            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
                            let src = [
                                (r + 0.5).clamp_or_lo(0.0, 255.0) as u8,
                                (g + 0.5).clamp_or_lo(0.0, 255.0) as u8,
                                (b + 0.5).clamp_or_lo(0.0, 255.0) as u8,
                                sa,
                            ];
                            blend_pm_over_u8(dst, src);
                        }
                        r += dr_dx;
                        g += dg_dx;
                        b += db_dx;
                        a += da_dx;
                    }
                }
            }
            w0_row += dw0_dy;
            w1_row += dw1_dy;
            w2_row += dw2_dy;
        }
        return;
    }

    // General path: per-vertex color interpolation with varying UV.
    for py in y0..y1 {
        if let Some((sx0, sx1)) = clip_scanline_span(x0, x1, [w0_row, w1_row, w2_row], [dw0_dx, dw1_dx, dw2_dx], top_left)
            && let (Ok(uy), Ok(ux0), Ok(ux1)) = (usize::try_from(py), usize::try_from(sx0), usize::try_from(sx1))
        {
            let dx_start = f64::from(sx0 - x0);
            #[allow(clippy::cast_possible_truncation)]
            let mut w0 = (w0_row + dx_start * dw0_dx) as f32;
            #[allow(clippy::cast_possible_truncation)]
            let mut w1 = (w1_row + dx_start * dw1_dx) as f32;
            #[allow(clippy::cast_possible_truncation)]
            let mut w2 = (w2_row + dx_start * dw2_dx) as f32;
            let row_offset = uy * ctx.fb_w;
            if let Some(span) = buf.get_mut(row_offset + ux0..row_offset + ux1) {
                for dst in span {
                    let c0 = w0.max(0.0);
                    let c1 = w1.max(0.0);
                    let c2 = w2.max(0.0);
                    let inv_sum = 1.0 / (c0 + c1 + c2).max(1e-6);
                    let b0 = c0 * inv_sum;
                    let b1 = c1 * inv_sum;
                    let b2 = c2 * inv_sum;

                    let tex_pm = ctx.texture.map_or([1.0, 1.0, 1.0, 1.0], |tex| {
                        let u = b0 * tv0.uv[0] + b1 * tv1.uv[0] + b2 * tv2.uv[0];
                        let v = b0 * tv0.uv[1] + b1 * tv1.uv[1] + b2 * tv2.uv[1];
                        tex.sample(u, v)
                    });
                    let vert_r = b0 * tv0.color_pm[0] + b1 * tv1.color_pm[0] + b2 * tv2.color_pm[0];
                    let vert_g = b0 * tv0.color_pm[1] + b1 * tv1.color_pm[1] + b2 * tv2.color_pm[1];
                    let vert_b = b0 * tv0.color_pm[2] + b1 * tv1.color_pm[2] + b2 * tv2.color_pm[2];
                    let vert_a = b0 * tv0.color_pm[3] + b1 * tv1.color_pm[3] + b2 * tv2.color_pm[3];
                    let src = pm_f32_to_u8([vert_r * tex_pm[0], vert_g * tex_pm[1], vert_b * tex_pm[2], vert_a * tex_pm[3]]);
                    blend_pm_over_u8(dst, src);
                    w0 += dw0_dx_f;
                    w1 += dw1_dx_f;
                    w2 += dw2_dx_f;
                }
            }
        }
        w0_row += dw0_dy;
        w1_row += dw1_dy;
        w2_row += dw2_dy;
    }
}

fn unpremultiply_rgba_in_place(buf: &mut [[u8; 4]]) {
    for px in buf {
        let [pr, pg, pb, pa] = *px;
        if pa == 255 {
            continue;
        }
        if pa == 0 {
            *px = [0, 0, 0, 0];
        } else {
            let a = u16::from(pa);
            #[allow(clippy::cast_possible_truncation)]
            let r = ((u16::from(pr) * 255 + a / 2) / a).min(255) as u8;
            #[allow(clippy::cast_possible_truncation)]
            let g = ((u16::from(pg) * 255 + a / 2) / a).min(255) as u8;
            #[allow(clippy::cast_possible_truncation)]
            let b = ((u16::from(pb) * 255 + a / 2) / a).min(255) as u8;
            *px = [r, g, b, pa];
        }
    }
}

fn logical_rect_to_pixel_crop(rect_pt: egui::Rect, ppp: f32, img_w: u32, img_h: u32) -> Result<(u32, u32, u32, u32), RenderError> {
    if !rect_pt.is_positive() {
        return Err(RenderError::InvalidTarget { message: String::from("screenshot region rect has zero area") });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let x0 = ((rect_pt.min.x * ppp).floor().max(0.0) as u32).min(img_w);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let y0 = ((rect_pt.min.y * ppp).floor().max(0.0) as u32).min(img_h);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let x1 = ((rect_pt.max.x * ppp).ceil().max(0.0) as u32).min(img_w);
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, clippy::cast_precision_loss)]
    let y1 = ((rect_pt.max.y * ppp).ceil().max(0.0) as u32).min(img_h);
    let w = x1.saturating_sub(x0);
    let h = y1.saturating_sub(y0);
    if w == 0 || h == 0 {
        return Err(RenderError::InvalidTarget { message: String::from("cropped screenshot region lies outside rendered framebuffer") });
    }
    Ok((x0, y0, w, h))
}

/// Crop a straight-RGBA [`RasterImage`] to an explicit sub-rectangle in physical pixels.
///
/// # Errors
/// Returns [`RenderError::InvalidTarget`] when the crop rectangle is empty or out of bounds.
pub fn crop_raster_rgba(image: &RasterImage, x: u32, y: u32, w: u32, h: u32) -> Result<RasterImage, RenderError> {
    if w == 0 || h == 0 || x.saturating_add(w) > image.width_px || y.saturating_add(h) > image.height_px {
        return Err(RenderError::InvalidTarget {
            message: format!("crop rectangle ({x}, {y}, {w}x{h}) exceeds image {}x{}", image.width_px, image.height_px),
        });
    }
    let src_w =
        usize::try_from(image.width_px).map_err(|_| RenderError::InvalidTarget { message: String::from("source image width exceeds usize") })?;
    let src_h =
        usize::try_from(image.height_px).map_err(|_| RenderError::InvalidTarget { message: String::from("source image height exceeds usize") })?;
    let expected_src_bytes = src_w
        .checked_mul(src_h)
        .and_then(|px| px.checked_mul(4))
        .ok_or_else(|| RenderError::InvalidTarget { message: String::from("source image byte size overflows usize") })?;
    if image.rgba.len() < expected_src_bytes {
        return Err(RenderError::InvalidTarget {
            message: format!(
                "source RGBA buffer truncated ({} bytes < expected {expected_src_bytes} bytes for {}x{})",
                image.rgba.len(),
                image.width_px,
                image.height_px
            ),
        });
    }
    let src_stride = src_w.checked_mul(4).ok_or_else(|| RenderError::InvalidTarget { message: String::from("source stride overflows usize") })?;
    let dst_w = usize::try_from(w).map_err(|_| RenderError::InvalidTarget { message: String::from("crop width exceeds usize") })?;
    let dst_h = usize::try_from(h).map_err(|_| RenderError::InvalidTarget { message: String::from("crop height exceeds usize") })?;
    let row_bytes = dst_w.checked_mul(4).ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop row bytes overflow usize") })?;
    let dst_bytes = dst_h
        .checked_mul(row_bytes)
        .ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop output buffer size overflows usize") })?;
    let mut rgba = Vec::with_capacity(dst_bytes);
    let x_off = usize::try_from(x)
        .ok()
        .and_then(|v| v.checked_mul(4))
        .ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop x offset overflows usize") })?;
    let y_base = usize::try_from(y).map_err(|_| RenderError::InvalidTarget { message: String::from("crop y offset exceeds usize") })?;
    for row in 0..dst_h {
        let start = y_base
            .checked_add(row)
            .and_then(|sy| sy.checked_mul(src_stride))
            .and_then(|off| off.checked_add(x_off))
            .ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop row offset overflows usize") })?;
        let end = start.checked_add(row_bytes).ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop row end overflows usize") })?;
        let row_slice = image
            .rgba
            .get(start..end)
            .ok_or_else(|| RenderError::InvalidTarget { message: String::from("crop rectangle row exceeds source buffer") })?;
        rgba.extend_from_slice(row_slice);
    }
    Ok(RasterImage { width_px: w, height_px: h, dpi: image.dpi, rgba })
}

impl EguiSoftwareRasterizer {
    /// Construct an empty software rasterizer with no uploaded textures.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Number of active uploaded `egui` textures tracked by this rasterizer.
    #[must_use]
    pub fn texture_count(&self) -> usize {
        self.textures.len()
    }

    /// Upload and patch all entries from `textures_delta.set`. Call prior to rasterizing frame primitives.
    pub fn apply_textures_set(&mut self, delta: &egui::TexturesDelta) {
        for (id, deltas) in &delta.set {
            for image_delta in deltas {
                let patch = TextureSurface::from_image_data(&image_delta.image, image_delta.options);
                if let Some(pos) = image_delta.pos
                    && let Some(existing) = self.textures.get_mut(id)
                {
                    existing.blit_subrect(pos, &patch);
                } else {
                    self.textures.insert(*id, patch);
                }
            }
        }
    }

    /// Release all texture entries scheduled in `textures_delta.free` after rasterizing a frame.
    pub fn free_textures(&mut self, delta: &egui::TexturesDelta) {
        for id in &delta.free {
            self.textures.remove(id);
        }
    }

    /// Rasterize `clipped_primitives` into a straight-RGBA [`RasterImage`] of exact dimensions `target`.
    ///
    /// # Errors
    /// Returns [`RenderError::InvalidTarget`] when `target` dimensions or `pixels_per_point` are invalid.
    pub fn rasterize_tessellated(
        &self,
        clipped_primitives: &[egui::ClippedPrimitive],
        target: RenderTargetSpec,
        pixels_per_point: f32,
        clear_color: egui::Color32,
    ) -> Result<RasterImage, RenderError> {
        if target.width_px == 0 || target.height_px == 0 {
            return Err(RenderError::InvalidTarget { message: String::from("raster target width and height must be positive") });
        }
        if !pixels_per_point.is_finite() || pixels_per_point <= 0.0 {
            return Err(RenderError::InvalidTarget { message: String::from("pixels_per_point must be finite and positive") });
        }
        let fb_w = usize::try_from(target.width_px).map_err(|_| RenderError::InvalidTarget { message: String::from("width overflow") })?;
        let fb_h = usize::try_from(target.height_px).map_err(|_| RenderError::InvalidTarget { message: String::from("height overflow") })?;
        let fb_w_i32 = i32::try_from(target.width_px).map_err(|_| RenderError::InvalidTarget { message: String::from("width overflow") })?;
        let fb_h_i32 = i32::try_from(target.height_px).map_err(|_| RenderError::InvalidTarget { message: String::from("height overflow") })?;

        let total_pixels = fb_w.checked_mul(fb_h).ok_or_else(|| RenderError::InvalidTarget { message: String::from("framebuffer size overflow") })?;
        let total_bytes =
            total_pixels.checked_mul(4).ok_or_else(|| RenderError::InvalidTarget { message: String::from("framebuffer byte size overflow") })?;
        let mut rgba = vec![0u8; total_bytes];
        let clear_px = clear_color.to_array();
        {
            let buf = rgba.as_chunks_mut::<4>().0;
            buf.fill(clear_px);
            for clipped in clipped_primitives {
                let Some(scissor) = ScissorBoxPx::from_clip_rect(clipped.clip_rect, pixels_per_point, fb_w_i32, fb_h_i32) else {
                    continue;
                };
                let egui::epaint::Primitive::Mesh(mesh) = &clipped.primitive else {
                    continue;
                };
                let texture = self.textures.get(&mesh.texture_id);
                let ctx = EdgeRasterContext { fb_w, scissor, texture };
                for &[i0, i1, i2] in mesh.indices.as_chunks::<3>().0 {
                    let Some(v0) = mesh.vertices.get(usize::try_from(i0).unwrap_or(usize::MAX)) else {
                        continue;
                    };
                    let Some(v1) = mesh.vertices.get(usize::try_from(i1).unwrap_or(usize::MAX)) else {
                        continue;
                    };
                    let Some(v2) = mesh.vertices.get(usize::try_from(i2).unwrap_or(usize::MAX)) else {
                        continue;
                    };
                    let tri = [
                        TriangleVertex::from_epaint(v0, pixels_per_point),
                        TriangleVertex::from_epaint(v1, pixels_per_point),
                        TriangleVertex::from_epaint(v2, pixels_per_point),
                    ];
                    rasterize_triangle(buf, ctx, tri);
                }
            }
            if clear_px[3] != 255 {
                unpremultiply_rgba_in_place(buf);
            }
        }
        Ok(RasterImage { width_px: target.width_px, height_px: target.height_px, dpi: target.dpi, rgba })
    }

    /// Upload and patch all entries from `textures_delta.set` and drain them so `TexturesDelta` can drop cleanly.
    pub fn consume_textures_set(&mut self, delta: &mut egui::TexturesDelta) {
        self.apply_textures_set(delta);
        delta.set.clear();
    }

    /// Release all texture entries scheduled in `textures_delta.free` and clear `free`.
    pub fn consume_textures_free(&mut self, delta: &mut egui::TexturesDelta) {
        self.free_textures(delta);
        delta.free.clear();
    }

    /// Apply `full_output.textures_delta` updates, tessellate `full_output.shapes`, rasterize at
    /// `target`, and crop to `region` returning a straight-RGBA [`RasterImage`].
    ///
    /// # Errors
    /// Returns [`RenderError`] if `target` is invalid or `region == Dialog` without an active dialog
    /// rect.
    pub fn render_egui_screenshot_rgba(
        &mut self,
        ctx: &egui::Context,
        full_output: &mut egui::FullOutput,
        target: RenderTargetSpec,
        region: ScreenshotRegionTarget,
        region_rects: EguiScreenshotRegions,
        clear_color: egui::Color32,
    ) -> Result<RasterImage, RenderError> {
        self.consume_textures_set(&mut full_output.textures_delta);
        let ppp = if full_output.pixels_per_point.is_finite() && full_output.pixels_per_point > 0.0 {
            full_output.pixels_per_point
        } else {
            pixels_per_point_for_dpi(target.dpi)
        };
        let clipped = ctx.tessellate(std::mem::take(&mut full_output.shapes), ppp);
        let full_img = self.rasterize_tessellated(&clipped, target, ppp, clear_color);
        self.consume_textures_free(&mut full_output.textures_delta);
        let full_img = full_img?;

        match region {
            ScreenshotRegionTarget::FullWindow => Ok(full_img),
            ScreenshotRegionTarget::Canvas => {
                let rect = region_rects
                    .canvas_rect_pt
                    .ok_or_else(|| RenderError::InvalidTarget { message: String::from("canvas screenshot region unavailable on current frame") })?;
                let (cx, cy, cw, ch) = logical_rect_to_pixel_crop(rect, ppp, full_img.width_px, full_img.height_px)?;
                crop_raster_rgba(&full_img, cx, cy, cw, ch)
            }
            ScreenshotRegionTarget::Dialog => {
                let rect = region_rects.dialog_rect_pt.ok_or_else(|| RenderError::InvalidTarget {
                    message: String::from("cannot capture `dialog` screenshot when no modal dialog is open"),
                })?;
                let (dx, dy, dw, dh) = logical_rect_to_pixel_crop(rect, ppp, full_img.width_px, full_img.height_px)?;
                crop_raster_rgba(&full_img, dx, dy, dw, dh)
            }
        }
    }

    /// Apply `full_output.textures_delta` updates, tessellate `full_output.shapes`, rasterize at
    /// `target`, crop to `region`, and encode an RGBA PNG (`(png_bytes, out_width_px, out_height_px)`).
    ///
    /// # Errors
    /// Returns [`RenderError`] if `target` is invalid, `region == Dialog` without an active dialog
    /// rect, or PNG encoding fails.
    pub fn render_egui_screenshot_png(
        &mut self,
        ctx: &egui::Context,
        full_output: &mut egui::FullOutput,
        target: RenderTargetSpec,
        region: ScreenshotRegionTarget,
        region_rects: EguiScreenshotRegions,
        clear_color: egui::Color32,
    ) -> Result<(Vec<u8>, u32, u32), RenderError> {
        let cropped = self.render_egui_screenshot_rgba(ctx, full_output, target, region, region_rects, clear_color)?;
        let out_w = cropped.width_px;
        let out_h = cropped.height_px;
        let png = encode_png(&cropped)?;
        Ok((png, out_w, out_h))
    }
}

/// Optional logical-point crop rectangles discovered during the settled `egui` layout pass.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct EguiScreenshotRegions {
    pub canvas_rect_pt: Option<egui::Rect>,
    pub dialog_rect_pt: Option<egui::Rect>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rasterizer_renders_solid_and_blended_rects_with_scissor_and_dpi() {
        let ctx = egui::Context::default();
        let raw = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(200.0, 120.0))),
            viewports: [(egui::ViewportId::ROOT, egui::ViewportInfo { native_pixels_per_point: Some(1.5), ..Default::default() })]
                .into_iter()
                .collect(),
            ..Default::default()
        };

        let mut modal_rect = None;
        let mut out = ctx.run_ui(raw, |ui| {
            let painter = ui.painter();
            painter.rect_filled(egui::Rect::from_min_size(egui::pos2(10.0, 10.0), egui::vec2(60.0, 40.0)), 0.0, egui::Color32::from_rgb(200, 40, 40));
            let mrect = egui::Rect::from_min_size(egui::pos2(30.0, 20.0), egui::vec2(80.0, 50.0));
            painter.rect_filled(mrect, 0.0, egui::Color32::from_rgba_unmultiplied(20, 40, 220, 128));
            modal_rect = Some(mrect);
            ui.label("CurveBook Rasterizer");
        });
        let saved_shapes = out.shapes.clone();

        let mut rast = EguiSoftwareRasterizer::new();
        let target = RenderTargetSpec { width_px: 300, height_px: 180, dpi: 144 };
        let (png, w, h) = rast
            .render_egui_screenshot_png(
                &ctx,
                &mut out,
                target,
                ScreenshotRegionTarget::FullWindow,
                EguiScreenshotRegions { canvas_rect_pt: None, dialog_rect_pt: modal_rect },
                egui::Color32::WHITE,
            )
            .expect("full_window screenshot should encode PNG");

        assert_eq!((w, h), (300, 180));
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));

        out.shapes = saved_shapes;
        let (dlg_png, dw, dh) = rast
            .render_egui_screenshot_png(
                &ctx,
                &mut out,
                target,
                ScreenshotRegionTarget::Dialog,
                EguiScreenshotRegions { canvas_rect_pt: None, dialog_rect_pt: modal_rect },
                egui::Color32::WHITE,
            )
            .expect("dialog crop should succeed");
        assert_eq!((dw, dh), (120, 75));
        assert!(dlg_png.starts_with(b"\x89PNG\r\n\x1a\n"));
    }

    #[test]
    fn rasterizer_handles_color_texture_subrect_delta_and_dialog_error() {
        let mut rast = EguiSoftwareRasterizer::new();
        let tex_id = egui::TextureId::User(7);
        let base_img = egui::ColorImage::filled([4, 4], egui::Color32::from_rgb(10, 20, 30));
        let mut set_delta = egui::TexturesDelta::default();
        set_delta.set.insert(tex_id, [egui::epaint::ImageDelta::full(base_img, egui::TextureOptions::NEAREST)].into_iter().collect());
        rast.consume_textures_set(&mut set_delta);
        assert_eq!(rast.texture_count(), 1);

        let patch_img = egui::ColorImage::filled([2, 2], egui::Color32::from_rgb(200, 210, 220));
        let mut patch_delta = egui::TexturesDelta::default();
        patch_delta.set.insert(tex_id, [egui::epaint::ImageDelta::partial([1, 1], patch_img, egui::TextureOptions::NEAREST)].into_iter().collect());
        rast.consume_textures_set(&mut patch_delta);

        let mut mesh = egui::epaint::Mesh::with_texture(tex_id);
        mesh.add_rect_with_uv(
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(4.0, 4.0)),
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
            egui::Color32::WHITE,
        );
        let clipped = [egui::ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: egui::epaint::Primitive::Mesh(mesh) }];
        let img = rast
            .rasterize_tessellated(&clipped, RenderTargetSpec { width_px: 4, height_px: 4, dpi: 96 }, 1.0, egui::Color32::BLACK)
            .expect("mesh rasterization");
        // Top-left pixel `(0,0)` stays `[10, 20, 30, 255]`, patched pixel `(1,1)` is `[200, 210, 220, 255]`.
        assert_eq!(&img.rgba[0..4], &[10, 20, 30, 255]);
        let idx11 = (4 + 1) * 4;
        assert_eq!(&img.rgba[idx11..idx11 + 4], &[200, 210, 220, 255]);

        let mut free_delta = egui::TexturesDelta::default();
        free_delta.free.insert(tex_id);
        rast.consume_textures_free(&mut free_delta);
        assert_eq!(rast.texture_count(), 0);
    }

    #[test]
    fn translucent_quad_has_zero_diagonal_seam_or_gap_pixels() {
        let rast = EguiSoftwareRasterizer::new();
        let (w, h) = (320u32, 200u32);
        let mut mesh = egui::epaint::Mesh::default();
        mesh.add_colored_rect(
            egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(w as f32, h as f32)),
            egui::Color32::from_rgba_unmultiplied(16, 16, 16, 128),
        );
        let clipped = [egui::ClippedPrimitive { clip_rect: egui::Rect::EVERYTHING, primitive: egui::epaint::Primitive::Mesh(mesh) }];
        let img = rast
            .rasterize_tessellated(&clipped, RenderTargetSpec { width_px: w, height_px: h, dpi: 96 }, 1.0, egui::Color32::WHITE)
            .expect("translucent quad rasterization");
        let expected = &img.rgba[0..4];
        assert!(expected[0] > 100 && expected[0] < 200, "scrim should blend midway over white, got {expected:?}");
        let (pixels, rem) = img.rgba.as_chunks::<4>();
        assert!(rem.is_empty(), "RGBA buffer length must be a multiple of 4");
        for (i, px) in pixels.iter().enumerate() {
            assert_eq!(px.as_slice(), expected, "pixel {i} diverged from uniform scrim blend (diagonal seam or gap)");
        }
    }
}
