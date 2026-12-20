//! Protrusions-based multi-panel grid sizing (`F6.3`, `F6.6`) and shared page-level legend
//! configuration (`F6.4`) for [`super::LayoutSpec`].

use crate::default_true;
use crate::error::{DocError, validate_title};
use crate::layout::MAX_LAYOUT_ITEMS;
use crate::schema::{
    SchemaNode, array_schema, bool_schema, enum_schema, integer_schema, nullable_schema, number_schema, object_schema, title_string_schema,
};

const DEFAULT_PAGE_MARGIN_PT: f64 = 12.0;

const fn default_one_usize() -> usize {
    1
}

const fn default_page_margins() -> Protrusions {
    Protrusions { left: DEFAULT_PAGE_MARGIN_PT, right: DEFAULT_PAGE_MARGIN_PT, top: DEFAULT_PAGE_MARGIN_PT, bottom: DEFAULT_PAGE_MARGIN_PT }
}

/// Directional outer chrome extents (axis ticks, titles, colorbars, legends, panel badges)
/// protruding outside a panel's core `plot_rect` in typographic points (`F6.3`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Protrusions {
    /// Left protrusion beyond `plot_rect.x` in points (Y ticks, Y axis title, panel badge).
    #[serde(default)]
    pub left: f64,
    /// Right protrusion beyond `plot_rect.right()` in points (Y2 axis, colorbar, right legend).
    #[serde(default)]
    pub right: f64,
    /// Top protrusion beyond `plot_rect.y` in points (graph title, panel badge, column header).
    #[serde(default)]
    pub top: f64,
    /// Bottom protrusion beyond `plot_rect.bottom()` in points (X ticks, X axis title, number-at-risk).
    #[serde(default)]
    pub bottom: f64,
}

impl Protrusions {
    /// Zero protrusions on all four sides.
    pub const ZERO: Self = Self { left: 0.0, right: 0.0, top: 0.0, bottom: 0.0 };

    /// Construct clamped non-negative finite protrusions in typographic points.
    #[must_use]
    pub fn new(left: f64, right: f64, top: f64, bottom: f64) -> Self {
        let clamp = |v: f64| if v.is_finite() { v.max(0.0) } else { 0.0 };
        Self { left: clamp(left), right: clamp(right), top: clamp(top), bottom: clamp(bottom) }
    }

    /// Construct uniform protrusions on all four sides.
    #[must_use]
    pub fn uniform(pt: f64) -> Self {
        Self::new(pt, pt, pt, pt)
    }

    /// Componentwise maximum of two [`Protrusions`] values.
    #[must_use]
    pub fn max_sides(self, other: Self) -> Self {
        Self {
            left: self.left.max(other.left),
            right: self.right.max(other.right),
            top: self.top.max(other.top),
            bottom: self.bottom.max(other.bottom),
        }
    }

    /// Combined horizontal protrusion (`left + right`).
    #[must_use]
    pub fn horizontal(self) -> f64 {
        self.left + self.right
    }

    /// Combined vertical protrusion (`top + bottom`).
    #[must_use]
    pub fn vertical(self) -> f64 {
        self.top + self.bottom
    }

    /// Return `true` when all four sides are finite.
    #[must_use]
    pub fn is_finite(self) -> bool {
        self.left.is_finite() && self.right.is_finite() && self.top.is_finite() && self.bottom.is_finite()
    }

    /// Validate that all four sides are finite and non-negative.
    pub fn validate(self) -> Result<(), DocError> {
        if !self.is_finite() || self.left < 0.0 || self.right < 0.0 || self.top < 0.0 || self.bottom < 0.0 {
            return Err(DocError::InvalidLayoutSpec { reason: "protrusions must be finite and >= 0" });
        }
        Ok(())
    }
}

/// Explicit grid placement, span, and track-sizing flags for a layout item in the protrusions solver (`F6.3`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct GridPanelPlacement {
    /// Target item identifier matching [`super::LayoutItem::id`].
    pub item_id: String,
    /// Zero-based grid row index.
    #[serde(default)]
    pub row: usize,
    /// Zero-based grid column index.
    #[serde(default)]
    pub col: usize,
    /// Number of grid rows spanned (`>= 1`).
    #[serde(default = "default_one_usize")]
    pub row_span: usize,
    /// Number of grid columns spanned (`>= 1`).
    #[serde(default = "default_one_usize")]
    pub col_span: usize,
    /// When `true` (default), this panel's intrinsic core width informs its column track width.
    #[serde(default = "default_true")]
    pub tell_width: bool,
    /// When `true` (default), this panel's intrinsic core height informs its row track height.
    #[serde(default = "default_true")]
    pub tell_height: bool,
}

impl GridPanelPlacement {
    /// Construct a 1×1 placement at `(row, col)` with `tell_width = true` and `tell_height = true`.
    #[must_use]
    pub fn new(item_id: impl Into<String>, row: usize, col: usize) -> Self {
        Self { item_id: item_id.into(), row, col, row_span: 1, col_span: 1, tell_width: true, tell_height: true }
    }

