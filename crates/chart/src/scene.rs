//! Device-independent vector scene intermediate representation (`ChartScene`) emitted by
//! `curvebook-chart` and consumed by SVG, PDF, CPU raster, and canvas backends.

use std::fmt;

use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::{
    ExportTypography, RICH_TEXT_LINE_HEIGHT_MULT, RichText, effective_span_scale, measure_text_pt_with_typography, metrics::split_rich_text_lines,
};
use serde::{Deserialize, Serialize};

/// Two-dimensional point in PostScript points (`1 pt = 1/72 inch`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct PointPt {
    pub x: f64,
    pub y: f64,
}

impl PointPt {
    /// Construct a point in PostScript points.
    #[must_use]
    pub const fn new(x: f64, y: f64) -> Self {
        Self { x, y }
    }
}

/// Axis-aligned rectangle in PostScript points (`1 pt = 1/72 inch`).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct RectPt {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

impl RectPt {
    /// Construct a rectangle with non-negative extents in PostScript points.
    #[must_use]
    pub fn new(x: f64, y: f64, width: f64, height: f64) -> Self {
        Self {
            x: if x.is_finite() { x } else { 0.0 },
            y: if y.is_finite() { y } else { 0.0 },
            width: if width.is_finite() { width.max(0.0) } else { 0.0 },
            height: if height.is_finite() { height.max(0.0) } else { 0.0 },
        }
    }

    /// Right-edge X coordinate (`x + width`).
    #[must_use]
    pub fn right(self) -> f64 {
        self.x + self.width
    }

    /// Bottom-edge Y coordinate (`y + height`).
    #[must_use]
    pub fn bottom(self) -> f64 {
        self.y + self.height
    }

    /// Geometric center point of the rectangle.
    #[must_use]
    pub fn center(self) -> PointPt {
        PointPt::new(self.x + 0.5 * self.width, self.y + 0.5 * self.height)
    }

    /// Expand the rectangle uniformly on all four sides by `pad_pt` (clamped to `>= 0`).
    #[must_use]
    pub fn expand(self, pad_pt: f64) -> Self {
        let p = if pad_pt.is_finite() { pad_pt.max(0.0) } else { 0.0 };
        Self::new(self.x - p, self.y - p, self.width + 2.0 * p, self.height + 2.0 * p)
    }
}

impl From<curvebook_doc::RectPt> for RectPt {
    fn from(rect: curvebook_doc::RectPt) -> Self {
        Self::new(rect.x, rect.y, rect.width, rect.height)
    }
}

impl From<RectPt> for curvebook_doc::RectPt {
    fn from(rect: RectPt) -> Self {
        Self::new(rect.x, rect.y, rect.width, rect.height)
    }
}

/// Single vector subpath command in a [`Path2D`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum PathCmd {
    MoveTo(PointPt),
    LineTo(PointPt),
    QuadTo { control: PointPt, to: PointPt },
    CubicTo { c1: PointPt, c2: PointPt, to: PointPt },
    Close,
}

/// Sequence of vector path commands representing a closed or open shape.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Path2D {
    pub commands: Vec<PathCmd>,
}

impl Path2D {
    /// Empty path with no commands.
    #[must_use]
    pub const fn new() -> Self {
        Self { commands: Vec::new() }
    }

    /// Two-point straight line segment.
    #[must_use]
    pub fn line(from: PointPt, to: PointPt) -> Self {
        Self { commands: vec![PathCmd::MoveTo(from), PathCmd::LineTo(to)] }
    }

    /// Closed axis-aligned rectangle path.
    #[must_use]
    pub fn rect(r: RectPt) -> Self {
        Self {
            commands: vec![
                PathCmd::MoveTo(PointPt::new(r.x, r.y)),
                PathCmd::LineTo(PointPt::new(r.right(), r.y)),
                PathCmd::LineTo(PointPt::new(r.right(), r.bottom())),
                PathCmd::LineTo(PointPt::new(r.x, r.bottom())),
                PathCmd::Close,
            ],
        }
    }

    /// Construct a closed polygon path from `pts`.
    #[must_use]
    pub fn polygon(pts: &[PointPt]) -> Self {
        let Some(&first) = pts.first() else {
            return Self::new();
        };
        let mut commands = Vec::with_capacity(pts.len().saturating_add(1));
        commands.push(PathCmd::MoveTo(first));
        for &p in pts.iter().skip(1) {
            commands.push(PathCmd::LineTo(p));
        }
        commands.push(PathCmd::Close);
        Self { commands }
    }

    /// Construct a closed polygon path from `(x, y)` coordinate tuples.
    #[must_use]
    pub fn polygon_xy(pts: &[(f64, f64)]) -> Self {
        let Some(&(x0, y0)) = pts.first() else {
            return Self::new();
        };
        let mut commands = Vec::with_capacity(pts.len().saturating_add(1));
        commands.push(PathCmd::MoveTo(PointPt::new(x0, y0)));
        for &(x, y) in pts.iter().skip(1) {
            commands.push(PathCmd::LineTo(PointPt::new(x, y)));
        }
        commands.push(PathCmd::Close);
        Self { commands }
    }

    /// Translate every coordinate in this path in place by `(dx, dy)`.
    pub fn translate_in_place(&mut self, dx: f64, dy: f64) {
        for cmd in &mut self.commands {
            match cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => {
                    p.x += dx;
                    p.y += dy;
                }
                PathCmd::QuadTo { control, to } => {
                    control.x += dx;
                    control.y += dy;
                    to.x += dx;
                    to.y += dy;
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    c1.x += dx;
                    c1.y += dy;
                    c2.x += dx;
                    c2.y += dy;
                    to.x += dx;
                    to.y += dy;
                }
                PathCmd::Close => {}
            }
        }
    }

    /// Return a translated copy of this path shifted by `(dx, dy)`.
    #[must_use]
    pub fn translated(&self, dx: f64, dy: f64) -> Self {
        let mut copy = self.clone();
        copy.translate_in_place(dx, dy);
        copy
    }

    /// True if the path contains no commands.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.commands.is_empty()
    }
}

