use curvebook_chart::{FillRule, PositionedText};
use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use curvebook_text::metrics::split_rich_text_lines;
use curvebook_text::{
    ExportFallbackEvent, ExportTypography, GlyphOutlineCmd, PositionedGlyphOutline, RICH_TEXT_LINE_HEIGHT_MULT, outline_rich_text_with_typography,
};

use super::flatten::{FlattenCtx, push_cubic_points, push_line_point, push_quad_points};
use super::scanline::{ScanTarget, fill_subpaths_target};
use super::stamps::{GlyphMaskKey, blit_mask_or_baked, compact_coverage_mask};
use super::{
    ClipRectPx, MAX_CACHED_GLYPH_MASKS, MAX_STAMP_RADIUS_PX, PointPx, RasterImage, RasterScratch, STAMP_PHASE_STEPS, Subpath, reclaim_subpaths,
    take_point_vec,
};

#[derive(Debug, Clone, Copy)]
struct TextTransform {
    anchor_dx: f64,
    anchor_x: f64,
    anchor_y: f64,
    cos_a: f64,
    sin_a: f64,
    sx: f64,
    sy: f64,
}

impl TextTransform {
    fn map_pt(self, x_pt: f64, y_pt: f64) -> PointPx {
        let lx = x_pt + self.anchor_dx;
        let rx = self.anchor_x + lx * self.cos_a - y_pt * self.sin_a;
        let ry = self.anchor_y + lx * self.sin_a + y_pt * self.cos_a;
        PointPx::new(rx * self.sx, ry * self.sy)
    }
}

