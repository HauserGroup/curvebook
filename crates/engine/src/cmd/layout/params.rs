//! Parameter structs and JSON schema helpers for layout commands.

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};

use super::super::analysis::de_present_opt;
use super::super::export::de_opt_usize;
use super::super::params::NonEmptyStrSchema;

/// Return all registered publication layout command specifications.
fn grid_template_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": ["array", "null"],
        "items": { "type": "integer", "minimum": 0, "maximum": 255 },
        "minItems": 2,
        "maxItems": 2
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LayoutSpecFieldsParams {
    /// Journal width preset (e.g., `single_column`, `double_column`, `a4_portrait`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Value>,
    /// Page width in the configured physical unit.
    #[schemars(range(min = 0.01))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<f64>,
    /// Page height in the configured physical unit.
    #[schemars(range(min = 0.01))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<f64>,
    /// Physical unit (`mm`, `cm`, `in`, `pt`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub unit: Option<Value>,
    /// Page orientation (`portrait` or `landscape`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub orientation: Option<Value>,
    /// Optional `[rows, cols]` panel grid template; pass null to clear.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "grid_template_schema")]
    pub grid_template: Option<Option<Value>>,
    /// Vertical gutter between adjacent grid rows in typographic points (`>= 0.0`, default `12.0`).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_gutter_pt: Option<f64>,
    /// Horizontal gutter between adjacent grid columns in typographic points (`>= 0.0`, default `12.0`).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_gutter_pt: Option<f64>,
    /// Align adjacent live graph plot-area origins.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align_plot_origins: Option<bool>,
    /// Automatic panel badge style (`none`, `uppercase`, `lowercase`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_badges: Option<Value>,
    /// Optional page background RGBA fill or `#RRGGBB` hex; null for transparent.
    #[serde(default, deserialize_with = "de_present_opt", skip_serializing_if = "Option::is_none")]
    pub background_fill: Option<Option<Value>>,
    /// Drop repeated inner axis titles and tick labels on linked grid axes (`F6.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub share_linked_grid_labels: Option<bool>,
    /// Optional user-set row labels placed once along the grid's row edge (`F6.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_labels: Option<Vec<String>>,
    /// Optional user-set column labels placed once along the grid's column edge (`F6.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_labels: Option<Vec<String>>,
    /// Panel item IDs that opt out of shared linked-grid axis label suppression (`F6.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_own_axis_label_panel_ids: Option<Vec<String>>,
}

