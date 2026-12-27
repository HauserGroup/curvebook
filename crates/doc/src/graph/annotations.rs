//! Graph annotations, legends, embedded result tables, pairwise brackets, and compact letter displays.

use curvebook_palette::{LineDashStyle, Rgba8};

use crate::default_true;
use crate::error::DocError;
use crate::ids::{RectPt, SheetId};
use crate::image::{CropInsetsPt, ImageBorderSpec};

const fn default_embedded_table_font_pt() -> f64 {
    7.5
}

const fn default_embedded_table_border_pt() -> f64 {
    0.75
}

const fn default_embedded_table_grid_pt() -> f64 {
    0.5
}

const fn default_embedded_table_border_color() -> Rgba8 {
    Rgba8::BLACK
}

const fn default_embedded_table_fill_color() -> Option<Rgba8> {
    Some(Rgba8::WHITE)
}

/// Visual formatting options for embedded live result/data tables on graphs and layouts.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct EmbeddedTableStyle {
    /// When `true`, renders the column header row (default `true`).
    #[serde(default = "default_true")]
    pub show_column_titles: bool,
    /// When `true`, renders row title labels in the leading column (default `true`).
    #[serde(default = "default_true")]
    pub show_row_titles: bool,
    /// When `true`, transposes rows and columns when rendering (default `false`).
    #[serde(default)]
    pub transpose: bool,
    /// When `true`, styles column and row headers in bold weight (default `true`).
    #[serde(default = "default_true")]
    pub bold_headers: bool,
    /// Cell text font size in typographic points (`> 0.0`, finite; default `7.5`).
    #[serde(default = "default_embedded_table_font_pt")]
    pub font_size_pt: f64,
    /// Outer border stroke width in typographic points (`>= 0.0`, `0.0` hides border; default `0.75`).
    #[serde(default = "default_embedded_table_border_pt")]
    pub outer_border_width_pt: f64,
    /// Interior gridline stroke width in typographic points (`>= 0.0`, `0.0` hides gridlines; default `0.5`).
    #[serde(default = "default_embedded_table_grid_pt")]
    pub gridline_width_pt: f64,
    /// Stroke color for outer border and interior gridlines (default black).
    #[serde(default = "default_embedded_table_border_color")]
    pub border_color: Rgba8,
    /// Optional solid cell-table background fill color (`None` = transparent; default opaque white).
    #[serde(default = "default_embedded_table_fill_color")]
    pub fill_color: Option<Rgba8>,
}

impl Default for EmbeddedTableStyle {
    fn default() -> Self {
        Self {
            show_column_titles: true,
            show_row_titles: true,
            transpose: false,
            bold_headers: true,
            font_size_pt: default_embedded_table_font_pt(),
            outer_border_width_pt: default_embedded_table_border_pt(),
            gridline_width_pt: default_embedded_table_grid_pt(),
            border_color: default_embedded_table_border_color(),
            fill_color: default_embedded_table_fill_color(),
        }
    }
}

impl EmbeddedTableStyle {
    /// Return the first non-finite field path inside this embedded table style, if any.
    #[must_use]
    pub fn first_non_finite_float(&self, prefix: &'static str) -> Option<&'static str> {
        if !self.font_size_pt.is_finite() || !self.outer_border_width_pt.is_finite() || !self.gridline_width_pt.is_finite() {
            return Some(prefix);
        }
        None
    }

    /// Validate positive font size and non-negative border/gridline widths.
    pub fn validate(&self) -> Result<(), DocError> {
        if !self.font_size_pt.is_finite() || self.font_size_pt <= 0.0 {
            return Err(DocError::InvalidGraphSpec {
                field: "embedded_table.style.font_size_pt",
                reason: "embedded_table style.font_size_pt must be finite and > 0",
            });
        }
        if !self.outer_border_width_pt.is_finite() || self.outer_border_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec {
                field: "embedded_table.style.outer_border_width_pt",
                reason: "embedded_table style.outer_border_width_pt must be finite and >= 0",
            });
        }
        if !self.gridline_width_pt.is_finite() || self.gridline_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec {
                field: "embedded_table.style.gridline_width_pt",
                reason: "embedded_table style.gridline_width_pt must be finite and >= 0",
            });
        }
        Ok(())
    }
}

