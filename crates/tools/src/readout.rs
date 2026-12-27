//! Compact live gesture readout formatter (`W × H`, `Δx, Δy`, `θ°`) for canvas HUD cards.

use curvebook_chart::RectPt;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::canvas::{CurveHit, PhysicalUnit};

/// Snapped coordinate readout along a hit curve in physical canvas units (`pt`, `mm`, or `in`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct CurveSnapReadout {
    pub x_pt: f64,
    pub y_pt: f64,
    pub distance_pt: f64,
}

impl CurveSnapReadout {
    /// Build a snapped curve readout from a [`CurveHit`].
    #[must_use]
    pub fn from_hit(hit: CurveHit) -> Self {
        Self { x_pt: sanitize_zero(hit.nearest_pt.x), y_pt: sanitize_zero(hit.nearest_pt.y), distance_pt: sanitize_zero(hit.distance_pt.max(0.0)) }
    }

    /// Format as a compact point-unit HUD string (`x 12.5, y 34.0 pt`).
    #[must_use]
    pub fn format_compact(&self) -> String {
        self.format_in_unit(PhysicalUnit::Points)
    }

    /// Format as a compact HUD string in `unit` (`pt`, `mm`, or `in`).
    #[must_use]
    pub fn format_in_unit(&self, unit: PhysicalUnit) -> String {
        let suffix = unit_suffix(unit);
        let decimals = unit_decimals(unit);
        let x = sanitize_zero(unit.from_points(self.x_pt));
        let y = sanitize_zero(unit.from_points(self.y_pt));
        format!("x {x:.decimals$}, y {y:.decimals$} {suffix}")
    }

    /// Structured JSON representation for inspection and diagnostics.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({
            "kind": "curve_snap",
            "x_pt": self.x_pt,
            "y_pt": self.y_pt,
            "distance_pt": self.distance_pt,
        })
    }
}

/// Live gesture readout payload emitted while moving, resizing, or rotating canvas objects.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum GestureReadout {
    /// Moving an object by `(dx_pt, dy_pt)` to `(x_pt, y_pt)`.
    Move { dx_pt: f64, dy_pt: f64, x_pt: f64, y_pt: f64 },
    /// Resizing an object to `(width_pt, height_pt)`.
    Resize { width_pt: f64, height_pt: f64 },
    /// Rotating an object to `angle_deg` degrees.
    Rotate { angle_deg: f64 },
}

impl GestureReadout {
    /// Build a move readout from the initial and current bounding rectangles.
    #[must_use]
    pub fn from_move(initial: RectPt, current: RectPt) -> Self {
        Self::Move {
            dx_pt: sanitize_zero(current.x - initial.x),
            dy_pt: sanitize_zero(current.y - initial.y),
            x_pt: sanitize_zero(current.x),
            y_pt: sanitize_zero(current.y),
        }
    }

    /// Build a resize readout from the current bounding rectangle.
    #[must_use]
    pub fn from_resize(current: RectPt) -> Self {
        Self::Resize { width_pt: sanitize_zero(current.width.max(0.0)), height_pt: sanitize_zero(current.height.max(0.0)) }
    }

    /// Build a rotation readout from an angle in degrees.
    #[must_use]
    pub fn from_rotate(angle_deg: f64) -> Self {
        Self::Rotate { angle_deg: sanitize_zero(angle_deg) }
    }

    /// Format as a compact point-unit HUD string (`W × H pt`, `Δx, Δy pt`, or `θ°`).
    #[must_use]
    pub fn format_compact(&self) -> String {
        self.format_in_unit(PhysicalUnit::Points)
    }

    /// Format as a compact HUD string in `unit` (`pt`, `mm`, or `in`).
    #[must_use]
    pub fn format_in_unit(&self, unit: PhysicalUnit) -> String {
        let suffix = unit_suffix(unit);
        let decimals = unit_decimals(unit);
        match *self {
            Self::Move { dx_pt, dy_pt, .. } => {
                let dx = sanitize_zero(unit.from_points(dx_pt));
                let dy = sanitize_zero(unit.from_points(dy_pt));
                format!("Δx {:+.decimals$}, Δy {:+.decimals$} {suffix}", dx, dy)
            }
            Self::Resize { width_pt, height_pt } => {
                let w = sanitize_zero(unit.from_points(width_pt));
                let h = sanitize_zero(unit.from_points(height_pt));
                format!("{w:.decimals$} × {h:.decimals$} {suffix}")
            }
            Self::Rotate { angle_deg } => {
                let a = sanitize_zero(angle_deg);
                format!("{a:.1}°")
            }
        }
    }

    /// Structured JSON representation for inspection and diagnostics.
    #[must_use]
    pub fn to_json(&self) -> Value {
        match *self {
            Self::Move { dx_pt, dy_pt, x_pt, y_pt } => json!({
                "kind": "move",
                "dx_pt": dx_pt,
                "dy_pt": dy_pt,
                "x_pt": x_pt,
                "y_pt": y_pt,
            }),
            Self::Resize { width_pt, height_pt } => json!({
                "kind": "resize",
                "width_pt": width_pt,
                "height_pt": height_pt,
            }),
            Self::Rotate { angle_deg } => json!({
                "kind": "rotate",
                "angle_deg": angle_deg,
            }),
        }
    }
}

/// Format a non-negative physical length in `unit` (`pt`, `mm`, or `in`) for canvas HUD and
/// redline distance readouts.
#[must_use]
pub fn format_physical_length(length_pt: f64, unit: PhysicalUnit) -> String {
    let suffix = unit_suffix(unit);
    let decimals = unit_decimals(unit);
    let safe_pt = if length_pt.is_finite() { length_pt.max(0.0) } else { 0.0 };
    let val = sanitize_zero(unit.from_points(safe_pt));
    format!("{val:.decimals$} {suffix}")
}

fn sanitize_zero(v: f64) -> f64 {
    if !v.is_finite() || v.abs() < 1e-9 { 0.0 } else { v }
}

const fn unit_suffix(unit: PhysicalUnit) -> &'static str {
    match unit {
        PhysicalUnit::Points => "pt",
        PhysicalUnit::Millimeters => "mm",
        PhysicalUnit::Inches => "in",
    }
}

const fn unit_decimals(unit: PhysicalUnit) -> usize {
    match unit {
        PhysicalUnit::Points | PhysicalUnit::Millimeters => 1,
        PhysicalUnit::Inches => 2,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_move_resize_and_rotate_compactly() {
        let m = GestureReadout::from_move(RectPt::new(10.0, 20.0, 80.0, 40.0), RectPt::new(22.5, 15.0, 80.0, 40.0));
        assert_eq!(m.format_compact(), "Δx +12.5, Δy -5.0 pt");

        let r = GestureReadout::from_resize(RectPt::new(0.0, 0.0, 144.0, 72.0));
        assert_eq!(r.format_compact(), "144.0 × 72.0 pt");
        assert_eq!(r.format_in_unit(PhysicalUnit::Inches), "2.00 × 1.00 in");

        let rot = GestureReadout::from_rotate(-45.0);
        assert_eq!(rot.format_compact(), "-45.0°");
        assert_eq!(rot.to_json()["kind"], "rotate");
    }
}
