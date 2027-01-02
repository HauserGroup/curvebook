//! Series specifications, graphical data objects (GDOs), error bars, point overrides, and multivariate encodings.

use curvebook_palette::{ColorRamp, ColormapKind, FillPattern, LineDashStyle, MarkerFillMode, MarkerShape, MarkerStyle, PaletteId, Rgba8};

use super::spec::SurvivalDisplayMetric;
use crate::archetypes::{ColumnDesignHint, LevelOrderSpec, TableArchetype};
use crate::default_true;
use crate::ids::SheetId;

/// Connecting-line behavior for multi-replicate XY series.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ReplicateLineMode {
    /// Connect row summary centers (`Mean` or `Median`) with one polyline per series (default).
    #[default]
    #[serde(alias = "summary_center", alias = "summary")]
    SummaryCenter,
    /// Trace an independent longitudinal polyline for each replicate subcolumn across rows (spaghetti plot).
    #[serde(alias = "individual_replicate_trajectories", alias = "individual", alias = "spaghetti")]
    IndividualReplicateTrajectories,
}

/// Per-series coordinate nudge applied in data units and/or post-projection typographic points.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct SeriesOffsetSpec {
    /// Additive horizontal shift in *X* data-axis units before axis mapping (for example `+0.5`).
    #[serde(default)]
    pub x_data: f64,
    /// Additive horizontal shift in typographic points (`pt`) after axis mapping.
    #[serde(default)]
    pub x_pt: f64,
    /// Additive vertical shift in typographic points (`pt`, positive shifts upward) after axis mapping.
    #[serde(default)]
    pub y_pt: f64,
}

/// Central tendency statistic for bars and summary crossbars.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SummaryMeasure {
    /// Sample arithmetic mean.
    #[default]
    Mean,
    /// Sample 50th percentile (median).
    Median,
    /// Geometric mean `exp(mean(ln(x)))` over strictly positive observations (`x > 0`).
    GeometricMean,
}

/// Whisker extent convention for box-and-whisker plots (`docs/implementation/graphing-and-layouts.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum WhiskerMethod {
    /// Tukey (1977) fences extending to the most extreme observations within `[Q1 - 1.5 * IQR, Q3 + 1.5 * IQR]`.
    #[default]
    Tukey1_5Iqr,
    /// Full sample range `[min, max]`.
    MinToMax,
    /// Sample 10th to 90th percentiles.
    Percentile10To90,
    /// Sample 5th to 95th percentiles.
    Percentile5To95,
    /// Sample 2.5th to 97.5th percentiles.
    Percentile2_5To97_5,
    /// Sample 1st to 99th percentiles.
    Percentile1To99,
}

/// Deterministic replicate point overlay on bars, boxes, violins, and XY scatter replicates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ReplicateOverlayStyle {
    /// Symmetric collision-avoiding horizontal beeswarm spread (deterministic; zero random jitter).
    #[default]
    #[serde(alias = "deterministic_beeswarm", alias = "beeswarm")]
    DeterministicBeeswarm,
    /// Bounded deterministic quasi-random horizontal jitter (`F4.2` reproducible).
    #[serde(alias = "deterministic_jitter", alias = "jitter")]
    DeterministicJitter,
    /// Vertically aligned column centered on the category's horizontal anchor.
    #[serde(alias = "aligned_column", alias = "aligned")]
    AlignedColumn,
}

const fn default_xy_replicate_spread() -> ReplicateOverlayStyle {
    ReplicateOverlayStyle::AlignedColumn
}

const fn is_aligned_column(style: &ReplicateOverlayStyle) -> bool {
    matches!(style, ReplicateOverlayStyle::AlignedColumn)
}

/// Curve interpolation rule for XY connecting lines (`docs/implementation/graphing-and-layouts.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LineConnectionKind {
    /// Piecewise linear segments connecting consecutive points.
    #[default]
    #[serde(alias = "point_to_point", alias = "straight")]
    PointToPoint,
    /// Horizontal-then-vertical right-continuous step function.
    #[serde(alias = "staircase", alias = "step", alias = "stepped")]
    Staircase,
    /// Shape-preserving Fritsch–Carlson (1980) / Steffen (1990) monotonic piecewise cubic Hermite spline (prevents overshoot between monotone points).
    #[serde(alias = "spline", alias = "smooth", alias = "monotonic_cubic")]
    MonotonicCubicSpline,
    /// Akima (1970) local five-point cubic spline resistant to oscillations near outlier slopes.
    #[serde(alias = "akima")]
    AkimaSpline,
}

