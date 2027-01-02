//! Device-independent vector scene intermediate representation (`ChartScene`) emitted by
//! `curvebook-chart` and consumed by SVG, PDF, CPU raster, and canvas backends.

use std::fmt;

use curvebook_palette::{LineDashStyle, Rgba8};
use curvebook_text::RichText;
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

    /// Exact tight axis-aligned bounding box of this path in PostScript points, using analytic
    /// Bézier curve extrema rather than control-point hulls.
    ///
    /// Returns `None` if the path is empty or contains any non-finite coordinates.
    #[must_use]
    pub fn tight_bounds_pt(&self) -> Option<RectPt> {
        crate::curve_geom::path_tight_bounds_pt(self)
    }

    /// Axis-aligned control-point bounding box of all finite vertices in this path.
    ///
    /// Returns `None` if the path contains no finite vertices.
    #[must_use]
    pub fn bbox_pt(&self) -> Option<RectPt> {
        let mut min_x = f64::INFINITY;
        let mut min_y = f64::INFINITY;
        let mut max_x = f64::NEG_INFINITY;
        let mut max_y = f64::NEG_INFINITY;
        let mut include = |p: PointPt| {
            if p.x.is_finite() && p.y.is_finite() {
                min_x = min_x.min(p.x);
                min_y = min_y.min(p.y);
                max_x = max_x.max(p.x);
                max_y = max_y.max(p.y);
            }
        };
        for cmd in &self.commands {
            match *cmd {
                PathCmd::MoveTo(p) | PathCmd::LineTo(p) => include(p),
                PathCmd::QuadTo { control, to } => {
                    include(control);
                    include(to);
                }
                PathCmd::CubicTo { c1, c2, to } => {
                    include(c1);
                    include(c2);
                    include(to);
                }
                PathCmd::Close => {}
            }
        }
        if min_x.is_finite() && min_y.is_finite() && max_x.is_finite() && max_y.is_finite() {
            Some(RectPt::new(min_x, min_y, (max_x - min_x).max(0.0), (max_y - min_y).max(0.0)))
        } else {
            None
        }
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

/// Lazy thread-safe FNV-1a content-hash cache for [`SceneRasterImage`], transparent to
/// equality and serialization (`CB-1289`).
#[derive(Debug, Default, Clone)]
pub struct RasterContentHash(std::sync::OnceLock<u64>);

impl RasterContentHash {
    /// Create an unpopulated lazy hash cache.
    #[must_use]
    pub const fn new() -> Self {
        Self(std::sync::OnceLock::new())
    }

    /// Create a pre-populated hash cache.
    #[must_use]
    pub fn with_value(hash: u64) -> Self {
        let lock = std::sync::OnceLock::new();
        let _ = lock.set(hash);
        Self(lock)
    }

    /// Return the cached hash if already computed.
    #[must_use]
    pub fn get(&self) -> Option<u64> {
        self.0.get().copied()
    }

    /// Populate or return the cached hash.
    pub fn get_or_init(&self, compute: impl FnOnce() -> u64) -> u64 {
        *self.0.get_or_init(compute)
    }
}

impl PartialEq for RasterContentHash {
    fn eq(&self, _other: &Self) -> bool {
        true
    }
}

/// Positioned straight-alpha RGBA8 raster image primitive emitted for embedded PNG/JPEG/TIFF images.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneRasterImage {
    pub asset_id: String,
    pub media_type: curvebook_doc::ImageMimeKind,
    pub pixel_size: (u32, u32),
    pub rgba: curvebook_doc::SharedVec<u8>,
    pub bounds_pt: RectPt,
    #[serde(default)]
    pub crop: curvebook_doc::CropInsetsPt,
    #[serde(default)]
    pub rotation_deg: f64,
    #[serde(default)]
    pub clip: Option<RectPt>,
    #[serde(skip)]
    pub content_hash: RasterContentHash,
}

