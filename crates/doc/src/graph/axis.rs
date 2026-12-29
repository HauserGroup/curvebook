//! Axis specifications, discontinuous segment geometry, tick formatting, and frame presets.

pub use curvebook_math::{AxisScale, LogitDomain};
use curvebook_palette::{LineDashStyle, Rgba8};

use crate::default_true;
use crate::error::{DocError, validate_title};

/// Axis frame geometry preset (`docs/implementation/graphing-and-layouts.md` §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum FramePreset {
    /// Classic open L-shaped left *Y* and bottom *X* axes meeting at the bottom-left corner.
    #[default]
    #[serde(alias = "open_l", alias = "bottom_left", alias = "classic", alias = "plain")]
    OpenL,
    /// Tufte range-frame style offsetting left *Y* and bottom *X* spines slightly away from the corner and trimming to data range.
    #[serde(alias = "offset", alias = "offset_range", alias = "tufte")]
    OffsetRangeTufte,
    /// Four-sided enclosed rectangular frame (left, bottom, top, and right spines).
    #[serde(alias = "plain_boxed", alias = "box", alias = "plain_box")]
    PlainBoxed,
    /// Left primary *Y* axis paired with an independent right secondary `y2_axis` spine.
    #[serde(alias = "dual_y", alias = "dual_y_secondary_right")]
    DualYSecondaryRight,
    /// Axes intersecting directly at data coordinate `(0, 0)`.
    #[serde(alias = "origin_crossing", alias = "origin_cross", alias = "cross")]
    OriginCrossing,
}

/// Guarded axis scale bijection (`docs/implementation/graphing-and-layouts.md` §3.1), unified with [`curvebook_math::AxisScale`].
pub type GraphAxisScale = AxisScale;

/// Break-mark ornament between discontinuous axis segments (`docs/implementation/graphing-and-layouts.md` §3.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum BreakOrnament {
    /// Parallel slanted slash ticks (`//`) straddling the segment gap.
    #[default]
    #[serde(alias = "double_slash", alias = "double")]
    DoubleSlash,
    /// Sawtooth zigzag wave bridging the segment gap.
    #[serde(alias = "zigzag")]
    Zigzag,
    /// Clean whitespace gap with no drawn ornament.
    #[serde(alias = "blank", alias = "blank_gap", alias = "none")]
    BlankGap,
}

/// Source for categorical tick labels on `Column` and `Grouped` X axes (`docs/implementation/graphing-and-layouts.md` §2.2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CategoricalTickSource {
    /// Read category tick labels from the source table's `row_titles`.
    #[default]
    #[serde(alias = "categorical", alias = "row_titles")]
    RowTitles,
    /// Read category tick labels from the source table's data-set / group `column` titles.
    #[serde(alias = "column_titles")]
    ColumnTitles,
    /// Display 1-based row numbers (`"1"`, `"2"`, `"3"`, ...).
    #[serde(alias = "row_numbers")]
    RowNumbers,
}

/// Numeric or categorical tick formatting mode (`docs/implementation/graphing-and-layouts.md` §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum TickLabelFormat {
    /// Standard fixed/trimmed decimal numerals (`0.1`, `1`, `10`, `100`).
    #[default]
    #[serde(alias = "decimal")]
    Decimal,
    /// Base-10 superscript powers (`10⁻⁶`, `10⁻³`, `10⁰`, `10³`).
    #[serde(alias = "power_of_ten", alias = "power_of_10", alias = "powers_of_10", alias = "superscript")]
    PowerOfTenSuperscript,
    /// Exponential scientific notation (`1e-6`, `1e-3`, `1e3`).
    #[serde(alias = "scientific", alias = "scientific_e")]
    ScientificE,
    /// Antilogarithm `10^x` display for pre-logged *X* concentrations (for example `-6` labeled as `1e-6` or `0.000001`).
    #[serde(alias = "antilog")]
    Antilog,
    /// SI metric prefix scaling (`p`, `n`, `µ`, `m`, `k`, `M`, `G`).
    #[serde(alias = "engineering", alias = "si", alias = "engineering_si")]
    EngineeringSi,
    /// Unsigned decimal magnitude (`|x|`) for symmetric diverging axes such as population pyramids.
    #[serde(alias = "absolute_decimal", alias = "absolute", alias = "abs_decimal")]
    AbsoluteDecimal,
    /// Discrete text category labels sourced via [`CategoricalTickSource`].
    Categorical(CategoricalTickSource),
}