/// Polygon winding rule used when rasterizing a filled [`ScenePrimitive::Path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum FillRule {
    #[default]
    NonZero,
    EvenOdd,
}

/// Fill style attached to a vector [`ScenePrimitive::Path`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FillPaint {
    pub color: Rgba8,
    #[serde(default)]
    pub fill_rule: FillRule,
}

impl FillPaint {
    /// Construct a solid RGBA fill with [`FillRule::NonZero`].
    #[must_use]
    pub const fn solid(color: Rgba8) -> Self {
        Self { color, fill_rule: FillRule::NonZero }
    }

    /// Construct a solid RGBA fill with an explicit [`FillRule`].
    #[must_use]
    pub const fn with_rule(color: Rgba8, fill_rule: FillRule) -> Self {
        Self { color, fill_rule }
    }
}

/// Stroke endpoint cap style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LineCap {
    #[default]
    Butt,
    Round,
    Square,
}

/// Stroke corner join style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum LineJoin {
    #[default]
    Miter,
    Round,
    Bevel,
}

/// Stroke style attached to a vector [`ScenePrimitive::Path`].
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct StrokePaint {
    pub color: Rgba8,
    pub width_pt: f64,
    pub dash: LineDashStyle,
    pub cap: LineCap,
    pub join: LineJoin,
}

impl StrokePaint {
    /// Construct a solid stroke with square/butt caps and miter joins.
    #[must_use]
    pub const fn solid(color: Rgba8, width_pt: f64) -> Self {
        Self { color, width_pt, dash: LineDashStyle::Solid, cap: LineCap::Butt, join: LineJoin::Miter }
    }
}

impl Default for StrokePaint {
    fn default() -> Self {
        Self::solid(Rgba8::BLACK, 1.0)
    }
}

/// Horizontal text alignment anchor relative to [`PositionedText::anchor_pt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum TextAnchor {
    #[default]
    Start,
    Middle,
    End,
}

impl TextAnchor {
    /// Horizontal offset in PostScript points from `anchor_pt.x` to the left edge of a line
    /// with advance width `line_width_pt`.
    #[must_use]
    pub const fn horizontal_offset_pt(self, line_width_pt: f64) -> f64 {
        match self {
            Self::Start => 0.0,
            Self::Middle => -0.5 * line_width_pt,
            Self::End => -line_width_pt,
        }
    }
}

/// Positioned rich-text label in PostScript point coordinates.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PositionedText {
    pub rich: RichText,
    pub anchor_pt: PointPt,
    pub anchor: TextAnchor,
    pub font_size_pt: f64,
    pub rotation_deg: f64,
    pub color: Rgba8,
}

/// Positioned straight-alpha RGBA8 raster image primitive emitted for embedded PNG/JPEG/TIFF images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneRasterImage {
    pub asset_id: String,
    pub media_type: curvebook_doc::ImageMimeKind,
    pub pixel_size: (u32, u32),
    pub rgba: Vec<u8>,
    pub bounds_pt: RectPt,
    #[serde(default)]
    pub crop: curvebook_doc::CropInsetsPt,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub clip: Option<RectPt>,
}

/// Individual drawing operation inside a compiled [`ChartScene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ScenePrimitive {
    Path { path: Path2D, fill: Option<FillPaint>, stroke: Option<StrokePaint>, clip: Option<RectPt> },
    Text(PositionedText),
    RasterImage(SceneRasterImage),
    PushClip { rect: RectPt },
    PopClip,
    PushGroup { id: String },
    PopGroup,
}

/// Severity tier of a [`ChartWarning`] (`F5.10`, `FD11`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum ChartWarningSeverity {
    /// Data loss, invalid axis bounds, failed/stale upstream result, or rendering error.
    #[default]
    Error,
    /// Non-blocking figure-design suggestion that can be dismissed per graph (`F5.10`).
    Advisory,
}

/// Non-fatal compilation warning emitted alongside a compiled scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChartWarning {
    pub code: String,
    pub message: String,
    #[serde(default)]
    pub severity: ChartWarningSeverity,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl ChartWarning {
    /// Construct a structured compiler warning (default [`ChartWarningSeverity::Error`]).
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), severity: ChartWarningSeverity::Error, suggestion: None }
    }

    /// Construct a dismissible figure-design advisory warning (`F5.10`).
    #[must_use]
    pub fn advisory(code: impl Into<String>, message: impl Into<String>, suggestion: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), severity: ChartWarningSeverity::Advisory, suggestion: Some(suggestion.into()) }
    }
}

/// Failure returned when compiling a graph or layout specification into a scene.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum ChartError {
    SheetNotFound { sheet_id: String },
    InvalidSpec { message: String },
    ResourceLimit { message: String },
    CompileFailed { message: String },
}

impl fmt::Display for ChartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SheetNotFound { sheet_id } => write!(f, "sheet not found: {sheet_id}"),
            Self::InvalidSpec { message } => write!(f, "invalid graph or layout spec: {message}"),
            Self::ResourceLimit { message } => write!(f, "chart resource limit exceeded: {message}"),
            Self::CompileFailed { message } => write!(f, "chart compilation failed: {message}"),
        }
    }
}

impl std::error::Error for ChartError {}

pub use curvebook_doc::SourceCellId;