impl LayoutSpecFieldsParams {
    pub(super) fn has_any(&self) -> bool {
        self.preset.is_some()
            || self.width.is_some()
            || self.height.is_some()
            || self.unit.is_some()
            || self.orientation.is_some()
            || self.grid_template.is_some()
            || self.row_gutter_pt.is_some()
            || self.col_gutter_pt.is_some()
            || self.align_plot_origins.is_some()
            || self.panel_badges.is_some()
            || self.background_fill.is_some()
            || self.share_linked_grid_labels.is_some()
            || self.row_labels.is_some()
            || self.col_labels.is_some()
            || self.keep_own_axis_label_panel_ids.is_some()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LayoutCreateParams {
    /// Optional explicit layout sheet ID.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sheet_id: Option<String>,
    /// Optional layout sheet title (defaults to `Layout 1`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(flatten)]
    pub fields: LayoutSpecFieldsParams,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
pub struct LayoutSetSpecParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Partial or full `LayoutSpec` JSON overlay.
    #[schemars(with = "Option<Map<String, Value>>")]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub spec: Option<Value>,
    /// Optional updated layout sheet title.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub title: Option<String>,
    #[serde(flatten)]
    pub fields: LayoutSpecFieldsParams,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutAddPanelParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Panel kind (`graph`, `table`, or `text`).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kind: Option<String>,
    /// Optional explicit panel identifier.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_id: Option<String>,
    /// Source graph sheet ID when adding a live graph panel.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub graph_sheet_id: Option<String>,
    /// Source data or result sheet ID when adding a live table panel.
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_sheet_id: Option<String>,
    /// Optional result tab ID or title for live table panels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    /// Markdown body text for text callout panels.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub markdown: Option<String>,
    /// Explicit `[x, y, width, height]` array or `RectPt` object in points.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bounds_pt: Option<Value>,
    /// Grid auto-placement outer page margin in points (default 18.0).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub margin_pt: Option<f64>,
    /// Grid auto-placement inter-panel gutter in points (default `LayoutSpec` gutters / 12.0).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gutter_pt: Option<f64>,
    /// Grid auto-placement vertical row gutter in points (overrides `gutter_pt` / `spec.row_gutter_pt`).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub row_gutter_pt: Option<f64>,
    /// Grid auto-placement horizontal column gutter in points (overrides `gutter_pt` / `spec.col_gutter_pt`).
    #[schemars(range(min = 0.0))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub col_gutter_pt: Option<f64>,
    /// Zero-based grid row index when auto-placing.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub row: Option<usize>,
    /// Zero-based grid column index when auto-placing.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub col: Option<usize>,
    /// Live graph display scale percentage (default 100.0).
    #[schemars(range(min = 0.01))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale_percent: Option<f64>,
    /// Custom panel badge label overriding automatic lettering.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub badge_override: Option<String>,
    /// When `true`, opt this panel out of shared linked-grid axis label suppression (`F6.6`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub keep_own_axis_labels: Option<bool>,
    /// Text callout font size in points (default 10.0).
    #[schemars(range(min = 0.5))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_size_pt: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutAlignOriginsParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Enable or disable plot-origin alignment (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub align: Option<bool>,
    /// Snap nearby live graph panel X/Y bounds into shared row/column bands (default true).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub normalize_bounds: Option<bool>,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutApplyCanvasPresetParams {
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

fn equalize_mode_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            {
                "type": "string",
                "enum": ["match_smallest", "match_largest", "explicit_percent", "MatchSmallest", "MatchLargest", "ExplicitPercent"]
            },
            { "type": "null" }
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutEqualizeScalingParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Scaling equalization rule (`match_smallest`, `match_largest`, or `explicit_percent`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "equalize_mode_schema")]
    pub mode: Option<String>,
    /// Explicit target scale percentage in [5.0, 500.0] for `explicit_percent`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 5.0, max = 500.0))]
    pub percent: Option<f64>,
    /// Optional subset of live graph panel IDs to equalize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(with = "Option<Vec<NonEmptyStrSchema>>")]
    pub panel_ids: Option<Vec<String>>,
    /// Optional subset of zero-based panel indices to equalize.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_indices: Option<Vec<usize>>,
}

fn distribute_axis_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "enum": ["horizontal", "vertical", "Horizontal", "Vertical"]
    })
}

fn distribute_mode_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "anyOf": [
            {
                "type": "string",
                "enum": ["even_span", "fixed_gap", "EvenSpan", "FixedGap"]
            },
            { "type": "null" }
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutDistributeParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Distribution axis (`horizontal` or `vertical`).
    #[schemars(schema_with = "distribute_axis_schema")]
    pub axis: String,
    /// Distribution rule (`even_span` to equalize gaps between outermost panels, or `fixed_gap` to pack with explicit `gap_pt`; default `even_span`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(schema_with = "distribute_mode_schema")]
    pub mode: Option<String>,
    /// Explicit inter-panel gap in typographic points (`>= 0.0`, required when `mode` is `fixed_gap`; e.g. `11.34` pt = `4 mm`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(range(min = 0.0))]
    pub gap_pt: Option<f64>,
    /// Optional subset of zero-based panel indices in `layout.spec.items` (defaults to all panels on the sheet).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub panel_indices: Option<Vec<usize>>,
}

fn reorder_action_schema(_gen: &mut schemars::SchemaGenerator) -> schemars::Schema {
    schemars::json_schema!({
        "type": "string",
        "enum": [
            "bring_to_front",
            "bring_forward",
            "send_backward",
            "send_to_back",
            "BringToFront",
            "BringForward",
            "SendBackward",
            "SendToBack"
        ]
    })
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutReorderPanelParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based index in `layout.spec.items`.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub panel_index: Option<usize>,
    /// Panel ID in `layout.spec.items`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub panel_id: Option<String>,
    /// Z-order stacking action.
    #[schemars(schema_with = "reorder_action_schema")]
    pub action: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct LayoutRemovePanelParams {
    /// Target layout sheet ID.
    #[schemars(length(min = 1))]
    pub sheet_id: String,
    /// Zero-based index in `layout.spec.items`.
    #[serde(default, deserialize_with = "de_opt_usize", skip_serializing_if = "Option::is_none")]
    pub panel_index: Option<usize>,
    /// Panel ID in `layout.spec.items`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schemars(length(min = 1))]
    pub panel_id: Option<String>,
}

// ---------------------------------------------------------------------------
// Command Runners
// ---------------------------------------------------------------------------