    /// Set `(row_span, col_span)` (clamped to `>= 1`).
    #[must_use]
    pub fn with_span(mut self, row_span: usize, col_span: usize) -> Self {
        self.row_span = row_span.max(1);
        self.col_span = col_span.max(1);
        self
    }

    /// Set `(tell_width, tell_height)` track-sizing flags.
    #[must_use]
    pub fn with_tell(mut self, tell_width: bool, tell_height: bool) -> Self {
        self.tell_width = tell_width;
        self.tell_height = tell_height;
        self
    }
}

/// Protrusions-based grid layout solver configuration on [`super::LayoutSpec`] (`F6.3`, `F6.6`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ProtrusionGridSpec {
    /// Enable protrusions-based core `plot_rect` grid alignment instead of raw `bounds_pt` placement.
    #[serde(default)]
    pub enabled: bool,
    /// Optional horizontal gutter override between adjacent column outer bounds in typographic
    /// points (`>= 0.0`). `None` inherits `LayoutSpec::col_gutter_pt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_gap_pt: Option<f64>,
    /// Optional vertical gutter override between adjacent row outer bounds in typographic points
    /// (`>= 0.0`). `None` inherits `LayoutSpec::row_gutter_pt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_gap_pt: Option<f64>,
    /// Outer page margins surrounding the grid's outer protrusions in typographic points.
    #[serde(default = "default_page_margins")]
    pub page_margins_pt: Protrusions,
    /// Default `tell_width` flag for items without an explicit [`GridPanelPlacement`] entry.
    #[serde(default = "default_true")]
    pub default_tell_width: bool,
    /// Default `tell_height` flag for items without an explicit [`GridPanelPlacement`] entry.
    #[serde(default = "default_true")]
    pub default_tell_height: bool,
    /// When `true`, shrink-wrap (`tight_fit`) the compiled layout canvas dimensions to the solved
    /// grid bounding box (core plot areas + solved protrusions + page margins).
    #[serde(default)]
    pub tight_fit: bool,
    /// Optional per-item grid positions, spans, and `tell_width`/`tell_height` flags.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub placements: Vec<GridPanelPlacement>,
}

impl Default for ProtrusionGridSpec {
    fn default() -> Self {
        Self {
            enabled: false,
            col_gap_pt: None,
            row_gap_pt: None,
            page_margins_pt: default_page_margins(),
            default_tell_width: true,
            default_tell_height: true,
            tight_fit: false,
            placements: Vec::new(),
        }
    }
}

impl ProtrusionGridSpec {
    /// Return `true` when this spec equals [`Self::default`] (used by `skip_serializing_if`).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Return the first non-finite float field path in this grid specification, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if self.col_gap_pt.is_some_and(|v| !v.is_finite()) {
            return Some("spec.protrusion_grid.col_gap_pt");
        }
        if self.row_gap_pt.is_some_and(|v| !v.is_finite()) {
            return Some("spec.protrusion_grid.row_gap_pt");
        }
        if !self.page_margins_pt.is_finite() {
            return Some("spec.protrusion_grid.page_margins_pt");
        }
        None
    }

    /// Validate finite non-negative gutters/margins and bounded placement specs.
    pub fn validate(&self) -> Result<(), DocError> {
        if let Some(reason) = self.first_non_finite_float() {
            return Err(DocError::InvalidLayoutSpec { reason });
        }
        if self.col_gap_pt.is_some_and(|v| v < 0.0) || self.row_gap_pt.is_some_and(|v| v < 0.0) {
            return Err(DocError::InvalidLayoutSpec { reason: "protrusion_grid gutters must be >= 0" });
        }
        self.page_margins_pt.validate()?;
        if self.placements.len() > MAX_LAYOUT_ITEMS {
            return Err(DocError::InvalidLayoutSpec { reason: "protrusion_grid placement count exceeds MAX_LAYOUT_ITEMS" });
        }
        for p in &self.placements {
            validate_title(&p.item_id)?;
            if p.row_span == 0 || p.col_span == 0 {
                return Err(DocError::InvalidLayoutSpec { reason: "protrusion_grid placement row_span and col_span must be >= 1" });
            }
            if p.row >= MAX_LAYOUT_ITEMS || p.col >= MAX_LAYOUT_ITEMS || p.row_span > MAX_LAYOUT_ITEMS || p.col_span > MAX_LAYOUT_ITEMS {
                return Err(DocError::InvalidLayoutSpec { reason: "protrusion_grid placement coordinates exceed MAX_LAYOUT_ITEMS" });
            }
        }
        Ok(())
    }
}

/// Dock position for a page-level shared layout legend (`F2.8`, `F6.4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SharedLegendPosition {
    /// Placed in a dedicated track to the right of the panel grid.
    #[default]
    Right,
    /// Placed centered below the panel grid.
    Bottom,
    /// Placed centered above the panel grid.
    Top,
    /// Placed to the left of the panel grid.
    Left,
    /// Placed at [`SharedLegendSpec::explicit_position_pt`].
    Explicit,
}

