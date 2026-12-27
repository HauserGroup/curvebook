//! Unified 8-handle bounding-box geometry, hit-testing, opposite-anchor scaling,
//! aspect-ratio locking, center scaling, rotation, and cursor mapping for graph
//! and publication layout canvases.

use curvebook_chart::{PointPt, RectPt};
use curvebook_math::SafeClamp;
use serde::{Deserialize, Serialize};

/// Minimum bounding-box span (in points) required before edge midpoint handles
/// are exposed for hit-testing, preventing edge handles from crowding corners.
pub const MIN_EDGE_HANDLE_SPAN_PT: f64 = 18.0;

/// Default minimum width or height (in points) enforced during bounding-box resizes.
pub const DEFAULT_MIN_SPAN_PT: f64 = 12.0;

/// Default vertical offset (in points) of the top-center rotation handle above the box.
pub const DEFAULT_ROTATION_HANDLE_OFFSET_PT: f64 = 18.0;

/// Logical cursor hint for bounding-box handle hover and drag feedback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BboxCursor {
    /// Diagonal resize along the northwest–southeast axis (`TopLeft`, `BottomRight`).
    ResizeNwSe,
    /// Diagonal resize along the northeast–southwest axis (`TopRight`, `BottomLeft`).
    ResizeNeSw,
    /// Horizontal resize (`Left`, `Right`).
    ResizeHorizontal,
    /// Vertical resize (`Top`, `Bottom`).
    ResizeVertical,
    /// Rotation handle or corner rotate zone.
    Rotate,
}

/// The 8 bounding-box resize handles, ordered clockwise from top-left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum BboxHandle {
    TopLeft,
    Top,
    TopRight,
    Right,
    BottomRight,
    Bottom,
    BottomLeft,
    Left,
}

impl BboxHandle {
    /// All 8 handles in clockwise order starting at `TopLeft`.
    pub const ALL: [Self; 8] = [Self::TopLeft, Self::Top, Self::TopRight, Self::Right, Self::BottomRight, Self::Bottom, Self::BottomLeft, Self::Left];

    /// The 4 corner handles in clockwise order starting at `TopLeft`.
    pub const CORNERS: [Self; 4] = [Self::TopLeft, Self::TopRight, Self::BottomRight, Self::BottomLeft];

    /// The 4 edge midpoint handles in clockwise order starting at `Top`.
    pub const EDGES: [Self; 4] = [Self::Top, Self::Right, Self::Bottom, Self::Left];

    /// Scene-space position of this handle on `rect`.
    #[must_use]
    pub fn pos(self, rect: RectPt) -> PointPt {
        let c = rect.center();
        match self {
            Self::TopLeft => PointPt::new(rect.x, rect.y),
            Self::Top => PointPt::new(c.x, rect.y),
            Self::TopRight => PointPt::new(rect.right(), rect.y),
            Self::Right => PointPt::new(rect.right(), c.y),
            Self::BottomRight => PointPt::new(rect.right(), rect.bottom()),
            Self::Bottom => PointPt::new(c.x, rect.bottom()),
            Self::BottomLeft => PointPt::new(rect.x, rect.bottom()),
            Self::Left => PointPt::new(rect.x, c.y),
        }
    }

    /// The opposite handle across the center of the bounding box.
    #[must_use]
    pub const fn opposite(self) -> Self {
        match self {
            Self::TopLeft => Self::BottomRight,
            Self::Top => Self::Bottom,
            Self::TopRight => Self::BottomLeft,
            Self::Right => Self::Left,
            Self::BottomRight => Self::TopLeft,
            Self::Bottom => Self::Top,
            Self::BottomLeft => Self::TopRight,
            Self::Left => Self::Right,
        }
    }

    /// Returns `true` for the four corner handles (`TopLeft`, `TopRight`, `BottomRight`, `BottomLeft`).
    #[must_use]
    pub const fn is_corner(self) -> bool {
        matches!(self, Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft)
    }

    /// Which axes `(scales_x, scales_y)` this handle directly scales.
    #[must_use]
    pub const fn axes(self) -> (bool, bool) {
        match self {
            Self::Top | Self::Bottom => (false, true),
            Self::Left | Self::Right => (true, false),
            Self::TopLeft | Self::TopRight | Self::BottomRight | Self::BottomLeft => (true, true),
        }
    }

    /// Returns `true` if dragging this handle moves the left edge (`x`).
    #[must_use]
    pub const fn moves_left(self) -> bool {
        matches!(self, Self::TopLeft | Self::Left | Self::BottomLeft)
    }

