//! Pure-pan viewport pixel reuse for the background raster worker (`CB-1206`).

use std::sync::Arc;

use curvebook_chart::ChartScene;
use curvebook_doc::SheetId;
use curvebook_palette::CanvasPreviewFilter;
use curvebook_render::{RasterImage, SceneRenderer};

/// Maximum pixel buffer bytes kept per slot on the background worker for pure-pan pixel reuse.
const MAX_KEPT_FRAME_BYTES: usize = 64 << 20;

/// Tolerance in device pixels for classifying a translation delta as a whole-pixel pan.
const WHOLE_PIXEL_TOL: f64 = 1e-6;

/// Last rendered viewport frame held by the background worker for pure-pan pixel reuse.
pub(in super::super) struct KeptViewportFrame {
    pub(in super::super) sheet_id: SheetId,
    pub(in super::super) mutation_seq: u64,
    pub(in super::super) filter: CanvasPreviewFilter,
    pub(in super::super) width_px: u32,
    pub(in super::super) height_px: u32,
    pub(in super::super) view_affine: [f64; 6],
    pub(in super::super) image: Arc<RasterImage>,
}

/// Parameters for [`render_viewport_with_pan_reuse`].
pub(in super::super) struct ViewportPanRenderReq<'a> {
    pub(in super::super) sheet_id: &'a SheetId,
    pub(in super::super) mutation_seq: u64,
    pub(in super::super) scene: &'a ChartScene,
    pub(in super::super) width_px: u32,
    pub(in super::super) height_px: u32,
    pub(in super::super) view_affine: [f64; 6],
    pub(in super::super) filter: CanvasPreviewFilter,
    pub(in super::super) may_copy: bool,
}

/// Return whole-pixel translation delta `(dx, dy)` when `prev_affine` and `next_affine` share
/// identical linear terms (`[0..4]`) and differ only by whole device pixels.
pub(in super::super) fn whole_pixel_pan_delta(prev_affine: [f64; 6], next_affine: [f64; 6]) -> Option<(i64, i64)> {
    if prev_affine[0] != next_affine[0] || prev_affine[1] != next_affine[1] || prev_affine[2] != next_affine[2] || prev_affine[3] != next_affine[3] {
        return None;
    }
    let dx = next_affine[4] - prev_affine[4];
    let dy = next_affine[5] - prev_affine[5];
    let to_whole = |d: f64| -> Option<i64> {
        if !d.is_finite() || (d - d.round()).abs() > WHOLE_PIXEL_TOL || d.abs() >= f64::from(u16::MAX) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation)]
        Some(d.round() as i64)
    };
    let (ix, iy) = (to_whole(dx)?, to_whole(dy)?);
    if ix == 0 && iy == 0 { None } else { Some((ix, iy)) }
}

/// Compute newly exposed `[x0, y0, x1, y1]` strips for a viewport of size `(w, h)` shifted by
/// `(dx, dy)` device pixels. Returns `None` when exposed area exceeds half the viewport.
pub(in super::super) fn exposed_pan_strips(w: u32, h: u32, (dx, dy): (i64, i64)) -> Option<Vec<[u32; 4]>> {
    if w == 0 || h == 0 {
        return None;
    }
    let span = |d: i64, n: u32| -> Option<(u32, u32)> {
        let len = u32::try_from(d.unsigned_abs()).ok()?.min(n);
        if len == 0 {
            return None;
        }
        Some(if d > 0 { (0, len) } else { (n.saturating_sub(len), n) })
    };
    let mut parts = Vec::with_capacity(2);
    if dx != 0 {
        let (x0, x1) = span(dx, w)?;
        parts.push([x0, 0, x1, h]);
    }
    if dy != 0 {
        let (y0, y1) = span(dy, h)?;
        parts.push([0, y0, w, y1]);
    }
    if parts.is_empty() {
        return None;
    }
    let exposed_area: u64 =
        parts.iter().map(|[x0, y0, x1, y1]| u64::from(x1.saturating_sub(*x0)).saturating_mul(u64::from(y1.saturating_sub(*y0)))).sum();
    let total_area = u64::from(w).saturating_mul(u64::from(h));
    (exposed_area.saturating_mul(2) <= total_area).then_some(parts)
}

