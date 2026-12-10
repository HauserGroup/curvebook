use curvebook_chart::{FillRule, Path2D, PathCmd};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;

use super::stamps::{BakedPixel, bake_pixel, blend_baked_pixel_onto, clamp_u8_f32};
use super::{ClipRectPx, PointPx, RasterImage, SUBPIXEL_OFFSETS, ScanScratch, Subpath, blend_pixel_slice};

pub(super) enum ScanTarget<'a> {
    Image { img: &'a mut RasterImage, color: Rgba8 },
    FillMask { min_dx: i32, min_dy: i32, width: u32, cells: &'a mut [[u8; 2]] },
    StrokeMask { min_dx: i32, min_dy: i32, width: u32, cells: &'a mut [[u8; 2]] },
}

impl ScanTarget<'_> {
    pub(super) fn bounds_px(&self) -> (u32, u32) {
        match self {
            Self::Image { img, .. } => (img.width_px, img.height_px),
            Self::FillMask { width, cells, .. } | Self::StrokeMask { width, cells, .. } => {
                let w = (*width).max(1);
                let h = u32::try_from(cells.len() / (w as usize)).unwrap_or(0);
                (w, h)
            }
        }
    }

    pub(super) fn build_color_lut(&self) -> Option<[BakedPixel; 17]> {
        match self {
            Self::Image { color, .. } => {
                let mut lut = [BakedPixel::Empty; 17];
                for (hits, slot) in lut.iter_mut().enumerate().skip(1) {
                    #[allow(clippy::cast_possible_truncation)]
                    let h = hits as u8;
                    *slot = bake_pixel(h, 0, Some(*color), None);
                }
                Some(lut)
            }
            Self::FillMask { .. } | Self::StrokeMask { .. } => None,
        }
    }

    pub(super) fn write_row(&mut self, py: u32, x_start: u32, row_cov: &[u8], lut: Option<&[BakedPixel; 17]>) {
        match self {
            Self::Image { img, color } => {
                let Some(row_start) =
                    (py as usize).checked_mul(img.width_px as usize).and_then(|r| r.checked_add(x_start as usize)).and_then(|p| p.checked_mul(4))
                else {
                    return;
                };
                let Some(row_end) = row_cov.len().checked_mul(4).and_then(|n| row_start.checked_add(n)) else {
                    return;
                };
                let Some(dst_row) = img.rgba.get_mut(row_start..row_end) else {
                    return;
                };
                if let Some(lut) = lut {
                    for (dst, &hits) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(row_cov.iter()) {
                        if hits == 0 {
                            continue;
                        }
                        if let Some(&px) = lut.get(usize::from(hits.min(16))) {
                            blend_baked_pixel_onto(dst, px);
                        }
                    }
                } else {
                    let color = *color;
                    for (dst, &hits) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(row_cov.iter()) {
                        if hits > 0 {
                            blend_pixel_slice(dst, color, f64::from(hits) / 16.0);
                        }
                    }
                }
            }
            Self::FillMask { min_dx, min_dy, width, cells } => {
                let mut dst = MaskRowTarget { min_dx: *min_dx, min_dy: *min_dy, width: *width, cells, channel: 0 };
                write_mask_row(py, x_start, row_cov, &mut dst);
            }
            Self::StrokeMask { min_dx, min_dy, width, cells } => {
                let mut dst = MaskRowTarget { min_dx: *min_dx, min_dy: *min_dy, width: *width, cells, channel: 1 };
                write_mask_row(py, x_start, row_cov, &mut dst);
            }
        }
    }

    pub(super) fn write_stroke_row(&mut self, py: u32, x_start: u32, row_masks: &[u16], lut: Option<&[BakedPixel; 17]>) {
        match self {
            Self::Image { img, color } => {
                let Some(row_start) =
                    (py as usize).checked_mul(img.width_px as usize).and_then(|r| r.checked_add(x_start as usize)).and_then(|p| p.checked_mul(4))
                else {
                    return;
                };
                let Some(row_end) = row_masks.len().checked_mul(4).and_then(|n| row_start.checked_add(n)) else {
                    return;
                };
                let Some(dst_row) = img.rgba.get_mut(row_start..row_end) else {
                    return;
                };
                if let Some(lut) = lut {
                    for (dst, &mask) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(row_masks.iter()) {
                        if mask == 0 {
                            continue;
                        }
                        let hits = mask.count_ones() as usize;
                        if let Some(&px) = lut.get(hits.min(16)) {
                            blend_baked_pixel_onto(dst, px);
                        }
                    }
                } else {
                    let color = *color;
                    for (dst, &mask) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(row_masks.iter()) {
                        let hits = mask.count_ones();
                        if hits > 0 {
                            blend_pixel_slice(dst, color, f64::from(hits) / 16.0);
                        }
                    }
                }
            }
            Self::FillMask { min_dx, min_dy, width, cells } => {
                let mut dst = MaskRowTarget { min_dx: *min_dx, min_dy: *min_dy, width: *width, cells, channel: 0 };
                write_stroke_mask_row(py, x_start, row_masks, &mut dst);
            }
            Self::StrokeMask { min_dx, min_dy, width, cells } => {
                let mut dst = MaskRowTarget { min_dx: *min_dx, min_dy: *min_dy, width: *width, cells, channel: 1 };
                write_stroke_mask_row(py, x_start, row_masks, &mut dst);
            }
        }
    }
}

struct MaskRowTarget<'a> {
    min_dx: i32,
    min_dy: i32,
    width: u32,
    cells: &'a mut [[u8; 2]],
    channel: usize,
}