/// Visual stroke and interpolation style for series connecting lines.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ConnectingLineStyle {
    /// Polyline, step, or spline curve geometry.
    pub kind: LineConnectionKind,
    /// Solid, dashed, or dotted stroke pattern.
    pub dash_style: LineDashStyle,
    /// Line stroke width in typographic points (`>= 0.0`, finite).
    pub stroke_width_pt: f64,
    /// Line stroke sRGB color.
    pub color: Rgba8,
}

/// Shaded polygon fill between a plotted XY series and a horizontal baseline.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AreaFillSpec {
    /// Horizontal reference *Y* coordinate in data-space units anchoring the area polygon (commonly `0.0`).
    pub baseline_y: f64,
    /// Fill color (typically carrying translucent alpha).
    pub fill_color: Rgba8,
}

/// Visual geometry for [`GraphicalDataObject::PartsOfWhole`] figures.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum PartsOfWholeLayout {
    /// Circular pie chart with radial wedges proportional to slice fractions.
    Pie,
    /// Annular ring chart leaving a central cutout (with optional total readout).
    #[default]
    #[serde(alias = "Waffle10x10")]
    Donut,
    /// Single `100%` stacked rectangular bar partitioned into proportional segments.
    StackedFractionBar,
}

/// Composable Graphical Data Object (GDO) describing how a series renders (`docs/implementation/graphing-and-layouts.md` §2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum GraphicalDataObject {
    /// XY scatter symbols, optional connecting curve/spline, and optional shaded area-under-curve fill.
    ScatterAndLine {
        /// Optional point symbol style; `None` hides individual point markers (line-only).
        marker: Option<MarkerStyle>,
        /// Optional connecting line or spline style; `None` draws unconnected scatter points.
        line: Option<ConnectingLineStyle>,
        /// Optional polygon shading to a horizontal baseline; `None` disables area fill.
        area_fill: Option<AreaFillSpec>,
        /// Summary-center connecting polyline vs per-replicate longitudinal spaghetti trajectories.
        #[serde(default)]
        replicate_lines: ReplicateLineMode,
    },
    /// Summary column/grouped bar anchored at zero (or axis baseline) with optional overlaid individual replicate points.
    BarWithReplicates {
        /// Central tendency statistic (`Mean`, `Median`, or `GeometricMean`) setting the bar height.
        summary: SummaryMeasure,
        /// Interior bar fill color.
        fill_color: Rgba8,
        /// Bar outline stroke color.
        border_color: Rgba8,
        /// Bar outline stroke width in typographic points (`>= 0.0`, finite).
        border_width_pt: f64,
        /// Optional individual replicate point overlay (`DeterministicBeeswarm` or `AlignedColumn`); `None` draws summary bars only.
        replicate_overlay: Option<ReplicateOverlayStyle>,
    },
    /// Individual-value dot plot (beeswarm/column) with optional horizontal summary crossbar.
    AlignedDotPlot {
        /// Summary statistic used when `show_crossbar == true`.
        summary: SummaryMeasure,
        /// Marker symbol, size, and colors for individual observations.
        marker: MarkerStyle,
        /// When `true`, draws a horizontal summary crossbar across the category column.
        show_crossbar: bool,
    },
    /// Quartile box (`Q1` to `Q3` with median line) and configurable whiskers.
    BoxAndWhisker {
        /// Rule determining lower and upper whisker endpoints.
        whiskers: WhiskerMethod,
        /// Box interior fill color.
        fill_color: Rgba8,
        /// Box, median line, and whisker stroke color.
        stroke_color: Rgba8,
        /// When `true`, plots individual observations lying outside the whisker endpoints.
        show_outliers: bool,
        /// When `true`, overlays all replicate observations across the box.
        show_all_points: bool,
    },
    /// Kernel density violin plot with optional quartile lines and half-violin point split.
    Violin {
        /// Violin density interior fill color.
        fill_color: Rgba8,
        /// Violin contour stroke color.
        stroke_color: Rgba8,
        /// When `true`, truncates kernel density tails strictly at observed `[min, max]`.
        clip_to_observed_range: bool,
        /// When `true`, draws internal median and `Q1`/`Q3` quartile rules inside the violin.
        show_median_and_quartiles: bool,
        /// When `true`, renders a raincloud-style one-sided half-violin paired with individual points on the opposite half.
        half_violin_with_points: bool,
    },
    /// Raincloud plot composing a half-violin density cloud, compact quartile box/median, and
    /// deterministic non-overlapping raw replicate points (`F4.1`).
    Raincloud {
        /// Half-violin and compact box interior fill color.
        fill_color: Rgba8,
        /// Density contour, box, whisker, median, and point stroke color.
        stroke_color: Rgba8,
        /// Rule determining lower and upper whisker endpoints on the compact box.
        #[serde(default)]
        whiskers: WhiskerMethod,
        /// When `true` (default), truncates kernel density tails strictly at observed `[min, max]`.
        #[serde(default = "default_true")]
        clip_to_observed_range: bool,
        /// Raw replicate point placement rule (`DeterministicBeeswarm` or `AlignedColumn`).
        #[serde(default)]
        point_style: ReplicateOverlayStyle,
        /// Optional marker shape, fill mode, size, and colours for raw replicate points; `None`
        /// defaults to filled circles using the series `fill_color`.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        marker: Option<MarkerStyle>,
    },
    /// Min-to-max floating range bar spanning `[min(y), max(y)]` with optional summary line.
    FloatingBar {
        /// Optional central tendency line drawn inside the `[min, max]` bar; `None` omits the internal line.
        summary: Option<SummaryMeasure>,
        /// Bar interior fill color.
        fill_color: Rgba8,
        /// Bar border stroke color.
        border_color: Rgba8,
        /// Bar border width in typographic points (`>= 0.0`, finite).
        border_width_pt: f64,
    },
    /// Matched-subject trajectories connecting paired observations across adjacent columns at the same row index.
    BeforeAfterLines {
        /// Optional symbol drawn at each subject-column vertex; `None` draws connecting lines only.
        marker: Option<MarkerStyle>,
        /// Subject trajectory line color.
        line_color: Rgba8,
        /// Subject trajectory stroke width in typographic points (`>= 0.0`, finite).
        stroke_width_pt: f64,
    },
    /// Right-continuous Kaplan–Meier survival step function (`S(t)` in `[0, 1]` or `[0%, 100%]`).
    KaplanMeierStep {
        /// Step curve stroke color.
        line_color: Rgba8,
        /// Step curve stroke width in typographic points (`>= 0.0`, finite).
        stroke_width_pt: f64,
        /// When `true`, marks right-censored observations with vertical tick marks along the survival curve.
        show_censored_ticks: bool,
        /// When `true`, draws pointwise confidence bands (log-log complementary Greenwood transform) around `S(t)`.
        show_greenwood_ci: bool,
        /// When `true`, strokes confidence band bounds with dashed lines rather than solid lines.
        ci_dashed: bool,
        /// Survival vs cumulative failure event display orientation.
        #[serde(default)]
        display_metric: SurvivalDisplayMetric,
        /// When `true`, draws right-continuous staircase steps; when `false`, connects points directly.
        #[serde(default = "default_true")]
        staircase: bool,
        /// Optional Greenwood error display (`Sem` or `ConfidenceInterval95`).
        #[serde(default)]
        error_display: Option<ErrorBarMetric>,
    },
    /// Proportional categorical composition plot (`Pie`, `Donut`, or `StackedFractionBar`).
    PartsOfWhole {
        /// Geometric layout of the categorical fractions.
        layout: PartsOfWholeLayout,
        /// When `true` and `layout == PartsOfWholeLayout::Donut`, prints the series sum inside the central cutout.
        show_center_total: bool,
    },
}