/// Interactive metadata for an individual plotted marker/point inside [`ChartScene`] (`QOL-5`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlottedPointMeta {
    pub center_pt: PointPt,
    pub radius_pt: f64,
    pub source_cell: SourceCellId,
    pub series_label: String,
    pub value_summary: String,
}

/// Contiguous [`ChartScene::primitives`] range emitted for one `GraphAnnotation`, by its index in
/// `GraphSpec::annotations`. Lets interactive canvases move a dragged annotation's pixels without
/// recompiling or re-rasterizing the rest of the figure.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnnotationPrimitiveSpan {
    pub annotation_index: usize,
    pub primitives: std::ops::Range<usize>,
}

/// Interactive metadata for a placed direct line-end series label inside [`ChartScene`] (`F5.8`, `FD7`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DirectLabelMeta {
    /// Zero-based index into `GraphSpec::series`.
    pub series_index: usize,
    /// Rendered plain text label for accessibility and hover inspection.
    pub label: String,
    /// Automatic (nudged) text anchor in scene coordinates before any user drag offset.
    pub default_anchor_pt: PointPt,
    /// Final rendered text anchor in scene coordinates (including `SeriesSpec::direct_label_offset_pt`).
    pub anchor_pt: PointPt,
    /// Axis-aligned bounding box of the rendered direct label in scene coordinates.
    pub bounds_pt: RectPt,
    /// Rendered text ink colour (matching the series line/curve colour).
    pub color: Rgba8,
}

/// Publication preflight diagnostic finding emitted by [`preflight_check_scene`] (`QOL-8`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PreflightIssue {
    pub code: String,
    pub severity: String,
    pub message: String,
}

/// Kind of editable text label inside a compiled [`ChartScene`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum TextHitKind {
    GraphTitle,
    XAxisTitle,
    YAxisTitle,
    Y2AxisTitle,
}

/// Interactive hit-test bounding box for an editable text label inside [`ChartScene`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TextHitTarget {
    pub kind: TextHitKind,
    pub bounds_pt: RectPt,
    pub font_size_pt: f64,
    pub rotation_deg: f64,
}

/// Internal compile-time flags for suppressing repeated inner axis titles and tick labels on
/// linked layout grids without altering `plot_rect_pt` (`F6.6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct AxisLabelSuppression {
    pub suppress_x_title: bool,
    pub suppress_x_tick_labels: bool,
    pub suppress_y_title: bool,
    pub suppress_y_tick_labels: bool,
}

thread_local! {
    static ACTIVE_AXIS_LABEL_SUPPRESSION: std::cell::Cell<AxisLabelSuppression> = const {
        std::cell::Cell::new(AxisLabelSuppression {
            suppress_x_title: false,
            suppress_x_tick_labels: false,
            suppress_y_title: false,
            suppress_y_tick_labels: false,
        })
    };
}

pub(crate) fn active_axis_label_suppression() -> AxisLabelSuppression {
    ACTIVE_AXIS_LABEL_SUPPRESSION.with(std::cell::Cell::get)
}

pub(crate) fn with_axis_label_suppression<R>(suppression: AxisLabelSuppression, f: impl FnOnce() -> R) -> R {
    struct Guard(AxisLabelSuppression);
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE_AXIS_LABEL_SUPPRESSION.with(|c| c.set(self.0));
        }
    }
    let prev = ACTIVE_AXIS_LABEL_SUPPRESSION.with(|c| c.replace(suppression));
    let _guard = Guard(prev);
    f()
}

/// Internal compile-time overrides applied when compiling panels inside a layout sheet
/// (suppressing duplicate legends onto a page-level shared legend, shrinking suppressed axis
/// protrusions, and pinning solved core `plot_rect_pt` dimensions).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct LayoutCompileOverrides {
    pub suppress_panel_legend: bool,
    pub use_suppressed_protrusions: bool,
    pub plot_rect_override: Option<RectPt>,
}

thread_local! {
    static ACTIVE_LAYOUT_OVERRIDES: std::cell::Cell<LayoutCompileOverrides> = const {
        std::cell::Cell::new(LayoutCompileOverrides {
            suppress_panel_legend: false,
            use_suppressed_protrusions: false,
            plot_rect_override: None,
        })
    };
}

pub(crate) fn active_layout_overrides() -> LayoutCompileOverrides {
    ACTIVE_LAYOUT_OVERRIDES.with(std::cell::Cell::get)
}

pub(crate) fn with_layout_overrides<R>(overrides: LayoutCompileOverrides, f: impl FnOnce() -> R) -> R {
    struct Guard(LayoutCompileOverrides);
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE_LAYOUT_OVERRIDES.with(|c| c.set(self.0));
        }
    }
    let prev = ACTIVE_LAYOUT_OVERRIDES.with(|c| c.replace(overrides));
    let _guard = Guard(prev);
    f()
}

/// Controls how much per-point hover metadata is populated during graph compilation (`CB-1157`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum HoverMetaMode {
    /// Emit full `PlottedPointMeta` including formatted hover strings (interactive canvas).
    #[default]
    Full,
    /// Emit only `(center_pt, radius_pt)` with empty strings (zero heap allocations per point)
    /// so fit-summary occlusion and overplotting advisories remain exact during headless exports.
    GeometryOnly,
    /// Skip `plotted_points` completely (domain-only linked-axis probe compiles).
    Disabled,
}

thread_local! {
    static ACTIVE_HOVER_META_MODE: std::cell::Cell<HoverMetaMode> = const {
        std::cell::Cell::new(HoverMetaMode::Full)
    };
}

#[inline]
pub(crate) fn active_hover_meta_mode() -> HoverMetaMode {
    ACTIVE_HOVER_META_MODE.with(std::cell::Cell::get)
}