pub(super) fn render_text(
    img: &mut RasterImage,
    text: &PositionedText,
    scale: (f64, f64),
    clip: ClipRectPx,
    typography: &ExportTypography,
    mut fallbacks: Option<&mut Vec<ExportFallbackEvent>>,
    scratch: &mut RasterScratch,
) {
    let (sx, sy) = scale;
    if !text.font_size_pt.is_finite() || text.font_size_pt <= 0.0 || !text.anchor_pt.x.is_finite() || !text.anchor_pt.y.is_finite() {
        return;
    }
    let lines = split_rich_text_lines(&text.rich);
    if lines.is_empty() {
        return;
    }

    let line_step = text.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let rad = if text.rotation_deg.is_finite() { text.rotation_deg.to_radians() } else { 0.0 };
    let (sin_a, cos_a) = rad.sin_cos();

    for (line_idx, line) in lines.iter().enumerate() {
        let y_line = (line_idx as f64) * line_step;
        let outlines = outline_rich_text_with_typography(line, 0.0, y_line, text.font_size_pt, typography, fallbacks.as_deref_mut());
        if outlines.is_empty() {
            continue;
        }

        let total_advance: f64 = outlines.iter().map(|g| if g.advance_x_pt.is_finite() { g.advance_x_pt } else { 0.0 }).sum();
        let anchor_dx = text.anchor.horizontal_offset_pt(total_advance);
        let xform = TextTransform { anchor_dx, anchor_x: text.anchor_pt.x, anchor_y: text.anchor_pt.y, cos_a, sin_a, sx, sy };

        for glyph in &outlines {
            if glyph.commands.is_empty() {
                continue;
            }
            let color = glyph.color.unwrap_or(text.color);
            if color.a == 0 {
                continue;
            }
            if try_rasterize_glyph_stamped(img, glyph, xform, color, clip, scratch) {
                continue;
            }
            flatten_glyph_commands_into(&glyph.commands, xform, Some(clip), &mut scratch.subpaths, &mut scratch.vec_pool);
            if !scratch.subpaths.is_empty() {
                fill_subpaths_target(ScanTarget::Image { img, color }, &scratch.subpaths, FillRule::NonZero, clip, &mut scratch.scan);
            }
            reclaim_subpaths(&mut scratch.subpaths, &mut scratch.vec_pool);
        }
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
fn try_rasterize_glyph_stamped(
    img: &mut RasterImage,
    glyph: &PositionedGlyphOutline,
    xform: TextTransform,
    color: Rgba8,
    clip: ClipRectPx,
    scratch: &mut RasterScratch,
) -> bool {
    if xform.sx.abs() <= 1e-9 || xform.sy.abs() <= 1e-9 || !glyph.origin_x_pt.is_finite() || !glyph.origin_y_pt.is_finite() {
        return false;
    }
    let Ok(cmd_len) = u16::try_from(glyph.commands.len()) else {
        return false;
    };
    let origin_px = xform.map_pt(glyph.origin_x_pt, glyph.origin_y_pt);
    if !origin_px.is_finite() {
        return false;
    }

    let mut min_dx_f = f64::INFINITY;
    let mut max_dx_f = f64::NEG_INFINITY;
    let mut min_dy_f = f64::INFINITY;
    let mut max_dy_f = f64::NEG_INFINITY;
    let mut outline_hash: u64 = 0xcbf2_9ce4_8422_2325;
    let feed_u8 = |h: &mut u64, b: u8| {
        *h ^= u64::from(b);
        *h = h.wrapping_mul(0x0100_0000_01b3);
    };
    let mut feed_pt = |h: &mut u64, x_pt: f64, y_pt: f64| -> bool {
        if !x_pt.is_finite() || !y_pt.is_finite() {
            return false;
        }
        let dx_pt = x_pt - glyph.origin_x_pt;
        let dy_pt = y_pt - glyph.origin_y_pt;
        let dx_px = (dx_pt * xform.cos_a - dy_pt * xform.sin_a) * xform.sx;
        let dy_px = (dx_pt * xform.sin_a + dy_pt * xform.cos_a) * xform.sy;
        if !dx_px.is_finite() || !dy_px.is_finite() {
            return false;
        }
        min_dx_f = min_dx_f.min(dx_px);
        max_dx_f = max_dx_f.max(dx_px);
        min_dy_f = min_dy_f.min(dy_px);
        max_dy_f = max_dy_f.max(dy_px);
        let qx_pt = (dx_pt * 256.0).round().clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32;
        let qy_pt = (dy_pt * 256.0).round().clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32;
        for b in qx_pt.to_le_bytes() {
            feed_u8(h, b);
        }
        for b in qy_pt.to_le_bytes() {
            feed_u8(h, b);
        }
        true
    };

    for cmd in &glyph.commands {
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                feed_u8(&mut outline_hash, 1);
                if !feed_pt(&mut outline_hash, x_pt, y_pt) {
                    return false;
                }
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                feed_u8(&mut outline_hash, 2);
                if !feed_pt(&mut outline_hash, x_pt, y_pt) {
                    return false;
                }
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                feed_u8(&mut outline_hash, 3);
                if !feed_pt(&mut outline_hash, cx_pt, cy_pt) || !feed_pt(&mut outline_hash, x_pt, y_pt) {
                    return false;
                }
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                feed_u8(&mut outline_hash, 4);
                if !feed_pt(&mut outline_hash, c1x_pt, c1y_pt)
                    || !feed_pt(&mut outline_hash, c2x_pt, c2y_pt)
                    || !feed_pt(&mut outline_hash, x_pt, y_pt)
                {
                    return false;
                }
            }
            GlyphOutlineCmd::Close => {
                feed_u8(&mut outline_hash, 5);
            }
        }
    }

    if !min_dx_f.is_finite() || !max_dx_f.is_finite() || !min_dy_f.is_finite() || !max_dy_f.is_finite() {
        return false;
    }

    let c_min_x = clip.min_x.max(0.0);
    let c_max_x = clip.max_x.min(f64::from(img.width_px));
    let c_min_y = clip.min_y.max(0.0);
    let c_max_y = clip.max_y.min(f64::from(img.height_px));
    if origin_px.x + max_dx_f <= c_min_x
        || origin_px.x + min_dx_f >= c_max_x
        || origin_px.y + max_dy_f <= c_min_y
        || origin_px.y + min_dy_f >= c_max_y
    {
        return true;
    }

    let ox_q = (origin_px.x * STAMP_PHASE_STEPS).round() as i64;
    let oy_q = (origin_px.y * STAMP_PHASE_STEPS).round() as i64;
    let Ok(anchor_x) = i32::try_from(ox_q.div_euclid(8)) else {
        return false;
    };
    let Ok(anchor_y) = i32::try_from(oy_q.div_euclid(8)) else {
        return false;
    };
    let qx = ox_q.rem_euclid(8) as u8;
    let qy = oy_q.rem_euclid(8) as u8;

    let max_stamp_span = 2.0 * MAX_STAMP_RADIUS_PX;
    let dx_span = max_dx_f - min_dx_f;
    let dy_span = max_dy_f - min_dy_f;
    if !dx_span.is_finite()
        || !dy_span.is_finite()
        || dx_span > max_stamp_span
        || dy_span > max_stamp_span
        || min_dx_f < f64::from(i32::MIN / 2)
        || max_dx_f > f64::from(i32::MAX / 2)
        || min_dy_f < f64::from(i32::MIN / 2)
        || max_dy_f > f64::from(i32::MAX / 2)
    {
        return false;
    }

    let local_ox_frac = f64::from(qx) / STAMP_PHASE_STEPS;
    let local_oy_frac = f64::from(qy) / STAMP_PHASE_STEPS;
    let min_dx = (local_ox_frac + min_dx_f).floor() as i32;
    let max_dx = (local_ox_frac + max_dx_f).ceil() as i32;
    let min_dy = (local_oy_frac + min_dy_f).floor() as i32;
    let max_dy = (local_oy_frac + max_dy_f).ceil() as i32;
    let (Some(w_i32), Some(h_i32)) = (max_dx.checked_sub(min_dx), max_dy.checked_sub(min_dy)) else {
        return false;
    };
    let width = u32::try_from(w_i32).unwrap_or(0);
    let height = u32::try_from(h_i32).unwrap_or(0);
    let max_dim = max_stamp_span as u32;
    if width == 0 || height == 0 || width > max_dim || height > max_dim {
        return false;
    }

    let (Some(ix0), Some(ix1), Some(iy0), Some(iy1)) =
        (anchor_x.checked_add(min_dx), anchor_x.checked_add(max_dx), anchor_y.checked_add(min_dy), anchor_y.checked_add(max_dy))
    else {
        return false;
    };
    if f64::from(ix0) < c_min_x || f64::from(ix1) > c_max_x || f64::from(iy0) < c_min_y || f64::from(iy1) > c_max_y {
        return false;
    }

    let key = GlyphMaskKey {
        codepoint: u32::from(glyph.codepoint),
        cmd_len,
        outline_hash,
        qx,
        qy,
        sx_q: (xform.sx * 1024.0).round().clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32,
        sy_q: (xform.sy * 1024.0).round().clamp_or_lo(f64::from(i32::MIN / 2), f64::from(i32::MAX / 2)) as i32,
        cos_q: (xform.cos_a * 4096.0).round().clamp_or_lo(-4096.0, 4096.0) as i16,
        sin_q: (xform.sin_a * 4096.0).round().clamp_or_lo(-4096.0, 4096.0) as i16,
    };

    let mask_id = if let Some(&id) = scratch.stamps.glyph_masks.get(&key) {
        Some(id)
    } else if scratch.stamps.glyph_masks.len() < MAX_CACHED_GLYPH_MASKS {
        let local_ox = local_ox_frac - f64::from(min_dx);
        let local_oy = local_oy_frac - f64::from(min_dy);
        let local_xform = TextTransform {
            anchor_dx: -glyph.origin_x_pt,
            anchor_x: local_ox / xform.sx + glyph.origin_y_pt * xform.sin_a,
            anchor_y: local_oy / xform.sy - glyph.origin_y_pt * xform.cos_a,
            cos_a: xform.cos_a,
            sin_a: xform.sin_a,
            sx: xform.sx,
            sy: xform.sy,
        };
        flatten_glyph_commands_into(&glyph.commands, local_xform, None, &mut scratch.subpaths, &mut scratch.vec_pool);
        let mut raw_cells = vec![[0u8; 2]; (width as usize) * (height as usize)];
        let local_clip = ClipRectPx::from_canvas(width, height);
        if !scratch.subpaths.is_empty() {
            fill_subpaths_target(
                ScanTarget::FillMask { min_dx: 0, min_dy: 0, width, cells: &mut raw_cells },
                &scratch.subpaths,
                FillRule::NonZero,
                local_clip,
                &mut scratch.scan,
            );
        }
        reclaim_subpaths(&mut scratch.subpaths, &mut scratch.vec_pool);
        let mask = compact_coverage_mask(min_dx, min_dy, width, height, &raw_cells);
        let id = scratch.stamps.masks.len();
        scratch.stamps.masks.push(mask);
        scratch.stamps.glyph_masks.insert(key, id);
        Some(id)
    } else {
        None
    };

    if let Some(id) = mask_id {
        blit_mask_or_baked(img, id, anchor_x, anchor_y, Some(color), None, scratch);
        true
    } else {
        false
    }
}

