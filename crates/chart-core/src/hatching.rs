//! Vector hatching fill compilation (`FillPattern`) into clipped `Path2D` strokes (`F4.7`).
//!
//! Hatching patterns compile directly to device-independent `Path2D` line segments clipped to the
//! target bar, box, slice, or legend swatch boundary, so `curvebook-render`, `curvebook-svg`, and
//! `curvebook-pdf` reproduce every pattern identically without backend-specific pattern shaders.

use curvebook_math::SafeClamp;
use curvebook_palette::{FillPattern, LineDashStyle, PaletteId, Rgba8};

use crate::scene::{FillPaint, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};

/// Inter-line hatch spacing and stroke width (in typographic points).
#[derive(Debug, Clone, Copy)]
#[doc(hidden)]
pub struct HatchMetrics {
    pub spacing_pt: f64,
    pub stroke_width_pt: f64,
}

impl HatchMetrics {
    /// Standard metrics for plot bars, boxes, violins, and slices.
    pub const PLOT: Self = Self {
        spacing_pt: 4.5,
        stroke_width_pt: 0.75, // design-token-exempt: vector hatch line stroke width for plot bars and boxes
    };
    /// Compact metrics for legend box swatches.
    pub const SWATCH: Self = Self {
        spacing_pt: 3.0,
        stroke_width_pt: 0.6, // design-token-exempt: vector hatch line stroke width for compact legend swatches
    };
}

const MAX_HATCH_LINES_PER_DIR: usize = 2_048;
const CURVE_FLATTEN_STEPS: usize = 16;

/// Resolve the effective [`FillPattern`] for a series, bar, box, or slice (`F4.7`, `F2.11`).
///
/// Explicit non-`Solid` patterns always win. When `explicit == FillPattern::Solid` on a
/// `UnifiedV1` graph using [`PaletteId::MonochromePrint`] with multiple categories/slices,
/// cycles deterministically through [`FillPattern::for_index`].
#[must_use]
#[doc(hidden)]
pub fn resolve_fill_pattern(explicit: FillPattern, palette: PaletteId, slot: usize, group_count: usize, legacy_v1: bool) -> FillPattern {
    if explicit != FillPattern::Solid {
        return explicit;
    }
    if !legacy_v1 && palette == PaletteId::MonochromePrint && group_count > 1 {
        return FillPattern::for_index(slot);
    }
    FillPattern::Solid
}

/// Resolve the effective [`LineDashStyle`] for a line series or survival curve (`F4.7`, `F2.11`).
///
/// Explicit non-`Solid` dash styles always win. When `explicit == LineDashStyle::Solid` on a
/// `UnifiedV1` graph using [`PaletteId::MonochromePrint`] with multiple line series,
/// cycles deterministically through [`LineDashStyle::for_index`].
#[must_use]
pub(crate) fn resolve_line_dash_style(
    explicit: LineDashStyle,
    palette: PaletteId,
    slot: usize,
    series_count: usize,
    legacy_v1: bool,
) -> LineDashStyle {
    if explicit != LineDashStyle::Solid {
        return explicit;
    }
    if !legacy_v1 && palette == PaletteId::MonochromePrint && series_count > 1 {
        return LineDashStyle::for_index(slot);
    }
    LineDashStyle::Solid
}

/// Choose high-contrast hatch ink (`BLACK` or `WHITE`) against `fill_color` composited over white
/// paper (`F3.6`).
#[must_use]
pub(crate) fn hatch_stroke_color(fill_color: Rgba8) -> Rgba8 {
    let alpha = f64::from(fill_color.a) / 255.0;
    let inv = 1.0 - alpha;
    let comp_r = (f64::from(fill_color.r) * alpha + 255.0 * inv).round().clamp_or_lo(0.0, 255.0) as u8;
    let comp_g = (f64::from(fill_color.g) * alpha + 255.0 * inv).round().clamp_or_lo(0.0, 255.0) as u8;
    let comp_b = (f64::from(fill_color.b) * alpha + 255.0 * inv).round().clamp_or_lo(0.0, 255.0) as u8;
    let composited = Rgba8::rgb(comp_r, comp_g, comp_b);
    if composited.contrast_ratio(Rgba8::WHITE) > composited.contrast_ratio(Rgba8::BLACK) { Rgba8::WHITE } else { Rgba8::BLACK }
}

