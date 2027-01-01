//! Canonical scientific marker shapes, fill modes, and shared ellipse/polygon geometry.

use curvebook_doc::FigureStyleProfile;
use curvebook_math::SafeClamp;
use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle};

use crate::scene::{FillPaint, Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};

const ELLIPSE_KAPPA: f64 = 0.552_284_749_830_793_6;
/// Exact `sqrt(3) / 2` for equal-area equilateral triangle and hexagon geometry (`F2.5`).
const SQRT_3_OVER_2: f64 = 0.866_025_403_784_438_6;
/// Legacy `sqrt(3) / 2` literal preserved for `F2.11` scene equivalence.
const LEGACY_TRIANGLE_HALF_BASE: f64 = 0.866_025;
/// `sqrt(pi / 4)` so a square of half-side `r * SCALE` has area `pi * r^2`.
const EQUAL_AREA_SQUARE_SCALE: f64 = 0.886_226_925_452_757_9;
/// `sqrt(4 * pi / (3 * sqrt(3)))` so an equilateral triangle of circumradius `r * SCALE` has area `pi * r^2`.
const EQUAL_AREA_TRIANGLE_SCALE: f64 = 1.555_120_301_556_214;
/// `sqrt(pi / 2)` so a diamond of half-diagonal `r * SCALE` has area `pi * r^2`.
const EQUAL_AREA_DIAMOND_SCALE: f64 = 1.253_314_137_315_500_1;
/// `sqrt(2 * pi / (3 * sqrt(3)))` so a regular hexagon of circumradius `r * SCALE` has area `pi * r^2`.
const EQUAL_AREA_HEXAGON_SCALE: f64 = 1.099_636_110_791_267_8;
/// `sqrt(pi / (5 * 0.42 * sin(pi / 5)))` so a 5-pointed star (`r_in = 0.42 * r_out`) has area `pi * r^2`.
const EQUAL_AREA_STAR_SCALE: f64 = 1.595_349_888_564_227_4;
/// Nominal diameter at or below which small open/hollow markers receive the maximum optical stroke
/// boost (`R41.3`).
const OPEN_STROKE_BOOST_FULL_PT: f64 = 3.5;
/// Nominal diameter at or above which open/hollow markers use their unmodified stroke width (`R41.3`).
const OPEN_STROKE_BOOST_NONE_PT: f64 = 5.5;
/// Maximum optical stroke multiplier for small open/hollow markers (`R41.3`).
const OPEN_STROKE_BOOST_MAX: f64 = 1.15;
/// Maximum raw stroke width eligible for the small-size optical boost (`R41.3`).
const OPEN_STROKE_BOOST_MAX_RAW_SW: f64 = 1.25;
/// Upper cap on boosted stroke width relative to `eff_r` so the interior hole stays clear (`R41.3`).
const OPEN_STROKE_MAX_RATIO_OF_EFF_R: f64 = 0.65;
/// Minimum inset centerline radius relative to `eff_r` so the interior hole never collapses (`R41.3`).
const OPEN_MIN_CENTERLINE_RATIO: f64 = 0.35;
/// Absolute floor on the inset centerline radius in points (`R41.3`).
const OPEN_MIN_CENTERLINE_PT: f64 = 0.25;

/// Marker polygon sizing mode (`F2.5`, `F2.11`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MarkerSizingMode {
    /// Scale filled polygon markers so their visual area equals the circle's `π r²` (`UnifiedV1`).
    #[default]
    EqualArea,
    /// Inscribe every shape in `±r` to preserve pre-`R24.5` saved figure geometry (`LegacyV1`).
    LegacyInscribed,
}

impl MarkerSizingMode {
    /// Select the canonical marker sizing mode for a resolved [`FigureStyleProfile`].
    #[must_use]
    pub const fn from_profile(profile: FigureStyleProfile) -> Self {
        match profile {
            FigureStyleProfile::UnifiedV1 => Self::EqualArea,
            FigureStyleProfile::LegacyV1 => Self::LegacyInscribed,
        }
    }
}

/// Effective outer radius of `shape` for nominal circle radius `r` under `mode`.
#[must_use]
pub fn marker_effective_radius(r: f64, shape: MarkerShape, mode: MarkerSizingMode) -> f64 {
    match mode {
        MarkerSizingMode::LegacyInscribed => r,
        MarkerSizingMode::EqualArea => match shape {
            MarkerShape::Square => r * EQUAL_AREA_SQUARE_SCALE,
            MarkerShape::TriangleUp | MarkerShape::TriangleDown => r * EQUAL_AREA_TRIANGLE_SCALE,
            MarkerShape::Diamond => r * EQUAL_AREA_DIAMOND_SCALE,
            MarkerShape::Hexagon => r * EQUAL_AREA_HEXAGON_SCALE,
            MarkerShape::Star => r * EQUAL_AREA_STAR_SCALE,
            MarkerShape::Circle | MarkerShape::Cross | MarkerShape::Plus | MarkerShape::HorizontalBar | MarkerShape::VerticalBar => r,
        },
    }
}