pub(crate) fn with_hover_meta_mode<R>(mode: HoverMetaMode, f: impl FnOnce() -> R) -> R {
    struct Guard(HoverMetaMode);
    impl Drop for Guard {
        fn drop(&mut self) {
            ACTIVE_HOVER_META_MODE.with(|c| c.set(self.0));
        }
    }
    let prev = ACTIVE_HOVER_META_MODE.with(|c| c.replace(mode));
    let _guard = Guard(prev);
    f()
}

/// Complete compiled figure or layout scene ready for SVG, PDF, raster, and canvas rendering.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChartScene {
    pub sheet_id: String,
    pub title: String,
    pub width_pt: f64,
    pub height_pt: f64,
    pub background: Option<Rgba8>,
    pub plot_rect_pt: RectPt,
    pub primitives: Vec<ScenePrimitive>,
    pub warnings: Vec<ChartWarning>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub plotted_points: Vec<PlottedPointMeta>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub text_hit_targets: Vec<TextHitTarget>,
    /// Resolved numeric domain `(min, max)` of the primary X axis after autorange / link resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_x_domain: Option<(f64, f64)>,
    /// Resolved numeric domain `(min, max)` of the primary Y axis after autorange / link resolution.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved_y_domain: Option<(f64, f64)>,
    /// User-typed custom bracket labels (`BracketLabelMode::Custom`) rendered in this scene (`F4.6`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub custom_bracket_labels: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct_labels: Vec<DirectLabelMeta>,
    /// In-memory primitive ranges per rendered graph annotation (never serialized; primitives are
    /// append-only after annotation rendering, so ranges stay valid for the compiled scene).
    #[serde(skip)]
    pub annotation_spans: Vec<AnnotationPrimitiveSpan>,
    /// In-memory legend entries collected during graph compilation (for page-level shared/merged legends).
    #[serde(skip)]
    pub(crate) legend_entries: Vec<crate::scales::LegendEntry>,
    /// Optional contiguous primitive ranges marked for selective rasterization in vector
    /// exports (`PDF`/`SVG`) while preserving vector axes, ticks, text, and fitted curves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raster_layers: Vec<crate::raster_layer::RasterLayer>,
}

impl ChartScene {
    /// Create an empty scene container with optional background fill primitive.
    #[must_use]
    pub fn new(sheet_id: impl Into<String>, title: impl Into<String>, width_pt: f64, height_pt: f64, background: Option<Rgba8>) -> Self {
        let w = if width_pt.is_finite() { width_pt.max(1.0) } else { 360.0 };
        let h = if height_pt.is_finite() { height_pt.max(1.0) } else { 260.0 };
        let plot_rect_pt = RectPt::new((w * 0.14).min(48.0), (h * 0.12).min(36.0), (w * 0.78).max(1.0), (h * 0.72).max(1.0));
        let mut primitives = Vec::new();
        if let Some(bg) = background {
            primitives.push(ScenePrimitive::PushGroup { id: String::from("background") });
            primitives.push(ScenePrimitive::Path {
                path: Path2D::rect(RectPt::new(0.0, 0.0, w, h)),
                fill: Some(FillPaint::solid(bg)),
                stroke: None,
                clip: None,
            });
            primitives.push(ScenePrimitive::PopGroup);
        }
        Self {
            sheet_id: sheet_id.into(),
            title: title.into(),
            width_pt: w,
            height_pt: h,
            background,
            plot_rect_pt,
            primitives,
            warnings: Vec::new(),
            plotted_points: Vec::new(),
            text_hit_targets: Vec::new(),
            resolved_x_domain: None,
            resolved_y_domain: None,
            custom_bracket_labels: Vec::new(),
            direct_labels: Vec::new(),
            annotation_spans: Vec::new(),
            legend_entries: Vec::new(),
            raster_layers: Vec::new(),
        }
    }

    /// Returns the number of leading primitives (`1` for a bare full-canvas background rect, `3`
    /// when wrapped in a `PushGroup`/`PopGroup` pair, or `0` otherwise) that represent a
    /// full-canvas filled rectangle matching `bg`.
    #[must_use]
    pub fn leading_full_bg_primitive_count(&self, bg: Rgba8) -> usize {
        let expected_bg_path = Path2D::rect(RectPt::new(0.0, 0.0, self.width_pt, self.height_pt));
        let is_bg_rect = |p: &ScenePrimitive| {
            matches!(
                p,
                ScenePrimitive::Path { path, fill: Some(fill), stroke: None, clip: None }
                    if fill.color == bg && *path == expected_bg_path
            )
        };
        match self.primitives.as_slice() {
            [ScenePrimitive::PushGroup { .. }, second, ScenePrimitive::PopGroup, ..] if is_bg_rect(second) => 3,
            [first, ..] if is_bg_rect(first) => 1,
            _ => 0,
        }
    }

    /// Returns `true` when the leading primitives represent an unclipped full-canvas filled
    /// rectangle matching `bg` (as emitted by [`ChartScene::new`]).
    #[must_use]
    pub fn has_matching_full_bg_rect(&self, bg: Rgba8) -> bool {
        self.leading_full_bg_primitive_count(bg) > 0
    }

    /// Begin a semantic drawing group with the given logical identifier.
    pub fn push_group(&mut self, id: impl Into<String>) {
        self.primitives.push(ScenePrimitive::PushGroup { id: id.into() });
    }

    /// End the most recently opened semantic drawing group.
    pub fn pop_group(&mut self) {
        self.primitives.push(ScenePrimitive::PopGroup);
    }