/// Dispersion statistic encoded by error bars (`docs/implementation/graphing-and-layouts.md` §2.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ErrorBarMetric {
    /// Sample standard deviation (`±1 SD`, `n - 1` denominator).
    #[default]
    #[serde(alias = "sd")]
    Sd,
    /// Standard error of the mean (`±1 SEM = SD / sqrt(n)`).
    #[serde(alias = "sem")]
    Sem,
    /// Two-sided 95% Student-*t* confidence interval around the sample mean (`mean ± t_{0.025, n-1} * SEM`).
    #[serde(alias = "ci95", alias = "ci_95", alias = "95ci")]
    ConfidenceInterval95,
    /// Asymmetric interquartile span from `Q1` (25th percentile) to `Q3` (75th percentile).
    #[serde(alias = "iqr")]
    InterquartileRange,
    /// Full observed span from sample minimum to sample maximum.
    #[serde(alias = "range")]
    Range,
    /// Pre-summarized bounds read directly from [`crate::SubcolumnMode::explicit_bounds`].
    #[serde(alias = "explicit")]
    ExplicitSubcolumns,
}

/// Which side(s) of the summary anchor draw error whiskers.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ErrorBarDirection {
    /// Symmetric/two-sided upper and lower whiskers.
    #[default]
    #[serde(alias = "both")]
    Both,
    /// Positive/upper whisker only (common above upward bars).
    #[serde(alias = "above", alias = "upper", alias = "upper_only")]
    UpperOnly,
    /// Negative/lower whisker only.
    #[serde(alias = "below", alias = "lower", alias = "lower_only")]
    LowerOnly,
}

/// Largest group size at which an error bar the app chose by itself is left out (`F4.1`).
pub const SMALL_N_ERROR_BAR_LIMIT: usize = 3;