/// Construct a smooth closed cubic-Bezier ellipse inside `r`.
#[must_use]
pub fn ellipse_path(r: RectPt) -> Path2D {
    rotated_ellipse_path(r.x + 0.5 * r.width, r.y + 0.5 * r.height, 0.5 * r.width, 0.5 * r.height, 0.0)
}

/// Construct a smooth closed cubic-Bezier ellipse centered at `(cx, cy)` with semi-axes `(rx, ry)`
/// rotated clockwise by `angle_rad` radians.
#[must_use]
pub fn rotated_ellipse_path(cx: f64, cy: f64, rx: f64, ry: f64, angle_rad: f64) -> Path2D {
    if !cx.is_finite() || !cy.is_finite() || !rx.is_finite() || !ry.is_finite() {
        return Path2D::new();
    }
    let safe_angle = if angle_rad.is_finite() { angle_rad } else { 0.0 };
    let (sin_a, cos_a) = safe_angle.sin_cos();
    let xf = |lx: f64, ly: f64| PointPt::new(cx + lx * cos_a - ly * sin_a, cy + lx * sin_a + ly * cos_a);
    let ox = rx * ELLIPSE_KAPPA;
    let oy = ry * ELLIPSE_KAPPA;
    Path2D {
        commands: vec![
            PathCmd::MoveTo(xf(rx, 0.0)),
            PathCmd::CubicTo { c1: xf(rx, oy), c2: xf(ox, ry), to: xf(0.0, ry) },
            PathCmd::CubicTo { c1: xf(-ox, ry), c2: xf(-rx, oy), to: xf(-rx, 0.0) },
            PathCmd::CubicTo { c1: xf(-rx, -oy), c2: xf(-ox, -ry), to: xf(0.0, -ry) },
            PathCmd::CubicTo { c1: xf(ox, -ry), c2: xf(rx, -oy), to: xf(rx, 0.0) },
            PathCmd::Close,
        ],
    }
}

/// Return the axis-aligned intersection of `a` and `b` (clamped to non-negative width/height).
#[must_use]
#[doc(hidden)]
pub fn intersect_rects(a: RectPt, b: RectPt) -> RectPt {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    RectPt::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Build the canonical [`Path2D`] geometry for any of the 11 [`MarkerShape`] variants centered at
/// `center` with nominal circle radius `radius`, using equal-area filled polygon scaling (`F2.5`).
#[must_use]
pub fn build_marker_path(center: PointPt, radius: f64, shape: MarkerShape) -> Path2D {
    build_marker_path_with_mode(center, radius, shape, MarkerSizingMode::EqualArea)
}

/// Build the canonical [`Path2D`] geometry for any of the 11 [`MarkerShape`] variants centered at
/// `center` with nominal circle radius `radius` under an explicit [`MarkerSizingMode`] (`F2.5`, `F2.11`).
#[must_use]
pub fn build_marker_path_with_mode(center: PointPt, radius: f64, shape: MarkerShape, mode: MarkerSizingMode) -> Path2D {
    if !center.x.is_finite() || !center.y.is_finite() {
        return Path2D::new();
    }
    let base_r = if radius.is_finite() { radius.max(0.5) } else { 0.5 };
    let r = marker_effective_radius(base_r, shape, mode);
    let tri_hb = match mode {
        MarkerSizingMode::EqualArea => SQRT_3_OVER_2,
        MarkerSizingMode::LegacyInscribed => LEGACY_TRIANGLE_HALF_BASE,
    };
    build_marker_path_at_radius_with_tri_hb(center, r, shape, tri_hb)
}

/// Build marker [`Path2D`] geometry directly at an already-computed effective radius `eff_r`
/// without re-clamping to the public `0.5 pt` nominal floor (`R41.3`).
fn build_marker_path_at_radius(center: PointPt, eff_r: f64, shape: MarkerShape) -> Path2D {
    build_marker_path_at_radius_with_tri_hb(center, eff_r, shape, SQRT_3_OVER_2)
}

fn build_marker_path_at_radius_with_tri_hb(center: PointPt, eff_r: f64, shape: MarkerShape, tri_hb: f64) -> Path2D {
    if !center.x.is_finite() || !center.y.is_finite() || !eff_r.is_finite() {
        return Path2D::new();
    }
    let r = eff_r.max(0.0);
    let c = center;
    match shape {
        MarkerShape::Circle => ellipse_path(RectPt::new(c.x - r, c.y - r, 2.0 * r, 2.0 * r)),
        MarkerShape::Square => Path2D::rect(RectPt::new(c.x - r, c.y - r, 2.0 * r, 2.0 * r)),
        MarkerShape::TriangleUp => Path2D::polygon(&[
            PointPt::new(c.x, c.y - r),
            PointPt::new(c.x + tri_hb * r, c.y + 0.5 * r),
            PointPt::new(c.x - tri_hb * r, c.y + 0.5 * r),
        ]),
        MarkerShape::TriangleDown => Path2D::polygon(&[
            PointPt::new(c.x, c.y + r),
            PointPt::new(c.x + tri_hb * r, c.y - 0.5 * r),
            PointPt::new(c.x - tri_hb * r, c.y - 0.5 * r),
        ]),
        MarkerShape::Diamond => {
            Path2D::polygon(&[PointPt::new(c.x, c.y - r), PointPt::new(c.x + r, c.y), PointPt::new(c.x, c.y + r), PointPt::new(c.x - r, c.y)])
        }
        MarkerShape::Hexagon => {
            let mut pts = Vec::with_capacity(6);
            for i in 0..6 {
                let ang = (i as f64) * std::f64::consts::FRAC_PI_3 - std::f64::consts::FRAC_PI_6;
                pts.push(PointPt::new(c.x + r * ang.cos(), c.y + r * ang.sin()));
            }
            Path2D::polygon(&pts)
        }
        MarkerShape::Star => {
            let mut pts = Vec::with_capacity(10);
            for i in 0..10 {
                let ang = (i as f64) * std::f64::consts::PI / 5.0 - std::f64::consts::FRAC_PI_2;
                let rad = if i % 2 == 0 { r } else { r * 0.42 };
                pts.push(PointPt::new(c.x + rad * ang.cos(), c.y + rad * ang.sin()));
            }
            Path2D::polygon(&pts)
        }
        MarkerShape::Cross => {
            let d = r * 0.72;
            Path2D {
                commands: vec![
                    PathCmd::MoveTo(PointPt::new(c.x - d, c.y - d)),
                    PathCmd::LineTo(PointPt::new(c.x + d, c.y + d)),
                    PathCmd::MoveTo(PointPt::new(c.x - d, c.y + d)),
                    PathCmd::LineTo(PointPt::new(c.x + d, c.y - d)),
                ],
            }
        }
        MarkerShape::Plus => Path2D {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(c.x - r, c.y)),
                PathCmd::LineTo(PointPt::new(c.x + r, c.y)),
                PathCmd::MoveTo(PointPt::new(c.x, c.y - r)),
                PathCmd::LineTo(PointPt::new(c.x, c.y + r)),
            ],
        },
        MarkerShape::HorizontalBar => Path2D::line(PointPt::new(c.x - r, c.y), PointPt::new(c.x + r, c.y)),
        MarkerShape::VerticalBar => Path2D::line(PointPt::new(c.x, c.y - r), PointPt::new(c.x, c.y + r)),
    }
}