/// Direction in which major and minor axis tick marks protrude from the axis spine.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum TickDirection {
    /// Ticks protrude outward from the plot frame (default).
    #[default]
    #[serde(alias = "outside")]
    Outside,
    /// Ticks protrude inward into the plot frame.
    #[serde(alias = "inside")]
    Inside,
    /// Ticks straddle the axis spine on both inside and outside edges.
    #[serde(alias = "both")]
    Both,
    /// Suppress major and minor tick marks completely.
    #[serde(alias = "none")]
    None,
}

/// Orientation of a cartesian column or grouped graph.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum CartesianOrientation {
    /// Vertical bars/plots: categories along horizontal *X* and values along vertical *Y* (default).
    #[default]
    #[serde(alias = "vertical")]
    Vertical,
    /// Horizontal bars/plots: categories along vertical *Y* and values along horizontal *X* (for example population pyramids).
    #[serde(alias = "horizontal")]
    Horizontal,
}

/// Plot-box aspect ratio constraint (`Auto`, 1:1 `DataAspect`, or `Fixed(width_pt / height_pt)`).
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum AspectMode {
    /// Fill the margin-bounded plot area freely (default).
    #[default]
    #[serde(alias = "auto")]
    Auto,
    /// Lock 1:1 data-unit scaling (`plot_width_pt / x_span == plot_height_pt / y_span`) by shrinking
    /// the plot box cleanly inside the margin-bounded rect.
    #[serde(alias = "data_aspect", alias = "equal", alias = "1:1")]
    DataAspect,
    /// Lock a specific plot-box aspect ratio (`plot_width_pt / plot_height_pt == ratio`) by
    /// shrinking the plot box cleanly inside the margin-bounded rect.
    #[serde(alias = "fixed")]
    Fixed(f64),
}

/// Reference threshold rule or shaded band drawn across a plot area (e.g. Volcano alpha/fold-change cutoffs).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisThreshold {
    /// Primary threshold coordinate in data-space units on the owning axis (finite).
    pub value: f64,
    /// Optional second coordinate in data-space units filling a translucent band between `value` and `shade_to`; `None` draws a single line only.
    pub shade_to: Option<f64>,
    /// Stroke color (and base tint for shaded bands).
    pub color: Rgba8,
    /// Solid, dashed, or dotted line pattern for the threshold rule.
    pub dash_style: LineDashStyle,
    /// Rule stroke width in typographic points (`>= 0.0`, finite).
    pub stroke_width_pt: f64,
    /// Optional text callout rendered adjacent to the threshold line; `None` omits text.
    pub label: Option<String>,
}

/// Custom extra tick mark (with optional label override and gridline) placed on an axis.
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct AdditionalTick {
    /// Coordinate in data-space units where the custom tick is placed (finite).
    pub value: f64,
    /// Custom tick text overriding the axis's [`TickLabelFormat`]; `None` formats `value` automatically.
    #[serde(default)]
    pub label: Option<String>,
    /// When `true`, extends a reference gridline perpendicular to the axis across the plot area.
    #[serde(default)]
    pub draw_gridline: bool,
}