/// Shift straight-alpha RGBA8 pixels of a `w x h` buffer in place by `(dx, dy)` device pixels
/// using `copy_within` (`CB-1206`). Newly exposed regions are zeroed (`[0, 0, 0, 0]`).
pub(in super::super) fn shift_rgba_pixels_in_place(rgba: &mut [u8], w: u32, h: u32, (dx, dy): (i64, i64)) {
    let total_bytes = (w as usize).saturating_mul(h as usize).saturating_mul(4);
    if rgba.len() != total_bytes || w == 0 || h == 0 {
        rgba.fill(0);
        return;
    }
    let wi = i64::from(w);
    let hi = i64::from(h);
    let x0 = dx.max(0);
    let x1 = (wi + dx).min(wi);
    let y0 = dy.max(0);
    let y1 = (hi + dy).min(hi);
    if x1 <= x0 || y1 <= y0 {
        rgba.fill(0);
        return;
    }
    let stride = (w as usize).saturating_mul(4);
    let copy_bytes = ((x1 - x0) as usize).saturating_mul(4);
    let shift_row = |buf: &mut [u8], y: i64| {
        let src_y = (y - dy) as usize;
        let src_x = (x0 - dx) as usize;
        let dst_y = y as usize;
        let dst_x = x0 as usize;
        let src_off = src_y.saturating_mul(stride).saturating_add(src_x.saturating_mul(4));
        let dst_off = dst_y.saturating_mul(stride).saturating_add(dst_x.saturating_mul(4));
        if src_off.saturating_add(copy_bytes) <= buf.len() && dst_off.saturating_add(copy_bytes) <= buf.len() {
            buf.copy_within(src_off..src_off + copy_bytes, dst_off);
        }
        // Zero exposed left/right margin on this row.
        let row_start = dst_y.saturating_mul(stride);
        if dst_x > 0
            && let Some(left) = buf.get_mut(row_start..row_start.saturating_add(dst_x.saturating_mul(4)))
        {
            left.fill(0);
        }
        let right_start = dst_off.saturating_add(copy_bytes);
        let row_end = row_start.saturating_add(stride);
        if right_start < row_end
            && let Some(right) = buf.get_mut(right_start..row_end)
        {
            right.fill(0);
        }
    };
    if dy > 0 {
        for y in (y0..y1).rev() {
            shift_row(rgba, y);
        }
    } else {
        for y in y0..y1 {
            shift_row(rgba, y);
        }
    }
    // Zero exposed top/bottom rows.
    if y0 > 0
        && let Some(top) = rgba.get_mut(0..(y0 as usize).saturating_mul(stride))
    {
        top.fill(0);
    }
    if y1 < hi
        && let Some(bottom) = rgba.get_mut((y1 as usize).saturating_mul(stride)..total_bytes)
    {
        bottom.fill(0);
    }
}

/// Render a viewport frame, reusing overlapping pixels from `kept` in place when `req.may_copy` is
/// enabled and only a whole-pixel pan occurred with identical scale, scene revision, and filter.
///
/// Returns `Some((image, reused_pixels))` on success (`CB-1206`: zero full-frame clones).
pub(in super::super) fn render_viewport_with_pan_reuse(
    renderer: &mut SceneRenderer,
    kept: &mut Option<KeptViewportFrame>,
    req: &ViewportPanRenderReq<'_>,
) -> Option<(Arc<RasterImage>, bool)> {
    let pan_plan = if req.may_copy
        && let Some(prev) = kept.as_ref()
        && prev.sheet_id == *req.sheet_id
        && prev.mutation_seq == req.mutation_seq
        && prev.filter == req.filter
        && prev.width_px == req.width_px
        && prev.height_px == req.height_px
        && let Some(pan) = whole_pixel_pan_delta(prev.view_affine, req.view_affine)
        && let Some(strips) = exposed_pan_strips(req.width_px, req.height_px, pan)
    {
        Some((pan, strips))
    } else {
        None
    };

    let try_reuse = if let Some((pan, strips)) = pan_plan
        && let Some(prev) = kept.take()
    {
        let mut img = Arc::try_unwrap(prev.image).unwrap_or_else(|arc| (*arc).clone());
        shift_rgba_pixels_in_place(&mut img.rgba, req.width_px, req.height_px, pan);
        let stride = (req.width_px as usize).saturating_mul(4);
        let mut ok = true;
        let mut dpi = img.dpi;
        for [x0, y0, x1, y1] in strips {
            let sw = x1.saturating_sub(x0);
            let sh = y1.saturating_sub(y0);
            if sw == 0 || sh == 0 {
                continue;
            }
            let strip_affine = [
                req.view_affine[0],
                req.view_affine[1],
                req.view_affine[2],
                req.view_affine[3],
                req.view_affine[4] - f64::from(x0),
                req.view_affine[5] - f64::from(y0),
            ];
            match renderer.render_scene_viewport(req.scene, sw, sh, strip_affine, req.filter) {
                Ok(strip_img) => {
                    dpi = strip_img.dpi;
                    let row_bytes = (sw as usize).saturating_mul(4);
                    for row in 0..(sh as usize) {
                        let src_off = row.saturating_mul(row_bytes);
                        let dst_off = (y0 as usize).saturating_add(row).saturating_mul(stride).saturating_add((x0 as usize).saturating_mul(4));
                        if let (Some(src_row), Some(dst_row)) =
                            (strip_img.rgba.get(src_off..src_off + row_bytes), img.rgba.get_mut(dst_off..dst_off + row_bytes))
                        {
                            dst_row.copy_from_slice(src_row);
                        }
                    }
                }
                Err(_) => {
                    ok = false;
                    break;
                }
            }
        }
        img.dpi = dpi;
        ok.then_some(img)
    } else {
        None
    };

    let (img, reused) = match try_reuse {
        Some(reused_img) => (Arc::new(reused_img), true),
        None => (Arc::new(renderer.render_scene_viewport(req.scene, req.width_px, req.height_px, req.view_affine, req.filter).ok()?), false),
    };

    if img.rgba.len() <= MAX_KEPT_FRAME_BYTES {
        *kept = Some(KeptViewportFrame {
            sheet_id: req.sheet_id.clone(),
            mutation_seq: req.mutation_seq,
            filter: req.filter,
            width_px: img.width_px,
            height_px: img.height_px,
            view_affine: req.view_affine,
            image: Arc::clone(&img),
        });
    } else {
        *kept = None;
    }

    Some((img, reused))
}