/// Compute optically compensated `(open_eff_r, adj_sw)` for a closed [`MarkerFillMode::Open`]
/// marker under [`MarkerSizingMode::EqualArea`] (`R41.3`).
///
/// A hollow marker stroked along the equal-area centerline blooms outward by `+0.5 * stroke_w`
/// while looking visually lighter at small diameters (`3–5 pt`). Applying a smooth, bounded small-size
/// stroke boost and insetting the centerline by `0.5 * adj_sw` (clamped so the inner hole stays open)
/// keeps the outer silhouette aligned with equal-area `Filled` markers.
fn open_marker_compensation(size_pt: f64, eff_r: f64, raw_sw: f64) -> (f64, f64) {
    let boost = if size_pt.is_finite() && size_pt < OPEN_STROKE_BOOST_NONE_PT && raw_sw <= OPEN_STROKE_BOOST_MAX_RAW_SW {
        let clamped_size = size_pt.clamp_or_lo(OPEN_STROKE_BOOST_FULL_PT, OPEN_STROKE_BOOST_NONE_PT);
        let t = (OPEN_STROKE_BOOST_NONE_PT - clamped_size) / (OPEN_STROKE_BOOST_NONE_PT - OPEN_STROKE_BOOST_FULL_PT);
        1.0 + (OPEN_STROKE_BOOST_MAX - 1.0) * t
    } else {
        1.0
    };
    let boosted_sw = (raw_sw * boost).min(OPEN_STROKE_MAX_RATIO_OF_EFF_R * eff_r);
    let adj_sw = raw_sw.max(boosted_sw);
    let open_eff_r = (eff_r - 0.5 * adj_sw).max(OPEN_MIN_CENTERLINE_RATIO * eff_r).max(OPEN_MIN_CENTERLINE_PT);
    (open_eff_r, adj_sw)
}

/// Emit any of the 11 [`MarkerShape`]s and 6 [`MarkerFillMode`]s at `center`, preserving and
/// intersecting any incoming `clip` rectangle for semi-filled markers.
pub fn emit_marker(primitives: &mut Vec<ScenePrimitive>, center: PointPt, style: &MarkerStyle, clip: Option<RectPt>) {
    emit_marker_with_mode(primitives, center, style, clip, MarkerSizingMode::EqualArea);
}