/// Geometry style of pairwise significance brackets (`docs/implementation/graphing-and-layouts.md` §4).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum BracketStyle {
    /// Classic inverted-U bracket with vertical downward legs at `group_a` and `group_b`.
    #[default]
    #[serde(alias = "square", alias = "capped", alias = "ticks")]
    Square,
    /// Horizontal bar with short downward end ticks.
    #[serde(alias = "half_tick")]
    HalfTick,
    /// Plain horizontal line segment with no vertical end ticks.
    #[serde(alias = "flat", alias = "flat_line", alias = "plain")]
    FlatLine,
    /// Smooth typographic curly brace pointing upward toward the significance label.
    #[serde(alias = "curly", alias = "curly_brace")]
    CurlyBrace,
}

/// Text label mode for pairwise significance brackets.
#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum BracketLabelMode {
    /// Display asterisk significance tiers (`"*"`, `"**"`, `"***"`, `"****"`, or `"ns"`) formatted via the upstream analysis's [`crate::PValueFormat`].
    #[serde(alias = "stars", alias = "summary_stars", alias = "stars_only")]
    SummaryStars,
    /// Display exact formatted numeric `p = ...` (or `q = ...` when [`crate::PairwiseComparisonRecord::is_fdr_q`] is `true`).
    #[default]
    #[serde(alias = "numeric", alias = "p_value", alias = "p_only", alias = "stars_and_p")]
    NumericPOrQ,
    /// Display an explicit caller-supplied text string.
    Custom(String),
}

/// Cell of a Grouped source table that takes part in a comparison.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ComparedCell {
    /// Zero-based table row.
    pub row: usize,
    /// Zero-based data set column.
    pub column: usize,
}

/// Live pairwise comparison bracket hooked to an upstream statistical `ResultSheet`.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PairwiseBracketSpec {
    /// Upstream statistical [`crate::ResultSheet`] publishing [`crate::PairwiseComparisonRecord`] entries.
    pub result_sheet_id: SheetId,
    /// Zero-based index of the first compared group on the categorical axis.
    pub group_a: usize,
    /// Zero-based index of the second compared group on the categorical axis.
    pub group_b: usize,
    /// Visual bracket leg/cap shape.
    pub style: BracketStyle,
    /// Asterisk, numeric *p*/*q*, or custom text label mode.
    pub label_mode: BracketLabelMode,
    /// When `true`, automatically suppresses rendering when [`crate::PairwiseComparisonRecord::significant`] is `false`.
    pub hide_if_non_significant: bool,
    /// Bracket line stroke width in typographic points (`>= 0.0`, finite).
    pub stroke_width_pt: f64,
    /// Label font size in typographic points (`> 0.0`, finite).
    pub font_size_pt: f64,
    /// Optional vertical stacking clearance in typographic points between nested/overlapping brackets;
    /// `None` inherits the graph figure style `spacing.xl_pt` role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket_step_pt: Option<f64>,
    /// Table cells of `group_a` and `group_b` when the comparison is between two cells of a Grouped
    /// table. They decide which groups are compared; `group_a` and `group_b` follow them, because
    /// group numbers change with the rows and columns that hold data. `None` for other comparisons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cells: Option<[ComparedCell; 2]>,
}

/// Geometric shape primitive for canvas callout regions (`docs/implementation/graphing-and-layouts.md`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum AnnotationShapeKind {
    /// Sharp-cornered axis-aligned rectangle.
    #[default]
    #[serde(alias = "rectangle", alias = "rect")]
    Rectangle,
    /// Axis-aligned rectangle with rounded corner arcs.
    #[serde(alias = "rounded_rectangle", alias = "rounded")]
    RoundedRectangle,
    /// Axis-aligned ellipse inscribed in `bounds_pt`.
    #[serde(alias = "ellipse", alias = "circle")]
    Ellipse,
}