    /// Emit primitives inside a semantic group `id`, eliding the group wrapper when `build`
    /// emits no primitives.
    pub fn with_group<R>(&mut self, id: impl Into<String>, build: impl FnOnce(&mut Self) -> R) -> R {
        let start = self.primitives.len();
        self.primitives.push(ScenePrimitive::PushGroup { id: id.into() });
        let out = build(self);
        if self.primitives.len() == start + 1 {
            self.primitives.pop();
        } else {
            self.primitives.push(ScenePrimitive::PopGroup);
        }
        out
    }

    /// Push a plotted-point metadata record, respecting the active [`HoverMetaMode`] (`CB-1157`).
    ///
    /// In [`HoverMetaMode::GeometryOnly`], stores only `(center_pt, radius_pt)` with empty strings
    /// (zero heap allocations per point). In [`HoverMetaMode::Disabled`], skips pushing altogether.
    #[inline]
    pub(crate) fn push_plotted_point(&mut self, center_pt: PointPt, radius_pt: f64, build_full: impl FnOnce() -> (SourceCellId, String, String)) {
        match active_hover_meta_mode() {
            HoverMetaMode::Full => {
                let (source_cell, series_label, value_summary) = build_full();
                self.plotted_points.push(PlottedPointMeta { center_pt, radius_pt, source_cell, series_label, value_summary });
            }
            HoverMetaMode::GeometryOnly => {
                self.plotted_points.push(PlottedPointMeta {
                    center_pt,
                    radius_pt,
                    source_cell: SourceCellId { sheet_id: curvebook_doc::SheetId::new(String::new()), row: 0, col: 0, subcol: 0 },
                    series_label: String::new(),
                    value_summary: String::new(),
                });
            }
            HoverMetaMode::Disabled => {}
        }
    }

    /// Hit-test individual plotted points in scene coordinates (`pt` in PostScript points) (`QOL-5`).
    #[must_use]
    pub fn hit_test_point(&self, pt: PointPt, tolerance_pt: f64) -> Option<&PlottedPointMeta> {
        let tol = if tolerance_pt.is_finite() { tolerance_pt.max(0.0) } else { 0.0 };
        let mut best: Option<(f64, &PlottedPointMeta)> = None;
        for meta in &self.plotted_points {
            let dist = (meta.center_pt.x - pt.x).hypot(meta.center_pt.y - pt.y);
            let max_r = meta.radius_pt.max(tol);
            if dist <= max_r && best.is_none_or(|(best_d, _)| dist < best_d) {
                best = Some((dist, meta));
            }
        }
        best.map(|(_, m)| m)
    }

    /// Hit-test editable text targets (graph title and X/Y/Y2 axis titles) in scene coordinates.
    #[must_use]
    pub fn hit_test_text_target(&self, pt: PointPt, tolerance_pt: f64) -> Option<&TextHitTarget> {
        let tol = if tolerance_pt.is_finite() { tolerance_pt.max(0.0) } else { 0.0 };
        for target in self.text_hit_targets.iter().rev() {
            let expanded = target.bounds_pt.expand(tol);
            if pt.x >= expanded.x && pt.x <= expanded.right() && pt.y >= expanded.y && pt.y <= expanded.bottom() {
                return Some(target);
            }
        }
        None
    }

    /// Hit-test placed direct line-end series labels in scene coordinates (`F5.8`).
    #[must_use]
    pub fn hit_test_direct_label(&self, pt: PointPt, padding_pt: f64) -> Option<&DirectLabelMeta> {
        let pad = if padding_pt.is_finite() { padding_pt.max(0.0) } else { 0.0 };
        self.direct_labels.iter().rev().find(|dl| {
            pt.x >= dl.bounds_pt.x - pad && pt.x <= dl.bounds_pt.right() + pad && pt.y >= dl.bounds_pt.y - pad && pt.y <= dl.bounds_pt.bottom() + pad
        })
    }
}

fn intersect_clip_rect(a: RectPt, b: RectPt) -> RectPt {
    let x0 = a.x.max(b.x);
    let y0 = a.y.max(b.y);
    let x1 = a.right().min(b.right());
    let y1 = a.bottom().min(b.bottom());
    RectPt::new(x0, y0, (x1 - x0).max(0.0), (y1 - y0).max(0.0))
}

/// Compute axis-aligned bounding box of a [`PositionedText`] in PostScript points.
#[must_use]
pub(crate) fn text_primitive_bounds_pt(t: &PositionedText, typography: &ExportTypography) -> Option<RectPt> {
    if !t.anchor_pt.x.is_finite() || !t.anchor_pt.y.is_finite() || !t.font_size_pt.is_finite() || t.font_size_pt <= 0.0 {
        return None;
    }
    let lines = split_rich_text_lines(&t.rich);
    let line_step = t.font_size_pt * RICH_TEXT_LINE_HEIGHT_MULT;
    let rad = if t.rotation_deg.is_finite() { t.rotation_deg.to_radians() } else { 0.0 };
    let (sin_a, cos_a) = rad.sin_cos();

    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;

    for (line_idx, line) in lines.iter().enumerate() {
        if line.plain_text().trim().is_empty() {
            continue;
        }
        let m = measure_text_pt_with_typography(line, t.font_size_pt, typography, None);
        let anchor_dx = t.anchor.horizontal_offset_pt(m.width_pt);
        let baseline_y = (line_idx as f64) * line_step;
        let x0 = anchor_dx;
        let x1 = anchor_dx + m.width_pt;
        let y0 = baseline_y - m.ascent_pt;
        let y1 = baseline_y + m.descent_pt;

        for lx in [x0, x1] {
            for ly in [y0, y1] {
                let wx = t.anchor_pt.x + lx * cos_a - ly * sin_a;
                let wy = t.anchor_pt.y + lx * sin_a + ly * cos_a;
                min_x = min_x.min(wx);
                max_x = max_x.max(wx);
                min_y = min_y.min(wy);
                max_y = max_y.max(wy);
            }
        }
    }

    if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
        Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
    } else {
        None
    }
}