/// Emit a filled-and-optionally-hatched rectangle into `primitives`.
#[doc(hidden)]
pub fn emit_patterned_rect(
    primitives: &mut Vec<ScenePrimitive>,
    rect: RectPt,
    fill_color: Rgba8,
    pattern: FillPattern,
    border: Option<StrokePaint>,
    clip: Option<RectPt>,
    metrics: HatchMetrics,
) {
    if pattern == FillPattern::Solid {
        primitives.push(ScenePrimitive::Path { path: Path2D::rect(rect), fill: Some(FillPaint::solid(fill_color)), stroke: border, clip });
        return;
    }
    primitives.push(ScenePrimitive::Path { path: Path2D::rect(rect), fill: Some(FillPaint::solid(fill_color)), stroke: None, clip });
    let hatch = hatch_path_for_rect(rect, pattern, metrics.spacing_pt);
    if !hatch.is_empty() {
        let stroke_w = if metrics.stroke_width_pt.is_finite() && metrics.stroke_width_pt >= 0.25 {
            metrics.stroke_width_pt
        } else {
            HatchMetrics::PLOT.stroke_width_pt
        };
        primitives.push(ScenePrimitive::Path {
            path: hatch,
            fill: None,
            stroke: Some(StrokePaint::solid(hatch_stroke_color(fill_color), stroke_w)),
            clip,
        });
    }
    if let Some(stroke) = border {
        primitives.push(ScenePrimitive::Path { path: Path2D::rect(rect), fill: None, stroke: Some(stroke), clip });
    }
}

/// Emit a filled-and-optionally-hatched arbitrary closed [`Path2D`] into `primitives`.
pub(crate) fn emit_patterned_path(
    primitives: &mut Vec<ScenePrimitive>,
    path: Path2D,
    fill_color: Rgba8,
    pattern: FillPattern,
    border: Option<StrokePaint>,
    clip: Option<RectPt>,
    metrics: HatchMetrics,
) {
    if pattern == FillPattern::Solid {
        primitives.push(ScenePrimitive::Path { path, fill: Some(FillPaint::solid(fill_color)), stroke: border, clip });
        return;
    }
    let hatch = hatch_path_for_path(&path, pattern, metrics.spacing_pt);
    primitives.push(ScenePrimitive::Path { path: path.clone(), fill: Some(FillPaint::solid(fill_color)), stroke: None, clip });
    if !hatch.is_empty() {
        let stroke_w = if metrics.stroke_width_pt.is_finite() && metrics.stroke_width_pt >= 0.25 {
            metrics.stroke_width_pt
        } else {
            HatchMetrics::PLOT.stroke_width_pt
        };
        primitives.push(ScenePrimitive::Path {
            path: hatch,
            fill: None,
            stroke: Some(StrokePaint::solid(hatch_stroke_color(fill_color), stroke_w)),
            clip,
        });
    }
    if let Some(stroke) = border {
        primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(stroke), clip });
    }
}

/// Compile clipped vector hatching strokes for `rect`.
#[must_use]
pub(crate) fn hatch_path_for_rect(rect: RectPt, pattern: FillPattern, spacing_pt: f64) -> Path2D {
    if pattern == FillPattern::Solid
        || !rect.x.is_finite()
        || !rect.y.is_finite()
        || !rect.width.is_finite()
        || !rect.height.is_finite()
        || rect.width <= 0.25
        || rect.height <= 0.25
    {
        return Path2D::new();
    }
    let poly = vec![
        PointPt::new(rect.x, rect.y),
        PointPt::new(rect.right(), rect.y),
        PointPt::new(rect.right(), rect.bottom()),
        PointPt::new(rect.x, rect.bottom()),
    ];
    hatch_path_for_polygons(&[poly], pattern, spacing_pt)
}

/// Compile clipped vector hatching strokes for an arbitrary closed [`Path2D`].
#[must_use]
pub(crate) fn hatch_path_for_path(path: &Path2D, pattern: FillPattern, spacing_pt: f64) -> Path2D {
    if pattern == FillPattern::Solid || path.commands.is_empty() {
        return Path2D::new();
    }
    let polygons = flatten_path_to_polygons(path);
    if polygons.is_empty() {
        return Path2D::new();
    }
    hatch_path_for_polygons(&polygons, pattern, spacing_pt)
}

