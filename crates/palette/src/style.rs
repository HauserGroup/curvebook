//! Data-point marker glyphs and stroke dash styles shared across `curvebook-doc`,
//! `curvebook-chart`, `curvebook-svg`, `curvebook-pdf`, and `curvebook-render`.

use crate::space::Rgba8;

/// Geometric shape of scatter / summary data-point symbols (`docs/implementation/graphing-and-layouts.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum MarkerShape {
    #[default]
    Circle,
    Square,
    TriangleUp,
    TriangleDown,
    Diamond,
    Cross,
    Plus,
    Star,
    Hexagon,
    HorizontalBar,
    VerticalBar,
}

/// Fill treatment of a data-point symbol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum MarkerFillMode {
    #[default]
    Filled,
    Open,
    SemiFilledTop,
    SemiFilledBottom,
    SemiFilledLeft,
    SemiFilledRight,
}

/// Complete visual styling for a scatter or summary marker.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MarkerStyle {
    pub shape: MarkerShape,
    pub fill_mode: MarkerFillMode,
    pub size_pt: f64,
    pub fill_color: Rgba8,
    pub stroke_color: Rgba8,
    pub stroke_width_pt: f64,
}

impl Default for MarkerStyle {
    fn default() -> Self {
        Self {
            shape: MarkerShape::Circle,
            fill_mode: MarkerFillMode::Filled,
            size_pt: 5.0,
            fill_color: crate::categorical::OKABE_ITO_BLUE,
            stroke_color: crate::categorical::OKABE_ITO_BLUE,
            stroke_width_pt: 1.0,
        }
    }
}

/// Stroke dash cadence for connecting lines, regression curves, thresholds, and error bars
/// (including dashed/dotted error bars per `docs/implementation/graphing-and-layouts.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LineDashStyle {
    #[default]
    Solid,
    Dashed,
    Dotted,
    DashDot,
    DashDotDot,
    LongDash,
}

impl LineDashStyle {
    /// Canonical ordered cycle of all 6 dash styles for monochrome print / CVD series separation (`F4.7`).
    pub const ALL: [Self; 6] = [Self::Solid, Self::Dashed, Self::Dotted, Self::DashDot, Self::DashDotDot, Self::LongDash];

    /// Deterministically pick a line dash style by cyclic zero-based index (`F4.7`).
    #[must_use]
    pub fn for_index(index: usize) -> Self {
        Self::ALL.get(index % Self::ALL.len()).copied().unwrap_or(Self::Solid)
    }

    /// Alternating `[dash, gap, ...]` multipliers relative to stroke width (`empty` for solid).
    #[must_use]
    pub const fn dash_multipliers(self) -> &'static [f64] {
        match self {
            Self::Solid => &[],
            Self::Dashed => &[4.0, 2.5],
            Self::Dotted => &[1.0, 2.0],
            Self::DashDot => &[4.5, 2.0, 1.0, 2.0],
            Self::DashDotDot => &[4.5, 2.0, 1.0, 2.0, 1.0, 2.0],
            Self::LongDash => &[7.0, 3.0],
        }
    }
}

/// Interior vector fill pattern for bars, boxes, and slices supporting monochrome print and
/// colour-vision-deficiency distinguishability (`F4.7`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FillPattern {
    /// Solid interior fill with no hatching strokes (default).
    #[default]
    #[serde(alias = "solid")]
    Solid,
    /// Forward diagonal (`/` in screen coordinates, bottom-left to top-right) vector hatching.
    #[serde(alias = "forward_diagonal", alias = "forward-diagonal", alias = "slash")]
    ForwardDiagonal,
    /// Backward diagonal (`\` in screen coordinates, top-left to bottom-right) vector hatching.
    #[serde(alias = "backward_diagonal", alias = "backward-diagonal", alias = "backslash")]
    BackwardDiagonal,
    /// Horizontal (`-`) vector hatching.
    #[serde(alias = "horizontal", alias = "horiz")]
    Horizontal,
    /// Vertical (`|`) vector hatching.
    #[serde(alias = "vertical", alias = "vert")]
    Vertical,
    /// Diagonal cross-hatch (`/` + `\`) combining forward and backward diagonals.
    #[serde(alias = "cross", alias = "diagonal_cross")]
    Cross,
    /// Orthogonal grid hatch (`-` + `|`) combining horizontal and vertical strokes.
    #[serde(alias = "plus", alias = "grid")]
    Plus,
}

impl FillPattern {
    /// Canonical ordered cycle of all 7 fill patterns for monochrome print / CVD series separation (`F4.7`).
    pub const ALL: [Self; 7] =
        [Self::Solid, Self::ForwardDiagonal, Self::BackwardDiagonal, Self::Horizontal, Self::Vertical, Self::Cross, Self::Plus];

    /// Deterministically pick a fill pattern by cyclic zero-based index (`F4.7`).
    #[must_use]
    pub fn for_index(index: usize) -> Self {
        Self::ALL.get(index % Self::ALL.len()).copied().unwrap_or(Self::Solid)
    }
}

#[cfg(test)]
mod tests {
    use super::LineDashStyle;

    #[test]
    fn line_dash_style_for_index_cycles_all_six_variants() {
        assert_eq!(LineDashStyle::for_index(0), LineDashStyle::Solid);
        assert_eq!(LineDashStyle::for_index(1), LineDashStyle::Dashed);
        assert_eq!(LineDashStyle::for_index(2), LineDashStyle::Dotted);
        assert_eq!(LineDashStyle::for_index(3), LineDashStyle::DashDot);
        assert_eq!(LineDashStyle::for_index(4), LineDashStyle::DashDotDot);
        assert_eq!(LineDashStyle::for_index(5), LineDashStyle::LongDash);
        assert_eq!(LineDashStyle::for_index(6), LineDashStyle::Solid);
    }
}