/// What a 95% CI error bar does in a group of [`SMALL_N_ERROR_BAR_LIMIT`] or fewer values (`F4.1`).
///
/// Records who chose the interval, so that asking for the default interval is not mistaken for
/// leaving it alone.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SmallNErrorBars {
    /// Specs that do not state a choice, which is every spec written before schema v16. An error bar
    /// with all-default settings is left out, and a bar that loses it is drawn as points and a mean
    /// line without its fill, as those versions drew it.
    #[default]
    BeforeSchema16,
    /// The app chose the interval: leave it out and keep everything else, a bar's fill included.
    Omit,
    /// The user chose the interval: always draw it.
    Show,
}

impl SmallNErrorBars {
    const fn is_before_schema_16(&self) -> bool {
        matches!(self, Self::BeforeSchema16)
    }
}

/// Vertical or horizontal error-bar styling (supporting solid, dashed, and dotted strokes).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ErrorBarSpec {
    /// Statistical dispersion or interval quantity represented by the whisker endpoints.
    pub metric: ErrorBarMetric,
    /// Upper, lower, or two-sided whisker visibility.
    pub direction: ErrorBarDirection,
    /// Optional whisker stem dash pattern override; `None` inherits the graph figure style role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dash_style: Option<LineDashStyle>,
    /// Optional whisker stem and cap stroke width override in typographic points (`>= 0.0`, finite);
    /// `None` inherits the graph figure style role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width_pt: Option<f64>,
    /// Optional end-cap crossbar length override in typographic points (`0.0` draws capless T-free whiskers);
    /// `None` inherits the graph figure style role.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cap_width_pt: Option<f64>,
    /// Explicit error-bar color override; `None` defaults to black.
    pub color: Option<Rgba8>,
    /// Whether a 95% CI is drawn in very small groups. Absent in files older than schema v16.
    #[serde(default, skip_serializing_if = "SmallNErrorBars::is_before_schema_16")]
    pub small_n: SmallNErrorBars,
}

impl ErrorBarSpec {
    /// Whether this error bar is left out of a group of `n` raw values (`F4.1`).
    #[must_use]
    pub fn is_omitted_at(&self, n: usize) -> bool {
        n <= SMALL_N_ERROR_BAR_LIMIT
            && match self.small_n {
                SmallNErrorBars::BeforeSchema16 => *self == Self { small_n: SmallNErrorBars::BeforeSchema16, ..Self::default() },
                SmallNErrorBars::Omit => self.metric == ErrorBarMetric::ConfidenceInterval95,
                SmallNErrorBars::Show => false,
            }
    }
}

impl Default for ErrorBarSpec {
    /// The error bar the app gives a new graph.
    fn default() -> Self {
        Self {
            metric: ErrorBarMetric::ConfidenceInterval95,
            direction: ErrorBarDirection::Both,
            dash_style: None,
            stroke_width_pt: None,
            cap_width_pt: None,
            color: None,
            small_n: SmallNErrorBars::Omit,
        }
    }
}

/// Overlaid smooth curve bound to an upstream nonlinear/linear regression `ResultSheet`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct RegressionOverlaySpec {
    /// Upstream regression [`crate::ResultSheet`] supplying [`crate::FittedCurveOverlay`] coordinates for `data_set_index`.
    pub result_sheet_id: SheetId,
    /// Adaptive polyline subdivision count in `[256, 1024]`.
    pub sample_segments: u16,
    /// When `true`, renders the curve's two-sided confidence band at the regression's configured [`ConfidenceLevel`](crate::ConfidenceLevel).
    pub show_confidence_band: bool,
    /// When `true`, renders the curve's two-sided single-observation prediction band at the regression's configured [`ConfidenceLevel`](crate::ConfidenceLevel).
    pub show_prediction_band: bool,
    /// When `true`, fills confidence/prediction bands as translucent ribbons; when `false`, draws dashed boundary curves.
    pub shaded_ribbon: bool,
}

/// Flags recording which series-level marker or connecting-line fields were explicitly overridden
/// by the user (distinguishing an explicit value equal to a built-in default from "inherit role").
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub struct SeriesStyleOverrideFlags {
    /// Marker shape was explicitly set and must not be replaced by a custom graph-level shape cycle.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub marker_shape: bool,
    /// Marker diameter (`size_pt`) was explicitly set and must beat graph-level `marker_role.diameter_pt`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub marker_size_pt: bool,
    /// Marker outline width (`stroke_width_pt`) was explicitly set and must beat graph-level `marker_role.outline_pt`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub marker_stroke_width_pt: bool,
    /// Connecting-line width (`stroke_width_pt`) was explicitly set and must beat graph-level `stroke_roles.data_line_pt`.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub line_stroke_width_pt: bool,
}