/// Display mode for a fitted model equation callout on a graph canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum EquationDisplayMode {
    /// Substitute converged numeric parameter estimates (for example `Y = 100.0 * X / (2.50 + X)`).
    #[default]
    #[serde(alias = "substituted")]
    Substituted,
    /// Render symbolic parameter names without numeric substitution (for example `Y = Vmax * X / (Km + X)`).
    #[serde(alias = "symbolic")]
    Symbolic,
}

const fn default_model_equation_font_size() -> f64 {
    10.0
}

/// Canvas annotation primitive placed on a [`super::GraphSpec`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum GraphAnnotation {
    /// Free-placed Markdown text callout (supports inline `{{info:...}}` and `{{result:...}}` hooks).
    TextBox {
        /// Canvas bounding box in typographic points (`width >= 0`, `height >= 0`).
        bounds_pt: RectPt,
        /// Markdown text content.
        markdown: String,
        /// When `true`, draws a rectangular border frame around the text box.
        bordered: bool,
    },
    /// Straight line segment or single-headed pointer arrow in canvas point coordinates.
    LineOrArrow {
        /// Starting `(x_pt, y_pt)` canvas coordinate in typographic points.
        start_pt: (f64, f64),
        /// Ending `(x_pt, y_pt)` canvas coordinate in typographic points (arrowhead tip when `arrowhead == true`).
        end_pt: (f64, f64),
        /// When `true`, draws a directional arrowhead at `end_pt`.
        arrowhead: bool,
        /// Solid, dashed, or dotted line stroke pattern.
        dash: LineDashStyle,
        /// Stroke and arrowhead sRGB color.
        color: Rgba8,
        /// Optional stem stroke width in typographic points (`None` inherits the `arrow` stroke role).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        width_pt: Option<f64>,
    },
    /// Geometric highlight region (`Rectangle`, `RoundedRectangle`, or `Ellipse`) in canvas point coordinates.
    Shape {
        /// Rectangle, rounded rectangle, or ellipse primitive.
        kind: AnnotationShapeKind,
        /// Bounding box in typographic points (`width >= 0`, `height >= 0`).
        bounds_pt: RectPt,
        /// Outline stroke color.
        stroke_color: Rgba8,
        /// Outline stroke width in typographic points (`>= 0.0`, finite).
        stroke_width_pt: f64,
        /// Solid, dashed, or dotted outline stroke style.
        dash: LineDashStyle,
        /// Optional interior fill color; `None` leaves the shape interior transparent.
        fill_color: Option<Rgba8>,
    },
    /// Live miniature table projecting an upstream [`crate::ResultSheet`] tab onto the graph canvas.
    EmbeddedResultTable {
        /// Upstream [`crate::ResultSheet`] identifier.
        result_sheet_id: SheetId,
        /// Specific [`crate::ResultTab::id`] to render; `None` renders the primary summary tab.
        tab_id: Option<String>,
        /// Canvas bounding box in typographic points (`width >= 0`, `height >= 0`).
        bounds_pt: RectPt,
        /// Optional zero-based row subset to display; `None` includes all rows.
        #[serde(default)]
        selected_rows: Option<Vec<usize>>,
        /// Optional zero-based column subset to display; `None` includes all columns.
        #[serde(default)]
        selected_cols: Option<Vec<usize>>,
        /// Table formatting, header visibility, transposition, and border styling.
        #[serde(default)]
        style: EmbeddedTableStyle,
    },
    /// Live TeX-formatted regression equation box bound to an upstream regression [`crate::ResultSheet`].
    ModelEquation {
        /// Upstream linear or nonlinear regression [`crate::ResultSheet`] identifier.
        result_sheet_id: SheetId,
        /// Zero-based fitted dataset index whose parameters populate [`EquationDisplayMode::Substituted`].
        #[serde(default)]
        data_set_index: usize,
        /// Numeric parameter substitution vs symbolic formula display.
        #[serde(default)]
        mode: EquationDisplayMode,
        /// Canvas bounding box in typographic points (`width >= 0`, `height >= 0`).
        bounds_pt: RectPt,
        /// Base equation font size in typographic points (`in (0, 144]`, default `10.0`).
        #[serde(default = "default_model_equation_font_size")]
        font_size_pt: f64,
        /// When `true`, draws a rectangular frame around the equation callout.
        #[serde(default)]
        bordered: bool,
    },
    /// Embedded PNG/JPEG/TIFF raster image referencing [`crate::ProjectImageAsset::asset_id`].
    EmbeddedImage {
        /// Content-addressed [`crate::ProjectImageAsset::asset_id`] stored on [`crate::ProjectDocument::image_assets`].
        asset_id: String,
        /// Placement bounding rectangle in canvas typographic points (`width > 0`, `height > 0`).
        bounds_pt: RectPt,
        /// Clockwise rotation angle in degrees around the center of `bounds_pt`.
        #[serde(default)]
        rotation_deg: f64,
        /// When `true`, interactive corner handles preserve the intrinsic aspect ratio.
        #[serde(default = "default_true")]
        lock_aspect_ratio: bool,
        /// Four-edge inward crop insets measured in typographic points.
        #[serde(default)]
        crop: CropInsetsPt,
        /// Optional outline stroke framing the cropped image region.
        #[serde(default)]
        border: Option<ImageBorderSpec>,
    },
}