fn hatch_path_for_polygons(polygons: &[Vec<PointPt>], pattern: FillPattern, spacing_pt: f64) -> Path2D {
    let inv_sqrt2 = std::f64::consts::FRAC_1_SQRT_2;
    let mut commands = Vec::new();
    match pattern {
        FillPattern::Solid => {}
        FillPattern::ForwardDiagonal => {
            // Line family `x + y = d` rises from bottom-left to top-right in screen coordinates.
            append_hatch_direction(polygons, inv_sqrt2, inv_sqrt2, spacing_pt, &mut commands);
        }
        FillPattern::BackwardDiagonal => {
            // Line family `x - y = d` descends from top-left to bottom-right in screen coordinates.
            append_hatch_direction(polygons, inv_sqrt2, -inv_sqrt2, spacing_pt, &mut commands);
        }
        FillPattern::Horizontal => {
            append_hatch_direction(polygons, 0.0, 1.0, spacing_pt, &mut commands);
        }
        FillPattern::Vertical => {
            append_hatch_direction(polygons, 1.0, 0.0, spacing_pt, &mut commands);
        }
        FillPattern::Cross => {
            append_hatch_direction(polygons, inv_sqrt2, inv_sqrt2, spacing_pt, &mut commands);
            append_hatch_direction(polygons, inv_sqrt2, -inv_sqrt2, spacing_pt, &mut commands);
        }
        FillPattern::Plus => {
            append_hatch_direction(polygons, 0.0, 1.0, spacing_pt, &mut commands);
            append_hatch_direction(polygons, 1.0, 0.0, spacing_pt, &mut commands);
        }
    }
    Path2D { commands }
}

fn append_hatch_direction(polygons: &[Vec<PointPt>], nx: f64, ny: f64, spacing_pt: f64, commands: &mut Vec<PathCmd>) {
    let tx = -ny;
    let ty = nx;

    let mut d_min = f64::INFINITY;
    let mut d_max = f64::NEG_INFINITY;
    for poly in polygons {
        for p in poly {
            if p.x.is_finite() && p.y.is_finite() {
                let d = p.x * nx + p.y * ny;
                d_min = d_min.min(d);
                d_max = d_max.max(d);
            }
        }
    }
    if !d_min.is_finite() || !d_max.is_finite() || d_max - d_min <= 1e-6 {
        return;
    }

    let step = if spacing_pt.is_finite() && spacing_pt >= 1.0 { spacing_pt } else { HatchMetrics::PLOT.spacing_pt };
    let start_k = (d_min / step).floor() as i64;
    let end_k = (d_max / step).ceil() as i64;
    let count = end_k.saturating_sub(start_k).saturating_add(1).max(0) as usize;

    let before_len = commands.len();
    let basis = ScanlineBasis { nx, ny, tx, ty };
    let mut hits = Vec::new();
    for i in 0..count.min(MAX_HATCH_LINES_PER_DIR) {
        let d = ((start_k.saturating_add(i as i64)) as f64 + 0.5) * step;
        if d <= d_min || d >= d_max {
            continue;
        }
        emit_scanline_segments(polygons, basis, d, &mut hits, commands);
    }

    // Ensure narrow bars/slices thinner than `step` still display a centered hatch stroke.
    if commands.len() == before_len {
        let d_mid = 0.5 * (d_min + d_max);
        emit_scanline_segments(polygons, basis, d_mid, &mut hits, commands);
    }
}

#[derive(Clone, Copy)]
struct ScanlineBasis {
    nx: f64,
    ny: f64,
    tx: f64,
    ty: f64,
}