impl SeriesStyleOverrideFlags {
    /// Returns `true` when no explicit series-level style override flags are set.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        !self.marker_shape && !self.marker_size_pt && !self.marker_stroke_width_pt && !self.line_stroke_width_pt
    }
}

/// Single plotted data series inside a [`super::GraphSpec`].
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SeriesSpec {
    /// Upstream [`crate::DataSheet`] (or analyzable transform [`crate::ResultSheet`]) supplying observations for this series.
    pub source_sheet_id: SheetId,
    /// Zero-based data-set, cohort, or group column index on `source_sheet_id`.
    pub data_set_index: usize,
    /// Optional custom legend label; `None` inherits the upstream column title dynamically.
    pub legend_label: Option<String>,
    /// When `true`, maps *Y* values against [`super::GraphSpec::y2_axis`] instead of [`super::GraphSpec::y_axis`].
    pub bind_to_right_y2: bool,
    /// Visual mark/bar/box/violin/step geometry for this series.
    pub gdo: GraphicalDataObject,
    /// Optional vertical (*Y*) error bars; `None` omits *Y* error bars.
    pub y_error_bars: Option<ErrorBarSpec>,
    /// Optional horizontal (*X*) error bars (for [`crate::XColumnMode::Numbers`] with summary/replicate subcolumns); `None` omits *X* error bars.
    pub x_error_bars: Option<ErrorBarSpec>,
    /// Optional live fitted regression curve and band overlay; `None` renders no regression overlay.
    pub regression_overlay: Option<RegressionOverlaySpec>,
    /// Per-series horizontal/vertical coordinate nudge (`offset.x_data`, `offset.x_pt`, `offset.y_pt`).
    #[serde(default)]
    pub offset: SeriesOffsetSpec,
    /// Explicit bar width override in typographic points (`> 0.0`) for XY and category bars.
    #[serde(default)]
    pub bar_width_override_pt: Option<f64>,
    /// When `true`, renders raw data points/bars/lines/error bars; when `false`, renders only fitted regression overlays.
    #[serde(default = "default_true")]
    pub show_raw_data: bool,
    /// User-dragged `(dx_pt, dy_pt)` offset for a direct line-end series label relative to its automatic anchor (`F5.8`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub direct_label_offset_pt: Option<(f64, f64)>,
    /// Optional zero-based semantic palette slot binding this series's primary colour to
    /// `graph.palette.color_at(slot)` so manually matched series stay theme-relative (`F2.7`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub palette_slot: Option<usize>,
    /// Interior vector hatching pattern for bars, boxes, and slices supporting Monochrome Print / CVD
    /// distinguishability (`F4.7`).
    #[serde(default, skip_serializing_if = "crate::is_default")]
    pub fill_pattern: FillPattern,
    /// Explicit series-level override flags preventing graph-level figure-style roles from
    /// overwriting values that happen to equal built-in defaults.
    #[serde(default, skip_serializing_if = "SeriesStyleOverrideFlags::is_empty")]
    pub style_overrides: SeriesStyleOverrideFlags,
    /// When `true` on a full symmetric [`GraphicalDataObject::Violin`], superimposes all
    /// individual observations using deterministic beeswarm placement (`FIG-A2`).
    /// Omitted (`false`) on saved graphs so saved `UnifiedV1` scenes remain unchanged.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub violin_show_all_points: bool,
    /// Horizontal point-spread strategy for individual XY replicate markers sharing an X coordinate
    /// (`AlignedColumn` by default so continuous XY curves stay on exact X; opt-in `DeterministicBeeswarm`
    /// or `DeterministicJitter` spreads overlapping replicates horizontally).
    #[serde(default = "default_xy_replicate_spread", skip_serializing_if = "is_aligned_column")]
    pub replicate_spread: ReplicateOverlayStyle,
}

/// Horizontal cluster arrangement for `Grouped` and `Contingency` graphs (`docs/implementation/graphing-and-layouts.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum GroupedArrangement {
    /// Place data-set columns side-by-side within each row-factor cluster (`Row 1: [A, B, C]`, `Row 2: [A, B, C]`).
    #[default]
    Interleaved,
    /// Group all row-factor levels within separate blocks per data-set column (`A: [Row 1, Row 2]`, `B: [Row 1, Row 2]`).
    Separated,
    /// Stack data-set magnitudes cumulatively within each row-factor position.
    Stacked,
    /// Overlay all data sets directly at identical horizontal category anchors (common for interaction line plots).
    Superimposed,
}