/// Legend display mode controlling whether direct line-end series labels replace the legend box (`F5.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LegendMode {
    /// Label 2–4 line/curve series directly at their right ends on `UnifiedV1` graphs when they fit without colliding or clipping; otherwise fall back to the standard legend.
    #[default]
    DirectIfFits,
    /// Always use the standard legend box and suppress automatic direct line-end labels.
    LegendOnly,
}

impl LegendMode {
    const fn is_default(&self) -> bool {
        matches!(self, Self::DirectIfFits)
    }
}

/// Legend visibility, placement, and frame configuration on a [`super::GraphSpec`].
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct LegendSpec {
    /// When `true`, renders the series/channel legend on the figure canvas.
    pub visible: bool,
    /// Optional explicit top-left `(x_pt, y_pt)` anchor in typographic points; `None` places the legend automatically outside/beside the plot frame.
    pub position_pt: Option<(f64, f64)>,
    /// When `true`, encloses the legend inside a bordered box.
    pub bordered: bool,
    /// Direct-labelling mode (`DirectIfFits` default on `UnifiedV1`; `LegacyV1` always uses legend-only per `F2.11`).
    #[serde(default, skip_serializing_if = "LegendMode::is_default")]
    pub mode: LegendMode,
    /// When `true`, renders legend items in reverse order (bottom-to-top / last-to-first).
    #[serde(default)]
    pub reverse_order: bool,
}

impl Default for LegendSpec {
    fn default() -> Self {
        Self { visible: true, position_pt: None, bordered: false, mode: LegendMode::DirectIfFits, reverse_order: false }
    }
}

/// Monotonic ordering direction for Piepho (2004) Compact Letter Display assignments.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum CldOrdering {
    /// Highest group mean/rank receives `'a'`; lower groups progress monotonically toward `'b'`, `'c'`, ....
    #[default]
    #[serde(alias = "descendingmean", alias = "descending", alias = "desc", alias = "highestfirst")]
    DescendingMean,
    /// Lowest group mean/rank receives `'a'`; higher groups progress monotonically toward `'b'`, `'c'`, ....
    #[serde(alias = "ascendingmean", alias = "ascending", alias = "asc", alias = "lowestfirst")]
    AscendingMean,
}

