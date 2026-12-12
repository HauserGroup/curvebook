use std::hash::{Hash, Hasher};

use curvebook_chart::{FillRule, LineCap, LineJoin, Path2D, PathCmd, StrokePaint};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};

use super::flatten::flatten_path_into;
use super::scanline::{ScanTarget, clipped_pixel_bounds, fill_subpaths_target};
use super::stroke::stroke_subpaths_target;
use super::{
    CIRCLE_KAPPA, ClipRectPx, FastMap, MAX_CACHED_BAKED_STAMPS, MAX_CACHED_ELLIPSE_MASKS, MAX_CACHED_POLY_MASKS, MAX_SMALL_POLY_EXTENT_PX,
    MAX_STAMP_RADIUS_PX, MITER_LIMIT, PathStyleEnv, PointPx, RasterImage, RasterScratch, STAMP_DIM_STEPS, STAMP_PHASE_STEPS, SUBPIXEL_OFFSETS,
    blend_pixel_slice, clamp_u8, reclaim_subpaths,
};

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct EllipseMaskKey {
    rx_q: u32,
    ry_q: u32,
    sr_q: u32,
    qx: u8,
    qy: u8,
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct SmallPolyCmdQ {
    op: u8,
    dx: i16,
    dy: i16,
}

#[derive(Clone, Copy)]
struct SmallPolyKey {
    len: u8,
    cmds: [SmallPolyCmdQ; 24],
    qx: u8,
    qy: u8,
    sr_q: u16,
    cap: u8,
    join: u8,
}

impl PartialEq for SmallPolyKey {
    fn eq(&self, other: &Self) -> bool {
        let len = usize::from(self.len);
        self.len == other.len
            && self.qx == other.qx
            && self.qy == other.qy
            && self.sr_q == other.sr_q
            && self.cap == other.cap
            && self.join == other.join
            && self.cmds.get(..len) == other.cmds.get(..len)
    }
}

impl Eq for SmallPolyKey {}

impl Hash for SmallPolyKey {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.len.hash(state);
        self.qx.hash(state);
        self.qy.hash(state);
        self.sr_q.hash(state);
        self.cap.hash(state);
        self.join.hash(state);
        if let Some(slice) = self.cmds.get(..usize::from(self.len)) {
            slice.hash(state);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct BakedStampKey {
    pub(super) mask_id: usize,
    pub(super) fill: Option<[u8; 4]>,
    pub(super) stroke: Option<[u8; 4]>,
}

#[derive(Clone, Copy)]
pub(super) struct MaskRowSpan {
    pub(super) x_off: u16,
    pub(super) len: u16,
    pub(super) offset: u32,
}

pub(super) struct CoverageMask {
    pub(super) min_dx: i32,
    pub(super) min_dy: i32,
    pub(super) rows: Vec<MaskRowSpan>,
    pub(super) cells: Vec<[u8; 2]>,
}

#[derive(Clone, Copy)]
pub(super) enum BakedPixel {
    Empty,
    Opaque([u8; 4]),
    Blend { straight: [u8; 4], pr: f32, pg: f32, pb: f32, sa: f32, inv_sa: f32, pr_q: u16, pg_q: u16, pb_q: u16, inv_sa_q: u16 },
}

struct BakedStamp {
    min_dx: i32,
    min_dy: i32,
    rows: Vec<MaskRowSpan>,
    pixels: Vec<BakedPixel>,
}

struct LastEllipseStyleCache {
    rx_q: u32,
    ry_q: u32,
    sr_q: u32,
    fill: Option<[u8; 4]>,
    stroke: Option<[u8; 4]>,
    slots: [Option<usize>; 64],
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
pub(super) struct GlyphMaskKey {
    pub(super) codepoint: u32,
    pub(super) cmd_len: u16,
    pub(super) outline_hash: u64,
    pub(super) qx: u8,
    pub(super) qy: u8,
    pub(super) sx_q: i32,
    pub(super) sy_q: i32,
    pub(super) cos_q: i16,
    pub(super) sin_q: i16,
}

#[derive(Default)]
pub(super) struct MarkerStampCache {
    ellipse_masks: FastMap<EllipseMaskKey, usize>,
    poly_masks: FastMap<SmallPolyKey, usize>,
    pub(super) glyph_masks: FastMap<GlyphMaskKey, usize>,
    pub(super) masks: Vec<CoverageMask>,
    baked: Vec<BakedStamp>,
    baked_index: FastMap<BakedStampKey, usize>,
    last_ellipse_style: Option<LastEllipseStyleCache>,
}

#[derive(Clone, Copy)]
pub(super) struct EllipsePx {
    pub(super) cx: f64,
    pub(super) cy: f64,
    pub(super) rx: f64,
    pub(super) ry: f64,
}

#[inline]
fn unit_axis_delta(pt: PointPx, cx: f64, cy: f64, rx: f64, ry: f64) -> Option<(f64, f64)> {
    let ux = (pt.x - cx) / rx;
    let uy = (pt.y - cy) / ry;
    let horiz = (ux.abs() - 1.0).abs() <= 1e-3 && uy.abs() <= 1e-3;
    let vert = (uy.abs() - 1.0).abs() <= 1e-3 && ux.abs() <= 1e-3;
    if horiz {
        Some((ux.signum(), 0.0))
    } else if vert {
        Some((0.0, uy.signum()))
    } else {
        None
    }
}

pub(super) fn try_extract_axis_aligned_ellipse(path: &Path2D, sx: f64, sy: f64) -> Option<EllipsePx> {
    let [
        PathCmd::MoveTo(raw_p0),
        PathCmd::CubicTo { c1: raw_a1, c2: raw_a2, to: raw_p1 },
        PathCmd::CubicTo { c1: raw_b1, c2: raw_b2, to: raw_p2 },
        PathCmd::CubicTo { c1: raw_c1, c2: raw_c2, to: raw_p3 },
        PathCmd::CubicTo { c1: raw_d1, c2: raw_d2, to: raw_p4 },
        PathCmd::Close,
    ] = path.commands.as_slice()
    else {
        return None;
    };

    let scale = |pt: curvebook_chart::PointPt| PointPx::new(pt.x * sx, pt.y * sy);
    let (p0, p1, p2, p3, p4) = (scale(*raw_p0), scale(*raw_p1), scale(*raw_p2), scale(*raw_p3), scale(*raw_p4));
    if !p0.is_finite() || !p1.is_finite() || !p2.is_finite() || !p3.is_finite() || !p4.is_finite() {
        return None;
    }
    if (p4.x - p0.x).abs() > 1e-3 || (p4.y - p0.y).abs() > 1e-3 {
        return None;
    }

    let cx = 0.5 * (p0.x + p2.x);
    let cy = 0.5 * (p0.y + p2.y);
    if (0.5 * (p1.x + p3.x) - cx).abs() > 1e-3 || (0.5 * (p1.y + p3.y) - cy).abs() > 1e-3 {
        return None;
    }

    let (rx, ry) = if (p0.y - cy).abs() <= 1e-3 && (p1.x - cx).abs() <= 1e-3 {
        ((p0.x - cx).abs(), (p1.y - cy).abs())
    } else if (p0.x - cx).abs() <= 1e-3 && (p1.y - cy).abs() <= 1e-3 {
        ((p1.x - cx).abs(), (p0.y - cy).abs())
    } else {
        return None;
    };
    if !rx.is_finite() || !ry.is_finite() || rx <= 1e-6 || ry <= 1e-6 {
        return None;
    }

    let tol_x = (0.005 * rx).max(1e-3);
    let tol_y = (0.005 * ry).max(1e-3);
    // Fast path for canonical clockwise `ellipse_path` order:
    // p0=(cx+rx, cy), p1=(cx, cy+ry), p2=(cx-rx, cy), p3=(cx, cy-ry).
    let (a1, a2, b1, b2, c1, c2, d1, d2) =
        (scale(*raw_a1), scale(*raw_a2), scale(*raw_b1), scale(*raw_b2), scale(*raw_c1), scale(*raw_c2), scale(*raw_d1), scale(*raw_d2));
    if (p0.x - (cx + rx)).abs() <= 1e-3 && (p0.y - cy).abs() <= 1e-3 && (p1.x - cx).abs() <= 1e-3 && (p1.y - (cy + ry)).abs() <= 1e-3 {
        let ox = CIRCLE_KAPPA * rx;
        let oy = CIRCLE_KAPPA * ry;
        if (a1.x - (cx + rx)).abs() <= tol_x
            && (a1.y - (cy + oy)).abs() <= tol_y
            && (a2.x - (cx + ox)).abs() <= tol_x
            && (a2.y - (cy + ry)).abs() <= tol_y
            && (b1.x - (cx - ox)).abs() <= tol_x
            && (b1.y - (cy + ry)).abs() <= tol_y
            && (b2.x - (cx - rx)).abs() <= tol_x
            && (b2.y - (cy + oy)).abs() <= tol_y
            && (c1.x - (cx - rx)).abs() <= tol_x
            && (c1.y - (cy - oy)).abs() <= tol_y
            && (c2.x - (cx - ox)).abs() <= tol_x
            && (c2.y - (cy - ry)).abs() <= tol_y
            && (d1.x - (cx + ox)).abs() <= tol_x
            && (d1.y - (cy - ry)).abs() <= tol_y
            && (d2.x - (cx + rx)).abs() <= tol_x
            && (d2.y - (cy - oy)).abs() <= tol_y
        {
            return Some(EllipsePx { cx, cy, rx, ry });
        }
        return None;
    }

    let segs = [(p0, a1, a2, p1), (p1, b1, b2, p2), (p2, c1, c2, p3), (p3, d1, d2, p4)];
    for (q0, c1, c2, q1) in segs {
        if !c1.is_finite() || !c2.is_finite() {
            return None;
        }
        let u = unit_axis_delta(q0, cx, cy, rx, ry)?;
        let v = unit_axis_delta(q1, cx, cy, rx, ry)?;
        if (u.0 * v.0 + u.1 * v.1).abs() > 1e-3 {
            return None;
        }
        let exp_c1x = cx + (u.0 + CIRCLE_KAPPA * v.0) * rx;
        let exp_c1y = cy + (u.1 + CIRCLE_KAPPA * v.1) * ry;
        let exp_c2x = cx + (v.0 + CIRCLE_KAPPA * u.0) * rx;
        let exp_c2y = cy + (v.1 + CIRCLE_KAPPA * u.1) * ry;
        if (c1.x - exp_c1x).abs() > tol_x || (c1.y - exp_c1y).abs() > tol_y || (c2.x - exp_c2x).abs() > tol_x || (c2.y - exp_c2y).abs() > tol_y {
            return None;
        }
    }

    Some(EllipsePx { cx, cy, rx, ry })
}

#[derive(Clone, Copy)]
struct EllipseEvalGeom {
    cx: f64,
    cy: f64,
    has_stroke: bool,
    is_circle: bool,
    r: f64,
    r_sq: f64,
    r_out: f64,
    r_out_sq: f64,
    r_in: f64,
    r_in_sq: f64,
    inv_rx_sq: f64,
    inv_ry_sq: f64,
    inv_rx_out_sq: f64,
    inv_ry_out_sq: f64,
    has_inner_ellipse: bool,
    inv_rx_in_sq: f64,
    inv_ry_in_sq: f64,
    max_outer: f64,
}

impl EllipseEvalGeom {
    fn new(cx: f64, cy: f64, rx: f64, ry: f64, sr: f64, has_stroke: bool) -> Self {
        let is_circle = (rx - ry).abs() < 1e-4;
        let r = 0.5 * (rx + ry);
        let r_out = r + sr;
        let r_in = (r - sr).max(0.0);
        let rx_out = rx + sr;
        let ry_out = ry + sr;
        let has_inner_ellipse = rx > sr && ry > sr;
        let rx_in = (rx - sr).max(1e-6);
        let ry_in = (ry - sr).max(1e-6);
        Self {
            cx,
            cy,
            has_stroke,
            is_circle,
            r,
            r_sq: r * r,
            r_out,
            r_out_sq: r_out * r_out,
            r_in,
            r_in_sq: r_in * r_in,
            inv_rx_sq: 1.0 / (rx * rx),
            inv_ry_sq: 1.0 / (ry * ry),
            inv_rx_out_sq: 1.0 / (rx_out * rx_out),
            inv_ry_out_sq: 1.0 / (ry_out * ry_out),
            has_inner_ellipse,
            inv_rx_in_sq: 1.0 / (rx_in * rx_in),
            inv_ry_in_sq: 1.0 / (ry_in * ry_in),
            max_outer: if has_stroke { rx_out.max(ry_out) } else { rx.max(ry) },
        }
    }

    #[inline]
    fn eval_unclipped_pixel(&self, px_f: f64, py_f: f64) -> (u8, u8) {
        let cdx = (px_f + 0.5) - self.cx;
        let cdy = (py_f + 0.5) - self.cy;
        let dist_c = cdx.hypot(cdy);
        if dist_c - 0.55 > self.max_outer {
            return (0, 0);
        }
        if !self.has_stroke && self.is_circle && dist_c + 0.55 < self.r {
            return (16, 0);
        }
        if self.has_stroke && self.is_circle && dist_c + 0.55 < self.r && self.r_in > 0.0 && dist_c + 0.55 < self.r_in {
            return (16, 0);
        }
        if self.has_stroke && self.is_circle && dist_c + 0.55 < self.r_out && (self.r_in <= 0.0 || dist_c - 0.55 > self.r_in) {
            let fill_hits = if dist_c + 0.55 < self.r {
                16
            } else if dist_c - 0.55 > self.r {
                0
            } else {
                count_circle_subpixels(px_f - self.cx, py_f - self.cy, self.r_sq)
            };
            return (fill_hits, 16);
        }

        let mut f_hits = 0u8;
        let mut s_hits = 0u8;
        for &dy_off in &SUBPIXEL_OFFSETS {
            let sy_d = (py_f + dy_off) - self.cy;
            let sy_d2 = sy_d * sy_d;
            for &dx_off in &SUBPIXEL_OFFSETS {
                let sx_d = (px_f + dx_off) - self.cx;
                let sx_d2 = sx_d * sx_d;
                if self.has_stroke {
                    if self.is_circle {
                        let d2 = sx_d2 + sy_d2;
                        if d2 <= self.r_sq {
                            f_hits += 1;
                        }
                        if d2 <= self.r_out_sq && (self.r_in <= 0.0 || d2 >= self.r_in_sq) {
                            s_hits += 1;
                        }
                    } else {
                        if sx_d2 * self.inv_rx_sq + sy_d2 * self.inv_ry_sq <= 1.0 {
                            f_hits += 1;
                        }
                        if sx_d2 * self.inv_rx_out_sq + sy_d2 * self.inv_ry_out_sq <= 1.0
                            && (!self.has_inner_ellipse || sx_d2 * self.inv_rx_in_sq + sy_d2 * self.inv_ry_in_sq >= 1.0)
                        {
                            s_hits += 1;
                        }
                    }
                } else if sx_d2 * self.inv_rx_sq + sy_d2 * self.inv_ry_sq <= 1.0 {
                    f_hits += 1;
                }
            }
        }
        (f_hits, s_hits)
    }

    #[inline]
    fn eval_clipped_pixel(&self, px_f: f64, py_f: f64, clip: ClipRectPx) -> (u8, u8) {
        let mut f_hits = 0u8;
        let mut s_hits = 0u8;
        for &dy_off in &SUBPIXEL_OFFSETS {
            let y_sub = py_f + dy_off;
            if y_sub < clip.min_y || y_sub >= clip.max_y {
                continue;
            }
            let sy_d = y_sub - self.cy;
            let sy_d2 = sy_d * sy_d;
            for &dx_off in &SUBPIXEL_OFFSETS {
                let x_sub = px_f + dx_off;
                if x_sub < clip.min_x || x_sub >= clip.max_x {
                    continue;
                }
                let sx_d = x_sub - self.cx;
                let sx_d2 = sx_d * sx_d;
                if self.has_stroke {
                    if self.is_circle {
                        let d2 = sx_d2 + sy_d2;
                        if d2 <= self.r_sq {
                            f_hits += 1;
                        }
                        if d2 <= self.r_out_sq && (self.r_in <= 0.0 || d2 >= self.r_in_sq) {
                            s_hits += 1;
                        }
                    } else {
                        if sx_d2 * self.inv_rx_sq + sy_d2 * self.inv_ry_sq <= 1.0 {
                            f_hits += 1;
                        }
                        if sx_d2 * self.inv_rx_out_sq + sy_d2 * self.inv_ry_out_sq <= 1.0
                            && (!self.has_inner_ellipse || sx_d2 * self.inv_rx_in_sq + sy_d2 * self.inv_ry_in_sq >= 1.0)
                        {
                            s_hits += 1;
                        }
                    }
                } else if sx_d2 * self.inv_rx_sq + sy_d2 * self.inv_ry_sq <= 1.0 {
                    f_hits += 1;
                }
            }
        }
        (f_hits, s_hits)
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
pub(super) fn try_rasterize_ellipse_path(
    img: &mut RasterImage,
    ellipse: EllipsePx,
    fill_color: Option<Rgba8>,
    stroke_paint: Option<StrokePaint>,
    env: PathStyleEnv,
    scratch: &mut RasterScratch,
) -> bool {
    let is_exact_circle = (ellipse.rx - ellipse.ry).abs() < 1e-4;
    let near_circle = ellipse.rx.max(ellipse.ry) <= 1.25 * ellipse.rx.min(ellipse.ry);
    if let Some(sp) = stroke_paint
        && (sp.dash != LineDashStyle::Solid || !near_circle)
    {
        return false;
    }

    let sr = stroke_paint.map_or(0.0, |s| 0.5 * (s.width_pt * env.stroke_scale).max(0.5));
    let stroke_color = stroke_paint.map(|s| s.color);
    let half_w = ellipse.rx + sr;
    let half_h = ellipse.ry + sr;

    let c_min_x = env.clip.min_x.max(0.0);
    let c_max_x = env.clip.max_x.min(f64::from(img.width_px));
    let c_min_y = env.clip.min_y.max(0.0);
    let c_max_y = env.clip.max_y.min(f64::from(img.height_px));
    if ellipse.cx + half_w <= c_min_x || ellipse.cx - half_w >= c_max_x || ellipse.cy + half_h <= c_min_y || ellipse.cy - half_h >= c_max_y {
        return true;
    }

    if half_w <= MAX_STAMP_RADIUS_PX && half_h <= MAX_STAMP_RADIUS_PX {
        let (rx_eff_raw, ry_eff_raw) = if stroke_color.is_some() && is_exact_circle {
            let r = 0.5 * (ellipse.rx + ellipse.ry);
            (r, r)
        } else {
            (ellipse.rx, ellipse.ry)
        };
        let rx_q = (rx_eff_raw * STAMP_DIM_STEPS).round() as u32;
        let ry_q = (ry_eff_raw * STAMP_DIM_STEPS).round() as u32;
        let sr_q = (sr * STAMP_DIM_STEPS).round() as u32;
        if rx_q > 0 && ry_q > 0 {
            let cx_q = (ellipse.cx * STAMP_PHASE_STEPS).round() as i64;
            let cy_q = (ellipse.cy * STAMP_PHASE_STEPS).round() as i64;
            let anchor_x = cx_q.div_euclid(8) as i32;
            let anchor_y = cy_q.div_euclid(8) as i32;
            let qx = cx_q.rem_euclid(8) as u8;
            let qy = cy_q.rem_euclid(8) as u8;
            let key = EllipseMaskKey { rx_q, ry_q, sr_q, qx, qy };
            let (min_dx, max_dx, min_dy, max_dy) = ellipse_mask_bounds(key);
            let ix0 = anchor_x + min_dx;
            let ix1 = anchor_x + max_dx;
            let iy0 = anchor_y + min_dy;
            let iy1 = anchor_y + max_dy;
            if f64::from(ix0) >= c_min_x && f64::from(ix1) <= c_max_x && f64::from(iy0) >= c_min_y && f64::from(iy1) <= c_max_y {
                let fill_arr = fill_color.map(|c| [c.r, c.g, c.b, c.a]);
                let stroke_arr = stroke_color.map(|c| [c.r, c.g, c.b, c.a]);
                let phase_slot = (usize::from(qy) << 3) | usize::from(qx);
                if let Some(ref style_cache) = scratch.stamps.last_ellipse_style
                    && style_cache.rx_q == rx_q
                    && style_cache.ry_q == ry_q
                    && style_cache.sr_q == sr_q
                    && style_cache.fill == fill_arr
                    && style_cache.stroke == stroke_arr
                    && let Some(baked_idx) = style_cache.slots.get(phase_slot).copied().flatten()
                    && let Some(stamp) = scratch.stamps.baked.get(baked_idx)
                {
                    blit_baked_stamp(img, stamp, anchor_x, anchor_y, scratch.canvas_opaque);
                    return true;
                }
                let mask_id = get_or_build_ellipse_mask(key, &mut scratch.stamps);
                if let Some(id) = mask_id {
                    if let Some(baked_idx) = blit_mask_or_baked(img, id, anchor_x, anchor_y, fill_color, stroke_color, scratch) {
                        let style_cache = match &mut scratch.stamps.last_ellipse_style {
                            Some(c) if c.rx_q == rx_q && c.ry_q == ry_q && c.sr_q == sr_q && c.fill == fill_arr && c.stroke == stroke_arr => c,
                            slot => slot.insert(LastEllipseStyleCache { rx_q, ry_q, sr_q, fill: fill_arr, stroke: stroke_arr, slots: [None; 64] }),
                        };
                        if let Some(entry) = style_cache.slots.get_mut(phase_slot) {
                            *entry = Some(baked_idx);
                        }
                    }
                    return true;
                }
            }
        }
    }

    rasterize_ellipse_direct(img, ellipse, fill_color, stroke_color, sr, env.clip);
    true
}

#[allow(clippy::cast_possible_truncation)]
fn ellipse_mask_bounds(key: EllipseMaskKey) -> (i32, i32, i32, i32) {
    let rx = f64::from(key.rx_q) / STAMP_DIM_STEPS;
    let ry = f64::from(key.ry_q) / STAMP_DIM_STEPS;
    let sr = f64::from(key.sr_q) / STAMP_DIM_STEPS;
    let half_w = rx + sr;
    let half_h = ry + sr;
    let local_cx = f64::from(key.qx) / STAMP_PHASE_STEPS;
    let local_cy = f64::from(key.qy) / STAMP_PHASE_STEPS;
    let min_dx = (local_cx - half_w).floor() as i32;
    let max_dx = (local_cx + half_w).ceil() as i32;
    let min_dy = (local_cy - half_h).floor() as i32;
    let max_dy = (local_cy + half_h).ceil() as i32;
    (min_dx, max_dx.max(min_dx), min_dy, max_dy.max(min_dy))
}

fn get_or_build_ellipse_mask(key: EllipseMaskKey, stamps: &mut MarkerStampCache) -> Option<usize> {
    if let Some(&id) = stamps.ellipse_masks.get(&key) {
        return Some(id);
    }
    if stamps.ellipse_masks.len() >= MAX_CACHED_ELLIPSE_MASKS {
        return None;
    }
    let mask = build_ellipse_mask(key);
    let id = stamps.masks.len();
    stamps.masks.push(mask);
    stamps.ellipse_masks.insert(key, id);
    Some(id)
}

fn build_ellipse_mask(key: EllipseMaskKey) -> CoverageMask {
    let (min_dx, max_dx, min_dy, max_dy) = ellipse_mask_bounds(key);
    let width = u32::try_from(max_dx - min_dx).unwrap_or(0);
    let height = u32::try_from(max_dy - min_dy).unwrap_or(0);
    let geom = EllipseEvalGeom::new(
        f64::from(key.qx) / STAMP_PHASE_STEPS,
        f64::from(key.qy) / STAMP_PHASE_STEPS,
        f64::from(key.rx_q) / STAMP_DIM_STEPS,
        f64::from(key.ry_q) / STAMP_DIM_STEPS,
        f64::from(key.sr_q) / STAMP_DIM_STEPS,
        key.sr_q > 0,
    );

    let mut raw_cells = vec![[0u8; 2]; (width as usize) * (height as usize)];
    for row_idx in 0..(height as usize) {
        let py = f64::from(min_dy + (row_idx as i32));
        for col_idx in 0..(width as usize) {
            let px = f64::from(min_dx + (col_idx as i32));
            let (f_hits, s_hits) = geom.eval_unclipped_pixel(px, py);
            if let Some(slot) = raw_cells.get_mut(row_idx * (width as usize) + col_idx) {
                *slot = [f_hits, s_hits];
            }
        }
    }

    compact_coverage_mask(min_dx, min_dy, width, height, &raw_cells)
}

#[inline]
fn count_circle_subpixels(base_dx: f64, base_dy: f64, r_sq: f64) -> u8 {
    let mut hits = 0u8;
    for &dy_off in &SUBPIXEL_OFFSETS {
        let dy = base_dy + dy_off;
        let dy2 = dy * dy;
        for &dx_off in &SUBPIXEL_OFFSETS {
            let dx = base_dx + dx_off;
            if dx * dx + dy2 <= r_sq {
                hits += 1;
            }
        }
    }
    hits
}

pub(super) fn compact_coverage_mask(min_dx: i32, min_dy: i32, width: u32, height: u32, raw_cells: &[[u8; 2]]) -> CoverageMask {
    let w = width as usize;
    let h = height as usize;
    let mut rows = Vec::with_capacity(h);
    let mut cells = Vec::with_capacity(raw_cells.len());
    if w == 0 {
        return CoverageMask { min_dx, min_dy, rows, cells };
    }
    for row in raw_cells.chunks_exact(w).take(h) {
        let first = row.iter().position(|&c| c[0] > 0 || c[1] > 0);
        let last = row.iter().rposition(|&c| c[0] > 0 || c[1] > 0);
        match (first, last) {
            (Some(lo), Some(hi)) => {
                if let Some(span) = row.get(lo..=hi) {
                    let offset = u32::try_from(cells.len()).unwrap_or(0);
                    let len = u16::try_from(hi - lo + 1).unwrap_or(0);
                    let x_off = u16::try_from(lo).unwrap_or(0);
                    cells.extend_from_slice(span);
                    rows.push(MaskRowSpan { x_off, len, offset });
                } else {
                    rows.push(MaskRowSpan { x_off: 0, len: 0, offset: 0 });
                }
            }
            _ => rows.push(MaskRowSpan { x_off: 0, len: 0, offset: 0 }),
        }
    }
    CoverageMask { min_dx, min_dy, rows, cells }
}

pub(super) fn bake_pixel(fill_hits: u8, stroke_hits: u8, fill_color: Option<Rgba8>, stroke_color: Option<Rgba8>) -> BakedPixel {
    let sa_f = match fill_color {
        Some(fc) if fill_hits > 0 => (f64::from(fc.a) / 255.0) * (f64::from(fill_hits) / 16.0),
        _ => 0.0,
    };
    let sa_s = match stroke_color {
        Some(sc) if stroke_hits > 0 => (f64::from(sc.a) / 255.0) * (f64::from(stroke_hits) / 16.0),
        _ => 0.0,
    };
    if sa_f <= 0.0 && sa_s <= 0.0 {
        return BakedPixel::Empty;
    }

    let (mut pr, mut pg, mut pb, mut a) = match fill_color {
        Some(fc) if sa_f > 0.0 => (f64::from(fc.r) * sa_f, f64::from(fc.g) * sa_f, f64::from(fc.b) * sa_f, sa_f),
        _ => (0.0, 0.0, 0.0, 0.0),
    };
    if let Some(sc) = stroke_color
        && sa_s > 0.0
    {
        let inv_s = 1.0 - sa_s;
        pr = f64::from(sc.r) * sa_s + pr * inv_s;
        pg = f64::from(sc.g) * sa_s + pg * inv_s;
        pb = f64::from(sc.b) * sa_s + pb * inv_s;
        a = sa_s + a * inv_s;
    }

    if a <= 1e-12 {
        return BakedPixel::Empty;
    }
    if a >= 1.0 - 1e-9 {
        return BakedPixel::Opaque([clamp_u8(pr), clamp_u8(pg), clamp_u8(pb), u8::MAX]);
    }
    let straight = [clamp_u8(pr / a), clamp_u8(pg / a), clamp_u8(pb / a), clamp_u8(a * 255.0)];
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    let (pr_q, pg_q, pb_q, inv_sa_q) = (
        (pr * 256.0).round().clamp_or_lo(0.0, 65_280.0) as u16,
        (pg * 256.0).round().clamp_or_lo(0.0, 65_280.0) as u16,
        (pb * 256.0).round().clamp_or_lo(0.0, 65_280.0) as u16,
        ((1.0 - a) * 256.0).round().clamp_or_lo(0.0, 256.0) as u16,
    );
    BakedPixel::Blend { straight, pr: pr as f32, pg: pg as f32, pb: pb as f32, sa: a as f32, inv_sa: (1.0 - a) as f32, pr_q, pg_q, pb_q, inv_sa_q }
}

fn bake_stamp_from_mask(mask: &CoverageMask, fill_color: Option<Rgba8>, stroke_color: Option<Rgba8>) -> BakedStamp {
    let mut pixels = Vec::with_capacity(mask.cells.len());
    for &[fh, sh] in &mask.cells {
        pixels.push(bake_pixel(fh, sh, fill_color, stroke_color));
    }
    BakedStamp { min_dx: mask.min_dx, min_dy: mask.min_dy, rows: mask.rows.clone(), pixels }
}

pub(super) fn blit_mask_or_baked(
    img: &mut RasterImage,
    mask_id: usize,
    anchor_x: i32,
    anchor_y: i32,
    fill_color: Option<Rgba8>,
    stroke_color: Option<Rgba8>,
    scratch: &mut RasterScratch,
) -> Option<usize> {
    let key = BakedStampKey { mask_id, fill: fill_color.map(|c| [c.r, c.g, c.b, c.a]), stroke: stroke_color.map(|c| [c.r, c.g, c.b, c.a]) };
    if let Some(&baked_idx) = scratch.stamps.baked_index.get(&key)
        && let Some(stamp) = scratch.stamps.baked.get(baked_idx)
    {
        blit_baked_stamp(img, stamp, anchor_x, anchor_y, scratch.canvas_opaque);
        return Some(baked_idx);
    }
    let mask = scratch.stamps.masks.get(mask_id)?;
    if scratch.stamps.baked.len() < MAX_CACHED_BAKED_STAMPS {
        let stamp = bake_stamp_from_mask(mask, fill_color, stroke_color);
        blit_baked_stamp(img, &stamp, anchor_x, anchor_y, scratch.canvas_opaque);
        let baked_idx = scratch.stamps.baked.len();
        scratch.stamps.baked.push(stamp);
        scratch.stamps.baked_index.insert(key, baked_idx);
        Some(baked_idx)
    } else {
        blit_mask_uncached(img, mask, anchor_x, anchor_y, fill_color, stroke_color);
        None
    }
}

#[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
#[inline]
pub(super) fn clamp_u8_f32(val: f32) -> u8 {
    val.round().clamp_or_lo(0.0, 255.0) as u8
}

#[inline]
fn blend_baked_translucent_dst(dst: &mut [u8], pr: f32, pg: f32, pb: f32, sa: f32, inv_sa: f32) {
    let [dst_r, dst_g, dst_b, dst_a, ..] = dst else {
        return;
    };
    let da = f64::from(*dst_a) / 255.0;
    let da_inv = da * f64::from(inv_sa);
    let out_a = f64::from(sa) + da_inv;
    if out_a <= 1e-12 {
        *dst_r = 0;
        *dst_g = 0;
        *dst_b = 0;
        *dst_a = 0;
        return;
    }
    *dst_r = clamp_u8((f64::from(pr) + f64::from(*dst_r) * da_inv) / out_a);
    *dst_g = clamp_u8((f64::from(pg) + f64::from(*dst_g) * da_inv) / out_a);
    *dst_b = clamp_u8((f64::from(pb) + f64::from(*dst_b) * da_inv) / out_a);
    *dst_a = clamp_u8(out_a * 255.0);
}

#[inline]
pub(super) fn blend_baked_pixel_onto(dst: &mut [u8; 4], px: BakedPixel) {
    match px {
        BakedPixel::Empty => {}
        BakedPixel::Opaque(rgba) => *dst = rgba,
        BakedPixel::Blend { straight, pr, pg, pb, sa, inv_sa, .. } => {
            if dst[3] == u8::MAX {
                dst[0] = clamp_u8_f32(pr + f32::from(dst[0]) * inv_sa);
                dst[1] = clamp_u8_f32(pg + f32::from(dst[1]) * inv_sa);
                dst[2] = clamp_u8_f32(pb + f32::from(dst[2]) * inv_sa);
            } else if dst[3] == 0 {
                *dst = straight;
            } else {
                blend_baked_translucent_dst(dst, pr, pg, pb, sa, inv_sa);
            }
        }
    }
}

fn blit_baked_stamp(img: &mut RasterImage, stamp: &BakedStamp, anchor_x: i32, anchor_y: i32, canvas_opaque: bool) {
    let Ok(dst_x0) = usize::try_from(anchor_x + stamp.min_dx) else { return };
    let Ok(dst_y0) = usize::try_from(anchor_y + stamp.min_dy) else { return };
    let img_w = img.width_px as usize;
    for (row_idx, span) in stamp.rows.iter().enumerate() {
        if span.len == 0 {
            continue;
        }
        let span_len = usize::from(span.len);
        let src_start = span.offset as usize;
        let Some(src_row) = stamp.pixels.get(src_start..src_start + span_len) else { continue };
        let row_byte_start = ((dst_y0 + row_idx) * img_w + dst_x0 + usize::from(span.x_off)) * 4;
        let Some(dst_row) = img.rgba.get_mut(row_byte_start..row_byte_start + span_len * 4) else { continue };

        if canvas_opaque {
            for (dst, &px) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row.iter()) {
                match px {
                    BakedPixel::Empty => {}
                    BakedPixel::Opaque(rgba) => *dst = rgba,
                    BakedPixel::Blend { pr_q, pg_q, pb_q, inv_sa_q, .. } => {
                        let inv = u32::from(inv_sa_q);
                        #[allow(clippy::cast_possible_truncation)]
                        {
                            dst[0] = ((u32::from(pr_q) + u32::from(dst[0]) * inv + 128) >> 8).min(255) as u8;
                            dst[1] = ((u32::from(pg_q) + u32::from(dst[1]) * inv + 128) >> 8).min(255) as u8;
                            dst[2] = ((u32::from(pb_q) + u32::from(dst[2]) * inv + 128) >> 8).min(255) as u8;
                        }
                    }
                }
            }
        } else {
            for (dst, &px) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row.iter()) {
                match px {
                    BakedPixel::Empty => {}
                    BakedPixel::Opaque(rgba) => *dst = rgba,
                    BakedPixel::Blend { straight, pr, pg, pb, sa, inv_sa, pr_q, pg_q, pb_q, inv_sa_q } => {
                        if dst[3] == 0 {
                            *dst = straight;
                        } else if dst[3] == u8::MAX {
                            let inv = u32::from(inv_sa_q);
                            #[allow(clippy::cast_possible_truncation)]
                            {
                                dst[0] = ((u32::from(pr_q) + u32::from(dst[0]) * inv + 128) >> 8).min(255) as u8;
                                dst[1] = ((u32::from(pg_q) + u32::from(dst[1]) * inv + 128) >> 8).min(255) as u8;
                                dst[2] = ((u32::from(pb_q) + u32::from(dst[2]) * inv + 128) >> 8).min(255) as u8;
                            }
                        } else {
                            blend_baked_translucent_dst(dst, pr, pg, pb, sa, inv_sa);
                        }
                    }
                }
            }
        }
    }
}

fn blit_mask_uncached(
    img: &mut RasterImage,
    mask: &CoverageMask,
    anchor_x: i32,
    anchor_y: i32,
    fill_color: Option<Rgba8>,
    stroke_color: Option<Rgba8>,
) {
    let Ok(dst_x0) = usize::try_from(anchor_x + mask.min_dx) else { return };
    let Ok(dst_y0) = usize::try_from(anchor_y + mask.min_dy) else { return };
    let img_w = img.width_px as usize;
    for (row_idx, span) in mask.rows.iter().enumerate() {
        if span.len == 0 {
            continue;
        }
        let span_len = usize::from(span.len);
        let src_start = span.offset as usize;
        let Some(src_row) = mask.cells.get(src_start..src_start + span_len) else { continue };
        let row_byte_start = ((dst_y0 + row_idx) * img_w + dst_x0 + usize::from(span.x_off)) * 4;
        let Some(dst_row) = img.rgba.get_mut(row_byte_start..row_byte_start + span_len * 4) else { continue };
        for (dst, &[fh, sh]) in dst_row.as_chunks_mut::<4>().0.iter_mut().zip(src_row.iter()) {
            if let Some(fc) = fill_color
                && fh > 0
            {
                blend_pixel_slice(dst, fc, f64::from(fh) / 16.0);
            }
            if let Some(sc) = stroke_color
                && sh > 0
            {
                blend_pixel_slice(dst, sc, f64::from(sh) / 16.0);
            }
        }
    }
}

fn rasterize_ellipse_direct(
    img: &mut RasterImage,
    ellipse: EllipsePx,
    fill_color: Option<Rgba8>,
    stroke_color: Option<Rgba8>,
    sr: f64,
    clip: ClipRectPx,
) {
    let half_w = ellipse.rx + sr;
    let half_h = ellipse.ry + sr;
    let Some((x_start, x_end, y_start, y_end)) =
        clipped_pixel_bounds(ellipse.cx - half_w, ellipse.cy - half_h, ellipse.cx + half_w, ellipse.cy + half_h, clip, img.width_px, img.height_px)
    else {
        return;
    };

    let geom = EllipseEvalGeom::new(ellipse.cx, ellipse.cy, ellipse.rx, ellipse.ry, sr, stroke_color.is_some() && sr > 0.0);
    let img_w = img.width_px as usize;

    for py in y_start..y_end {
        let py_f = f64::from(py);
        let row_full_y = py_f + 0.125 >= clip.min_y && py_f + 0.875 < clip.max_y;
        let row_base = (py as usize) * img_w;
        for px in x_start..x_end {
            let px_f = f64::from(px);
            let (f_hits, s_hits) = if row_full_y && px_f + 0.125 >= clip.min_x && px_f + 0.875 < clip.max_x {
                geom.eval_unclipped_pixel(px_f, py_f)
            } else {
                geom.eval_clipped_pixel(px_f, py_f, clip)
            };
            if f_hits == 0 && s_hits == 0 {
                continue;
            }
            let idx = (row_base + (px as usize)) * 4;
            let Some(dst) = img.rgba.get_mut(idx..idx + 4) else { continue };
            if let Some(fc) = fill_color
                && f_hits > 0
            {
                blend_pixel_slice(dst, fc, f64::from(f_hits) / 16.0);
            }
            if let Some(sc) = stroke_color
                && s_hits > 0
            {
                blend_pixel_slice(dst, sc, f64::from(s_hits) / 16.0);
            }
        }
    }
}

#[allow(clippy::cast_possible_truncation)]
pub(super) fn try_rasterize_small_poly_stamp(
    img: &mut RasterImage,
    path: &Path2D,
    fill_color: Option<Rgba8>,
    stroke_paint: Option<StrokePaint>,
    env: PathStyleEnv,
    scratch: &mut RasterScratch,
) -> bool {
    let n = path.commands.len();
    if !(4..=24).contains(&n) {
        return false;
    }
    if let Some(sp) = stroke_paint
        && sp.dash != LineDashStyle::Solid
    {
        return false;
    }
    let Some(PathCmd::MoveTo(raw_p0)) = path.commands.first() else {
        return false;
    };
    let p0 = PointPx::new(raw_p0.x * env.sx, raw_p0.y * env.sy);
    if !p0.is_finite() {
        return false;
    }

    let c_min_x = env.clip.min_x.max(0.0);
    let c_max_x = env.clip.max_x.min(f64::from(img.width_px));
    let c_min_y = env.clip.min_y.max(0.0);
    let c_max_y = env.clip.max_y.min(f64::from(img.height_px));
    if c_min_x >= c_max_x || c_min_y >= c_max_y {
        return false;
    }
    let stamp_margin = MAX_SMALL_POLY_EXTENT_PX + 64.0;
    if p0.x < c_min_x - stamp_margin || p0.x > c_max_x + stamp_margin || p0.y < c_min_y - stamp_margin || p0.y > c_max_y + stamp_margin {
        return false;
    }

    let cx_q = (p0.x * STAMP_PHASE_STEPS).round() as i64;
    let cy_q = (p0.y * STAMP_PHASE_STEPS).round() as i64;
    let Ok(anchor_x) = i32::try_from(cx_q.div_euclid(8)) else {
        return false;
    };
    let Ok(anchor_y) = i32::try_from(cy_q.div_euclid(8)) else {
        return false;
    };
    let qx = cx_q.rem_euclid(8) as u8;
    let qy = cy_q.rem_euclid(8) as u8;

    let mut cmds = [SmallPolyCmdQ { op: 0, dx: 0, dy: 0 }; 24];
    let mut min_dx_f = 0.0f64;
    let mut max_dx_f = 0.0f64;
    let mut min_dy_f = 0.0f64;
    let mut max_dy_f = 0.0f64;
    let mut has_close = false;
    let mut move_count = 0u8;

    for (idx, cmd) in path.commands.iter().enumerate() {
        let (op, pt_opt) = match *cmd {
            PathCmd::MoveTo(pt) => {
                move_count += 1;
                (0u8, Some(pt))
            }
            PathCmd::LineTo(pt) => (1u8, Some(pt)),
            PathCmd::Close => {
                has_close = true;
                (2u8, None)
            }
            PathCmd::QuadTo { .. } | PathCmd::CubicTo { .. } => return false,
        };
        if let Some(pt) = pt_opt {
            let p = PointPx::new(pt.x * env.sx, pt.y * env.sy);
            if !p.is_finite() {
                return false;
            }
            let rdx = p.x - p0.x;
            let rdy = p.y - p0.y;
            if rdx.abs() > MAX_SMALL_POLY_EXTENT_PX || rdy.abs() > MAX_SMALL_POLY_EXTENT_PX {
                return false;
            }
            let Ok(dx_q) = i16::try_from((rdx * STAMP_DIM_STEPS).round() as i64) else { return false };
            let Ok(dy_q) = i16::try_from((rdy * STAMP_DIM_STEPS).round() as i64) else { return false };
            let qdx_f = f64::from(dx_q) / STAMP_DIM_STEPS;
            let qdy_f = f64::from(dy_q) / STAMP_DIM_STEPS;
            min_dx_f = min_dx_f.min(qdx_f);
            max_dx_f = max_dx_f.max(qdx_f);
            min_dy_f = min_dy_f.min(qdy_f);
            max_dy_f = max_dy_f.max(qdy_f);
            if let Some(slot) = cmds.get_mut(idx) {
                *slot = SmallPolyCmdQ { op, dx: dx_q, dy: dy_q };
            }
        } else if let Some(slot) = cmds.get_mut(idx) {
            *slot = SmallPolyCmdQ { op, dx: 0, dy: 0 };
        }
    }

    if !has_close && move_count < 2 {
        return false;
    }
    if (max_dx_f - min_dx_f) > MAX_SMALL_POLY_EXTENT_PX || (max_dy_f - min_dy_f) > MAX_SMALL_POLY_EXTENT_PX {
        return false;
    }

    let sr = stroke_paint.map_or(0.0, |s| 0.5 * (s.width_pt * env.stroke_scale).max(0.5));
    let Ok(sr_q) = u16::try_from((sr * STAMP_DIM_STEPS).round() as i64) else { return false };
    let sr_eff = f64::from(sr_q) / STAMP_DIM_STEPS;
    let stroke_pad = if sr_q > 0 { (MITER_LIMIT * sr_eff).max(sr_eff * 2.0) + 1.0 } else { 1.0 };

    let local_cx = f64::from(qx) / STAMP_PHASE_STEPS;
    let local_cy = f64::from(qy) / STAMP_PHASE_STEPS;
    let min_dx = (local_cx + min_dx_f - stroke_pad).floor() as i32;
    let max_dx = (local_cx + max_dx_f + stroke_pad).ceil() as i32;
    let min_dy = (local_cy + min_dy_f - stroke_pad).floor() as i32;
    let max_dy = (local_cy + max_dy_f + stroke_pad).ceil() as i32;
    let width = u32::try_from(max_dx - min_dx).unwrap_or(0);
    let height = u32::try_from(max_dy - min_dy).unwrap_or(0);
    if width == 0 || height == 0 || width > 48 || height > 48 {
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

    let (cap_u8, join_u8) = match stroke_paint {
        Some(sp) => (line_cap_code(sp.cap), line_join_code(sp.join)),
        None => (0, 0),
    };
    let key = SmallPolyKey { len: n as u8, cmds, qx, qy, sr_q, cap: cap_u8, join: join_u8 };
    let mask_id = if let Some(&id) = scratch.stamps.poly_masks.get(&key) {
        Some(id)
    } else if scratch.stamps.poly_masks.len() < MAX_CACHED_POLY_MASKS {
        let mask = build_small_poly_mask(&key, min_dx, min_dy, width, height, stroke_paint, scratch);
        let id = scratch.stamps.masks.len();
        scratch.stamps.masks.push(mask);
        scratch.stamps.poly_masks.insert(key, id);
        Some(id)
    } else {
        None
    };

    if let Some(id) = mask_id {
        blit_mask_or_baked(img, id, anchor_x, anchor_y, fill_color, stroke_paint.map(|s| s.color), scratch);
        true
    } else {
        false
    }
}

fn line_cap_code(cap: LineCap) -> u8 {
    match cap {
        LineCap::Butt => 0,
        LineCap::Round => 1,
        LineCap::Square => 2,
    }
}

fn line_join_code(join: LineJoin) -> u8 {
    match join {
        LineJoin::Miter => 0,
        LineJoin::Round => 1,
        LineJoin::Bevel => 2,
    }
}

fn build_small_poly_mask(
    key: &SmallPolyKey,
    min_dx: i32,
    min_dy: i32,
    width: u32,
    height: u32,
    stroke_paint: Option<StrokePaint>,
    scratch: &mut RasterScratch,
) -> CoverageMask {
    let origin_x = f64::from(key.qx) / STAMP_PHASE_STEPS - f64::from(min_dx);
    let origin_y = f64::from(key.qy) / STAMP_PHASE_STEPS - f64::from(min_dy);
    let mut local_path = Path2D::new();
    for cmd in key.cmds.get(..usize::from(key.len)).unwrap_or(&key.cmds) {
        let pt = curvebook_chart::PointPt::new(origin_x + f64::from(cmd.dx) / STAMP_DIM_STEPS, origin_y + f64::from(cmd.dy) / STAMP_DIM_STEPS);
        match cmd.op {
            0 => local_path.commands.push(PathCmd::MoveTo(pt)),
            1 => local_path.commands.push(PathCmd::LineTo(pt)),
            _ => local_path.commands.push(PathCmd::Close),
        }
    }

    flatten_path_into(&local_path, 1.0, 1.0, None, &mut scratch.subpaths, &mut scratch.vec_pool);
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
        if let Some(sp) = stroke_paint {
            let mut local_sp = sp;
            local_sp.width_pt = (f64::from(key.sr_q) * 2.0) / STAMP_DIM_STEPS;
            stroke_subpaths_target(
                ScanTarget::StrokeMask { min_dx: 0, min_dy: 0, width, cells: &mut raw_cells },
                &scratch.subpaths,
                &local_sp,
                1.0,
                local_clip,
                false,
                &mut scratch.scan,
            );
        }
    }
    reclaim_subpaths(&mut scratch.subpaths, &mut scratch.vec_pool);
    compact_coverage_mask(min_dx, min_dy, width, height, &raw_cells)
}