/// Per-point visual style override (`graph.formatSelectedPoints`).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct PointStyleOverride {
    /// Zero-based index into [`super::GraphSpec::series`].
    pub series_index: usize,
    /// Zero-based row or observation index within the series.
    pub point_index: usize,
    /// Optional zero-based replicate subcolumn index; `None` applies the override to the summary point or all replicates at `(series_index, point_index)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Optional stroke/outline color override; `None` keeps the series stroke color.
    #[serde(default)]
    pub color: Option<Rgba8>,
    /// Optional marker glyph shape override; `None` keeps the series marker shape.
    #[serde(default)]
    pub symbol: Option<MarkerShape>,
    /// Optional marker diameter in typographic points (`> 0.0`, finite); `None` keeps the series marker size.
    #[serde(default)]
    pub size_pt: Option<f64>,
    /// Optional marker border stroke width in typographic points (`>= 0.0`, finite); `None` keeps the series border width.
    #[serde(default)]
    pub border_width_pt: Option<f64>,
    /// Optional marker interior fill color override; `None` keeps the series fill color.
    #[serde(default)]
    pub fill_color: Option<Rgba8>,
    /// Optional solid/open/semi-filled marker fill mode override; `None` keeps the series fill mode.
    #[serde(default)]
    pub fill_mode: Option<MarkerFillMode>,
    /// When `true`, suppresses rendering of the targeted point without excluding it from upstream analyses.
    #[serde(default)]
    pub hidden: bool,
}

/// Nonlinear data-to-ramp scaling applied to quantitative values before sampling a continuous
/// [`ColorRamp`], decoupled from the perceptual ramp (`F4.10`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum ColorScale {
    /// Linear mapping over `[lo, hi]` (default).
    #[default]
    #[serde(alias = "linear")]
    Linear,
    /// Common (base-10) logarithmic mapping `log10(v)` over strictly positive `v > 0`.
    #[serde(alias = "log10", alias = "log")]
    Log10,
    /// Smooth bi-symmetric base-10 logarithmic mapping `sgn(v) * log10(1 + |v| / linthresh)`
    /// (`linthresh > 0`, finite; Webber 2012), shared with [`crate::AxisScale::Symlog10`] so
    /// colour bars and axes with the same threshold place ticks at identical normalized positions.
    #[serde(alias = "symlog10", alias = "symlog")]
    Symlog10 {
        /// Positive finite linear-threshold half-width around zero.
        linthresh: f64,
    },
}

impl ColorScale {
    /// Guarded forward coordinate transform `g(v)` returning `None` when `v` is non-finite,
    /// `<= 0` on [`Self::Log10`], or when [`Self::Symlog10`] has an invalid (`<= 0` / non-finite)
    /// `linthresh`.
    #[must_use]
    pub fn transform(self, v: f64) -> Option<f64> {
        if !v.is_finite() {
            return None;
        }
        let out = match self {
            Self::Linear => v,
            Self::Log10 => {
                if v <= 0.0 {
                    return None;
                }
                v.log10()
            }
            Self::Symlog10 { linthresh } => return curvebook_math::symlog10_transform(v, linthresh),
        };
        out.is_finite().then_some(out)
    }

    /// Guarded inverse transform `g^{-1}(t)` mapping transformed coordinate `t` back to data space.
    #[must_use]
    pub fn inverse(self, t: f64) -> Option<f64> {
        if !t.is_finite() {
            return None;
        }
        let out = match self {
            Self::Linear => t,
            Self::Log10 => 10.0_f64.powf(t),
            Self::Symlog10 { linthresh } => return curvebook_math::symlog10_inverse(t, linthresh),
        };
        let in_domain = match self {
            Self::Linear | Self::Symlog10 { .. } => out.is_finite(),
            Self::Log10 => out.is_finite() && out > 0.0,
        };
        in_domain.then_some(out)
    }
}

const fn is_default_color_scale(scale: &ColorScale) -> bool {
    matches!(scale, ColorScale::Linear)
}