/// Inspect a compiled [`ChartScene`] for typography or stroke violations at print dimensions (`QOL-8`).
#[must_use]
pub fn preflight_check_scene(scene: &ChartScene) -> Vec<PreflightIssue> {
    preflight_check_scene_with_typography(scene, ExportTypography::global_default())
}

fn push_unique_edge(edges: &mut Vec<&'static str>, edge: &'static str) {
    if !edges.contains(&edge) {
        edges.push(edge);
    }
}

fn check_rect_against_bounds(tb: RectPt, min_x: f64, min_y: f64, max_x: f64, max_y: f64, edges: &mut Vec<&'static str>) {
    if tb.x < min_x {
        push_unique_edge(edges, "left");
    }
    if tb.right() > max_x {
        push_unique_edge(edges, "right");
    }
    if tb.y < min_y {
        push_unique_edge(edges, "top");
    }
    if tb.bottom() > max_y {
        push_unique_edge(edges, "bottom");
    }
}

fn normalize_clip_rect(rect: RectPt) -> RectPt {
    RectPt::new(rect.x, rect.y, rect.width, rect.height)
}

fn effective_primitive_clip(clip_stack: &[RectPt], local_clip: Option<RectPt>) -> Option<RectPt> {
    let local = local_clip.map(normalize_clip_rect);
    match (clip_stack.last().copied(), local) {
        (Some(s), Some(l)) => Some(intersect_clip_rect(s, l)),
        (Some(s), None) => Some(s),
        (None, Some(l)) => Some(l),
        (None, None) => None,
    }
}

fn text_is_visible(t: &PositionedText) -> bool {
    t.rich.spans.iter().any(|span| !span.text.trim().is_empty() && span.color.unwrap_or(t.color).a > 0)
}

enum PrimitiveBounds {
    Empty,
    NonFinite,
    Rect(RectPt),
}

fn path_bounds_pt(path: &Path2D, stroke_half_width: f64) -> PrimitiveBounds {
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    let mut any = false;
    let mut visit = |p: PointPt| -> bool {
        if !p.x.is_finite() || !p.y.is_finite() {
            return false;
        }
        any = true;
        min_x = min_x.min(p.x);
        max_x = max_x.max(p.x);
        min_y = min_y.min(p.y);
        max_y = max_y.max(p.y);
        true
    };
    for cmd in &path.commands {
        let ok = match *cmd {
            PathCmd::MoveTo(p) | PathCmd::LineTo(p) => visit(p),
            PathCmd::QuadTo { control, to } => visit(control) && visit(to),
            PathCmd::CubicTo { c1, c2, to } => visit(c1) && visit(c2) && visit(to),
            PathCmd::Close => true,
        };
        if !ok {
            return PrimitiveBounds::NonFinite;
        }
    }
    if !any {
        return PrimitiveBounds::Empty;
    }
    let pad = if stroke_half_width.is_finite() { stroke_half_width.max(0.0) } else { 0.0 };
    let x0 = min_x - pad;
    let y0 = min_y - pad;
    let w = (max_x - min_x) + 2.0 * pad;
    let h = (max_y - min_y) + 2.0 * pad;
    if !x0.is_finite() || !y0.is_finite() || !w.is_finite() || !h.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    PrimitiveBounds::Rect(RectPt::new(x0, y0, w.max(0.0), h.max(0.0)))
}

fn raster_image_bounds_pt(img: &SceneRasterImage) -> PrimitiveBounds {
    let b = img.bounds_pt;
    if !b.x.is_finite() || !b.y.is_finite() || !b.width.is_finite() || !b.height.is_finite() || !img.rotation_deg.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    if b.width <= 0.0 || b.height <= 0.0 {
        return PrimitiveBounds::Empty;
    }
    let Some(vis_doc) = img.crop.visible_rect(curvebook_doc::RectPt::from(b)) else {
        return PrimitiveBounds::Empty;
    };
    let vis = RectPt::from(vis_doc);
    if vis.width <= 0.0 || vis.height <= 0.0 {
        return PrimitiveBounds::Empty;
    }
    let cx = b.x + 0.5 * b.width;
    let cy = b.y + 0.5 * b.height;
    let (sin_t, cos_t) = img.rotation_deg.to_radians().sin_cos();
    let mut min_x = f64::INFINITY;
    let mut min_y = f64::INFINITY;
    let mut max_x = f64::NEG_INFINITY;
    let mut max_y = f64::NEG_INFINITY;
    for vx in [vis.x, vis.right()] {
        for vy in [vis.y, vis.bottom()] {
            let dx = vx - cx;
            let dy = vy - cy;
            let wx = cx + dx * cos_t - dy * sin_t;
            let wy = cy + dx * sin_t + dy * cos_t;
            min_x = min_x.min(wx);
            max_x = max_x.max(wx);
            min_y = min_y.min(wy);
            max_y = max_y.max(wy);
        }
    }
    if !min_x.is_finite() || !min_y.is_finite() || !max_x.is_finite() || !max_y.is_finite() {
        return PrimitiveBounds::NonFinite;
    }
    PrimitiveBounds::Rect(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
}

fn clipped_bounds_overflow_edges(bounds: PrimitiveBounds, scene: &ChartScene, eff_clip: Option<RectPt>, edges: &mut Vec<&'static str>) -> bool {
    let mut local_edges = Vec::new();
    match bounds {
        PrimitiveBounds::Empty => return false,
        PrimitiveBounds::NonFinite => {
            push_unique_edge(&mut local_edges, "non-finite");
        }
        PrimitiveBounds::Rect(tb) => {
            let vis = if let Some(c) = eff_clip {
                if c.width <= 0.0 || c.height <= 0.0 || tb.right() < c.x || tb.x > c.right() || tb.bottom() < c.y || tb.y > c.bottom() {
                    return false;
                }
                intersect_clip_rect(tb, c)
            } else {
                tb
            };
            check_rect_against_bounds(vis, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut local_edges);
        }
    }
    for e in &local_edges {
        push_unique_edge(edges, e);
    }
    !local_edges.is_empty()
}

fn text_overflow_edges(t: &PositionedText, scene: &ChartScene, active_clip: Option<RectPt>, typography: &ExportTypography) -> Vec<&'static str> {
    let mut edges = Vec::new();
    if !t.anchor_pt.x.is_finite() || !t.anchor_pt.y.is_finite() {
        push_unique_edge(&mut edges, "non-finite");
        return edges;
    }
    let anchor_box = RectPt::new(t.anchor_pt.x, t.anchor_pt.y, 0.0, 0.0);
    check_rect_against_bounds(anchor_box, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut edges);
    if let Some(tb) = text_primitive_bounds_pt(t, typography) {
        check_rect_against_bounds(tb, -2.0, -2.0, scene.width_pt + 2.0, scene.height_pt + 2.0, &mut edges);
        if let Some(c) = active_clip {
            check_rect_against_bounds(tb, c.x - 1.5, c.y - 1.5, c.right() + 1.5, c.bottom() + 1.5, &mut edges);
        }
    }
    edges
}