/// One continuous segment (`1..=3` per axis) of a standard or discontinuous axis (`docs/implementation/graphing-and-layouts.md` §3.2).
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisSegment {
    /// Explicit lower bound in data-space units; `None` selects an automatic data-driven lower bound.
    pub min: Option<f64>,
    /// Explicit upper bound in data-space units; `None` selects an automatic data-driven upper bound.
    pub max: Option<f64>,
    /// Coordinate scale bijection applied across this segment (`Linear`, `Log10`, `Log2`, `Ln`, `Logit`, `Probit`, or `Reciprocal`).
    pub scale: GraphAxisScale,
    /// Relative physical length weight on the rendered axis (`> 0.0`).
    pub length_share: f64,
    /// Explicit major tick spacing (in data units for `Linear`, or log-decade step where applicable); `None` chooses nice ticks automatically.
    pub major_tick_interval: Option<f64>,
    /// Number of minor tick subdivisions drawn between consecutive major ticks (`0` disables minor ticks
    /// unless [`Self::auto_log_minor_ticks`] is `true` on a `Log10` segment).
    pub minor_ticks_per_interval: u8,
    /// When `true` (default) and `minor_ticks_per_interval == 0`, a `Log10` segment draws the
    /// conventional `2..=9 × 10^k` decade minor ticks; set to `false` to explicitly disable `Log10`
    /// minor ticks (`R0.36`).
    #[serde(default = "default_true")]
    pub auto_log_minor_ticks: bool,
    /// When `true` on `segments[0]` of a broken axis whose `segments[1]` is log-like, reserves
    /// this segment as a dynamic zero-dose anchor (`[-h, +h]` centered at `0`, single `"0"` tick)
    /// so exact `X = 0` vehicle/control values can be displayed beside a logarithmic axis (`R33.21`).
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub zero_dose_anchor: bool,
}

impl Default for AxisSegment {
    fn default() -> Self {
        Self {
            min: None,
            max: None,
            scale: GraphAxisScale::Linear,
            length_share: 1.0,
            major_tick_interval: None,
            minor_ticks_per_interval: 0,
            auto_log_minor_ticks: true,
            zero_dose_anchor: false,
        }
    }
}

/// Complete X, Y, or secondary Y2 axis model.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct AxisSpec {
    /// Axis title rendered alongside the spine (supports inline `{{info:...}}` and `{{result:...}}` hooks).
    pub title: String,
    /// Ordered `1..=3` continuous segments composing a standard (`len == 1`) or broken (`len in 2..=3`) axis.
    pub segments: Vec<AxisSegment>,
    /// Physical gap width in typographic points inserted between adjacent discontinuous segments.
    pub gap_width_pt: f64,
    /// Visual break-mark symbol drawn at segment boundaries when `segments.len() >= 2`.
    pub break_ornament: BreakOrnament,
    /// Numeric or categorical formatting applied to major tick labels.
    pub tick_format: TickLabelFormat,
    /// Rotation angle of tick labels in degrees (`0.0` = horizontal, `-45.0` / `45.0` = angled, `90.0` = vertical).
    pub tick_angle_deg: f64,
    /// Spine and tick-mark stroke width in typographic points (`>= 0.0`, finite).
    pub stroke_width_pt: f64,
    /// Reference threshold lines and shaded target zones anchored to this axis.
    pub thresholds: Vec<AxisThreshold>,
    /// Extra user-pinned tick marks and optional gridlines.
    #[serde(default)]
    pub additional_ticks: Vec<AdditionalTick>,
    /// Direction in which major and minor tick marks protrude from the axis spine.
    #[serde(default)]
    pub tick_direction: TickDirection,
    /// When `true`, renders numeric or categorical tick labels alongside tick marks (default `true`).
    #[serde(default = "default_true")]
    pub show_tick_labels: bool,
    /// Optional asymmetric autorange margin `(lower_frac, upper_frac)` added as fractions of the
    /// data span when segment bounds are automatic (`None` uses the graph family's default policy).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub autolimit_margin: Option<(f64, f64)>,
}