    /// Returns `true` if dragging this handle moves the right edge (`x + width`).
    #[must_use]
    pub const fn moves_right(self) -> bool {
        matches!(self, Self::TopRight | Self::Right | Self::BottomRight)
    }

    /// Returns `true` if dragging this handle moves the top edge (`y`).
    #[must_use]
    pub const fn moves_top(self) -> bool {
        matches!(self, Self::TopLeft | Self::Top | Self::TopRight)
    }

    /// Returns `true` if dragging this handle moves the bottom edge (`y + height`).
    #[must_use]
    pub const fn moves_bottom(self) -> bool {
        matches!(self, Self::BottomLeft | Self::Bottom | Self::BottomRight)
    }

    /// Short lowercase identifier (`nw`, `n`, `ne`, `e`, `se`, `s`, `sw`, `w`) used for widget IDs.
    #[must_use]
    pub const fn slug(self) -> &'static str {
        match self {
            Self::TopLeft => "nw",
            Self::Top => "n",
            Self::TopRight => "ne",
            Self::Right => "e",
            Self::BottomRight => "se",
            Self::Bottom => "s",
            Self::BottomLeft => "sw",
            Self::Left => "w",
        }
    }

    /// Short uppercase compass label (`NW`, `N`, `NE`, `E`, `SE`, `S`, `SW`, `W`) for accessibility.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::TopLeft => "NW",
            Self::Top => "N",
            Self::TopRight => "NE",
            Self::Right => "E",
            Self::BottomRight => "SE",
            Self::Bottom => "S",
            Self::BottomLeft => "SW",
            Self::Left => "W",
        }
    }

    /// Logical resize cursor shape for this handle.
    #[must_use]
    pub const fn cursor(self) -> BboxCursor {
        match self {
            Self::TopLeft | Self::BottomRight => BboxCursor::ResizeNwSe,
            Self::TopRight | Self::BottomLeft => BboxCursor::ResizeNeSw,
            Self::Left | Self::Right => BboxCursor::ResizeHorizontal,
            Self::Top | Self::Bottom => BboxCursor::ResizeVertical,
        }
    }

    /// Index in the 9-point reference grid (row-major from top-left; `4` is center).
    #[must_use]
    pub const fn reference_index(self) -> usize {
        match self {
            Self::TopLeft => 0,
            Self::Top => 1,
            Self::TopRight => 2,
            Self::Left => 3,
            Self::Right => 5,
            Self::BottomLeft => 6,
            Self::Bottom => 7,
            Self::BottomRight => 8,
        }
    }
}

/// Options controlling bounding-box resize behavior.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ResizeOptions {
    /// Lock aspect ratio during the drag (e.g. Shift modifier or aspect-locked image).
    pub proportional: bool,
    /// Scale symmetrically about the initial center (Alt modifier).
    pub from_center: bool,
    /// Minimum resulting width in points.
    pub min_width_pt: f64,
    /// Minimum resulting height in points.
    pub min_height_pt: f64,
}

impl Default for ResizeOptions {
    fn default() -> Self {
        Self { proportional: false, from_center: false, min_width_pt: DEFAULT_MIN_SPAN_PT, min_height_pt: DEFAULT_MIN_SPAN_PT }
    }
}

/// Hit-test `pt` against the bounding-box handles of `rect` within `tol_pt` (Chebyshev distance).
///
/// Corners are tested before edge midpoints. Edge midpoints are only hit-tested when both
/// `rect.width` and `rect.height` are at least [`MIN_EDGE_HANDLE_SPAN_PT`].
#[must_use]
pub fn hit_handle(rect: RectPt, pt: PointPt, tol_pt: f64) -> Option<BboxHandle> {
    if !pt.x.is_finite() || !pt.y.is_finite() || !tol_pt.is_finite() || tol_pt < 0.0 {
        return None;
    }
    for handle in BboxHandle::CORNERS {
        let q = handle.pos(rect);
        if (q.x - pt.x).abs() <= tol_pt && (q.y - pt.y).abs() <= tol_pt {
            return Some(handle);
        }
    }
    if rect.width >= MIN_EDGE_HANDLE_SPAN_PT && rect.height >= MIN_EDGE_HANDLE_SPAN_PT {
        for handle in BboxHandle::EDGES {
            let q = handle.pos(rect);
            if (q.x - pt.x).abs() <= tol_pt && (q.y - pt.y).abs() <= tol_pt {
                return Some(handle);
            }
        }
    }
    None
}