fn format_clipped_label_sample(t: &PositionedText, edges: &[&'static str]) -> String {
    let raw = t.rich.plain_text();
    let compact = raw.split_whitespace().collect::<Vec<_>>().join(" ");
    let snippet = if compact.chars().count() > 36 {
        let prefix: String = compact.chars().take(35).collect();
        format!("{prefix}…")
    } else {
        compact
    };
    let edge_str = edges.join("/");
    let edge_noun = if edges.len() == 1 { "edge" } else { "edges" };
    format!("\"{snippet}\" ({edge_str} {edge_noun})")
}

/// Inspect a compiled [`ChartScene`] for typography or stroke violations using `typography`.
#[must_use]
pub fn preflight_check_scene_with_typography(scene: &ChartScene, typography: &ExportTypography) -> Vec<PreflightIssue> {
    preflight_check_scene_scaled(scene, typography, 1.0)
}

/// Inspect a compiled [`ChartScene`] at its resolved raster export print size (`F2.3`, `F2.4`, `FD12`).
///
/// For PNG, TIFF, and JPEG exports, the printed size is `width_px / dpi × height_px / dpi` inches
/// (`72 pt/in`), and the effective scale factor is `min(scale_x, scale_y)`. Every text size and
/// stroke width is multiplied by that scale before checking the `5.0 pt` text floor and `0.25 pt`
/// stroke floor.
#[must_use]
pub fn preflight_check_scene_for_raster(
    scene: &ChartScene,
    typography: &ExportTypography,
    width_px: u32,
    height_px: u32,
    dpi: u16,
) -> Vec<PreflightIssue> {
    let export_scale = if width_px > 0
        && height_px > 0
        && dpi > 0
        && scene.width_pt.is_finite()
        && scene.width_pt > 0.0
        && scene.height_pt.is_finite()
        && scene.height_pt > 0.0
    {
        let scale_x = (f64::from(width_px) / f64::from(dpi) * 72.0) / scene.width_pt;
        let scale_y = (f64::from(height_px) / f64::from(dpi) * 72.0) / scene.height_pt;
        let s = scale_x.min(scale_y);
        if s.is_finite() && s > 0.0 { s } else { 1.0 }
    } else {
        1.0
    };
    preflight_check_scene_scaled(scene, typography, export_scale)
}

fn preflight_check_scene_scaled(scene: &ChartScene, typography: &ExportTypography, export_scale: f64) -> Vec<PreflightIssue> {
    let mut issues = Vec::new();
    let mut min_font_found: Option<f64> = None;
    let mut min_stroke_found: Option<f64> = None;
    let mut clipped_text_count = 0_usize;
    let mut clipped_label_samples: Vec<String> = Vec::new();
    let mut clipped_path_count = 0_usize;
    let mut clipped_path_edges: Vec<&'static str> = Vec::new();
    let mut clipped_image_count = 0_usize;
    let mut clipped_image_edges: Vec<&'static str> = Vec::new();
    let mut clip_stack: Vec<RectPt> = Vec::new();

    for prim in &scene.primitives {
        match prim {
            ScenePrimitive::PushClip { rect } => {
                let norm = normalize_clip_rect(*rect);
                let effective = clip_stack.last().copied().map_or(norm, |prev| intersect_clip_rect(prev, norm));
                clip_stack.push(effective);
            }
            ScenePrimitive::PopClip => {
                clip_stack.pop();
            }
            ScenePrimitive::Text(t) if text_is_visible(t) => {
                if t.font_size_pt > 0.0 {
                    let eff_base = t.font_size_pt * export_scale;
                    if eff_base < 5.0 {
                        min_font_found = Some(min_font_found.map_or(eff_base, |m| m.min(eff_base)));
                    }
                    for span in &t.rich.spans {
                        if !span.text.trim().is_empty() && span.color.unwrap_or(t.color).a > 0 {
                            let eff_pt = eff_base * effective_span_scale(span);
                            if eff_pt > 0.0 && eff_pt < 5.0 {
                                min_font_found = Some(min_font_found.map_or(eff_pt, |m| m.min(eff_pt)));
                            }
                        }
                    }
                }
                let edges = text_overflow_edges(t, scene, clip_stack.last().copied(), typography);
                if !edges.is_empty() {
                    clipped_text_count += 1;
                    if clipped_label_samples.len() < 3 {
                        clipped_label_samples.push(format_clipped_label_sample(t, &edges));
                    }
                }
            }
            ScenePrimitive::Path { path, fill, stroke, clip } => {
                let has_fill = fill.is_some_and(|f| f.color.a > 0);
                let visible_stroke = stroke.filter(|s| s.color.a > 0 && s.width_pt.is_finite() && s.width_pt > 0.0);
                if !has_fill && visible_stroke.is_none() {
                    continue;
                }
                if let Some(s) = visible_stroke {
                    let eff_w = s.width_pt * export_scale;
                    if eff_w > 0.0 && eff_w < 0.25 {
                        min_stroke_found = Some(min_stroke_found.map_or(eff_w, |m| m.min(eff_w)));
                    }
                }
                let stroke_half_w = visible_stroke.map_or(0.0, |s| 0.5 * s.width_pt);
                let eff_clip = effective_primitive_clip(&clip_stack, *clip);
                if clipped_bounds_overflow_edges(path_bounds_pt(path, stroke_half_w), scene, eff_clip, &mut clipped_path_edges) {
                    clipped_path_count += 1;
                }
            }
            ScenePrimitive::RasterImage(img) => {
                let eff_clip = effective_primitive_clip(&clip_stack, img.clip);
                if clipped_bounds_overflow_edges(raster_image_bounds_pt(img), scene, eff_clip, &mut clipped_image_edges) {
                    clipped_image_count += 1;
                }
            }
            ScenePrimitive::Text(_) | ScenePrimitive::PushGroup { .. } | ScenePrimitive::PopGroup => {}
        }
    }

    if let Some(sz) = min_font_found {
        issues.push(PreflightIssue {
            code: String::from("min_font_size"),
            severity: String::from("warn"),
            message: format!("visible text size {sz:.2} pt is below recommended 5.0 pt journal print minimum"),
        });
    }
    if let Some(w) = min_stroke_found {
        issues.push(PreflightIssue {
            code: String::from("hairline_stroke"),
            severity: String::from("warn"),
            message: format!("stroke width {w:.3} pt is below recommended 0.25 pt hairline minimum"),
        });
    }
    if clipped_text_count > 0 {
        let sample_list = clipped_label_samples.join(", ");
        let more = clipped_text_count.saturating_sub(clipped_label_samples.len());
        let suffix = if more > 0 { format!(", and {more} more") } else { String::new() };
        let detail = if sample_list.is_empty() { String::new() } else { format!(": {sample_list}{suffix}") };
        let noun = if clipped_text_count == 1 { "label clips or extends" } else { "labels clip or extend" };
        issues.push(PreflightIssue {
            code: String::from("text_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_text_count} {noun} outside canvas/clip bounds ({:.1}x{:.1} pt){detail}", scene.width_pt, scene.height_pt),
        });
    }
    if clipped_path_count > 0 {
        let edge_str = clipped_path_edges.join("/");
        let noun = if clipped_path_count == 1 { "path extends" } else { "paths extend" };
        issues.push(PreflightIssue {
            code: String::from("path_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_path_count} {noun} outside canvas bounds ({:.1}x{:.1} pt) ({edge_str})", scene.width_pt, scene.height_pt),
        });
    }
    if clipped_image_count > 0 {
        let edge_str = clipped_image_edges.join("/");
        let noun = if clipped_image_count == 1 { "image extends" } else { "images extend" };
        issues.push(PreflightIssue {
            code: String::from("image_outside_canvas"),
            severity: String::from("warn"),
            message: format!("{clipped_image_count} {noun} outside canvas bounds ({:.1}x{:.1} pt) ({edge_str})", scene.width_pt, scene.height_pt),
        });
    }
    for w in &scene.warnings {
        if matches!(
            w.code.as_str(),
            "axis_break_gap_skipped"
                | "axis_segment_out_of_range"
                | "violin_tails_clamped"
                | "legend_text_shrunk"
                | "legend_overlaps_plot"
                | "legend_layout_overflow"
                | "layout_item_out_of_bounds"
        ) {
            issues.push(PreflightIssue { code: w.code.clone(), severity: String::from("warn"), message: w.message.clone() });
        }
    }
    if !scene.custom_bracket_labels.is_empty() {
        let quoted: Vec<String> = scene.custom_bracket_labels.iter().map(|s| format!("\"{s}\"")).collect();
        issues.push(PreflightIssue {
            code: String::from("custom_bracket_labels"),
            severity: String::from("info"),
            message: format!(
                "figure contains {} custom bracket label(s) (user-typed text, not live statistical result output): {}",
                scene.custom_bracket_labels.len(),
                quoted.join(", ")
            ),
        });
    }
    issues
}

/// FNV-1a 64-bit offset basis (`0xcbf2_9ce4_8422_2325`).
pub const FNV1A_64_OFFSET_BASIS: u64 = 0xcbf2_9ce4_8422_2325;

/// Update an FNV-1a 64-bit hash state with `bytes`.
#[must_use]
pub fn fnv1a_64_step(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash
}

/// Compute the deterministic FNV-1a 64-bit hash of `bytes`.
#[must_use]
pub fn fnv1a_64(bytes: &[u8]) -> u64 {
    fnv1a_64_step(FNV1A_64_OFFSET_BASIS, bytes)
}

#[cfg(test)]
#[path = "scene_tests.rs"]
mod tests;