impl SceneRasterImage {
    /// Return the cached deterministic 64-bit FNV-1a content hash over `pixel_size`, `asset_id`, and `rgba`.
    #[must_use]
    pub fn content_hash(&self) -> u64 {
        self.content_hash.get_or_init(|| {
            const FNV_OFFSET: u64 = 0xcbf2_9ce4_8422_2325;
            const FNV_PRIME: u64 = 0x0000_0100_0000_01b3;
            let mut hash = FNV_OFFSET;
            let mix = |h: &mut u64, word: u64| {
                *h ^= word;
                *h = h.wrapping_mul(FNV_PRIME);
            };
            mix(&mut hash, u64::from(self.pixel_size.0));
            mix(&mut hash, u64::from(self.pixel_size.1));
            mix(&mut hash, self.asset_id.len() as u64);
            for &byte in self.asset_id.as_bytes() {
                mix(&mut hash, u64::from(byte));
            }
            let (chunks, remainder) = self.rgba.as_chunks::<8>();
            for &chunk in chunks {
                mix(&mut hash, u64::from_le_bytes(chunk));
            }
            for &byte in remainder {
                mix(&mut hash, u64::from(byte));
            }
            hash
        })
    }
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
    /// States how a correct figure or table is to be read. Nothing was lost or degraded.
    Notice,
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