impl AxisSpec {
    /// Construct a single-segment linear `AxisSpec` with default decimal ticks and `1.0 pt` stroke width.
    #[must_use]
    pub fn linear(title: impl Into<String>) -> Self {
        Self {
            title: title.into(),
            segments: vec![AxisSegment::default()],
            gap_width_pt: 8.0,
            break_ornament: BreakOrnament::DoubleSlash,
            tick_format: TickLabelFormat::Decimal,
            tick_angle_deg: 0.0,
            stroke_width_pt: 1.0,
            thresholds: Vec::new(),
            additional_ticks: Vec::new(),
            tick_direction: TickDirection::Outside,
            show_tick_labels: true,
            autolimit_margin: None,
        }
    }

    /// Construct a two-segment broken `Log10` axis with an explicit `X = 0` anchor segment (`R33.21`).
    ///
    /// Segment 0 is a `Linear` zero-dose anchor (`length_share: 0.12`, automatic bounds) separated
    /// by a [`BreakOrnament::DoubleSlash`] gap from Segment 1 (`Log10`, `length_share: 0.88`,
    /// automatic bounds).
    #[must_use]
    pub fn broken_log10_with_zero(title: impl Into<String>) -> Self {
        Self {
            segments: vec![
                AxisSegment { scale: GraphAxisScale::Linear, length_share: 0.12, zero_dose_anchor: true, ..AxisSegment::default() },
                AxisSegment { scale: GraphAxisScale::Log10, length_share: 0.88, ..AxisSegment::default() },
            ],
            break_ornament: BreakOrnament::DoubleSlash,
            ..Self::linear(title)
        }
    }

    /// Return `true` when `self` and `other` share the exact same scale transform and segment/break
    /// structure required to belong to the same [`crate::AxisLinkGroup`] (`F5.3`).
    #[must_use]
    pub fn has_compatible_link_structure(&self, other: &Self) -> bool {
        if self.segments.len() != other.segments.len() || self.segments.is_empty() {
            return false;
        }
        for (a, b) in self.segments.iter().zip(&other.segments) {
            if a.scale != b.scale || a.zero_dose_anchor != b.zero_dose_anchor {
                return false;
            }
        }
        if self.segments.len() >= 2 {
            for idx in 0..self.segments.len() {
                let (Some(a), Some(b)) = (self.segments.get(idx), other.segments.get(idx)) else {
                    return false;
                };
                if (a.length_share - b.length_share).abs() > 1e-9 {
                    return false;
                }
                if idx + 1 < self.segments.len() && a.max != b.max {
                    return false;
                }
                if idx > 0 && a.min != b.min {
                    return false;
                }
            }
        }
        true
    }