/// Scene-space center of the top-center rotation handle above `rect`.
#[must_use]
pub fn rotation_handle_pos(rect: RectPt, offset_pt: f64) -> PointPt {
    let off = if offset_pt.is_finite() { offset_pt.max(0.0) } else { DEFAULT_ROTATION_HANDLE_OFFSET_PT };
    PointPt::new(rect.x + rect.width * 0.5, rect.y - off)
}

/// Returns the corner handle if `pt` lies in the annular rotate zone just outside a corner of `rect`.
#[must_use]
pub fn in_rotate_zone(rect: RectPt, pt: PointPt, inner_pt: f64, outer_pt: f64) -> Option<BboxHandle> {
    if !pt.x.is_finite() || !pt.y.is_finite() || !inner_pt.is_finite() || !outer_pt.is_finite() || outer_pt <= inner_pt || rect_contains_pt(rect, pt)
    {
        return None;
    }
    BboxHandle::CORNERS.into_iter().find(|handle| {
        let q = handle.pos(rect);
        let d = (pt.x - q.x).hypot(pt.y - q.y);
        d > inner_pt && d <= outer_pt
    })
}

/// Compute the resized rectangle when dragging `handle` of `initial` so that the handle targets `pointer`.
///
/// - Without modifiers, the opposite handle stays pinned and only the handle's active axis/axes scale.
/// - With `opts.proportional` (Shift), corner drags project onto the handle-to-origin diagonal to
///   preserve aspect ratio smoothly even on wide/tall boxes, and edge drags scale the cross-axis uniformly.
/// - With `opts.from_center` (Alt), the rectangle scales symmetrically about `initial.center()`.
/// - Width and height are clamped to at least `opts.min_width_pt` / `opts.min_height_pt` (no inversion).
#[must_use]
pub fn resize_rect_for_drag(initial: RectPt, handle: BboxHandle, pointer: PointPt, opts: ResizeOptions) -> RectPt {
    if !pointer.x.is_finite()
        || !pointer.y.is_finite()
        || !initial.x.is_finite()
        || !initial.y.is_finite()
        || !initial.width.is_finite()
        || !initial.height.is_finite()
    {
        return initial;
    }

    let min_w = if opts.min_width_pt.is_finite() { opts.min_width_pt.max(1e-3) } else { DEFAULT_MIN_SPAN_PT };
    let min_h = if opts.min_height_pt.is_finite() { opts.min_height_pt.max(1e-3) } else { DEFAULT_MIN_SPAN_PT };
    let base_w = initial.width.max(1e-6);
    let base_h = initial.height.max(1e-6);
    let base = RectPt::new(initial.x, initial.y, base_w, base_h);

    let origin = if opts.from_center { base.center() } else { handle.opposite().pos(base) };
    let start = handle.pos(base);
    let (ax, ay) = handle.axes();
    let d0x = start.x - origin.x;
    let d0y = start.y - origin.y;
    let d1x = pointer.x - origin.x;
    let d1y = pointer.y - origin.y;

    let mut sx = if ax && d0x.abs() > 1e-9 { d1x / d0x } else { 1.0 };
    let mut sy = if ay && d0y.abs() > 1e-9 { d1y / d0y } else { 1.0 };

    if opts.proportional {
        if handle.is_corner() {
            let l2 = d0x * d0x + d0y * d0y;
            let s = if l2 > 1e-18 { (d1x * d0x + d1y * d0y) / l2 } else { 1.0 };
            sx = s;
            sy = s;
        } else if ax {
            sy = sx;
        } else {
            sx = sy;
        }
    }

    let min_sx = min_w / base_w;
    let min_sy = min_h / base_h;
    const MAX_SCALE: f64 = 1e6;

    if opts.proportional {
        let min_s = min_sx.max(min_sy);
        let s = sx.clamp_or_lo(min_s, MAX_SCALE);
        sx = s;
        sy = s;
    } else {
        sx = if ax { sx.clamp_or_lo(min_sx, MAX_SCALE) } else { 1.0_f64.max(min_sx) };
        sy = if ay { sy.clamp_or_lo(min_sy, MAX_SCALE) } else { 1.0_f64.max(min_sy) };
    }

    let new_x = origin.x + (base.x - origin.x) * sx;
    let new_y = origin.y + (base.y - origin.y) * sy;
    let new_w = (base_w * sx).max(min_w);
    let new_h = (base_h * sy).max(min_h);
    RectPt::new(new_x, new_y, new_w, new_h)
}