/// Fill-colour visual channel in a five-channel `MultipleVariables` plot (`docs/implementation/graphing-and-layouts.md` §2.5).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum ColorChannelMapping {
    /// Uniform fill color across all plotted observations.
    Constant(Rgba8),
    /// Discrete categorical color encoding mapped from a `MultipleVariables` column.
    Categorical {
        /// Zero-based variable column index supplying categorical group tokens.
        column: usize,
        /// Discrete colorblind-safe or publication palette cycled across levels.
        palette: PaletteId,
        /// Optional graph-local level order overriding the column's stored [`LevelOrderSpec`]; `None` uses the column's level order.
        level_order_override: Option<LevelOrderSpec>,
    },
    /// Continuous gradient color encoding mapped from a quantitative `MultipleVariables` column.
    Continuous {
        /// Zero-based variable column index supplying finite numeric values.
        column: usize,
        /// Perceptually uniform or diverging [`ColorRamp`] mapped across the value domain.
        ramp: ColorRamp,
        /// Optional explicit `(min, max)` clamping interval in data units; `None` auto-scales to observed `[min, max]`.
        domain_clamp: Option<(f64, f64)>,
        /// Nonlinear scaling function decoupled from the perceptual ramp (`Linear`, `Log10`, `Symlog10`).
        #[serde(default, skip_serializing_if = "is_default_color_scale")]
        scale: ColorScale,
        /// Optional discrete bin count (`N >= 2`) quantizing the perceptual ramp into `N` crisp bands.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        color_bins: Option<u8>,
        /// Optional colour for finite values strictly below the lower domain bound (`v < lo`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lowclip: Option<Rgba8>,
        /// Optional colour for finite values strictly above the upper domain bound (`v > hi`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        highclip: Option<Rgba8>,
        /// Optional colour for missing, `NaN`, or out-of-scale-domain (e.g. `<= 0` on `Log10`) values.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        nan_color: Option<Rgba8>,
        /// Optional reference value placed at the neutral midpoint (`0.5`) of diverging colour ramps
        /// (`F4.13`, `FD19`). Defaults to `Some(0.0)` for newly constructed diverging ramps; `None`
        /// preserves legacy `[min, max]` mapping (`F2.11`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        center: Option<f64>,
    },
}

impl ColorChannelMapping {
    /// Construct a default linear, unbinned continuous mapping with no clip or NaN colour overrides.
    ///
    /// Diverging named ramps default `center` to `Some(0.0)` per `F4.13`; sequential and custom
    /// ramps default `center` to `None`.
    #[must_use]
    pub const fn continuous(column: usize, ramp: ColorRamp, domain_clamp: Option<(f64, f64)>) -> Self {
        let center = match &ramp {
            ColorRamp::Named { id, .. } if matches!(id.kind(), ColormapKind::Diverging) => Some(0.0),
            _ => None,
        };
        Self::Continuous {
            column,
            ramp,
            domain_clamp,
            scale: ColorScale::Linear,
            color_bins: None,
            lowclip: None,
            highclip: None,
            nan_color: None,
            center,
        }
    }
}

/// Symbol-area / radius channel in a five-channel `MultipleVariables` bubble plot.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum SizeChannelMapping {
    /// Uniform symbol radius across all observations.
    Constant {
        /// Marker radius in typographic points (`> 0.0`, finite).
        radius_pt: f64,
    },
    /// Proportional bubble sizing mapped from a quantitative `MultipleVariables` column.
    Variable {
        /// Zero-based variable column index supplying numeric magnitudes.
        column: usize,
        /// Minimum marker radius in typographic points mapped to the smallest observed value.
        min_radius_pt: f64,
        /// Maximum marker radius in typographic points mapped to the largest observed value.
        max_radius_pt: f64,
    },
}

/// Rendering mode for a `MultipleVariables` graph (`docs/implementation/graphing-and-layouts.md` §2.5).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum MultivariatePlotMode {
    /// Five-channel continuous/categorical scatter and bubble plot.
    #[default]
    BubbleScatter,
    /// Categorical × continuous group summary plot (bar, box-and-whisker, violin, dot plot, floating bar).
    CategoricalSummary {
        /// Summary GDO rendered for each distinct level of `x_column`.
        gdo: GraphicalDataObject,
        /// Optional vertical error bars computed over each category's active `y_column` values; `None` omits error bars.
        y_error_bars: Option<ErrorBarSpec>,
    },
}

/// Declarative five-channel (`X`, `Y`, `Color`, `Size`, `Label`) or categorical × continuous
/// encoding for `MultipleVariables` plots.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct MultivariateGraphEncoding {
    /// Scatter/bubble vs categorical-summary rendering mode.
    pub plot_mode: MultivariatePlotMode,
    /// Zero-based variable column index mapped to the horizontal *X* axis.
    pub x_column: usize,
    /// Zero-based variable column index mapped to the vertical *Y* axis.
    pub y_column: usize,
    /// Point or category color channel mapping.
    pub color: ColorChannelMapping,
    /// Point radius channel mapping (used in [`MultivariatePlotMode::BubbleScatter`]).
    pub size: SizeChannelMapping,
    /// Optional zero-based variable column index supplying per-point text labels; `None` draws no point labels.
    pub label_column: Option<usize>,
    /// Optional graph-local ordering override when `x_column` is categorical; `None` uses the column's [`LevelOrderSpec`].
    pub x_level_order_override: Option<LevelOrderSpec>,
    /// When `true` and `color` is [`ColorChannelMapping::Categorical`], draws convex-hull polygons around each color group.
    pub show_convex_hulls: bool,
    /// When `true` and `color` is [`ColorChannelMapping::Categorical`], draws bivariate normal confidence ellipses around each color group.
    pub show_confidence_ellipses: bool,
}