    /// Return the first non-finite float field name on this axis specification, if any.
    #[must_use]
    pub fn first_non_finite_float(&self) -> Option<&'static str> {
        if !self.gap_width_pt.is_finite() {
            return Some("axis.gap_width_pt");
        }
        if !self.tick_angle_deg.is_finite() {
            return Some("axis.tick_angle_deg");
        }
        if !self.stroke_width_pt.is_finite() {
            return Some("axis.stroke_width_pt");
        }
        if self.autolimit_margin.is_some_and(|(lo, hi)| !lo.is_finite() || !hi.is_finite()) {
            return Some("axis.autolimit_margin");
        }
        for seg in &self.segments {
            if let AxisScale::Symlog10 { linthresh } = seg.scale
                && !linthresh.is_finite()
            {
                return Some("axis.segments.scale.linthresh");
            }
            if let AxisScale::Asinh { scale } = seg.scale
                && !scale.is_finite()
            {
                return Some("axis.segments.scale.scale");
            }
            if seg.min.is_some_and(|v| !v.is_finite()) {
                return Some("axis.segments.min");
            }
            if seg.max.is_some_and(|v| !v.is_finite()) {
                return Some("axis.segments.max");
            }
            if !seg.length_share.is_finite() {
                return Some("axis.segments.length_share");
            }
            if seg.major_tick_interval.is_some_and(|v| !v.is_finite()) {
                return Some("axis.segments.major_tick_interval");
            }
        }
        for threshold in &self.thresholds {
            if !threshold.value.is_finite() {
                return Some("axis.thresholds.value");
            }
            if threshold.shade_to.is_some_and(|v| !v.is_finite()) {
                return Some("axis.thresholds.shade_to");
            }
            if !threshold.stroke_width_pt.is_finite() {
                return Some("axis.thresholds.stroke_width_pt");
            }
        }
        for tick in &self.additional_ticks {
            if !tick.value.is_finite() {
                return Some("axis.additional_ticks.value");
            }
        }
        None
    }

    /// Enforce axis segment counts (`1..=3`), stroke widths, segment shares/ranges, and float finiteness
    /// without inspecting string title lengths.
    pub fn validate_geometry_and_bounds(&self) -> Result<(), DocError> {
        if !(1..=3).contains(&self.segments.len()) {
            return Err(DocError::InvalidAxisSegments { count: self.segments.len() });
        }
        if let Some(field) = self.first_non_finite_float() {
            return Err(DocError::InvalidGraphSpec { field, reason: "axis specification float must be finite" });
        }
        if self.stroke_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec { field: "axis.stroke_width_pt", reason: "axis.stroke_width_pt must be >= 0" });
        }
        if self.gap_width_pt < 0.0 {
            return Err(DocError::InvalidGraphSpec { field: "axis.gap_width_pt", reason: "axis.gap_width_pt must be >= 0" });
        }
        if let Some((lo_m, hi_m)) = self.autolimit_margin
            && (lo_m < 0.0 || hi_m < 0.0)
        {
            return Err(DocError::InvalidGraphSpec { field: "axis.autolimit_margin", reason: "axis.autolimit_margin fractions must be >= 0" });
        }
        for (seg_idx, seg) in self.segments.iter().enumerate() {
            if seg.zero_dose_anchor {
                if seg_idx != 0 {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis.segments.zero_dose_anchor",
                        reason: "axis.segments.zero_dose_anchor is permitted only on segment 0",
                    });
                }
                let Some(next_seg) = self.segments.get(1) else {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis.segments.zero_dose_anchor",
                        reason: "axis.segments.zero_dose_anchor requires at least 2 axis segments",
                    });
                };
                if seg.scale != GraphAxisScale::Linear {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis.segments.zero_dose_anchor",
                        reason: "axis.segments.zero_dose_anchor segment must use Linear scale",
                    });
                }
                if seg.min.is_some() || seg.max.is_some() {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis.segments.zero_dose_anchor",
                        reason: "axis.segments.zero_dose_anchor segment must use automatic min and max bounds",
                    });
                }
                if !matches!(next_seg.scale, GraphAxisScale::Log10 | GraphAxisScale::Log2 | GraphAxisScale::Ln) {
                    return Err(DocError::InvalidGraphSpec {
                        field: "axis.segments.zero_dose_anchor",
                        reason: "axis.segments.zero_dose_anchor requires segment 1 to use a logarithmic scale (Log10, Log2, or Ln)",
                    });
                }
            }
            if let AxisScale::Symlog10 { linthresh } = seg.scale
                && linthresh <= 0.0
            {
                return Err(DocError::InvalidGraphSpec {
                    field: "axis.segments.scale.linthresh",
                    reason: "axis.segments.scale.linthresh must be finite and > 0",
                });
            }
            if let AxisScale::Asinh { scale } = seg.scale
                && scale <= 0.0
            {
                return Err(DocError::InvalidGraphSpec {
                    field: "axis.segments.scale.scale",
                    reason: "axis.segments.scale.scale must be finite and > 0",
                });
            }
            if seg.length_share <= 0.0 {
                return Err(DocError::InvalidGraphSpec { field: "axis.segments.length_share", reason: "axis.segments.length_share must be > 0" });
            }
            if seg.major_tick_interval.is_some_and(|v| v <= 0.0) {
                return Err(DocError::InvalidGraphSpec {
                    field: "axis.segments.major_tick_interval",
                    reason: "axis.segments.major_tick_interval must be > 0",
                });
            }
            if let (Some(lo), Some(hi)) = (seg.min, seg.max)
                && lo >= hi
            {
                return Err(DocError::InvalidGraphSpec { field: "axis.segments", reason: "axis.segments.min must be < max" });
            }
        }
        for (idx, pair) in self.segments.windows(2).enumerate() {
            let [prev, next] = pair else { continue };
            if let (Some(p_max), Some(n_min)) = (prev.max, next.min)
                && p_max >= n_min
            {
                return Err(DocError::InvalidAxisSegmentOrder { first_index: idx, second_index: idx + 1 });
            }
            if let (Some(p_min), Some(n_max)) = (prev.min, next.max)
                && p_min >= n_max
            {
                return Err(DocError::InvalidAxisSegmentOrder { first_index: idx, second_index: idx + 1 });
            }
        }
        for thr in &self.thresholds {
            if thr.stroke_width_pt < 0.0 {
                return Err(DocError::InvalidGraphSpec {
                    field: "axis.thresholds.stroke_width_pt",
                    reason: "axis.thresholds.stroke_width_pt must be >= 0",
                });
            }
        }
        Ok(())
    }

    /// Validate axis title, custom tick label, and threshold label byte ceilings.
    pub(super) fn validate_titles(&self) -> Result<(), DocError> {
        validate_title(&self.title)?;
        for tick in &self.additional_ticks {
            if let Some(label) = &tick.label {
                validate_title(label)?;
            }
        }
        for threshold in &self.thresholds {
            if let Some(label) = &threshold.label {
                validate_title(label)?;
            }
        }
        Ok(())
    }

    /// Normalize legacy 0.2.0-compatible axis settings (negative `gap_width_pt` and non-positive
    /// `major_tick_interval`) into valid geometry with human-readable load warnings (`CB-1553`).
    pub(crate) fn normalize_legacy_geometry(&mut self, axis_label: &str, warnings: &mut Vec<String>) {
        if self.gap_width_pt.is_finite() && self.gap_width_pt < 0.0 {
            let old = self.gap_width_pt;
            self.gap_width_pt = 8.0;
            warnings.push(format!("reset negative {axis_label} axis gap_width_pt ({old}) to default 8.0 pt"));
        }
        for (idx, seg) in self.segments.iter_mut().enumerate() {
            if let Some(iv) = seg.major_tick_interval
                && iv.is_finite()
                && iv <= 0.0
            {
                seg.major_tick_interval = None;
                warnings.push(format!("cleared non-positive {axis_label} axis segment {idx} major_tick_interval ({iv})"));
            }
        }
    }

    /// Enforce that discontinuous axes carry `1`, `2`, or `3` segments (`docs/implementation/graphing-and-layouts.md` §3.2)
    /// and validate axis labels, custom tick labels, stroke widths, segment shares/ranges, and float finiteness.
    pub fn validate(&self) -> Result<(), DocError> {
        self.validate_titles()?;
        self.validate_geometry_and_bounds()
    }
}

pub(crate) fn axis_segment_schema() -> crate::schema::SchemaNode {
    use crate::schema::{bool_schema, integer_schema, nullable_schema, number_schema, object_schema};
    object_schema(
        vec![
            ("min", nullable_schema(number_schema())),
            ("max", nullable_schema(number_schema())),
            ("length_share", number_schema()),
            ("major_tick_interval", nullable_schema(number_schema())),
            ("minor_ticks_per_interval", integer_schema().with_minimum_i64(0).with_maximum_i64(255)),
            ("auto_log_minor_ticks", bool_schema()),
            (
                "zero_dose_anchor",
                bool_schema().with_description(
                    "Reserves segment 0 as a dynamic linear zero-dose anchor beside a logarithmic segment 1 so exact X = 0 values can be plotted.",
                ),
            ),
        ],
        &[],
        true,
    )
    .with_title("AxisSegment")
}