/// Emit any of the 11 [`MarkerShape`]s and 6 [`MarkerFillMode`]s at `center` using an explicit
/// [`MarkerSizingMode`], preserving and intersecting any incoming `clip` rectangle.
pub fn emit_marker_with_mode(
    primitives: &mut Vec<ScenePrimitive>,
    center: PointPt,
    style: &MarkerStyle,
    clip: Option<RectPt>,
    mode: MarkerSizingMode,
) {
    if !center.x.is_finite() || !center.y.is_finite() {
        return;
    }
    let base_r = if style.size_pt.is_finite() { (style.size_pt * 0.5).max(0.5) } else { 0.5 };
    let eff_r = marker_effective_radius(base_r, style.shape, mode);
    let safe_stroke_w = if style.stroke_width_pt.is_finite() { style.stroke_width_pt } else { 0.0 };
    let stroke = (safe_stroke_w > 0.0).then(|| StrokePaint::solid(style.stroke_color, safe_stroke_w));

    if is_open_stroke_shape(style.shape) {
        let path = build_marker_path_with_mode(center, base_r, style.shape, mode);
        let line_stroke = Some(StrokePaint::solid(style.stroke_color, safe_stroke_w.max(1.0)));
        primitives.push(ScenePrimitive::Path { path, fill: None, stroke: line_stroke, clip });
        return;
    }

    match style.fill_mode {
        MarkerFillMode::Filled => {
            let path = build_marker_path_with_mode(center, base_r, style.shape, mode);
            primitives.push(ScenePrimitive::Path { path, fill: Some(FillPaint::solid(style.fill_color)), stroke, clip });
        }
        MarkerFillMode::Open => {
            if mode == MarkerSizingMode::EqualArea {
                let raw_sw = if safe_stroke_w > 0.0 { safe_stroke_w } else { 1.0 };
                let (open_eff_r, adj_sw) = open_marker_compensation(style.size_pt, eff_r, raw_sw);
                let path = build_marker_path_at_radius(center, open_eff_r, style.shape);
                primitives.push(ScenePrimitive::Path { path, fill: None, stroke: Some(StrokePaint::solid(style.stroke_color, adj_sw)), clip });
            } else {
                let path = build_marker_path_with_mode(center, base_r, style.shape, mode);
                primitives.push(ScenePrimitive::Path {
                    path,
                    fill: None,
                    stroke: stroke.or_else(|| Some(StrokePaint::solid(style.stroke_color, 1.0))),
                    clip,
                });
            }
        }
        MarkerFillMode::SemiFilledTop | MarkerFillMode::SemiFilledBottom | MarkerFillMode::SemiFilledLeft | MarkerFillMode::SemiFilledRight => {
            let path = build_marker_path_with_mode(center, base_r, style.shape, mode);
            let half_rect = semi_fill_rect(center, eff_r, style.fill_mode);
            let combined_clip = clip.map_or(half_rect, |c| intersect_rects(c, half_rect));
            primitives.push(ScenePrimitive::Path {
                path: path.clone(),
                fill: Some(FillPaint::solid(style.fill_color)),
                stroke: None,
                clip: Some(combined_clip),
            });
            primitives.push(ScenePrimitive::Path {
                path,
                fill: None,
                stroke: stroke.or_else(|| Some(StrokePaint::solid(style.stroke_color, 1.0))),
                clip,
            });
        }
    }
}

const fn is_open_stroke_shape(shape: MarkerShape) -> bool {
    matches!(shape, MarkerShape::Cross | MarkerShape::Plus | MarkerShape::HorizontalBar | MarkerShape::VerticalBar)
}

fn semi_fill_rect(center: PointPt, r: f64, mode: MarkerFillMode) -> RectPt {
    let pad = r + 1.0;
    match mode {
        MarkerFillMode::SemiFilledTop => RectPt::new(center.x - pad, center.y - pad, 2.0 * pad, pad),
        MarkerFillMode::SemiFilledBottom => RectPt::new(center.x - pad, center.y, 2.0 * pad, pad),
        MarkerFillMode::SemiFilledLeft => RectPt::new(center.x - pad, center.y - pad, pad, 2.0 * pad),
        MarkerFillMode::SemiFilledRight => RectPt::new(center.x, center.y - pad, pad, 2.0 * pad),
        MarkerFillMode::Filled | MarkerFillMode::Open => RectPt::new(center.x - pad, center.y - pad, 2.0 * pad, 2.0 * pad),
    }
}

#[cfg(test)]
mod tests {
    use curvebook_palette::{MarkerFillMode, MarkerShape, MarkerStyle, Rgba8};

    use super::{MarkerSizingMode, build_marker_path, build_marker_path_with_mode, emit_marker, emit_marker_with_mode, marker_effective_radius};
    use crate::scene::{Path2D, PathCmd, PointPt, RectPt, ScenePrimitive, StrokePaint};

    const CLOSED_SHAPES: [MarkerShape; 7] = [
        MarkerShape::Circle,
        MarkerShape::Square,
        MarkerShape::TriangleUp,
        MarkerShape::TriangleDown,
        MarkerShape::Diamond,
        MarkerShape::Hexagon,
        MarkerShape::Star,
    ];

    const OPEN_STROKE_SHAPES: [MarkerShape; 4] = [MarkerShape::Cross, MarkerShape::Plus, MarkerShape::HorizontalBar, MarkerShape::VerticalBar];