fn write_mask_row(py: u32, x_start: u32, row_cov: &[u8], dst: &mut MaskRowTarget<'_>) {
    let Ok(ly) = i32::try_from(py).map(|v| v - dst.min_dy) else { return };
    if ly < 0 {
        return;
    }
    let row_base = (ly as usize) * (dst.width as usize);
    for (offset, &hits) in row_cov.iter().enumerate() {
        if hits == 0 {
            continue;
        }
        let Ok(lx) = i32::try_from(x_start + (offset as u32)).map(|v| v - dst.min_dx) else { continue };
        if lx >= 0
            && (lx as u32) < dst.width
            && let Some(cell) = dst.cells.get_mut(row_base + (lx as usize))
            && let Some(slot) = cell.get_mut(dst.channel)
        {
            *slot = hits.min(16);
        }
    }
}

fn write_stroke_mask_row(py: u32, x_start: u32, row_masks: &[u16], dst: &mut MaskRowTarget<'_>) {
    let Ok(ly) = i32::try_from(py).map(|v| v - dst.min_dy) else { return };
    if ly < 0 {
        return;
    }
    let row_base = (ly as usize) * (dst.width as usize);
    for (offset, &mask) in row_masks.iter().enumerate() {
        let hits = mask.count_ones();
        if hits == 0 {
            continue;
        }
        let Ok(lx) = i32::try_from(x_start + (offset as u32)).map(|v| v - dst.min_dx) else { continue };
        if lx >= 0
            && (lx as u32) < dst.width
            && let Some(cell) = dst.cells.get_mut(row_base + (lx as usize))
            && let Some(slot) = cell.get_mut(dst.channel)
        {
            *slot = (hits as u8).min(16);
        }
    }
}

pub(super) fn try_extract_axis_aligned_rect(path: &Path2D, sx: f64, sy: f64) -> Option<(f64, f64, f64, f64)> {
    let [PathCmd::MoveTo(r0), PathCmd::LineTo(r1), PathCmd::LineTo(r2), PathCmd::LineTo(r3), PathCmd::Close] = path.commands.as_slice() else {
        return None;
    };
    let p0 = PointPx::new(r0.x * sx, r0.y * sy);
    let p1 = PointPx::new(r1.x * sx, r1.y * sy);
    let p2 = PointPx::new(r2.x * sx, r2.y * sy);
    let p3 = PointPx::new(r3.x * sx, r3.y * sy);
    if !p0.is_finite() || !p1.is_finite() || !p2.is_finite() || !p3.is_finite() {
        return None;
    }
    let horiz_first = (p0.y - p1.y).abs() <= 1e-9 && (p1.x - p2.x).abs() <= 1e-9 && (p2.y - p3.y).abs() <= 1e-9 && (p3.x - p0.x).abs() <= 1e-9;
    let vert_first = (p0.x - p1.x).abs() <= 1e-9 && (p1.y - p2.y).abs() <= 1e-9 && (p2.x - p3.x).abs() <= 1e-9 && (p3.y - p0.y).abs() <= 1e-9;
    if !horiz_first && !vert_first {
        return None;
    }
    let min_x = p0.x.min(p2.x);
    let max_x = p0.x.max(p2.x);
    let min_y = p0.y.min(p2.y);
    let max_y = p0.y.max(p2.y);
    if max_x <= min_x || max_y <= min_y {
        return None;
    }
    Some((min_x, min_y, max_x, max_y))
}