fn flatten_glyph_commands_into(
    cmds: &[GlyphOutlineCmd],
    xform: TextTransform,
    clip: Option<ClipRectPx>,
    subpaths: &mut Vec<Subpath>,
    pool: &mut Vec<Vec<PointPx>>,
) {
    reclaim_subpaths(subpaths, pool);
    let mut ctx = FlattenCtx::new(clip);
    let mut current: Option<Subpath> = None;
    let mut start_pt: Option<PointPx> = None;

    for cmd in cmds {
        if ctx.remaining_points == 0 {
            break;
        }
        match *cmd {
            GlyphOutlineCmd::MoveTo { x_pt, y_pt } => {
                if let Some(mut sub) = current.take() {
                    if !sub.points.is_empty() {
                        subpaths.push(sub);
                    } else if pool.len() < 16 {
                        sub.points.clear();
                        pool.push(sub.points);
                    }
                }
                let p = xform.map_pt(x_pt, y_pt);
                if p.is_finite() && ctx.take_point() {
                    start_pt = Some(p);
                    current = Some(Subpath { points: take_point_vec(pool, p), closed: true, has_segment: false });
                } else {
                    start_pt = None;
                }
            }
            GlyphOutlineCmd::LineTo { x_pt, y_pt } => {
                let p = xform.map_pt(x_pt, y_pt);
                if p.is_finite() {
                    push_line_point(&mut current, &mut start_pt, p, &mut ctx, pool);
                }
            }
            GlyphOutlineCmd::QuadTo { cx_pt, cy_pt, x_pt, y_pt } => {
                let c = xform.map_pt(cx_pt, cy_pt);
                let p = xform.map_pt(x_pt, y_pt);
                if c.is_finite() && p.is_finite() {
                    push_quad_points(&mut current, &mut start_pt, c, p, &mut ctx, pool);
                }
            }
            GlyphOutlineCmd::CubicTo { c1x_pt, c1y_pt, c2x_pt, c2y_pt, x_pt, y_pt } => {
                let c1 = xform.map_pt(c1x_pt, c1y_pt);
                let c2 = xform.map_pt(c2x_pt, c2y_pt);
                let p = xform.map_pt(x_pt, y_pt);
                if c1.is_finite() && c2.is_finite() && p.is_finite() {
                    push_cubic_points(&mut current, &mut start_pt, c1, c2, p, &mut ctx, pool);
                }
            }
            GlyphOutlineCmd::Close => {
                if let Some(mut sub) = current.take() {
                    sub.closed = true;
                    if !sub.points.is_empty() {
                        subpaths.push(sub);
                    } else if pool.len() < 16 {
                        sub.points.clear();
                        pool.push(sub.points);
                    }
                }
                if let Some(st) = start_pt
                    && ctx.take_point()
                {
                    current = Some(Subpath { points: take_point_vec(pool, st), closed: true, has_segment: false });
                }
            }
        }
    }

    if let Some(mut sub) = current {
        if sub.points.len() > 2 {
            subpaths.push(sub);
        } else if pool.len() < 16 {
            sub.points.clear();
            pool.push(sub.points);
        }
    }
}
