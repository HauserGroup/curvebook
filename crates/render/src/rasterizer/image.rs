use curvebook_chart::{RectPt, SceneRasterImage};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;

use super::{ClipRectPx, RasterImage, blend_pixel_slice, clamp_u8};

pub(crate) fn render_raster_image_with_bounds(img: &mut RasterImage, prim: &SceneRasterImage, bounds: RectPt, sx: f64, sy: f64, clip: ClipRectPx) {
    let (src_w, src_h) = prim.pixel_size;
    let Some(expected_len) = (src_w as usize).checked_mul(src_h as usize).and_then(|p| p.checked_mul(4)) else {
        return;
    };
    if src_w == 0
        || src_h == 0
        || prim.rgba.len() != expected_len
        || clip.is_empty()
        || !sx.is_finite()
        || !sy.is_finite()
        || sx <= 0.0
        || sy <= 0.0
        || !prim.rotation_deg.is_finite()
    {
        return;
    }
    if !bounds.x.is_finite()
        || !bounds.y.is_finite()
        || !bounds.width.is_finite()
        || !bounds.height.is_finite()
        || bounds.width <= 0.0
        || bounds.height <= 0.0
        || !bounds.right().is_finite()
        || !bounds.bottom().is_finite()
    {
        return;
    }
    let Some(vis_doc) = prim.crop.visible_rect(curvebook_doc::RectPt::from(bounds)) else {
        return;
    };

    let vis = RectPt::from(vis_doc);
    if !vis.x.is_finite()
        || !vis.y.is_finite()
        || !vis.width.is_finite()
        || !vis.height.is_finite()
        || vis.width <= 0.0
        || vis.height <= 0.0
        || !vis.right().is_finite()
        || !vis.bottom().is_finite()
    {
        return;
    }
    let cx = bounds.x + 0.5 * bounds.width;
    let cy = bounds.y + 0.5 * bounds.height;
    let inv_w = f64::from(src_w) / bounds.width;
    let inv_h = f64::from(src_h) / bounds.height;
    if !cx.is_finite() || !cy.is_finite() || !inv_w.is_finite() || !inv_h.is_finite() {
        return;
    }
    let aabb = crate::rotated_cropped_aabb_pt(bounds, vis, prim.rotation_deg);
    if !aabb.x.is_finite() || !aabb.y.is_finite() || !aabb.right().is_finite() || !aabb.bottom().is_finite() {
        return;
    }
    let (sin_t, cos_t) = prim.rotation_deg.to_radians().sin_cos();

    let min_px = aabb.x * sx;
    let max_px = aabb.right() * sx;
    let min_py = aabb.y * sy;
    let max_py = aabb.bottom() * sy;
    if min_px.is_nan() || max_px.is_nan() || min_py.is_nan() || max_py.is_nan() {
        return;
    }

    let x_lo = (min_px.max(clip.min_x).floor() as i64).clamp_or_lo(0, i64::from(img.width_px)) as u32;
    let x_hi = (max_px.min(clip.max_x).ceil() as i64).clamp_or_lo(0, i64::from(img.width_px)) as u32;
    let y_lo = (min_py.max(clip.min_y).floor() as i64).clamp_or_lo(0, i64::from(img.height_px)) as u32;
    let y_hi = (max_py.min(clip.max_y).ceil() as i64).clamp_or_lo(0, i64::from(img.height_px)) as u32;
    if x_lo >= x_hi || y_lo >= y_hi {
        return;
    }

    let dst_w = img.width_px as usize;

    for py in y_lo..y_hi {
        let py_center = f64::from(py) + 0.5;
        if py_center < clip.min_y || py_center >= clip.max_y {
            continue;
        }
        let sy_pt = py_center / sy;
        for px in x_lo..x_hi {
            let px_center = f64::from(px) + 0.5;
            if px_center < clip.min_x || px_center >= clip.max_x {
                continue;
            }
            let sx_pt = px_center / sx;
            let dx = sx_pt - cx;
            let dy = sy_pt - cy;
            let ux = cx + dx * cos_t + dy * sin_t;
            let uy = cy - dx * sin_t + dy * cos_t;
            if !(ux >= vis.x && ux <= vis.right() && uy >= vis.y && uy <= vis.bottom()) {
                continue;
            }
            let u = ((ux - bounds.x) * inv_w - 0.5).clamp_or_lo(0.0, f64::from(src_w - 1));
            let v = ((uy - bounds.y) * inv_h - 0.5).clamp_or_lo(0.0, f64::from(src_h - 1));
            let sampled = sample_bilinear_rgba(&prim.rgba, src_w, src_h, u, v);
            let dst_idx = ((py as usize) * dst_w + (px as usize)) * 4;
            if let Some(dst_px) = img.rgba.get_mut(dst_idx..dst_idx + 4) {
                blend_pixel_slice(dst_px, sampled, 1.0);
            }
        }
    }
}

#[inline]
#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn sample_bilinear_rgba(rgba: &[u8], w: u32, h: u32, u: f64, v: f64) -> Rgba8 {
    let x0 = (u.floor() as u32).min(w - 1);
    let y0 = (v.floor() as u32).min(h - 1);
    let x1 = (x0 + 1).min(w - 1);
    let y1 = (y0 + 1).min(h - 1);
    let fx = (u - f64::from(x0)).clamp_or_lo(0.0, 1.0);
    let fy = (v - f64::from(y0)).clamp_or_lo(0.0, 1.0);

    let w00 = (1.0 - fx) * (1.0 - fy);
    let w10 = fx * (1.0 - fy);
    let w01 = (1.0 - fx) * fy;
    let w11 = fx * fy;

    let load = |x: u32, y: u32| -> (f64, f64, f64, f64) {
        let idx = ((y as usize) * (w as usize) + (x as usize)) * 4;
        let Some(&[r, g, b, a_byte]) = rgba.get(idx..idx + 4) else {
            return (0.0, 0.0, 0.0, 0.0);
        };
        let a = f64::from(a_byte);
        (f64::from(r) * a, f64::from(g) * a, f64::from(b) * a, a)
    };
    let (r00, g00, b00, a00) = load(x0, y0);
    let (r10, g10, b10, a10) = load(x1, y0);
    let (r01, g01, b01, a01) = load(x0, y1);
    let (r11, g11, b11, a11) = load(x1, y1);

    let a = a00 * w00 + a10 * w10 + a01 * w01 + a11 * w11;
    if a <= 1e-9 {
        return Rgba8::TRANSPARENT;
    }
    let r = (r00 * w00 + r10 * w10 + r01 * w01 + r11 * w11) / a;
    let g = (g00 * w00 + g10 * w10 + g01 * w01 + g11 * w11) / a;
    let b = (b00 * w00 + b10 * w10 + b01 * w01 + b11 * w11) / a;
    Rgba8::rgba(clamp_u8(r), clamp_u8(g), clamp_u8(b), clamp_u8(a))
}