    fn measured_centerline_radius(path: &Path2D, center: PointPt, shape: MarkerShape) -> f64 {
        let mut max_r = 0.0_f64;
        for cmd in &path.commands {
            let p = match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::QuadTo { to: p, .. } | PathCmd::CubicTo { to: p, .. } => p,
                PathCmd::Close => continue,
            };
            let dx = (p.x - center.x).abs();
            let dy = (p.y - center.y).abs();
            let d = match shape {
                MarkerShape::Square => dx.max(dy),
                _ => dx.hypot(dy),
            };
            if d > max_r {
                max_r = d;
            }
        }
        max_r
    }

    fn assert_path_all_finite(path: &Path2D) {
        assert!(!path.commands.is_empty(), "expected non-empty path");
        for cmd in &path.commands {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                    assert!(p.x.is_finite() && p.y.is_finite(), "non-finite vertex: {p:?}");
                }
                PathCmd::QuadTo { control, to } => {
                    assert!(
                        control.x.is_finite() && control.y.is_finite() && to.x.is_finite() && to.y.is_finite(),
                        "non-finite quad control/end point: {control:?}, {to:?}"
                    );
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    assert!(
                        c1.x.is_finite() && c1.y.is_finite() && c2.x.is_finite() && c2.y.is_finite() && to.x.is_finite() && to.y.is_finite(),
                        "non-finite cubic control/end point: {c1:?}, {c2:?}, {to:?}"
                    );
                }
                PathCmd::Close => {}
            }
        }
    }

    #[test]
    fn semi_filled_marker_intersects_incoming_clip_rect() {
        let plot_clip = RectPt::new(50.0, 20.0, 100.0, 80.0);
        // Marker positioned near the top-left corner of `plot_clip` so its half-rect extends past `plot_clip`.
        let edge_center = PointPt::new(51.0, 21.0);
        for fill_mode in
            [MarkerFillMode::SemiFilledTop, MarkerFillMode::SemiFilledBottom, MarkerFillMode::SemiFilledLeft, MarkerFillMode::SemiFilledRight]
        {
            let style = MarkerStyle {
                shape: MarkerShape::Circle,
                size_pt: 10.0,
                fill_mode,
                fill_color: Rgba8::rgb(0, 114, 178),
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 0.9,
            };
            let mut prims = Vec::new();
            emit_marker(&mut prims, edge_center, &style, Some(plot_clip));
            assert_eq!(prims.len(), 2, "semi-filled marker emits fill + stroke primitives");
            let fill_clip = match prims.first() {
                Some(ScenePrimitive::Path { clip: Some(c), fill: Some(_), .. }) => *c,
                other => {
                    assert!(other.is_none(), "expected clipped fill path as first primitive, got {other:?}");
                    continue;
                }
            };
            assert!(fill_clip.x >= plot_clip.x - 1e-12, "{fill_mode:?}: fill clip left escaped plot_clip");
            assert!(fill_clip.y >= plot_clip.y - 1e-12, "{fill_mode:?}: fill clip top escaped plot_clip");
            assert!(fill_clip.right() <= plot_clip.right() + 1e-12, "{fill_mode:?}: fill clip right escaped plot_clip");
            assert!(fill_clip.bottom() <= plot_clip.bottom() + 1e-12, "{fill_mode:?}: fill clip bottom escaped plot_clip");
        }
    }

    #[test]
    fn all_eleven_marker_shapes_build_non_empty_paths() {
        let shapes = [
            MarkerShape::Circle,
            MarkerShape::Square,
            MarkerShape::TriangleUp,
            MarkerShape::TriangleDown,
            MarkerShape::Diamond,
            MarkerShape::Hexagon,
            MarkerShape::Star,
            MarkerShape::Cross,
            MarkerShape::Plus,
            MarkerShape::HorizontalBar,
            MarkerShape::VerticalBar,
        ];
        for shape in shapes {
            let path = build_marker_path(PointPt::new(10.0, 20.0), 4.0, shape);
            assert!(!path.commands.is_empty(), "{shape:?} produced empty path");
        }
    }

    #[test]
    fn non_finite_marker_and_ellipse_inputs_never_emit_non_finite_coords_or_strokes() {
        use crate::scene::PathCmd;

        let ell_nan_angle = super::rotated_ellipse_path(10.0, 20.0, 5.0, 3.0, f64::NAN);
        assert!(!ell_nan_angle.commands.is_empty());
        for cmd in &ell_nan_angle.commands {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) | PathCmd::CubicTo { to: p, .. } = *cmd {
                assert!(p.x.is_finite() && p.y.is_finite());
            }
        }
        assert!(super::rotated_ellipse_path(f64::NAN, 0.0, 5.0, 5.0, 0.0).commands.is_empty());

        let inf_path = super::build_marker_path(PointPt::new(10.0, 10.0), f64::INFINITY, MarkerShape::Square);
        for cmd in &inf_path.commands {
            if let PathCmd::MoveTo(p) | PathCmd::LineTo(p) = *cmd {
                assert!(p.x.is_finite() && p.y.is_finite());
            }
        }

        let mut prims = Vec::new();
        let bad_style = MarkerStyle {
            shape: MarkerShape::Cross,
            size_pt: f64::INFINITY,
            fill_mode: MarkerFillMode::Filled,
            fill_color: Rgba8::BLACK,
            stroke_color: Rgba8::BLACK,
            stroke_width_pt: f64::INFINITY,
        };
        emit_marker(&mut prims, PointPt::new(15.0, 15.0), &bad_style, None);
        assert_eq!(prims.len(), 1);
        if let ScenePrimitive::Path { stroke: Some(s), .. } = &prims[0] {
            assert!(s.width_pt.is_finite() && s.width_pt > 0.0);
        } else {
            panic!("expected stroked cross marker");
        }
    }

    #[test]
    fn open_equal_area_compensates_envelope_and_preserves_hole_across_shapes_and_sizes() {
        let center = PointPt::new(40.0, 60.0);
        let sizes: [f64; 6] = [2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
        let strokes: [f64; 4] = [0.0, 0.75, 1.0, 2.0];

        for shape in CLOSED_SHAPES {
            for &size_pt in &sizes {
                let eff_r = marker_effective_radius((size_pt * 0.5).max(0.5), shape, MarkerSizingMode::EqualArea);
                let filled_style = MarkerStyle {
                    shape,
                    size_pt,
                    fill_mode: MarkerFillMode::Filled,
                    fill_color: Rgba8::rgb(0, 114, 178),
                    stroke_color: Rgba8::BLACK,
                    stroke_width_pt: 0.0,
                };
                let mut filled_prims = Vec::new();
                emit_marker_with_mode(&mut filled_prims, center, &filled_style, None, MarkerSizingMode::EqualArea);
                assert_eq!(filled_prims.len(), 1);
                let filled_r = match &filled_prims[0] {
                    ScenePrimitive::Path { path, .. } => measured_centerline_radius(path, center, shape),
                    other => panic!("expected Path for filled marker, got {other:?}"),
                };
                assert!((filled_r - eff_r).abs() < 1e-12, "{shape:?} @ {size_pt}pt: filled_r={filled_r} != eff_r={eff_r}");

                for &sw in &strokes {
                    let raw_sw = if sw > 0.0 { sw } else { 1.0 };
                    let open_style = MarkerStyle {
                        shape,
                        size_pt,
                        fill_mode: MarkerFillMode::Open,
                        fill_color: Rgba8::rgb(0, 114, 178),
                        stroke_color: Rgba8::BLACK,
                        stroke_width_pt: sw,
                    };
                    let mut open_prims = Vec::new();
                    emit_marker_with_mode(&mut open_prims, center, &open_style, None, MarkerSizingMode::EqualArea);
                    assert_eq!(open_prims.len(), 1);
                    let (open_path, open_stroke) = match &open_prims[0] {
                        ScenePrimitive::Path { path, fill: None, stroke: Some(s), .. } => (path, *s),
                        other => panic!("expected hollow stroked Path for {shape:?} @ {size_pt}pt, got {other:?}"),
                    };
                    assert_path_all_finite(open_path);
                    let open_r = measured_centerline_radius(open_path, center, shape);
                    let hole_floor = (0.35 * eff_r).max(0.25);

                    assert!(
                        open_stroke.width_pt >= raw_sw - 1e-12,
                        "{shape:?} @ {size_pt}pt sw={sw}: adj_sw {} shrunk below raw_sw {raw_sw}",
                        open_stroke.width_pt
                    );
                    assert!(
                        open_r >= 0.35 * eff_r - 1e-12 && open_r >= 0.25 - 1e-12,
                        "{shape:?} @ {size_pt}pt sw={sw}: open_r={open_r} violated hole floor (eff_r={eff_r})"
                    );

                    let unclipped_inset = eff_r - 0.5 * open_stroke.width_pt;
                    if unclipped_inset >= hole_floor - 1e-12 {
                        let outer_envelope = open_r + 0.5 * open_stroke.width_pt;
                        assert!(
                            (outer_envelope - filled_r).abs() < 1e-12,
                            "{shape:?} @ {size_pt}pt sw={sw}: outer envelope {outer_envelope} != filled silhouette {filled_r}"
                        );
                    } else {
                        assert!(
                            (open_r - hole_floor).abs() < 1e-12,
                            "{shape:?} @ {size_pt}pt sw={sw}: hole-clamped open_r {open_r} != floor {hole_floor}"
                        );
                    }
                }
            }
        }

        // Open-stroke shapes (Cross, Plus, HorizontalBar, VerticalBar) stay uncompensated across all sizes.
        for shape in OPEN_STROKE_SHAPES {
            for &size_pt in &sizes {
                for &sw in &strokes {
                    let style = MarkerStyle {
                        shape,
                        size_pt,
                        fill_mode: MarkerFillMode::Open,
                        fill_color: Rgba8::BLACK,
                        stroke_color: Rgba8::rgb(213, 94, 0),
                        stroke_width_pt: sw,
                    };
                    let mut prims = Vec::new();
                    emit_marker_with_mode(&mut prims, center, &style, None, MarkerSizingMode::EqualArea);
                    assert_eq!(prims.len(), 1);
                    let expected_path = build_marker_path_with_mode(center, (size_pt * 0.5).max(0.5), shape, MarkerSizingMode::EqualArea);
                    let expected_stroke = StrokePaint::solid(style.stroke_color, sw.max(1.0));
                    assert_eq!(
                        prims[0],
                        ScenePrimitive::Path { path: expected_path, fill: None, stroke: Some(expected_stroke), clip: None },
                        "open-stroke shape {shape:?} @ {size_pt}pt sw={sw} must remain unchanged"
                    );
                }
            }
        }
    }

    #[test]
    fn open_equal_area_optical_stroke_boost_interpolates_and_respects_caps() {
        let center = PointPt::new(25.0, 25.0);

        let stroke_at = |shape: MarkerShape, size_pt: f64, sw: f64| -> (f64, f64) {
            let style = MarkerStyle {
                shape,
                size_pt,
                fill_mode: MarkerFillMode::Open,
                fill_color: Rgba8::BLACK,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: sw,
            };
            let mut prims = Vec::new();
            emit_marker_with_mode(&mut prims, center, &style, None, MarkerSizingMode::EqualArea);
            match &prims[0] {
                ScenePrimitive::Path { path, stroke: Some(s), .. } => (measured_centerline_radius(path, center, shape), s.width_pt),
                other => panic!("expected stroked Path, got {other:?}"),
            }
        };

        // Smooth linear boost for raw_sw = 0.75 across 3.0..=8.0 pt on Circle.
        let (_, sw_30) = stroke_at(MarkerShape::Circle, 3.0, 0.75);
        let (_, sw_35) = stroke_at(MarkerShape::Circle, 3.5, 0.75);
        let (_, sw_45) = stroke_at(MarkerShape::Circle, 4.5, 0.75);
        let (_, sw_50) = stroke_at(MarkerShape::Circle, 5.0, 0.75);
        let (_, sw_55) = stroke_at(MarkerShape::Circle, 5.5, 0.75);
        let (_, sw_60) = stroke_at(MarkerShape::Circle, 6.0, 0.75);
        let (_, sw_80) = stroke_at(MarkerShape::Circle, 8.0, 0.75);

        assert!((sw_30 - 0.75 * 1.15).abs() < 1e-12, "3.0pt should get full 1.15x boost, got {sw_30}");
        assert!((sw_35 - 0.75 * 1.15).abs() < 1e-12, "3.5pt should get full 1.15x boost, got {sw_35}");
        assert!((sw_45 - 0.75 * 1.075).abs() < 1e-12, "4.5pt should get midpoint 1.075x boost, got {sw_45}");
        assert!((sw_50 - 0.75 * 1.0375).abs() < 1e-12, "5.0pt should get quarter 1.0375x boost, got {sw_50}");
        assert!((sw_55 - 0.75).abs() < 1e-12, "5.5pt should return to 1.0x, got {sw_55}");
        assert!((sw_60 - 0.75).abs() < 1e-12, "6.0pt should return to 1.0x, got {sw_60}");
        assert!((sw_80 - 0.75).abs() < 1e-12, "8.0pt should return to 1.0x, got {sw_80}");
        assert!(sw_30 >= sw_35 && sw_35 > sw_45 && sw_45 > sw_50 && sw_50 > sw_55);

        // Explicit thick user strokes (> 1.25 pt) are never inflated.
        let (_, thick_sw) = stroke_at(MarkerShape::Circle, 4.0, 1.5);
        assert!((thick_sw - 1.5).abs() < 1e-12, "explicit thick stroke should not be boosted, got {thick_sw}");

        // Tiny square (size_pt = 1.0 => eff_r ≈ 0.443) with raw_sw = 1.0 clamps centerline to 0.25 pt
        // without being re-clamped up to the 0.5 pt public radius floor.
        let (tiny_r, tiny_sw) = stroke_at(MarkerShape::Square, 1.0, 1.0);
        assert!((tiny_sw - 1.0).abs() < 1e-12);
        assert!((tiny_r - 0.25).abs() < 1e-12, "expected 0.25 pt centerline floor, got {tiny_r}");
    }

    #[test]
    fn legacy_inscribed_filled_and_semi_filled_markers_are_unchanged() {
        let center = PointPt::new(30.0, 50.0);
        let sizes: [f64; 6] = [2.0, 3.0, 4.0, 5.0, 6.0, 8.0];
        let semi_modes =
            [MarkerFillMode::SemiFilledTop, MarkerFillMode::SemiFilledBottom, MarkerFillMode::SemiFilledLeft, MarkerFillMode::SemiFilledRight];

        for shape in CLOSED_SHAPES {
            for &size_pt in &sizes {
                let base_r = (size_pt * 0.5).max(0.5);

                // LegacyInscribed + Open must stay bit-for-bit identical to uncompensated geometry.
                let legacy_style = MarkerStyle {
                    shape,
                    size_pt,
                    fill_mode: MarkerFillMode::Open,
                    fill_color: Rgba8::rgb(0, 114, 178),
                    stroke_color: Rgba8::BLACK,
                    stroke_width_pt: 0.8,
                };
                let mut legacy_prims = Vec::new();
                emit_marker_with_mode(&mut legacy_prims, center, &legacy_style, None, MarkerSizingMode::LegacyInscribed);
                assert_eq!(legacy_prims.len(), 1);
                let expected_legacy_path = build_marker_path_with_mode(center, base_r, shape, MarkerSizingMode::LegacyInscribed);
                assert_eq!(
                    legacy_prims[0],
                    ScenePrimitive::Path { path: expected_legacy_path, fill: None, stroke: Some(StrokePaint::solid(Rgba8::BLACK, 0.8)), clip: None }
                );

                // EqualArea + Filled must keep un-inset equal-area path and raw stroke.
                let filled_style = MarkerStyle { fill_mode: MarkerFillMode::Filled, ..legacy_style };
                let mut filled_prims = Vec::new();
                emit_marker_with_mode(&mut filled_prims, center, &filled_style, None, MarkerSizingMode::EqualArea);
                assert_eq!(filled_prims.len(), 1);
                let expected_ea_path = build_marker_path_with_mode(center, base_r, shape, MarkerSizingMode::EqualArea);
                if let ScenePrimitive::Path { path, fill: Some(_), stroke: Some(s), clip: None } = &filled_prims[0] {
                    assert_eq!(*path, expected_ea_path);
                    assert!((s.width_pt - 0.8).abs() < 1e-12);
                } else {
                    panic!("expected filled+stroked equal-area Path");
                }

                // EqualArea + SemiFilled* must keep un-inset equal-area paths and raw outline stroke.
                for semi_mode in semi_modes {
                    let semi_style = MarkerStyle { fill_mode: semi_mode, ..legacy_style };
                    let mut semi_prims = Vec::new();
                    emit_marker_with_mode(&mut semi_prims, center, &semi_style, None, MarkerSizingMode::EqualArea);
                    assert_eq!(semi_prims.len(), 2);
                    if let ScenePrimitive::Path { path: fill_path, fill: Some(_), stroke: None, clip: Some(_) } = &semi_prims[0] {
                        assert_eq!(*fill_path, expected_ea_path);
                    } else {
                        panic!("expected clipped fill primitive for {semi_mode:?}");
                    }
                    if let ScenePrimitive::Path { path: stroke_path, fill: None, stroke: Some(s), clip: None } = &semi_prims[1] {
                        assert_eq!(*stroke_path, expected_ea_path);
                        assert!((s.width_pt - 0.8).abs() < 1e-12);
                    } else {
                        panic!("expected outline stroke primitive for {semi_mode:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn open_marker_non_finite_inputs_never_emit_nan_or_inf() {
        let bad_centers = [PointPt::new(f64::NAN, 10.0), PointPt::new(10.0, f64::INFINITY), PointPt::new(f64::NEG_INFINITY, 0.0)];
        for center in bad_centers {
            let style = MarkerStyle {
                shape: MarkerShape::Circle,
                size_pt: 4.0,
                fill_mode: MarkerFillMode::Open,
                fill_color: Rgba8::BLACK,
                stroke_color: Rgba8::BLACK,
                stroke_width_pt: 1.0,
            };
            let mut prims = Vec::new();
            emit_marker(&mut prims, center, &style, None);
            assert!(prims.is_empty(), "non-finite center {center:?} must emit no primitives");
        }

        let edge_sizes = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -4.0, 0.0, -f64::MAX];
        let edge_strokes = [f64::NAN, f64::INFINITY, f64::NEG_INFINITY, -2.0, 0.0, 0.5];
        let center = PointPt::new(12.0, 18.0);

        for shape in [MarkerShape::Circle, MarkerShape::Square, MarkerShape::TriangleUp, MarkerShape::Star, MarkerShape::Cross] {
            for &size_pt in &edge_sizes {
                for &stroke_width_pt in &edge_strokes {
                    let style = MarkerStyle {
                        shape,
                        size_pt,
                        fill_mode: MarkerFillMode::Open,
                        fill_color: Rgba8::BLACK,
                        stroke_color: Rgba8::BLACK,
                        stroke_width_pt,
                    };
                    let mut prims = Vec::new();
                    emit_marker(&mut prims, center, &style, None);
                    assert_eq!(prims.len(), 1);
                    match &prims[0] {
                        ScenePrimitive::Path { path, stroke: Some(s), .. } => {
                            assert_path_all_finite(path);
                            assert!(s.width_pt.is_finite() && s.width_pt > 0.0, "{shape:?} size={size_pt} sw={stroke_width_pt}: bad stroke {s:?}");
                        }
                        other => panic!("expected stroked Path, got {other:?}"),
                    }
                }
            }
        }
    }
}
