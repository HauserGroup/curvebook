//! Schemas and typed parameter structs for graph commands.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use crate::cmd::analysis::de_present_opt;
use crate::cmd::export::{de_opt_u16, de_opt_usize};
use crate::cmd::image::{CropInsetsPatchParams, ImageBorderParams};
use crate::cmd::params::NonEmptyStrSchema;

fn nullable_enum_str_schema(variants: &[&str]) -> schemars::Schema {
    let vals: Vec<Value> = variants.iter().map(|v| Value::String((*v).to_owned())).collect();
    schemars::json_schema!({
        "anyOf": [
            { "type": "string", "enum": vals },
            { "type": "null" }
        ]
    })
}

fn graph_orientation_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    nullable_enum_str_schema(&["vertical", "horizontal"])
}

fn series_update_mode_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    nullable_enum_str_schema(&["patch", "replace"])
}

fn annotation_eq_mode_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    nullable_enum_str_schema(&["substituted", "symbolic"])
}

fn point_override_mode_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    nullable_enum_str_schema(&["merge", "replace", "clear"])
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphCreateParams {
    /// Source data sheet ID to plot.
    #[schemars(length(min = 1))]
    pub data_sheet_id: String,
    /// Optional explicit graph sheet ID (prefix when creating multiple graphs).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional graph title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional initial graph kind string or GraphKind object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Value>,
    /// Optional graph preset catalog identifier (e.g. `xy.scatter`, `col.violin`, `grouped.stacked`, `hist.cumulative`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    /// Whether the graph starts marked as initialized.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initialized: Option<bool>,
    /// When true, create one single-series graph sheet per data set in one undo step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub one_per_data_set: Option<bool>,
    /// Optional initial Y-axis title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_axis_title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphInitializeParams {
    /// Graph sheet ID to initialize.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional graph kind string or GraphKind object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<Value>,
    /// Optional graph preset catalog identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    /// Optional graph title override.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSetKindParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Replacement graph kind string or typed GraphKind object.
    pub kind: Value,
    /// Reinitialize series GDOs and error bars to preset defaults (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_series_style: Option<bool>,
    /// Optional graph preset catalog identifier (e.g. `xy.scatter`, `grouped.stacked`, `hist.cumulative`, `diag.forest`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub option_id: Option<String>,
    /// Optional grouped/contingency arrangement (`Interleaved`, `Separated`, `Stacked`, `Superimposed`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grouped_arrangement: Option<Value>,
    /// Optional histogram bin display style (`Bars`, `XyCurve`, `StepOutline`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub histogram_display_style: Option<Value>,
    /// Optional cumulative distribution curve flag for histogram graphs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub histogram_cumulative: Option<bool>,
    /// Optional summary center measure (`Mean`, `Median`, `GeometricMean`) for bar/dot presets.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub summary_measure: Option<Value>,
    /// Optional Y error bar metric (`Sd`, `Sem`, `ConfidenceInterval95`, `InterquartileRange`, `Range`, `ExplicitSubcolumns`, or `none`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error_bar_metric: Option<Value>,
    /// Optional Kaplan-Meier Y display metric (`PercentSurvival`, `PercentCumulativeEvent`, `FractionSurvival`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_metric: Option<Value>,
    /// Optional Kaplan-Meier staircase step rendering flag (true = staircase, false = point-to-point).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_staircase: Option<bool>,
    /// Optional Kaplan-Meier Greenwood error display (`Sem`, `ConfidenceInterval95`, or `none`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_error_display: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GraphSetSpecParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Partial or complete GraphSpec JSON patch.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<Value>,
    /// Optional updated graph title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    /// Optional initialized state.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub initialized: Option<bool>,
    /// Show number-at-risk table under survival plots.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub survival_number_at_risk: Option<bool>,
    /// 5-channel multivariate encoding specification.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multivariate: Option<Value>,
    #[serde(flatten)]
    pub patch_fields: Map<String, Value>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct GraphSetSpecSchema {
    #[serde(flatten)]
    base: GraphSetSpecParams,
    /// Outer canvas paper background color or null for transparent.
    paper_fill: Option<Value>,
    /// Cartesian plot orientation.
    #[serde(default)]
    #[schemars(schema_with = "graph_orientation_schema")]
    orientation: Option<String>,
    /// Show pooled summary diamond row on diagnostic forest plots.
    forest_show_pooled_diamond: Option<bool>,
    /// Filter displayed contrast-family forest plot rows to significant comparisons without altering the adjustment set (`R38.38`).
    forest_significant_only: Option<bool>,
    /// Connect matched subject pairs with slope lines on Gardner-Altman estimation plots.
    estimation_paired_lines: Option<bool>,
    /// Estimation plot effect size, comparison mode, bootstrap density curve, paired lines, and BCa resampling settings.
    #[schemars(with = "Option<Map<String, Value>>")]
    estimation: Option<Value>,
    /// Volcano plot natural cutoffs, non-overlapping hit labels, Up/Down/NS colors, hit counts, and NS rendering mode.
    #[schemars(with = "Option<Map<String, Value>>")]
    volcano: Option<Value>,
    /// Heatmap row/column label mode and rotation spec.
    #[schemars(with = "Option<Map<String, Value>>")]
    heatmap_labels: Option<Value>,
    /// Histogram display style, bin alignment, cumulative curve, Gaussian overlay, and binning options.
    #[schemars(with = "Option<Map<String, Value>>")]
    histogram: Option<Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GraphSetAxesParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Axis frame preset (`open_l`, `offset`, `plain_boxed`, `dual_y`, `origin_crossing`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frame_preset: Option<Value>,
    /// Axis specification fields (title, segments, scale, min, max, zero_dose_anchor, tick_format, additional_ticks, etc.).
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x_axis: Option<Value>,
    /// Axis specification fields (title, segments, scale, min, max, zero_dose_anchor, tick_format, additional_ticks, etc.).
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y_axis: Option<Value>,
    /// Axis specification fields (title, segments, scale, min, max, zero_dose_anchor, tick_format, additional_ticks, etc.).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Map<String, Value>>")]
    pub y2_axis: Option<Option<Value>>,
    /// Single axis shorthand target (`x`, `y`, or `y2`) when specifying axis properties at top level.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// When `true`, propagate scale transform or axis-break changes to all members of any active
    /// `AxisLinkGroup` on the edited axis (`F5.3`). When `false`/omitted, changing transform or
    /// breaks on a linked axis fails with a typed error until unlinked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub propagate_to_link_group: Option<bool>,
    #[serde(flatten)]
    pub axis_fields: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphLinkAxesParams {
    /// Continuous axis slot to link (`x` or `y`). Required when creating a new group; validated when joining `group_id`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// Graph sheet IDs to include in the axis link group.
    #[schemars(length(min = 1))]
    pub sheet_ids: Vec<String>,
    /// Optional explicit link group identifier (joins an existing group if already present, or creates a new one).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
    /// Optional human-readable name for a newly created (or renamed) axis link group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// Optional explicit `[min, max]` manual limits applied to the group and all members.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manual_limits: Option<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphUnlinkAxesParams {
    /// Graph sheet ID to remove from its axis link group(s). If omitted, dissolves `group_id`.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional axis slot (`x` or `y`) when unlinking a graph; omits to unlink both slots.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub axis: Option<String>,
    /// Optional specific axis link group ID to leave or dissolve.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AdditionalTickParam {
    /// Finite numeric coordinate on the axis.
    pub value: f64,
    /// Optional override tick label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label: Option<String>,
    /// Whether to draw a gridline at this tick.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub draw_gridline: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSetAdditionalTicksParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Target axis (`x`, `y`, or `y2`).
    #[schemars(length(min = 1))]
    pub axis: String,
    /// Ordered custom ticks along the target axis.
    pub ticks: Vec<AdditionalTickParam>,
}

/// Series patch object; optionally includes `series_index` (or `data_set_index` when targeting a bound series) plus styling fields.
#[allow(dead_code)]
#[derive(JsonSchema)]
struct GraphSeriesPatchItemSchema {
    /// Optional zero-based target series slot index within `spec.series`.
    series_index: Option<usize>,
    /// Data set column index to bind or match against an existing series.
    data_set_index: Option<usize>,
    #[serde(flatten)]
    extra: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GraphSetSeriesParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based series slot index.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub series_index: Option<usize>,
    /// Data set column index to match against bound series.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub data_set_index: Option<usize>,
    /// Batch series patch array (patches existing `spec.series` slots in place by default; pass `mode: "replace"` to replace the full list).
    #[schemars(with = "Option<Vec<GraphSeriesPatchItemSchema>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series: Option<Vec<Value>>,
    /// Array update mode when `series` is provided: `patch` (default; patches matching series slots in place and preserves trailing series) or `replace` (replaces the full series list).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "series_update_mode_schema")]
    pub mode: Option<String>,
    /// When true, apply the single-series patch fields to every series on the graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_series: Option<bool>,
    /// Multivariate 5-channel bubble/scatter encoding.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multivariate: Option<Value>,
    #[serde(flatten)]
    pub patch_fields: Map<String, Value>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSetRegressionOverlayParams {
    /// Graph sheet ID to update.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Clear existing regression overlay instead of attaching one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
    /// Result sheet ID supplying fitted curves and bands.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_sheet_id: Option<String>,
    /// Target series index.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub series_index: Option<usize>,
    /// Target bound dataset index.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub data_set_index: Option<usize>,
    /// Apply overlay to all series on the graph.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_series: Option<bool>,
    /// Curve subdivision density (clamped to 256..=1024).
    #[serde(default, deserialize_with = "de_opt_u16", skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 1, max = 65535))]
    pub sample_segments: Option<u16>,
    /// Render 95% confidence band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_confidence_band: Option<bool>,
    /// Render 95% prediction band.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub show_prediction_band: Option<bool>,
    /// Fill confidence/prediction bands as translucent ribbons.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shaded_ribbon: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphAddComparisonBracketsParams {
    /// Graph sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Result sheet ID with pairwise comparison records.
    #[schemars(length(min = 1))]
    pub result_sheet_id: String,
    /// Optional first group index or label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_a: Option<Value>,
    /// Optional second group index or label.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub group_b: Option<Value>,
    /// Skip non-significant comparisons when adding all pairs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub significant_only: Option<bool>,
    /// Remove existing brackets before appending new ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear_existing: Option<bool>,
    /// Bracket shape (`square`, `half_tick`, `flat_line`, `curly`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub style: Option<String>,
    /// Label format (`numeric` default, `stars`, or custom string).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub label_mode: Option<Value>,
    /// Hide bracket automatically if P exceeds alpha.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hide_if_non_significant: Option<bool>,
    /// Stroke width in points.
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stroke_width_pt: Option<f64>,
    /// Label font size in points.
    #[schemars(range(min = 1.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<f64>,
    /// Vertical step spacing between stacked brackets in points.
    #[schemars(range(min = 1.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bracket_step_pt: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct GraphAddAnnotationParams {
    /// Graph sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Full serialized GraphAnnotation object.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub annotation: Option<Value>,
    #[serde(flatten)]
    pub fields: Map<String, Value>,
}

#[allow(dead_code)]
#[derive(JsonSchema)]
pub(crate) struct GraphAddAnnotationSchema {
    #[serde(flatten)]
    base: GraphAddAnnotationParams,
    /// Annotation shorthand kind (`text`, `line`, `arrow`, `shape`, `table`, `equation` / `model_equation`).
    #[schemars(length(min = 1))]
    kind: Option<String>,
    /// Text or markdown body for text annotations.
    text: Option<String>,
    /// Bounding rectangle [x, y, w, h] or RectPt object.
    bounds_pt: Option<Value>,
    /// Result sheet ID for embedded table or model equation annotations.
    #[schemars(length(min = 1))]
    result_sheet_id: Option<String>,
    /// Zero-based fitted dataset curve index for model equation annotations (default 0).
    data_set_index: Option<usize>,
    /// Equation rendering mode for model equation annotations (`substituted` or `symbolic`, default `substituted`).
    #[serde(default)]
    #[schemars(schema_with = "annotation_eq_mode_schema")]
    mode: Option<String>,
    /// Font size in points for model equation annotations (default 10.0).
    #[schemars(range(min = 1.0, max = 144.0))]
    font_size_pt: Option<f64>,
    /// Whether to draw a border around text box or model equation annotations.
    bordered: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphApplyStyleFromParams {
    /// Target graph sheet ID.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// Optional batch list of target graph sheet IDs (any entry matching `donor_sheet_id` is skipped cleanly).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<NonEmptyStrSchema>>")]
    pub target_sheet_ids: Option<Vec<String>>,
    /// Donor graph sheet ID to copy styling from.
    #[schemars(length(min = 1))]
    pub donor_sheet_id: String,
    /// Optional external `.curvebook`, `.cbtemplate`, or `.curvebook.d/` donor file path (read-only).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub donor_path: Option<String>,
    /// Copy color palette and series colors.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_palette: Option<bool>,
    /// Copy frame and axis styling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_frame_and_axes: Option<bool>,
    /// Copy error bar and legend settings.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_error_bars_and_legend: Option<bool>,
    /// Copy marker geometry, data/fit/reference/arrow/leader strokes, annotation/dense type roles, and spacing scale.
    ///
    /// When omitted (`None`): defaults to `false` if any of the three legacy flags was explicitly set
    /// (preserving older selective calls and journal replays), or `true` when all four flags are omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clone_marks_and_annotations: Option<bool>,
    /// When `true`, clears target series- and element-level visual overrides before applying copied
    /// graph-level style roles (`F6.1`). Defaults to `false` (preserve target overrides).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reset_target_overrides: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphApplyStyleParams {
    /// Target graph sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Serialized `GraphStyleSnapshot` capturing visual formatting only (palette, background, frame/axes, typography, legend, default line/marker sizing).
    #[schemars(with = "Map<String, Value>")]
    pub style: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphUpdateFigureStyleParams {
    /// Target graph or layout sheet ID (required unless `all_graphs` is `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub sheet_id: Option<String>,
    /// When `true`, upgrades every `LegacyV1` graph sheet and layout sheet in the project to `UnifiedV1` in one undoable step.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub all_graphs: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct ApplyCanvasPresetParams {
    /// Target graph or layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Canvas preset (`SingleColumn88mm`, `ColumnAndHalf130mm`, `DoubleColumn180mm`, `FullPagePortrait`, `Slide16x9`, `PosterPanel`).
    #[schemars(length(min = 1))]
    pub preset: String,
    /// Resize mode (`KeepTypographyPt` or `ProportionalScale`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resize_mode: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PreflightCheckParams {
    /// Graph or layout sheet ID to audit.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointCoordParam {
    /// Zero-based series index.
    pub series_index: usize,
    /// Zero-based data point index within the series.
    pub point_index: usize,
    /// Optional zero-based replicate subcolumn index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct PointStyleOverrideParam {
    /// Zero-based series index.
    pub series_index: usize,
    /// Zero-based data point index within the series.
    pub point_index: usize,
    /// Optional zero-based replicate subcolumn index.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subcol: Option<usize>,
    /// Override accent/stroke color (hex, color name, `[r,g,b]`, `[r,g,b,a]`, or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub color: Option<Option<Value>>,
    /// Override marker shape (circle, square, triangle_up, triangle_down, diamond, cross, plus, star, hexagon, or null).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Option<String>>,
    /// Override positive marker size in points (> 0, or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub size_pt: Option<Option<f64>>,
    /// Override marker border width in points (>= 0, or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub border_width_pt: Option<Option<f64>>,
    /// Override marker fill color (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<Option<Value>>,
    /// Override marker fill mode (filled, open, semi_top, semi_bottom, semi_left, semi_right, or null).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub fill_mode: Option<Option<String>>,
    /// True hides this point marker while leaving data intact.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphFormatSelectedPointsParams {
    /// Target graph sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Override update mode: merge (default, updates provided fields), replace (replaces full override table), or clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "point_override_mode_schema")]
    pub mode: Option<String>,
    /// Convenience flag: true selects clear mode when `mode` is omitted.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub clear: Option<bool>,
    /// Explicit per-point override records.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub overrides: Option<Vec<PointStyleOverrideParam>>,
    /// Target (series_index, point_index) points to format uniformly or clear.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<PointCoordParam>>,
    /// Shared stroke/accent color for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub color: Option<Option<Value>>,
    /// Shared marker shape for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub symbol: Option<Option<String>>,
    /// Shared positive marker size in points for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub size_pt: Option<Option<f64>>,
    /// Shared marker border width in points for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub border_width_pt: Option<Option<f64>>,
    /// Shared marker fill color for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub fill_color: Option<Option<Value>>,
    /// Shared marker fill mode for batch `points` (or null to clear).
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub fill_mode: Option<Option<String>>,
    /// Shared hidden flag applied across batch `points`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hidden: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSetCompactLetterDisplayParams {
    /// Graph sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Enable (true) or clear (false) compact letter display annotation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enabled: Option<bool>,
    /// Result sheet ID supplying all-pairwise adjusted p/q comparisons.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result_sheet_id: Option<String>,
    /// Pairwise display mode (`brackets_only`, `compact_letter_display_only` / `cld_only`, or `brackets_and_compact_letter_display` / `both`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pairwise_display_mode: Option<String>,
    /// Monotonic letter assignment direction (`descending_mean` or `ascending_mean`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ordering: Option<String>,
    /// Use uppercase letters (A, B, AB) instead of lowercase (a, b, ab).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uppercase: Option<bool>,
    /// Optional explicit significance alpha in (0, 1) overriding result decisions.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub alpha_override: Option<Option<f64>>,
    /// Letter font size in points in (0, 144].
    #[schemars(range(min = 1.0, max = 144.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<f64>,
    /// Vertical clearance above plotted elements in points in [0, 200].
    #[schemars(range(min = 0.0, max = 200.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub offset_pt: Option<f64>,
    /// Text color (`#RRGGBB`, `#RRGGBBAA`, color name, or `[r, g, b]` / `[r, g, b, a]`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub color: Option<Value>,
}

// ---------------------------------------------------------------------------
// Command Runners
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Default, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphInsertImageParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Regular local file path to a PNG, JPEG, or TIFF image (URLs rejected).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub path: Option<String>,
    /// Base64-encoded PNG, JPEG, or TIFF image payload.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub bytes_base64: Option<String>,
    /// Existing content-addressed image `asset_id` already stored in the project.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub asset_id: Option<String>,
    /// Optional placement `[x, y, width, height]` or `RectPt` in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<Value>,
    /// Clockwise rotation in degrees around the center of `bounds_pt`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -3600.0, max = 3600.0))]
    pub rotation_deg: Option<f64>,
    /// Preserve intrinsic image aspect ratio when resizing one dimension (default `true`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_aspect_ratio: Option<bool>,
    /// Optional crop insets object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<CropInsetsPatchParams>")]
    pub crop: Option<Value>,
    /// Optional image border specification.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ImageBorderParams>")]
    pub border: Option<Option<Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphUpdateImageParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based index of the EmbeddedImage annotation.
    pub annotation_index: usize,
    /// Updated placement `[x, y, width, height]` or `RectPt` in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<Value>,
    /// Updated width in points (> 0); adjusts `height_pt` when aspect ratio is locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.001))]
    pub width_pt: Option<f64>,
    /// Updated height in points (> 0); adjusts `width_pt` when aspect ratio is locked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.001))]
    pub height_pt: Option<f64>,
    /// Updated clockwise rotation in degrees.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = -3600.0, max = 3600.0))]
    pub rotation_deg: Option<f64>,
    /// Lock or unlock intrinsic aspect ratio during single-axis resize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lock_aspect_ratio: Option<bool>,
    /// Optional crop insets object.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<CropInsetsPatchParams>")]
    pub crop: Option<Value>,
    /// Optional image border specification.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<ImageBorderParams>")]
    pub border: Option<Option<Value>>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphDismissAdvisoryParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Advisory warning code to dismiss for this graph (for example `"advisory_angle_encoding"`).
    #[schemars(length(min = 1, max = 128))]
    pub code: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphRestoreAdvisoriesParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Optional specific advisory code to restore; omit or pass `null` to restore all dismissed advisories.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1, max = 128))]
    pub code: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphSetDirectLabelOffsetParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based index into `GraphSpec::series`.
    pub series_index: usize,
    /// User-dragged `[dx_pt, dy_pt]` offset in points relative to the automatic anchor, or `null` to reset to automatic placement.
    #[serde(default)]
    pub offset_pt: Option<[f64; 2]>,
}

/// Parameters for `graph.editCaption` (`R38.9`).
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct GraphEditCaptionParams {
    /// Target GraphSheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Action: `init_auto`, `sync`, `reset`, `set_prose`, `insert_prose`, `override_fact`, `remove_placeholder`, `restore_placeholder`, `mark_reviewed`, or `dismiss_review`.
    #[schemars(length(min = 1, max = 64))]
    pub action: String,
    /// Target caption span ID (optional for `set_prose`/`insert_prose`, ignored for `init_auto`/`sync`/`reset`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub span_id: Option<String>,
    /// Author prose or literal override wording.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub text: Option<String>,
    /// Optional explicit insertion index for `insert_prose`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub insert_index: Option<usize>,
    /// Optional explicit last-reviewed typed value for `override_fact`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reviewed_value: Option<String>,
    /// Optional unit/noun associated with `reviewed_value` for `override_fact`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<String>,
    /// Optional dismissal note for `dismiss_review`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reason: Option<String>,
}