    /// Construct a [`ChartWarningSeverity::Notice`]: information about a correct result.
    #[must_use]
    pub fn notice(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self { code: code.into(), message: message.into(), severity: ChartWarningSeverity::Notice, suggestion: None }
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
pub struct AxisLabelSuppression {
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

#[doc(hidden)]
pub fn active_axis_label_suppression() -> AxisLabelSuppression {
    ACTIVE_AXIS_LABEL_SUPPRESSION.with(std::cell::Cell::get)
}

#[doc(hidden)]
pub fn with_axis_label_suppression<R>(suppression: AxisLabelSuppression, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_AXIS_LABEL_SUPPRESSION.with(|c| c.replace(suppression));
    let _guard = core::mem::DropGuard::new(prev, |prev| ACTIVE_AXIS_LABEL_SUPPRESSION.with(|c| c.set(prev)));
    f()
}

/// Internal compile-time overrides applied when compiling panels inside a layout sheet
/// (suppressing duplicate legends onto a page-level shared legend, shrinking suppressed axis
/// protrusions, and pinning solved core `plot_rect_pt` dimensions).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
#[doc(hidden)]
pub struct LayoutCompileOverrides {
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

#[doc(hidden)]
pub fn active_layout_overrides() -> LayoutCompileOverrides {
    ACTIVE_LAYOUT_OVERRIDES.with(std::cell::Cell::get)
}

#[doc(hidden)]
pub fn with_layout_overrides<R>(overrides: LayoutCompileOverrides, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_LAYOUT_OVERRIDES.with(|c| c.replace(overrides));
    let _guard = core::mem::DropGuard::new(prev, |prev| ACTIVE_LAYOUT_OVERRIDES.with(|c| c.set(prev)));
    f()
}

/// Controls how much per-point hover metadata is populated during graph compilation (`CB-1157`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
#[doc(hidden)]
pub enum HoverMetaMode {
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
#[doc(hidden)]
pub fn active_hover_meta_mode() -> HoverMetaMode {
    ACTIVE_HOVER_META_MODE.with(std::cell::Cell::get)
}

#[doc(hidden)]
pub fn with_hover_meta_mode<R>(mode: HoverMetaMode, f: impl FnOnce() -> R) -> R {
    let prev = ACTIVE_HOVER_META_MODE.with(|c| c.replace(mode));
    let _guard = core::mem::DropGuard::new(prev, |prev| ACTIVE_HOVER_META_MODE.with(|c| c.set(prev)));
    f()
}

/// Semantic category of an inlaid figure element tracked for overlap preflight checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SceneInlayKind {
    Legend,
    ModelEquation,
    EmbeddedResultTable,
    TextBox,
    FitSummary,
}

/// Rendered bounding box of a single figure inlay recorded during scene compilation.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneInlayBounds {
    pub kind: SceneInlayKind,
    pub label: String,
    pub bounds_pt: RectPt,
    /// Optional panel-local plot rectangle in scene coordinates (populated for multi-panel layouts
    /// so preflight data-overlap checks evaluate each panel inlay against its own plot area).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub plot_rect_pt: Option<RectPt>,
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
    /// Comparison-family disclosure for the brackets actually drawn, so captions repeat the badge
    /// instead of counting brackets again (in-memory only).
    #[serde(skip)]
    pub comparison_disclosure: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub direct_labels: Vec<DirectLabelMeta>,
    /// In-memory primitive ranges per rendered graph annotation (never serialized; primitives are
    /// append-only after annotation rendering, so ranges stay valid for the compiled scene).
    #[serde(skip)]
    pub annotation_spans: Vec<AnnotationPrimitiveSpan>,
    /// In-memory legend entries collected during graph compilation (for page-level shared/merged legends).
    #[serde(skip)]
    #[doc(hidden)]
    pub legend_entries: Vec<crate::scales::LegendEntry>,
    /// In-memory bounding boxes of rendered figure inlays (legend, equations, tables, text boxes,
    /// fit summaries) used by preflight overlap checks.
    #[serde(skip)]
    pub inlay_bounds: Vec<SceneInlayBounds>,
    /// In-memory primitive index ranges emitted by non-annotation inlays (legends, fit summaries)
    /// so `detect_inlay_overlaps` never harvests an inlay's own swatches/borders as data curves.
    #[serde(skip)]
    pub(crate) inlay_primitive_spans: Vec<std::ops::Range<usize>>,
    /// In-memory indices into [`ChartScene::plotted_points`] whose markers were already rendered
    /// with translucent fill (e.g. small-`n` replicate overlays) to mitigate overplotting.
    #[serde(skip)]
    pub overplotting_mitigated_points: std::collections::HashSet<usize>,
    /// Deduplicated per-`(series, layer)` structured display accounting emitted during compilation
    /// (in-memory only so serialized legacy/unified scene baselines remain unchanged).
    #[serde(skip)]
    pub display_accounting: Vec<SeriesDisplayAccounting>,
    /// Optional contiguous primitive ranges marked for selective rasterization in vector
    /// exports (`PDF`/`SVG`) while preserving vector axes, ticks, text, and fitted curves.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub raster_layers: Vec<crate::raster_layer::RasterLayer>,
    /// Lazy 2D uniform-grid spatial index over [`ChartScene::plotted_points`] for fast hover
    /// hit-testing (`R42.2`). Transparent to equality, serialization, and cloning.
    #[serde(skip)]
    point_hit_index: spatial::PointHitIndexCell,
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
            comparison_disclosure: None,
            direct_labels: Vec::new(),
            annotation_spans: Vec::new(),
            legend_entries: Vec::new(),
            inlay_bounds: Vec::new(),
            inlay_primitive_spans: Vec::new(),
            overplotting_mitigated_points: std::collections::HashSet::new(),
            display_accounting: Vec::new(),
            raster_layers: Vec::new(),
            point_hit_index: spatial::PointHitIndexCell::new(),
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

    /// Merge transformed inlay bounds and primitive spans from a compiled layout sub-panel into
    /// this layout scene so preflight overlap checks inspect layout figures (`CB-1539`).
    #[doc(hidden)]
    pub fn merge_panel_inlays(
        &mut self,
        panel_idx: usize,
        panel_plot_rect_pt: RectPt,
        sub: &Self,
        prim_base: Option<usize>,
        transform: (f64, f64, f64),
    ) {
        let (tx, ty, scale) = transform;
        let transform_rect = |r: RectPt| RectPt::new(tx + r.x * scale, ty + r.y * scale, r.width * scale, r.height * scale);
        for inlay in &sub.inlay_bounds {
            let bounds_pt = transform_rect(inlay.bounds_pt);
            if bounds_pt.width <= 0.0 || bounds_pt.height <= 0.0 {
                continue;
            }
            let plot_rect_pt = Some(inlay.plot_rect_pt.map_or(panel_plot_rect_pt, transform_rect));
            self.inlay_bounds.push(SceneInlayBounds {
                kind: inlay.kind,
                label: format!("panel {}: {}", panel_idx + 1, inlay.label),
                bounds_pt,
                plot_rect_pt,
            });
        }
        if let Some(base) = prim_base {
            for span in &sub.inlay_primitive_spans {
                self.inlay_primitive_spans.push(base.saturating_add(span.start)..base.saturating_add(span.end));
            }
            for ann in &sub.annotation_spans {
                self.inlay_primitive_spans.push(base.saturating_add(ann.primitives.start)..base.saturating_add(ann.primitives.end));
            }
        }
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
    #[doc(hidden)]
    pub fn push_plotted_point(&mut self, center_pt: PointPt, radius_pt: f64, build_full: impl FnOnce() -> (SourceCellId, String, String)) {
        match active_hover_meta_mode() {
            HoverMetaMode::Full => {
                let (source_cell, series_label, value_summary) = build_full();
                self.plotted_points.push(PlottedPointMeta { center_pt, radius_pt, source_cell, series_label, value_summary });
                self.point_hit_index.clear();
            }
            HoverMetaMode::GeometryOnly => {
                self.plotted_points.push(PlottedPointMeta {
                    center_pt,
                    radius_pt,
                    source_cell: SourceCellId { sheet_id: curvebook_doc::SheetId::new(String::new()), row: 0, col: 0, subcol: 0 },
                    series_label: String::new(),
                    value_summary: String::new(),
                });
                self.point_hit_index.clear();
            }
            HoverMetaMode::Disabled => {}
        }
    }

    /// Hit-test individual plotted points in scene coordinates (`pt` in PostScript points),
    /// returning both the index into [`ChartScene::plotted_points`] and its metadata (`QOL-5`, `R42.2`).
    #[must_use]
    pub fn hit_test_point_index(&self, pt: PointPt, tolerance_pt: f64) -> Option<(usize, &PlottedPointMeta)> {
        spatial::hit_test_point_indexed(&self.plotted_points, &self.point_hit_index, pt, tolerance_pt)
    }

    /// Hit-test individual plotted points in scene coordinates (`pt` in PostScript points) (`QOL-5`).
    #[must_use]
    pub fn hit_test_point(&self, pt: PointPt, tolerance_pt: f64) -> Option<&PlottedPointMeta> {
        self.hit_test_point_index(pt, tolerance_pt).map(|(_, m)| m)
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
    /// Insert or replace the structured display-accounting record for `(series_index, layer)`,
    /// ensuring repeated compile passes never double-count the same series and layer.
    pub fn record_display_accounting(&mut self, entry: SeriesDisplayAccounting) {
        if let Some(existing) = self.display_accounting.iter_mut().find(|e| e.series_index == entry.series_index && e.layer == entry.layer) {
            *existing = entry;
        } else {
            self.display_accounting.push(entry);
        }
    }

    #[must_use]
    pub fn hit_test_direct_label(&self, pt: PointPt, padding_pt: f64) -> Option<&DirectLabelMeta> {
        let pad = if padding_pt.is_finite() { padding_pt.max(0.0) } else { 0.0 };
        self.direct_labels.iter().rev().find(|dl| {
            pt.x >= dl.bounds_pt.x - pad && pt.x <= dl.bounds_pt.right() + pad && pt.y >= dl.bounds_pt.y - pad && pt.y <= dl.bounds_pt.bottom() + pad
        })
    }
}

#[path = "scene_accounting.rs"]
mod accounting;
#[path = "scene_preflight.rs"]
mod preflight;
#[path = "scene_spatial.rs"]
mod spatial;

pub use accounting::{DisplayLayerKind, DisplayOmissionReason, SeriesDisplayAccounting};
pub use preflight::{detect_inlay_overlaps, preflight_check_scene, preflight_check_scene_for_raster, preflight_check_scene_with_typography};
pub(crate) use preflight::{rendered_primitives_bounds_pt, text_primitive_bounds_pt};

/// Hard ceiling on total emitted scene primitives within a compiled multi-panel layout.
pub const MAX_LAYOUT_PRIMITIVES: usize = 500_000;

/// Enforce the cumulative [`MAX_LAYOUT_PRIMITIVES`] budget before emitting layout primitives.
#[doc(hidden)]
pub fn check_layout_primitive_budget(current: usize, added: usize, context: &str) -> Result<(), ChartError> {
    let next = current.saturating_add(added);
    if next > MAX_LAYOUT_PRIMITIVES {
        return Err(ChartError::ResourceLimit { message: format!("{context} primitive count {next} exceeds layout budget {MAX_LAYOUT_PRIMITIVES}") });
    }
    Ok(())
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