/// Return the canonical default [`MarkerShape`] for zero-based series index `index` (`F2.5`).
#[must_use]
pub fn default_marker_shape(index: usize) -> MarkerShape {
    const SHAPES: [MarkerShape; 6] =
        [MarkerShape::Circle, MarkerShape::Square, MarkerShape::TriangleUp, MarkerShape::TriangleDown, MarkerShape::Diamond, MarkerShape::Hexagon];
    SHAPES.get(index % SHAPES.len()).copied().unwrap_or(MarkerShape::Circle)
}

pub(super) fn default_gdo_for_archetype(archetype: &TableArchetype, color: Rgba8, marker: MarkerStyle) -> GraphicalDataObject {
    match archetype {
        TableArchetype::Xy(_) | TableArchetype::MultipleVariables(_) => GraphicalDataObject::ScatterAndLine {
            marker: Some(marker),
            line: None,
            area_fill: None,
            replicate_lines: ReplicateLineMode::SummaryCenter,
        },
        TableArchetype::Column(col) if col.design_hint == ColumnDesignHint::PairedRepeatedMeasures => {
            GraphicalDataObject::BeforeAfterLines { marker: Some(marker), line_color: color, stroke_width_pt: 1.2 }
        }
        TableArchetype::Column(_) | TableArchetype::Grouped(_) | TableArchetype::Nested(_) => {
            GraphicalDataObject::AlignedDotPlot { summary: SummaryMeasure::Mean, marker, show_crossbar: true }
        }
        TableArchetype::Contingency(_) => GraphicalDataObject::BarWithReplicates {
            summary: SummaryMeasure::Mean,
            fill_color: color.with_alpha(210),
            border_color: Rgba8::BLACK,
            border_width_pt: 1.0,
            replicate_overlay: Some(ReplicateOverlayStyle::DeterministicBeeswarm),
        },
        TableArchetype::Survival(_) => GraphicalDataObject::KaplanMeierStep {
            line_color: color,
            stroke_width_pt: 1.5,
            show_censored_ticks: true,
            show_greenwood_ci: false,
            ci_dashed: true,
            display_metric: SurvivalDisplayMetric::PercentSurvival,
            staircase: true,
            error_display: None,
        },
        TableArchetype::PartsOfWhole(_) => GraphicalDataObject::PartsOfWhole { layout: PartsOfWholeLayout::Donut, show_center_total: true },
    }
}

pub(super) fn recolor_gdo(gdo: &mut GraphicalDataObject, swatch: Rgba8) {
    match gdo {
        GraphicalDataObject::ScatterAndLine { marker, line, area_fill, .. } => {
            if let Some(m) = marker {
                m.fill_color = swatch.with_alpha(m.fill_color.a);
                m.stroke_color = swatch.with_alpha(m.stroke_color.a);
            }
            if let Some(l) = line {
                l.color = swatch.with_alpha(l.color.a);
            }
            if let Some(af) = area_fill {
                af.fill_color = swatch.with_alpha(af.fill_color.a);
            }
        }
        GraphicalDataObject::BarWithReplicates { fill_color, .. } | GraphicalDataObject::FloatingBar { fill_color, .. } => {
            *fill_color = swatch.with_alpha(fill_color.a);
        }
        GraphicalDataObject::AlignedDotPlot { marker, .. } => {
            marker.fill_color = swatch.with_alpha(marker.fill_color.a);
            marker.stroke_color = swatch.with_alpha(marker.stroke_color.a);
        }
        GraphicalDataObject::BoxAndWhisker { fill_color, .. } | GraphicalDataObject::Violin { fill_color, .. } => {
            *fill_color = swatch.with_alpha(fill_color.a);
        }
        GraphicalDataObject::Raincloud { fill_color, marker, .. } => {
            *fill_color = swatch.with_alpha(fill_color.a);
            if let Some(m) = marker {
                m.fill_color = swatch.with_alpha(m.fill_color.a);
                m.stroke_color = swatch.with_alpha(m.stroke_color.a);
            }
        }
        GraphicalDataObject::BeforeAfterLines { marker, line_color, .. } => {
            *line_color = swatch.with_alpha(line_color.a);
            if let Some(m) = marker {
                m.fill_color = swatch.with_alpha(m.fill_color.a);
                m.stroke_color = swatch.with_alpha(m.stroke_color.a);
            }
        }
        GraphicalDataObject::KaplanMeierStep { line_color, .. } => {
            *line_color = swatch.with_alpha(line_color.a);
        }
        GraphicalDataObject::PartsOfWhole { .. } => {}
    }
}