/// Page-level shared and merged legend configuration on [`super::LayoutSpec`] (`F6.4`).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SharedLegendSpec {
    /// Enable the shared page-level legend across panels and suppress duplicate per-panel legends.
    #[serde(default)]
    pub enabled: bool,
    /// Merge multi-layer series sharing the same label (scatter + fit curve + CI band -> one composite swatch).
    #[serde(default = "default_true")]
    pub merge: bool,
    /// Deduplicate identical group entries across panels onto the shared legend.
    #[serde(default = "default_true")]
    pub unique: bool,
    /// Dock position on the layout page.
    #[serde(default)]
    pub position: SharedLegendPosition,
    /// Explicit `(x_pt, y_pt)` top-left anchor when [`Self::position`] is [`SharedLegendPosition::Explicit`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub explicit_position_pt: Option<(f64, f64)>,
    /// Enclose the shared legend in a bordered frame (`F5.5`: `false` by default).
    #[serde(default)]
    pub bordered: bool,
    /// Optional header title above the shared legend entries.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional column count cap when rendered horizontally (`Top` / `Bottom`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_cols: Option<u8>,
    /// When `true` (default), reserve grid track space for the shared legend (`tell_width` / `tell_height`).
    #[serde(default = "default_true")]
    pub tell_size: bool,
}

impl Default for SharedLegendSpec {
    fn default() -> Self {
        Self {
            enabled: false,
            merge: true,
            unique: true,
            position: SharedLegendPosition::Right,
            explicit_position_pt: None,
            bordered: false,
            title: None,
            max_cols: None,
            tell_size: true,
        }
    }
}

impl SharedLegendSpec {
    /// Return `true` when this spec equals [`Self::default`] (used by `skip_serializing_if`).
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Return the first non-finite float field path in this shared legend specification, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if let Some((x, y)) = self.explicit_position_pt
            && (!x.is_finite() || !y.is_finite())
        {
            return Some("spec.shared_legend.explicit_position_pt");
        }
        None
    }

    /// Validate explicit coordinates, title length, and column count cap.
    pub fn validate(&self) -> Result<(), DocError> {
        if let Some(reason) = self.first_non_finite_float() {
            return Err(DocError::InvalidLayoutSpec { reason });
        }
        if let Some(title) = &self.title {
            validate_title(title)?;
        }
        if self.max_cols == Some(0) {
            return Err(DocError::InvalidLayoutSpec { reason: "shared_legend max_cols must be >= 1" });
        }
        Ok(())
    }
}

pub(crate) fn protrusions_schema() -> SchemaNode {
    let non_neg = || number_schema().with_minimum_f64(0.0);
    object_schema(vec![("left", non_neg()), ("right", non_neg()), ("top", non_neg()), ("bottom", non_neg())], &[], false)
}

pub(crate) fn protrusion_grid_schema() -> SchemaNode {
    let non_neg_int = || integer_schema().with_minimum_i64(0).with_maximum_i64(MAX_LAYOUT_ITEMS as i64);
    let span_int = || integer_schema().with_minimum_i64(1).with_maximum_i64(MAX_LAYOUT_ITEMS as i64);
    let placement = object_schema(
        vec![
            ("item_id", title_string_schema()),
            ("row", non_neg_int()),
            ("col", non_neg_int()),
            ("row_span", span_int()),
            ("col_span", span_int()),
            ("tell_width", bool_schema()),
            ("tell_height", bool_schema()),
        ],
        &["item_id"],
        false,
    );
    object_schema(
        vec![
            ("enabled", bool_schema()),
            ("col_gap_pt", crate::schema::nullable_schema(number_schema().with_minimum_f64(0.0))),
            ("row_gap_pt", crate::schema::nullable_schema(number_schema().with_minimum_f64(0.0))),
            ("page_margins_pt", protrusions_schema()),
            ("default_tell_width", bool_schema()),
            ("default_tell_height", bool_schema()),
            ("tight_fit", bool_schema()),
            ("placements", SchemaNode { max_items: Some(MAX_LAYOUT_ITEMS as u64), ..array_schema(placement) }),
        ],
        &[],
        false,
    )
}

pub(crate) fn shared_legend_schema() -> SchemaNode {
    let pos = SchemaNode { min_items: Some(2), max_items: Some(2), ..array_schema(number_schema()) };
    object_schema(
        vec![
            ("enabled", bool_schema()),
            ("merge", bool_schema()),
            ("unique", bool_schema()),
            ("position", enum_schema(&["Right", "Bottom", "Top", "Left", "Explicit"])),
            ("explicit_position_pt", nullable_schema(pos)),
            ("bordered", bool_schema()),
            ("title", nullable_schema(title_string_schema())),
            ("max_cols", nullable_schema(integer_schema().with_minimum_i64(1).with_maximum_i64(255))),
            ("tell_size", bool_schema()),
        ],
        &[],
        false,
    )
}