fn emit_scanline_segments(polygons: &[Vec<PointPt>], basis: ScanlineBasis, d: f64, hits: &mut Vec<f64>, commands: &mut Vec<PathCmd>) {
    let ScanlineBasis { nx, ny, tx, ty } = basis;
    hits.clear();
    for poly in polygons {
        let n = poly.len();
        if n < 3 {
            continue;
        }
        for i in 0..n {
            let Some(&a) = poly.get(i) else { continue };
            let Some(&b) = poly.get((i + 1) % n) else { continue };
            let da = a.x * nx + a.y * ny - d;
            let db = b.x * nx + b.y * ny - d;
            if (da <= 0.0 && db > 0.0) || (db <= 0.0 && da > 0.0) {
                let denom = db - da;
                if denom.abs() > 1e-12 {
                    let u = -da / denom;
                    let sa = a.x * tx + a.y * ty;
                    let sb = b.x * tx + b.y * ty;
                    let s = sa + u * (sb - sa);
                    if s.is_finite() {
                        hits.push(s);
                    }
                }
            }
        }
    }
    if hits.len() < 2 {
        return;
    }
    hits.sort_unstable_by(f64::total_cmp);
    for &[s0, s1] in hits.as_chunks::<2>().0 {
        if s1 - s0 > 1e-3 {
            let p0 = PointPt::new(d * nx + s0 * tx, d * ny + s0 * ty);
            let p1 = PointPt::new(d * nx + s1 * tx, d * ny + s1 * ty);
            if p0.x.is_finite() && p0.y.is_finite() && p1.x.is_finite() && p1.y.is_finite() {
                commands.push(PathCmd::MoveTo(p0));
                commands.push(PathCmd::LineTo(p1));
            }
        }
    }
}

fn flatten_path_to_polygons(path: &Path2D) -> Vec<Vec<PointPt>> {
    let mut polys: Vec<Vec<PointPt>> = Vec::new();
    let mut cur_poly: Vec<PointPt> = Vec::new();
    let mut cur_pt = PointPt::new(0.0, 0.0);

    for cmd in &path.commands {
        match *cmd {
            PathCmd::MoveTo(p) => {
                if cur_poly.len() >= 3 {
                    polys.push(std::mem::take(&mut cur_poly));
                } else {
                    cur_poly.clear();
                }
                if p.x.is_finite() && p.y.is_finite() {
                    cur_poly.push(p);
                    cur_pt = p;
                }
            }
            PathCmd::LineTo(p) => {
                if p.x.is_finite() && p.y.is_finite() {
                    cur_poly.push(p);
                    cur_pt = p;
                }
            }
            PathCmd::QuadTo { control, to } => {
                if control.x.is_finite() && control.y.is_finite() && to.x.is_finite() && to.y.is_finite() {
                    for s in 1..=CURVE_FLATTEN_STEPS {
                        let t = (s as f64) / (CURVE_FLATTEN_STEPS as f64);
                        let omt = 1.0 - t;
                        let x = omt * omt * cur_pt.x + 2.0 * omt * t * control.x + t * t * to.x;
                        let y = omt * omt * cur_pt.y + 2.0 * omt * t * control.y + t * t * to.y;
                        cur_poly.push(PointPt::new(x, y));
                    }
                    cur_pt = to;
                }
            }
            PathCmd::CubicTo { c1, c2, to } => {
                if c1.x.is_finite() && c1.y.is_finite() && c2.x.is_finite() && c2.y.is_finite() && to.x.is_finite() && to.y.is_finite() {
                    for s in 1..=CURVE_FLATTEN_STEPS {
                        let t = (s as f64) / (CURVE_FLATTEN_STEPS as f64);
                        let omt = 1.0 - t;
                        let omt2 = omt * omt;
                        let t2 = t * t;
                        let x = omt2 * omt * cur_pt.x + 3.0 * omt2 * t * c1.x + 3.0 * omt * t2 * c2.x + t2 * t * to.x;
                        let y = omt2 * omt * cur_pt.y + 3.0 * omt2 * t * c1.y + 3.0 * omt * t2 * c2.y + t2 * t * to.y;
                        cur_poly.push(PointPt::new(x, y));
                    }
                    cur_pt = to;
                }
            }
            PathCmd::Close => {
                if cur_poly.len() >= 3 {
                    polys.push(std::mem::take(&mut cur_poly));
                } else {
                    cur_poly.clear();
                }
            }
        }
    }
    if cur_poly.len() >= 3 {
        polys.push(cur_poly);
    }
    polys
}