#[inline]
fn subpixel_interval_hits(px: u32, lo: f64, hi: f64) -> u8 {
    let px_f = f64::from(px);
    if lo <= px_f + 0.125 && px_f + 0.875 < hi {
        return 4;
    }
    let mut hits = 0u8;
    for &off in &SUBPIXEL_OFFSETS {
        let s = px_f + off;
        if lo <= s && s < hi {
            hits += 1;
        }
    }
    hits
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn fill_rect_fast(img: &mut RasterImage, rect: (f64, f64, f64, f64), color: Rgba8, clip: ClipRectPx, canvas_opaque: bool) {
    let lo_x = rect.0.max(clip.min_x).max(0.0);
    let hi_x = rect.2.min(clip.max_x).min(f64::from(img.width_px));
    let lo_y = rect.1.max(clip.min_y).max(0.0);
    let hi_y = rect.3.min(clip.max_y).min(f64::from(img.height_px));
    if !lo_x.is_finite() || !hi_x.is_finite() || !lo_y.is_finite() || !hi_y.is_finite() || hi_x <= lo_x || hi_y <= lo_y {
        return;
    }
    let x_start = (lo_x.floor() as u32).min(img.width_px);
    let x_end = (hi_x.ceil() as u32).clamp_or_lo(x_start, img.width_px);
    let y_start = (lo_y.floor() as u32).min(img.height_px);
    let y_end = (hi_y.ceil() as u32).clamp_or_lo(y_start, img.height_px);
    if x_end <= x_start || y_end <= y_start {
        return;
    }

    let left_hits = subpixel_interval_hits(x_start, lo_x, hi_x);
    let full_x_lo = x_start + u32::from(left_hits < 4);
    let (right_hits, full_x_hi) = if x_end > full_x_lo {
        let rh = subpixel_interval_hits(x_end - 1, lo_x, hi_x);
        (rh, x_end - u32::from(rh < 4))
    } else {
        (0, full_x_lo)
    };

    let img_w = img.width_px as usize;
    let src_arr = [color.r, color.g, color.b, u8::MAX];
    for py in y_start..y_end {
        let y_hits = subpixel_interval_hits(py, lo_y, hi_y);
        if y_hits == 0 {
            continue;
        }
        let row_base = (py as usize) * img_w;
        if left_hits < 4 && left_hits > 0 {
            let idx = (row_base + (x_start as usize)) * 4;
            if let Some(px) = img.rgba.get_mut(idx..idx + 4) {
                blend_pixel_slice(px, color, f64::from(left_hits * y_hits) / 16.0);
            }
        }
        if full_x_hi > full_x_lo {
            let start_b = (row_base + (full_x_lo as usize)) * 4;
            let end_b = (row_base + (full_x_hi as usize)) * 4;
            if let Some(span) = img.rgba.get_mut(start_b..end_b) {
                if y_hits == 4 && color.a == u8::MAX {
                    for px in span.as_chunks_mut::<4>().0 {
                        *px = src_arr;
                    }
                } else if canvas_opaque {
                    let sa = (f64::from(color.a) / 255.0) * (f64::from(y_hits) / 4.0);
                    let inv = (1.0 - sa) as f32;
                    let pr = (f64::from(color.r) * sa) as f32;
                    let pg = (f64::from(color.g) * sa) as f32;
                    let pb = (f64::from(color.b) * sa) as f32;
                    for px in span.as_chunks_mut::<4>().0 {
                        px[0] = clamp_u8_f32(pr + f32::from(px[0]) * inv);
                        px[1] = clamp_u8_f32(pg + f32::from(px[1]) * inv);
                        px[2] = clamp_u8_f32(pb + f32::from(px[2]) * inv);
                    }
                } else {
                    let cov = f64::from(y_hits) / 4.0;
                    for px in span.as_chunks_mut::<4>().0 {
                        blend_pixel_slice(px, color, cov);
                    }
                }
            }
        }
        if x_end > full_x_lo && right_hits < 4 && right_hits > 0 {
            let idx = (row_base + ((x_end - 1) as usize)) * 4;
            if let Some(px) = img.rgba.get_mut(idx..idx + 4) {
                blend_pixel_slice(px, color, f64::from(right_hits * y_hits) / 16.0);
            }
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct PolyEdge {
    x_at_ymin: f64,
    inv_slope: f64,
    y_min: f64,
    y_max: f64,
    dir: i32,
}

pub(super) fn fill_subpaths_target(mut target: ScanTarget<'_>, subpaths: &[Subpath], fill_rule: FillRule, clip: ClipRectPx, scan: &mut ScanScratch) {
    scan.edges.clear();
    let mut min_x = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for sub in subpaths {
        if sub.points.len() < 3 {
            continue;
        }
        for i in 0..sub.points.len() {
            let Some(&a) = sub.points.get(i) else { continue };
            let Some(&b) = sub.points.get((i + 1) % sub.points.len()) else { continue };
            min_x = min_x.min(a.x).min(b.x);
            max_x = max_x.max(a.x).max(b.x);
            min_y = min_y.min(a.y).min(b.y);
            max_y = max_y.max(a.y).max(b.y);
            let dy = b.y - a.y;
            if dy.abs() <= 1e-12 {
                continue;
            }
            let inv_slope = (b.x - a.x) / dy;
            let (x_at_ymin, y_min, y_max, dir) = if a.y < b.y { (a.x, a.y, b.y, 1) } else { (b.x, b.y, a.y, -1) };
            scan.edges.push(PolyEdge { x_at_ymin, inv_slope, y_min, y_max, dir });
        }
    }

    if scan.edges.is_empty() {
        return;
    }

    let (bound_w, bound_h) = target.bounds_px();
    let Some((x_start, x_end, y_start, y_end)) = clipped_pixel_bounds(min_x, min_y, max_x, max_y, clip, bound_w, bound_h) else {
        return;
    };
    let color_lut = target.build_color_lut();
    let row_len = (x_end - x_start) as usize;
    scan.row_cov.resize(row_len, 0);
    scan.edges.sort_by(|e0, e1| e0.y_min.total_cmp(&e1.y_min));
    scan.active.clear();
    let mut next_edge = 0usize;

    for py in y_start..y_end {
        let row_top = f64::from(py);
        let row_bot = row_top + 1.0;
        while let Some(edge) = scan.edges.get(next_edge) {
            if edge.y_min > row_bot {
                break;
            }
            scan.active.push(next_edge);
            next_edge += 1;
        }
        scan.active.retain(|&idx| scan.edges.get(idx).is_some_and(|e| e.y_max >= row_top));
        if scan.active.is_empty() {
            continue;
        }

        scan.row_cov.fill(0);
        for &dy_off in &SUBPIXEL_OFFSETS {
            let y_sub = row_top + dy_off;
            if y_sub < clip.min_y || y_sub >= clip.max_y {
                continue;
            }
            collect_scanline_crossings(&scan.edges, &scan.active, y_sub, &mut scan.crossings);
            accumulate_winding_spans(&scan.crossings, fill_rule, x_start, x_end, clip, &mut scan.row_cov);
        }

        target.write_row(py, x_start, &scan.row_cov, color_lut.as_ref());
    }
}

fn collect_scanline_crossings(edges: &[PolyEdge], active: &[usize], y_sub: f64, out: &mut Vec<(f64, i32)>) {
    out.clear();
    for &idx in active {
        let Some(edge) = edges.get(idx) else { continue };
        if edge.y_min <= y_sub && y_sub < edge.y_max {
            let x_cross = edge.x_at_ymin + (y_sub - edge.y_min) * edge.inv_slope;
            if x_cross.is_finite() {
                out.push((x_cross, edge.dir));
            }
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
}

fn accumulate_winding_spans(crossings: &[(f64, i32)], fill_rule: FillRule, x_start: u32, x_end: u32, clip: ClipRectPx, row_cov: &mut [u8]) {
    let mut winding = 0i32;
    let mut was_inside = false;
    let mut span_start = 0.0f64;

    for &(x_cross, dir) in crossings {
        winding += dir;
        let is_inside = match fill_rule {
            FillRule::NonZero => winding != 0,
            FillRule::EvenOdd => (winding & 1) != 0,
        };
        if !was_inside && is_inside {
            span_start = x_cross;
        } else if was_inside && !is_inside {
            fill_interval_subpixels(span_start, x_cross, x_start, x_end, clip, row_cov);
        }
        was_inside = is_inside;
    }
}

#[inline]
fn fill_edge_pixel_subpixels(px: u32, x_start: u32, lo: f64, hi: f64, row_cov: &mut [u8]) {
    let idx = (px - x_start) as usize;
    let Some(slot) = row_cov.get_mut(idx) else { return };
    let px_f = f64::from(px);
    if lo <= px_f + 0.125 && px_f + 0.875 < hi {
        *slot = slot.saturating_add(4);
    } else {
        let mut hits = 0u8;
        for &dx_off in &SUBPIXEL_OFFSETS {
            let x_sub = px_f + dx_off;
            if lo <= x_sub && x_sub < hi {
                hits += 1;
            }
        }
        *slot = slot.saturating_add(hits);
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn fill_interval_subpixels(x0: f64, x1: f64, x_start: u32, x_end: u32, clip: ClipRectPx, row_cov: &mut [u8]) {
    let lo = x0.max(clip.min_x);
    let hi = x1.min(clip.max_x);
    if hi <= lo {
        return;
    }
    let p_start = (lo.floor().max(f64::from(x_start)) as u32).min(x_end);
    let p_end = (hi.ceil().min(f64::from(x_end)) as u32).max(p_start);
    if p_start >= p_end {
        return;
    }
    fill_edge_pixel_subpixels(p_start, x_start, lo, hi, row_cov);
    if p_end > p_start + 1 {
        let inner_start = (p_start + 1 - x_start) as usize;
        let inner_end = (p_end - 1 - x_start) as usize;
        if inner_start < inner_end
            && let Some(inner) = row_cov.get_mut(inner_start..inner_end)
        {
            for slot in inner {
                *slot = slot.saturating_add(4);
            }
        }
        fill_edge_pixel_subpixels(p_end - 1, x_start, lo, hi, row_cov);
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn clipped_pixel_bounds(
    min_x: f64,
    min_y: f64,
    max_x: f64,
    max_y: f64,
    clip: ClipRectPx,
    width_px: u32,
    height_px: u32,
) -> Option<(u32, u32, u32, u32)> {
    let x0 = min_x.max(clip.min_x).max(0.0);
    let y0 = min_y.max(clip.min_y).max(0.0);
    let x1 = max_x.min(clip.max_x).min(f64::from(width_px));
    let y1 = max_y.min(clip.max_y).min(f64::from(height_px));
    if !x0.is_finite() || !y0.is_finite() || !x1.is_finite() || !y1.is_finite() || x1 <= x0 || y1 <= y0 {
        return None;
    }
    let xs = (x0.floor() as u32).min(width_px);
    let ys = (y0.floor() as u32).min(height_px);
    let xe = (x1.ceil() as u32).clamp_or_lo(xs, width_px);
    let ye = (y1.ceil() as u32).clamp_or_lo(ys, height_px);
    if xe <= xs || ye <= ys { None } else { Some((xs, xe, ys, ye)) }
}