/// Normalize an angle in degrees into `(-180.0, 180.0]`.
#[must_use]
pub fn normalize_deg_180(deg: f64) -> f64 {
    if !deg.is_finite() {
        return 0.0;
    }
    let mut d = (deg + 180.0).rem_euclid(360.0) - 180.0;
    if d <= -180.0 {
        d += 360.0;
    }
    if d == 0.0 { 0.0 } else { d }
}

/// Compute the updated rotation angle (in degrees, normalized to `(-180, 180]`) when dragging
/// from `from` to `to` about `center`, starting from `initial_deg`.
///
/// When `snap_step_deg` is `Some(step)` with a positive finite `step` (e.g. `15.0` or `45.0`),
/// the resulting angle snaps to multiples of `step`.
#[must_use]
pub fn rotate_deg_for_drag(center: PointPt, from: PointPt, to: PointPt, initial_deg: f64, snap_step_deg: Option<f64>) -> f64 {
    if !center.x.is_finite()
        || !center.y.is_finite()
        || !from.x.is_finite()
        || !from.y.is_finite()
        || !to.x.is_finite()
        || !to.y.is_finite()
        || !initial_deg.is_finite()
    {
        return normalize_deg_180(initial_deg);
    }
    let a0 = (from.y - center.y).atan2(from.x - center.x).to_degrees();
    let a1 = (to.y - center.y).atan2(to.x - center.x).to_degrees();
    let delta = normalize_deg_180(a1 - a0);
    let raw = normalize_deg_180(initial_deg + delta);
    if let Some(step) = snap_step_deg.filter(|s| s.is_finite() && *s > 0.0) { normalize_deg_180((raw / step).round() * step) } else { raw }
}

fn rect_contains_pt(rect: RectPt, pt: PointPt) -> bool {
    pt.x >= rect.x && pt.x <= rect.right() && pt.y >= rect.y && pt.y <= rect.bottom()
}

#[cfg(test)]
mod tests {
    use super::*;

    const R: RectPt = RectPt { x: 10.0, y: 20.0, width: 100.0, height: 50.0 };

    #[test]
    fn handle_geometry_and_opposites() {
        assert_eq!(BboxHandle::Right.pos(R), PointPt::new(110.0, 45.0));
        assert_eq!(BboxHandle::TopLeft.opposite(), BboxHandle::BottomRight);
        assert_eq!(BboxHandle::Top.opposite(), BboxHandle::Bottom);
        assert_eq!(hit_handle(R, PointPt::new(109.0, 44.0), 3.0), Some(BboxHandle::Right));
        assert_eq!(hit_handle(R, PointPt::new(60.0, 45.0), 3.0), None);
        for h in BboxHandle::ALL {
            assert_eq!(h.opposite().opposite(), h);
        }
    }

    #[test]
    fn resize_opposite_anchor_and_modifiers() {
        let free = resize_rect_for_drag(R, BboxHandle::BottomRight, PointPt::new(210.0, 70.0), ResizeOptions::default());
        assert!((free.x - 10.0).abs() < 1e-9 && (free.y - 20.0).abs() < 1e-9);
        assert!((free.width - 200.0).abs() < 1e-9 && (free.height - 50.0).abs() < 1e-9);

        let prop =
            resize_rect_for_drag(R, BboxHandle::BottomRight, PointPt::new(210.0, 120.0), ResizeOptions { proportional: true, ..Default::default() });
        assert!((prop.width / prop.height - 2.0).abs() < 1e-9);

        let centered =
            resize_rect_for_drag(R, BboxHandle::Right, PointPt::new(160.0, 999.0), ResizeOptions { from_center: true, ..Default::default() });
        assert!((centered.center().x - R.center().x).abs() < 1e-9);
        assert!((centered.width - 200.0).abs() < 1e-9 && (centered.height - 50.0).abs() < 1e-9);
    }

    #[test]
    fn rotate_and_min_span_clamping() {
        let deg = rotate_deg_for_drag(PointPt::new(0.0, 0.0), PointPt::new(10.0, 0.0), PointPt::new(10.0, 9.0), 0.0, Some(45.0));
        assert!((deg - 45.0).abs() < 1e-9);

        let clamped = resize_rect_for_drag(
            R,
            BboxHandle::BottomRight,
            PointPt::new(-100.0, -100.0),
            ResizeOptions { min_width_pt: 16.0, min_height_pt: 16.0, ..Default::default() },
        );
        assert!((clamped.width - 16.0).abs() < 1e-9 && (clamped.height - 16.0).abs() < 1e-9);
    }
}