/// Pairwise significance presentation mode on categorical/column/grouped graphs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum PairwiseDisplayMode {
    /// Render pairwise significance brackets only (`comparisons`).
    #[default]
    #[serde(alias = "bracketsonly", alias = "brackets")]
    BracketsOnly,
    /// Render Piepho (2004) compact letter display annotations above plotted groups only.
    #[serde(alias = "compactletterdisplayonly", alias = "cldonly", alias = "cld", alias = "lettersonly", alias = "letters")]
    CompactLetterDisplayOnly,
    /// Render both compact letter display letters and non-overlapping significance brackets.
    #[serde(alias = "bracketsandcompactletterdisplay", alias = "bracketsandcld", alias = "both")]
    BracketsAndCompactLetterDisplay,
}

fn default_cld_font_size() -> f64 {
    9.5
}

fn default_cld_color() -> Rgba8 {
    Rgba8::BLACK
}

/// Compact Letter Display (CLD) overlay binding a graph to an all-pairwise [`crate::ResultSheet`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct CompactLetterDisplaySpec {
    /// Upstream all-pairwise [`crate::ResultSheet`] supplying pairwise significance decisions (Piepho 2004).
    pub result_sheet_id: SheetId,
    /// Optional explicit alpha threshold in `(0, 1)` overriding precomputed `significant` decisions when adjusted *p*/*q* values are present; `None` uses the upstream result sheet's significance flags.
    #[serde(default)]
    pub alpha_override: Option<f64>,
    /// Whether `'a'` starts at the highest (`DescendingMean`) or lowest (`AscendingMean`) group location.
    #[serde(default)]
    pub ordering: CldOrdering,
    /// When `true`, formats CLD labels in uppercase (`"A"`, `"AB"`, `"B"`) instead of lowercase (`"a"`, `"ab"`, `"b"`).
    #[serde(default)]
    pub uppercase: bool,
    /// Font size of CLD group letters in typographic points (`in (0, 144]`, default `9.5`).
    #[serde(default = "default_cld_font_size")]
    pub font_size_pt: f64,
    /// Optional vertical clearance in typographic points above each group's highest bar/error-bar/point
    /// (`in [0, 200]`); `None` inherits the graph figure style `spacing.md_pt` role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_pt: Option<f64>,
    /// Text color of rendered CLD letters (default black).
    #[serde(default = "default_cld_color")]
    pub color: Rgba8,
}

impl CompactLetterDisplaySpec {
    /// Default CLD overlay targeting `result_sheet_id`.
    #[must_use]
    pub fn new(result_sheet_id: impl Into<SheetId>) -> Self {
        Self {
            result_sheet_id: result_sheet_id.into(),
            alpha_override: None,
            ordering: CldOrdering::DescendingMean,
            uppercase: false,
            font_size_pt: default_cld_font_size(),
            offset_pt: None,
            color: default_cld_color(),
        }
    }
}

/// Maximum number of annotations allowed on a single [`super::GraphSpec`].
pub const MAX_GRAPH_ANNOTATIONS: usize = 64;

pub(super) fn deserialize_bounded_annotations<'de, D>(deserializer: D) -> Result<Vec<GraphAnnotation>, D::Error>
where
    D: serde::Deserializer<'de>,
{
    struct BoundedAnnotationsVisitor;

    impl<'de> serde::de::Visitor<'de> for BoundedAnnotationsVisitor {
        type Value = Vec<GraphAnnotation>;

        fn expecting(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            write!(formatter, "a sequence of at most {MAX_GRAPH_ANNOTATIONS} graph annotations")
        }

        fn visit_seq<A>(self, mut seq: A) -> Result<Self::Value, A::Error>
        where
            A: serde::de::SeqAccess<'de>,
        {
            let cap = seq.size_hint().unwrap_or(0).min(MAX_GRAPH_ANNOTATIONS);
            let mut items = Vec::with_capacity(cap);
            while let Some(item) = seq.next_element()? {
                if items.len() >= MAX_GRAPH_ANNOTATIONS {
                    return Err(serde::de::Error::custom(format!("graph annotation count exceeds maximum allowed {MAX_GRAPH_ANNOTATIONS}")));
                }
                items.push(item);
            }
            Ok(items)
        }
    }

    deserializer.deserialize_seq(BoundedAnnotationsVisitor)
}
