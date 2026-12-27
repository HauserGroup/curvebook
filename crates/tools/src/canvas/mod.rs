//! Graph and layout canvas interaction state machines emitting declarative engine command intents.

mod curve_hit;
mod hit_test;
mod viewport;

pub use curve_hit::{CurveHit, nearest_point_on_path};
pub use hit_test::{
    CategorySlotBound, SceneCurveHit, axis_break_positions_pt, hit_test_category_slot, hit_test_graph, hit_test_graph_curves, hit_test_layout,
    hit_test_scene, resolve_category_slots,
};
use hit_test::{layout_item_bounds, set_layout_item_bounds};
pub use viewport::{
    JournalWidthPreset, NavigatorDragState, PanZoomInertiaState, PhysicalUnit, RulerTick, build_ruler_ticks, compute_edge_scroll_delta,
};
use viewport::{compute_fit_zoom_and_pan, sanitized_zoom};

use curvebook_chart::{ChartScene, PointPt, RectPt};
use curvebook_doc::{
    AxisSpec, BracketLabelMode, BracketStyle, GraphAnnotation, GraphSheet, GraphSpec, LayoutSpec, PairwiseBracketSpec, ProjectDocument, SheetId,
};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::Cursor;

/// Which axis (`X`, `Y`, or secondary `Y2`) is referenced on a graph scene.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisKind {
    X,
    Y,
    Y2,
}

const DEFAULT_SNAP_GRID_PT: f64 = 6.0;
const DEFAULT_SNAP_TOLERANCE_PT: f64 = 5.0;
const DEFAULT_PAGE_MARGIN_PT: f64 = 36.0;
/// Minimum allowed viewport zoom factor across canvas and inertia states.
pub const MIN_ZOOM: f64 = 0.1;
/// Maximum allowed viewport zoom factor across canvas and inertia states.
pub const MAX_ZOOM: f64 = 32.0;
const DEFAULT_CALLOUT_WIDTH_PT: f64 = 120.0;
const DEFAULT_CALLOUT_HEIGHT_PT: f64 = 44.0;
const MIN_ARROW_CALLOUT_LEN_PT: f64 = 2.0;
const DEFAULT_PAN_FRICTION_PER_SEC: f64 = 8.0;
const INERTIA_STOP_SPEED_PT_PER_SEC: f64 = 0.5;
const PAN_VELOCITY_SMOOTHING_RATE: f64 = 45.0;
const MIN_PAN_DT_SEC: f64 = 1e-4;
const PT_PER_INCH: f64 = 72.0;
const PT_PER_MM: f64 = 72.0 / 25.4;
const MIN_MAJOR_TICK_PX: f64 = 48.0;
const MIN_MINOR_TICK_PX: f64 = 8.0;
const MAX_RULER_SPAN_PT: f64 = 1_000_000.0;
const MAX_RULER_MAJOR_TICKS: usize = 512;
const MAX_RULER_TICKS: usize = 2_048;

const fn default_snap_grid_pt() -> f64 {
    DEFAULT_SNAP_GRID_PT
}

const fn default_snap_tolerance_pt() -> f64 {
    DEFAULT_SNAP_TOLERANCE_PT
}

/// Serialize any `Serialize` value without panicking on fallback.
fn serialize_value<T: Serialize>(value: &T) -> Value {
    serde_json::to_value(value).unwrap_or(Value::Null)
}

/// Declarative intent emitted by a UI/canvas tool to be executed by `curvebook-engine`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCommandIntent {
    pub command_id: String,
    pub params: Value,
}

impl ToolCommandIntent {
    /// Construct a new command intent.
    #[must_use]
    pub fn new(command_id: impl Into<String>, params: Value) -> Self {
        Self { command_id: command_id.into(), params }
    }
}

/// Active interaction mode on a graph or publication layout canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum CanvasToolMode {
    #[default]
    Select,
    Bracket,
    AxisBreakResize,
    TextCallout,
    ArrowCallout,
    Pan,
    /// Legacy alias for text callout mode preserved for compatibility.
    Callout,
    /// Legacy alias for axis break/endpoint adjustment mode preserved for compatibility.
    AxisAdjust,
}

/// Endpoint of a cartesian plot axis line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum AxisEndpointKind {
    Min,
    Max,
}

/// Handle location on a layout panel bounding box (unified with [`crate::bbox::BboxHandle`]).
pub type ResizeHandleCorner = crate::bbox::BboxHandle;

/// Interactive hit-test target inside a graph scene or publication layout.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum CanvasHitTarget {
    PlotArea,
    Axis { kind: AxisKind },
    AxisEndpoint { kind: AxisKind, end: AxisEndpointKind },
    AxisBreak { kind: AxisKind, segment_index: usize },
    Annotation { index: usize },
    EmbeddedTable { index: usize },
    LayoutPanel { index: usize },
    PanelResizeHandle { index: usize, corner: ResizeHandleCorner },
}

/// Anchor recorded on the first click of two-click comparison bracket placement.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BracketAnchor {
    pub pt: PointPt,
    pub group_index: Option<usize>,
    pub data_value: Option<f64>,
    #[serde(default)]
    pub result_sheet_id: Option<SheetId>,
}

pub use crate::guides::{SnapGuide, SnapOrientation, SnapSource};

/// Result of snapping a candidate layout panel rectangle against page and sibling guides.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LayoutSnapResult {
    pub snapped_bounds_pt: RectPt,
    pub guides: Vec<SnapGuide>,
}

/// Interactive pan/zoom/object-placement state for graph and layout viewports.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CanvasToolState {
    pub mode: CanvasToolMode,
    pub zoom: f64,
    pub pan_pt: PointPt,
    pub selected_object_id: Option<String>,
    pub drag_start_pt: Option<PointPt>,
    pub snap_to_grid: bool,
    #[serde(default = "default_snap_grid_pt")]
    pub snap_grid_pt: f64,
    #[serde(default = "default_snap_tolerance_pt")]
    pub snap_tolerance_pt: f64,
    #[serde(default)]
    pub hover_target: Option<CanvasHitTarget>,
    #[serde(default)]
    pub pending_bracket_start: Option<BracketAnchor>,
    #[serde(default)]
    pub active_snap_guides: Vec<SnapGuide>,
}

impl Default for CanvasToolState {
    fn default() -> Self {
        Self {
            mode: CanvasToolMode::Select,
            zoom: 1.0,
            pan_pt: PointPt::default(),
            selected_object_id: None,
            drag_start_pt: None,
            snap_to_grid: true,
            snap_grid_pt: DEFAULT_SNAP_GRID_PT,
            snap_tolerance_pt: DEFAULT_SNAP_TOLERANCE_PT,
            hover_target: None,
            pending_bracket_start: None,
            active_snap_guides: Vec::new(),
        }
    }
}

impl CanvasToolState {
    /// Switch the active tool mode, clearing incomplete multi-step placement state when leaving a mode.
    pub fn set_mode(&mut self, mode: CanvasToolMode) {
        if self.mode != mode {
            self.pending_bracket_start = None;
            self.drag_start_pt = None;
            self.active_snap_guides.clear();
            self.mode = mode;
        }
    }

    /// Logical cursor corresponding to the active canvas tool mode and hovered target.
    #[must_use]
    pub const fn cursor(&self) -> Cursor {
        match self.mode {
            CanvasToolMode::Pan => Cursor::HandGrab,
            CanvasToolMode::Bracket | CanvasToolMode::TextCallout | CanvasToolMode::ArrowCallout | CanvasToolMode::Callout => Cursor::Crosshair,
            CanvasToolMode::AxisBreakResize | CanvasToolMode::AxisAdjust => Cursor::AxisResize,
            CanvasToolMode::Select => match self.hover_target {
                Some(CanvasHitTarget::EmbeddedTable { .. }) => Cursor::CellGrid,
                Some(
                    CanvasHitTarget::Axis { .. }
                    | CanvasHitTarget::AxisEndpoint { .. }
                    | CanvasHitTarget::AxisBreak { .. }
                    | CanvasHitTarget::PanelResizeHandle { .. },
                ) => Cursor::AxisResize,
                _ => Cursor::Select,
            },
        }
    }

    /// Transform a scene coordinate (points) into screen/viewport coordinates (pixels).
    #[must_use]
    pub fn scene_to_screen(&self, scene_pt: PointPt) -> PointPt {
        let zoom = sanitized_zoom(self.zoom);
        PointPt::new(scene_pt.x * zoom + self.pan_pt.x, scene_pt.y * zoom + self.pan_pt.y)
    }

    /// Transform a screen/viewport coordinate (pixels) back into scene coordinates (points).
    #[must_use]
    pub fn screen_to_scene(&self, screen_pt: PointPt) -> PointPt {
        let zoom = sanitized_zoom(self.zoom);
        PointPt::new((screen_pt.x - self.pan_pt.x) / zoom, (screen_pt.y - self.pan_pt.y) / zoom)
    }

    /// Transform a scene rectangle (points) into viewport coordinates (pixels).
    #[must_use]
    pub fn scene_rect_to_screen(&self, rect: RectPt) -> RectPt {
        let zoom = sanitized_zoom(self.zoom);
        let origin = self.scene_to_screen(PointPt::new(rect.x, rect.y));
        RectPt::new(origin.x, origin.y, rect.width * zoom, rect.height * zoom)
    }

    /// Pan the canvas viewport by `(dx_pt, dy_pt)`.
    pub fn pan_by(&mut self, dx_pt: f64, dy_pt: f64) {
        if dx_pt.is_finite() {
            self.pan_pt.x += dx_pt;
        }
        if dy_pt.is_finite() {
            self.pan_pt.y += dy_pt;
        }
    }

    /// Clamp and update viewport zoom multiplier in `[MIN_ZOOM, MAX_ZOOM]`.
    pub fn set_zoom(&mut self, zoom: f64) {
        if zoom.is_finite() && zoom > 0.0 {
            self.zoom = zoom.clamp_or_lo(MIN_ZOOM, MAX_ZOOM);
        }
    }

    /// Scale zoom multiplicatively while keeping `anchor_screen_pt` pinned to the same scene point.
    pub fn zoom_by_at(&mut self, factor: f64, anchor_screen_pt: PointPt) {
        if !factor.is_finite() || factor <= 0.0 || !anchor_screen_pt.x.is_finite() || !anchor_screen_pt.y.is_finite() {
            return;
        }
        let world_before = self.screen_to_scene(anchor_screen_pt);
        let next_zoom = (sanitized_zoom(self.zoom) * factor).clamp_or_lo(MIN_ZOOM, MAX_ZOOM);
        self.zoom = next_zoom;
        self.pan_pt = PointPt::new(anchor_screen_pt.x - world_before.x * next_zoom, anchor_screen_pt.y - world_before.y * next_zoom);
    }

    /// Reset pan and zoom back to `1.0x` at the origin.
    pub fn reset_viewport(&mut self) {
        self.zoom = 1.0;
        self.pan_pt = PointPt::default();
    }

    /// Fit a scene of `scene_size_pt` centered inside `viewport_size_px` with uniform padding.
    pub fn fit_scene(&mut self, scene_size_pt: PointPt, viewport_size_px: PointPt, padding_px: f64) {
        if let Some((fit_zoom, pan_x, pan_y)) =
            compute_fit_zoom_and_pan([scene_size_pt.x, scene_size_pt.y], [viewport_size_px.x, viewport_size_px.y], padding_px)
        {
            self.zoom = fit_zoom;
            self.pan_pt = PointPt::new(pan_x, pan_y);
        }
    }

    /// Update hovered target against a rendered graph scene and spec, returning the resolved target.
    pub fn update_hover_graph(&mut self, scene: &ChartScene, spec: &GraphSpec, pt: PointPt) -> Option<CanvasHitTarget> {
        let hit = hit_test_graph(scene, spec, pt, self.snap_tolerance_pt.max(2.0));
        self.hover_target = hit;
        hit
    }

    /// Update hovered target against a publication layout spec, returning the resolved target.
    pub fn update_hover_layout(&mut self, layout: &LayoutSpec, pt: PointPt) -> Option<CanvasHitTarget> {
        let hit = hit_test_layout(layout, pt, self.snap_tolerance_pt.max(2.0));
        self.hover_target = hit;
        hit
    }

    /// Record the starting point of a pointer drag gesture.
    pub fn begin_drag(&mut self, pt: PointPt) {
        self.drag_start_pt = Some(pt);
    }

    /// Cancel an in-progress two-click bracket placement.
    pub fn cancel_bracket(&mut self) {
        self.pending_bracket_start = None;
    }

    /// Advance two-click comparison bracket placement; click 1 arms, click 2 emits `graph.addComparisonBrackets`.
    pub fn click_bracket(&mut self, sheet_id: &SheetId, anchor: BracketAnchor, default_label: BracketLabelMode) -> Option<ToolCommandIntent> {
        let group = anchor.group_index?;
        let Some(ref armed) = self.pending_bracket_start else {
            self.pending_bracket_start = Some(anchor);
            return None;
        };
        if armed.group_index == Some(group) {
            return None;
        }
        let first = self.pending_bracket_start.take()?;
        let (group_a, group_b) = resolve_bracket_group_pair(&first, &anchor)?;
        let result_sheet_id = anchor.result_sheet_id.or(first.result_sheet_id)?;
        let step_pt = (first.pt.y - anchor.pt.y).abs().clamp_or_lo(10.0, 48.0);
        let spec = PairwiseBracketSpec {
            result_sheet_id,
            group_a,
            group_b,
            style: BracketStyle::Square,
            label_mode: default_label,
            hide_if_non_significant: false,
            stroke_width_pt: 1.0,
            font_size_pt: 9.0,
            bracket_step_pt: Some(step_pt),
            cells: None,
        };
        Some(build_add_comparison_brackets_intent(sheet_id, &spec))
    }

    /// Resolve a pairwise comparison `(group_a, group_b)` by mapping drag start and end
    /// scene coordinates onto compiled category slots of `graph`. Returns `None` if either
    /// endpoint falls outside real category slots or both hit the same group.
    #[must_use]
    pub fn resolve_bracket_drag_pair(
        &mut self,
        scene: &ChartScene,
        graph: &GraphSheet,
        doc: &ProjectDocument,
        end_pt: PointPt,
    ) -> Option<(usize, usize)> {
        let start_pt = self.drag_start_pt.take()?;
        let slots = resolve_category_slots(scene, graph, doc);
        let first =
            BracketAnchor { pt: start_pt, group_index: hit_test_category_slot(&slots, scene, start_pt), data_value: None, result_sheet_id: None };
        let second =
            BracketAnchor { pt: end_pt, group_index: hit_test_category_slot(&slots, scene, end_pt), data_value: None, result_sheet_id: None };
        resolve_bracket_group_pair(&first, &second)
    }

    /// Finalize a pointer drag gesture against a compiled `GraphSheet`, yielding an engine intent
    /// when applicable without guessing category slots from fixed pixel strides.
    pub fn end_drag_on_graph(&mut self, scene: &ChartScene, graph: &GraphSheet, doc: &ProjectDocument, end_pt: PointPt) -> Option<ToolCommandIntent> {
        if self.mode == CanvasToolMode::Bracket {
            let (group_a, group_b) = self.resolve_bracket_drag_pair(scene, graph, doc, end_pt)?;
            let result_sheet_id = doc
                .result_sheets
                .iter()
                .find(|res| {
                    res.analysis.source_sheet_id.as_ref() == Some(&graph.spec.primary_source_sheet_id)
                        && res
                            .pairwise_comparisons
                            .iter()
                            .any(|c| (c.group_a == group_a && c.group_b == group_b) || (c.group_a == group_b && c.group_b == group_a))
                })
                .or_else(|| {
                    doc.result_sheets.iter().find(|res| {
                        res.analysis.source_sheet_id.as_ref() == Some(&graph.spec.primary_source_sheet_id) && !res.pairwise_comparisons.is_empty()
                    })
                })
                .map(|res| res.id.clone())?;
            let spec = PairwiseBracketSpec {
                result_sheet_id,
                group_a,
                group_b,
                style: BracketStyle::Square,
                label_mode: BracketLabelMode::NumericPOrQ,
                hide_if_non_significant: false,
                stroke_width_pt: 1.0,
                font_size_pt: 9.0,
                bracket_step_pt: None,
                cells: None,
            };
            return Some(build_add_comparison_brackets_intent(&graph.id, &spec));
        }
        self.end_drag(&graph.id, end_pt)
    }

    /// Finalize a pointer drag gesture on `sheet_id`, yielding an engine intent when applicable.
    pub fn end_drag(&mut self, sheet_id: &SheetId, end_pt: PointPt) -> Option<ToolCommandIntent> {
        let start = self.drag_start_pt.take()?;
        match self.mode {
            CanvasToolMode::Pan => {
                self.pan_by(end_pt.x - start.x, end_pt.y - start.y);
                None
            }
            CanvasToolMode::Bracket => None,
            CanvasToolMode::TextCallout | CanvasToolMode::Callout => {
                let bounds = normalized_rect_from_drag(start, end_pt, DEFAULT_CALLOUT_WIDTH_PT, DEFAULT_CALLOUT_HEIGHT_PT)?;
                Some(build_add_text_callout_intent(sheet_id, bounds, "Callout", true))
            }
            CanvasToolMode::ArrowCallout => {
                if !start.x.is_finite()
                    || !start.y.is_finite()
                    || !end_pt.x.is_finite()
                    || !end_pt.y.is_finite()
                    || (end_pt.x - start.x).hypot(end_pt.y - start.y) < MIN_ARROW_CALLOUT_LEN_PT
                {
                    return None;
                }
                Some(build_add_arrow_callout_intent(sheet_id, start, end_pt, true))
            }
            CanvasToolMode::Select | CanvasToolMode::AxisBreakResize | CanvasToolMode::AxisAdjust => None,
        }
    }

    /// Snap a candidate layout rectangle to page edges/centers, margins, plot origins, siblings, equal gaps, and grid.
    #[must_use]
    pub fn compute_layout_snap(
        &self,
        layout: &LayoutSpec,
        moving_index: Option<usize>,
        candidate_bounds_pt: RectPt,
        plot_origins_pt: &[PointPt],
    ) -> LayoutSnapResult {
        let page_size = layout.page_size_pt();
        let siblings: Vec<RectPt> =
            layout.items.iter().enumerate().filter(|(idx, _)| moving_index != Some(*idx)).map(|(_, item)| layout_item_bounds(item).into()).collect();
        let out = crate::guides::solve_snap_guides(&crate::guides::SnapSolveInput {
            candidate: candidate_bounds_pt,
            page_bounds: Some(RectPt::new(0.0, 0.0, page_size.width, page_size.height)),
            page_margin_pt: Some(DEFAULT_PAGE_MARGIN_PT),
            siblings: &siblings,
            plot_origins: if layout.align_plot_origins { plot_origins_pt } else { &[] },
            user_guides: &[],
            snap_to_grid: self.snap_to_grid,
            grid_pt: self.snap_grid_pt,
            tolerance_pt: self.snap_tolerance_pt.max(0.0),
            resize_handle: None,
            min_span_pt: crate::bbox::DEFAULT_MIN_SPAN_PT,
        });
        LayoutSnapResult { snapped_bounds_pt: out.snapped_rect, guides: out.guides }
    }

    /// Snap a dragged layout item to active guides, update `active_snap_guides`, and emit `layout.setSpec`.
    pub fn commit_layout_panel_bounds(
        &mut self,
        sheet_id: &SheetId,
        layout: &LayoutSpec,
        item_index: usize,
        candidate_bounds_pt: RectPt,
        plot_origins_pt: &[PointPt],
    ) -> Option<ToolCommandIntent> {
        if item_index >= layout.items.len() {
            return None;
        }
        let snapped = self.compute_layout_snap(layout, Some(item_index), candidate_bounds_pt, plot_origins_pt);
        self.active_snap_guides = snapped.guides;
        let mut updated = layout.clone();
        if let Some(item) = updated.items.get_mut(item_index) {
            set_layout_item_bounds(item, snapped.snapped_bounds_pt.into());
        }
        Some(build_set_layout_spec_intent(sheet_id, &updated))
    }

    /// Move the axis break `segment_index` (between segments `segment_index - 1` and
    /// `segment_index`, as in [`CanvasHitTarget::AxisBreak`]) so segment `segment_index` takes
    /// `new_share`, trading length with segment `segment_index - 1`, and emit `graph.setAxes`.
    #[must_use]
    pub fn apply_axis_break_resize(
        &self,
        sheet: &GraphSheet,
        kind: AxisKind,
        segment_index: usize,
        new_share: f64,
        new_gap_pt: Option<f64>,
    ) -> Option<ToolCommandIntent> {
        let mut x_axis = sheet.spec.x_axis.clone();
        let mut y_axis = sheet.spec.y_axis.clone();
        let mut y2_axis = sheet.spec.y2_axis.clone();
        let target_axis = match kind {
            AxisKind::X => &mut x_axis,
            AxisKind::Y => &mut y_axis,
            AxisKind::Y2 => y2_axis.as_mut()?,
        };
        if !adjust_axis_segment_share(target_axis, segment_index, new_share, new_gap_pt) {
            return None;
        }
        Some(build_set_axes_intent(&sheet.id, &x_axis, &y_axis, y2_axis.as_ref()))
    }
}

const fn bracket_style_str(style: BracketStyle) -> &'static str {
    match style {
        BracketStyle::Square => "square",
        BracketStyle::HalfTick => "half_tick",
        BracketStyle::FlatLine => "flat_line",
        BracketStyle::CurlyBrace => "curly_brace",
    }
}

/// Build a flat intent for `graph.addComparisonBrackets` matching engine `GraphAddComparisonBracketsParams`.
#[must_use]
pub fn build_add_comparison_brackets_intent(sheet_id: &SheetId, bracket: &PairwiseBracketSpec) -> ToolCommandIntent {
    let mut obj = serde_json::Map::new();
    obj.insert(String::from("sheet_id"), json!(sheet_id.as_str()));
    obj.insert(String::from("result_sheet_id"), json!(bracket.result_sheet_id.as_str()));
    obj.insert(String::from("group_a"), json!(bracket.group_a));
    obj.insert(String::from("group_b"), json!(bracket.group_b));
    obj.insert(String::from("style"), json!(bracket_style_str(bracket.style)));
    obj.insert(String::from("label_mode"), serialize_value(&bracket.label_mode));
    obj.insert(String::from("hide_if_non_significant"), json!(bracket.hide_if_non_significant));
    obj.insert(String::from("stroke_width_pt"), json!(bracket.stroke_width_pt));
    obj.insert(String::from("font_size_pt"), json!(bracket.font_size_pt));
    if let Some(step) = bracket.bracket_step_pt {
        obj.insert(String::from("bracket_step_pt"), json!(step));
    }
    ToolCommandIntent::new("graph.addComparisonBrackets", Value::Object(obj))
}

/// Build an intent for `graph.setAxes`.
#[must_use]
pub fn build_set_axes_intent(sheet_id: &SheetId, x_axis: &AxisSpec, y_axis: &AxisSpec, y2_axis: Option<&AxisSpec>) -> ToolCommandIntent {
    let x_val = serialize_value(x_axis);
    let y_val = serialize_value(y_axis);
    let y2_val = y2_axis.map(serialize_value).unwrap_or(Value::Null);
    ToolCommandIntent::new(
        "graph.setAxes",
        json!({
            "sheet_id": sheet_id.as_str(),
            "x_axis": x_val,
            "y_axis": y_val,
            "y2_axis": y2_val,
        }),
    )
}

/// Build an intent for `graph.addAnnotation`.
#[must_use]
pub fn build_add_annotation_intent(sheet_id: &SheetId, annotation: &GraphAnnotation) -> ToolCommandIntent {
    let ann_val = serialize_value(annotation);
    ToolCommandIntent::new("graph.addAnnotation", json!({ "sheet_id": sheet_id.as_str(), "annotation": ann_val }))
}

/// Build a text callout `graph.addAnnotation` intent.
#[must_use]
pub fn build_add_text_callout_intent(sheet_id: &SheetId, bounds_pt: RectPt, markdown: impl Into<String>, bordered: bool) -> ToolCommandIntent {
    let annotation = GraphAnnotation::TextBox { bounds_pt: bounds_pt.into(), markdown: markdown.into(), bordered };
    build_add_annotation_intent(sheet_id, &annotation)
}

/// Build an arrow callout `graph.addAnnotation` intent.
#[must_use]
pub fn build_add_arrow_callout_intent(sheet_id: &SheetId, start_pt: PointPt, end_pt: PointPt, arrowhead: bool) -> ToolCommandIntent {
    let annotation = GraphAnnotation::LineOrArrow {
        start_pt: (start_pt.x, start_pt.y),
        end_pt: (end_pt.x, end_pt.y),
        arrowhead,
        dash: LineDashStyle::Solid,
        color: Rgba8::BLACK,
        width_pt: None,
    };
    build_add_annotation_intent(sheet_id, &annotation)
}

/// Build an intent for `layout.setSpec`.
#[must_use]
pub fn build_set_layout_spec_intent(sheet_id: &SheetId, spec: &LayoutSpec) -> ToolCommandIntent {
    let spec_val = serialize_value(spec);
    ToolCommandIntent::new("layout.setSpec", json!({ "sheet_id": sheet_id.as_str(), "spec": spec_val }))
}

fn resolve_bracket_group_pair(first: &BracketAnchor, second: &BracketAnchor) -> Option<(usize, usize)> {
    match (first.group_index, second.group_index) {
        (Some(a), Some(b)) if a != b => Some((a.min(b), a.max(b))),
        _ => None,
    }
}

fn normalized_rect_from_drag(start: PointPt, end: PointPt, fallback_w: f64, fallback_h: f64) -> Option<RectPt> {
    if !start.x.is_finite() || !start.y.is_finite() || !end.x.is_finite() || !end.y.is_finite() || !fallback_w.is_finite() || !fallback_h.is_finite()
    {
        return None;
    }
    let x = start.x.min(end.x);
    let y = start.y.min(end.y);
    let raw_w = (end.x - start.x).abs();
    let raw_h = (end.y - start.y).abs();
    let width = if raw_w < 8.0 { fallback_w } else { raw_w };
    let height = if raw_h < 8.0 { fallback_h } else { raw_h };
    (x.is_finite() && y.is_finite() && width.is_finite() && height.is_finite()).then_some(RectPt::new(x, y, width, height))
}

fn adjust_axis_segment_share(axis: &mut AxisSpec, segment_index: usize, new_share: f64, new_gap_pt: Option<f64>) -> bool {
    if !new_share.is_finite() || axis.segments.len() <= 1 || segment_index >= axis.segments.len() {
        return false;
    }
    // `segment_index` names the break between segments `segment_index - 1` and `segment_index`
    // (as reported by `hit_test_axis_breaks`), so the share is traded with the segment before it.
    let Some(neighbor_idx) = segment_index.checked_sub(1) else {
        return false;
    };
    let Some(curr_share) = axis.segments.get(segment_index).map(|seg| seg.length_share) else {
        return false;
    };
    let Some(neighbor_share) = axis.segments.get(neighbor_idx).map(|seg| seg.length_share) else {
        return false;
    };
    let pair_total = curr_share + neighbor_share;
    if !curr_share.is_finite() || !neighbor_share.is_finite() || !pair_total.is_finite() || pair_total <= 0.1 {
        return false;
    }
    let clamped = new_share.clamp_or_lo(0.05, pair_total - 0.05);
    if let Some(gap) = new_gap_pt.filter(|val| val.is_finite() && *val >= 0.0) {
        axis.gap_width_pt = gap;
    }
    if let Some(seg) = axis.segments.get_mut(segment_index) {
        seg.length_share = clamped;
    }
    if let Some(neighbor) = axis.segments.get_mut(neighbor_idx) {
        neighbor.length_share = (pair_total - clamped).max(0.05);
    }
    true
}

#[cfg(test)]
mod tests {
    use curvebook_doc::{
        AxisSegment, BreakOrnament, ColumnDesignHint, ColumnTable, DataSheet, GraphAxisScale, LayoutItem, PageOrientation, RectPt as DocRectPt,
        TableArchetype,
    };

    use super::hit_test::{checked_slot_count, grouped_category_slots};
    use super::*;

    #[test]
    fn end_drag_text_callout_rejects_non_finite_coordinates() {
        let mut tool = CanvasToolState { mode: CanvasToolMode::TextCallout, ..CanvasToolState::default() };
        let sheet_id = SheetId::new("g-1");
        tool.begin_drag(PointPt::new(f64::NAN, 10.0));
        assert!(tool.end_drag(&sheet_id, PointPt::new(50.0, 40.0)).is_none());

        tool.begin_drag(PointPt::new(10.0, 20.0));
        assert!(tool.end_drag(&sheet_id, PointPt::new(f64::INFINITY, 40.0)).is_none());

        tool.begin_drag(PointPt::new(10.0, 20.0));
        assert!(tool.end_drag(&sheet_id, PointPt::new(50.0, 40.0)).is_some());
    }

    fn sample_scene() -> ChartScene {
        let mut scene = ChartScene::new("g-1", "Sample", 400.0, 300.0, Some(Rgba8::WHITE));
        scene.plot_rect_pt = RectPt::new(60.0, 40.0, 280.0, 200.0);
        scene
    }

    fn sample_data_sheet() -> DataSheet {
        let col = ColumnTable::new(ColumnDesignHint::UnpairedReplicates, 3, 5).expect("col");
        DataSheet::new("t-1", "Sample Data", TableArchetype::Column(col)).expect("data sheet")
    }

    fn broken_y_graph_spec() -> GraphSpec {
        let ds = sample_data_sheet();
        let mut spec = GraphSpec::default_for_data_sheet(&ds);
        let mut y_axis = AxisSpec::linear("Response");
        y_axis.gap_width_pt = 8.0;
        y_axis.break_ornament = BreakOrnament::DoubleSlash;
        y_axis.segments = vec![
            AxisSegment { min: Some(0.0), max: Some(50.0), scale: GraphAxisScale::Linear, length_share: 0.4, ..AxisSegment::default() },
            AxisSegment { min: Some(100.0), max: Some(500.0), scale: GraphAxisScale::Linear, length_share: 0.6, ..AxisSegment::default() },
        ];
        spec.y_axis = y_axis;
        spec.annotations.push(GraphAnnotation::EmbeddedResultTable {
            result_sheet_id: SheetId::new("r-1"),
            tab_id: Some("summary".into()),
            bounds_pt: DocRectPt { x: 200.0, y: 60.0, width: 90.0, height: 50.0 },
            selected_rows: None,
            selected_cols: None,
            style: curvebook_doc::EmbeddedTableStyle::default(),
        });
        spec
    }

    #[test]
    fn cursor_maps_all_five_variants_accurately() {
        let mut state = CanvasToolState::default();
        assert_eq!(state.cursor(), Cursor::Select);

        state.hover_target = Some(CanvasHitTarget::EmbeddedTable { index: 0 });
        assert_eq!(state.cursor(), Cursor::CellGrid);

        state.hover_target = Some(CanvasHitTarget::AxisBreak { kind: AxisKind::Y, segment_index: 1 });
        assert_eq!(state.cursor(), Cursor::AxisResize);

        state.set_mode(CanvasToolMode::Bracket);
        assert_eq!(state.cursor(), Cursor::Crosshair);
        state.set_mode(CanvasToolMode::TextCallout);
        assert_eq!(state.cursor(), Cursor::Crosshair);
        state.set_mode(CanvasToolMode::ArrowCallout);
        assert_eq!(state.cursor(), Cursor::Crosshair);

        state.set_mode(CanvasToolMode::AxisBreakResize);
        assert_eq!(state.cursor(), Cursor::AxisResize);

        state.set_mode(CanvasToolMode::Pan);
        assert_eq!(state.cursor(), Cursor::HandGrab);
    }

    #[test]
    fn graph_and_layout_hit_testing_detects_targets() {
        let scene = sample_scene();
        let spec = broken_y_graph_spec();

        assert_eq!(hit_test_graph(&scene, &spec, PointPt::new(220.0, 80.0), 4.0), Some(CanvasHitTarget::EmbeddedTable { index: 0 }));
        assert_eq!(hit_test_graph(&scene, &spec, PointPt::new(100.0, 100.0), 4.0), Some(CanvasHitTarget::PlotArea));
        assert_eq!(hit_test_graph(&scene, &spec, PointPt::new(140.0, 240.0), 4.0), Some(CanvasHitTarget::Axis { kind: AxisKind::X }));
        assert_eq!(
            hit_test_graph(&scene, &spec, PointPt::new(60.0, 240.0), 4.0),
            Some(CanvasHitTarget::AxisEndpoint { kind: AxisKind::X, end: AxisEndpointKind::Min })
        );

        let breaks = axis_break_positions_pt(scene.plot_rect_pt, AxisKind::Y, &spec.y_axis);
        assert_eq!(breaks.len(), 1);
        assert_eq!(
            hit_test_graph(&scene, &spec, PointPt::new(60.0, breaks[0]), 4.0),
            Some(CanvasHitTarget::AxisBreak { kind: AxisKind::Y, segment_index: 1 })
        );

        let layout = LayoutSpec {
            orientation: PageOrientation::Landscape,
            align_plot_origins: true,
            items: vec![
                LayoutItem::LiveGraph {
                    id: "p1".into(),
                    graph_sheet_id: SheetId::new("g-1"),
                    bounds_pt: DocRectPt { x: 40.0, y: 40.0, width: 200.0, height: 150.0 },
                    scale_percent: 100.0,
                    badge_override: None,
                },
                LayoutItem::LiveTable {
                    id: "t1".into(),
                    source_sheet_id: SheetId::new("t-1"),
                    tab_id: Some("summary".into()),
                    bounds_pt: DocRectPt { x: 300.0, y: 60.0, width: 120.0, height: 80.0 },
                    selected_rows: None,
                    selected_cols: None,
                    style: curvebook_doc::EmbeddedTableStyle::default(),
                },
            ],
            ..LayoutSpec::default()
        };
        assert_eq!(
            hit_test_layout(&layout, PointPt::new(240.0, 190.0), 4.0),
            Some(CanvasHitTarget::PanelResizeHandle { index: 0, corner: ResizeHandleCorner::BottomRight })
        );
        // LiveGraph must not expose stretching edge handles, while LiveTable still does.
        assert_eq!(hit_test_layout(&layout, PointPt::new(140.0, 50.0), 4.0), Some(CanvasHitTarget::LayoutPanel { index: 0 }));
        assert_eq!(hit_test_layout(&layout, PointPt::new(240.0, 120.0), 4.0), Some(CanvasHitTarget::LayoutPanel { index: 0 }));
        assert_eq!(
            hit_test_layout(&layout, PointPt::new(360.0, 60.0), 4.0),
            Some(CanvasHitTarget::PanelResizeHandle { index: 1, corner: ResizeHandleCorner::Top })
        );
        assert_eq!(hit_test_layout(&layout, PointPt::new(340.0, 100.0), 4.0), Some(CanvasHitTarget::EmbeddedTable { index: 1 }));
        assert_eq!(hit_test_layout(&layout, PointPt::new(100.0, 100.0), 4.0), Some(CanvasHitTarget::LayoutPanel { index: 0 }));
    }

    #[test]
    fn two_click_bracket_and_callout_and_break_intents() {
        let mut state = CanvasToolState { mode: CanvasToolMode::Bracket, ..CanvasToolState::default() };
        let g1 = SheetId::new("g-1");

        assert!(
            state
                .click_bracket(
                    &g1,
                    BracketAnchor { pt: PointPt::new(220.0, 90.0), group_index: Some(2), data_value: Some(15.0), result_sheet_id: None },
                    BracketLabelMode::SummaryStars,
                )
                .is_none()
        );
        assert!(state.pending_bracket_start.is_some());

        let intent = state
            .click_bracket(
                &g1,
                BracketAnchor {
                    pt: PointPt::new(120.0, 95.0),
                    group_index: Some(0),
                    data_value: Some(18.0),
                    result_sheet_id: Some(SheetId::new("res-1")),
                },
                BracketLabelMode::SummaryStars,
            )
            .expect("second click emits intent");
        assert!(state.pending_bracket_start.is_none());
        assert_eq!(intent.command_id, "graph.addComparisonBrackets");
        assert!(intent.params.get("brackets").is_none());
        assert_eq!(intent.params["sheet_id"], "g-1");
        assert_eq!(intent.params["group_a"], 0);
        assert_eq!(intent.params["group_b"], 2);
        assert_eq!(intent.params["result_sheet_id"], "res-1");
        assert_eq!(intent.params["style"], "square");

        state.set_mode(CanvasToolMode::ArrowCallout);
        state.begin_drag(PointPt::new(50.0, 50.0));
        let arrow = state.end_drag(&g1, PointPt::new(120.0, 90.0)).expect("arrow callout intent");
        assert_eq!(arrow.command_id, "graph.addAnnotation");

        let ds = sample_data_sheet();
        let mut sheet = GraphSheet::new_uninitialized_for_data(g1.clone(), &ds).expect("graph sheet");
        sheet.spec = broken_y_graph_spec();
        let axes_intent = state.apply_axis_break_resize(&sheet, AxisKind::Y, 1, 0.7, Some(10.0)).expect("axis intent");
        assert_eq!(axes_intent.command_id, "graph.setAxes");
        assert_eq!(axes_intent.params["y_axis"]["gap_width_pt"], 10.0);
    }

    #[test]
    fn axis_break_resize_trades_share_across_the_dragged_break_on_three_segment_axis() {
        // CB-1137: break 1 sits between segments 0 and 1, so dragging it must leave segment 2 alone.
        let ds = sample_data_sheet();
        let mut sheet = GraphSheet::new_uninitialized_for_data(SheetId::new("g-three"), &ds).expect("graph sheet");
        sheet.spec = broken_y_graph_spec();
        sheet.spec.y_axis.segments = [(0.0, 10.0, 0.2), (20.0, 50.0, 0.3), (100.0, 500.0, 0.5)]
            .into_iter()
            .map(|(min, max, share)| AxisSegment {
                min: Some(min),
                max: Some(max),
                scale: GraphAxisScale::Linear,
                length_share: share,
                ..AxisSegment::default()
            })
            .collect();
        let state = CanvasToolState::default();
        let shares = |intent: &ToolCommandIntent| -> Vec<f64> {
            intent.params["y_axis"]["segments"].as_array().expect("segments").iter().map(|seg| seg["length_share"].as_f64().expect("share")).collect()
        };
        let close = |got: &[f64], want: &[f64]| got.len() == want.len() && got.iter().zip(want).all(|(g, w)| (g - w).abs() < 1e-12);

        let lower = state.apply_axis_break_resize(&sheet, AxisKind::Y, 1, 0.4, None).expect("lower break intent");
        assert!(close(&shares(&lower), &[0.1, 0.4, 0.5]), "lower break: {:?}", shares(&lower));
        let upper = state.apply_axis_break_resize(&sheet, AxisKind::Y, 2, 0.2, None).expect("upper break intent");
        assert!(close(&shares(&upper), &[0.2, 0.6, 0.2]), "upper break: {:?}", shares(&upper));

        // Index 0 is not a break; a non-finite share on either side of the break is refused.
        assert!(state.apply_axis_break_resize(&sheet, AxisKind::Y, 0, 0.4, None).is_none());
        assert!(state.apply_axis_break_resize(&sheet, AxisKind::Y, 3, 0.4, None).is_none());
        sheet.spec.y_axis.segments[0].length_share = f64::NAN;
        assert!(state.apply_axis_break_resize(&sheet, AxisKind::Y, 1, 0.4, None).is_none());
    }

    #[test]
    fn layout_snap_guides_and_viewport_helpers() {
        let mut state = CanvasToolState::default();
        let layout = LayoutSpec {
            orientation: PageOrientation::Portrait,
            align_plot_origins: true,
            items: vec![
                LayoutItem::LiveGraph {
                    id: "left".into(),
                    graph_sheet_id: SheetId::new("g-1"),
                    bounds_pt: DocRectPt { x: 72.0, y: 72.0, width: 200.0, height: 140.0 },
                    scale_percent: 100.0,
                    badge_override: None,
                },
                LayoutItem::LiveGraph {
                    id: "right".into(),
                    graph_sheet_id: SheetId::new("g-2"),
                    bounds_pt: DocRectPt { x: 300.0, y: 75.0, width: 200.0, height: 140.0 },
                    scale_percent: 100.0,
                    badge_override: None,
                },
            ],
            ..LayoutSpec::default()
        };
        let intent = state
            .commit_layout_panel_bounds(&SheetId::new("l-1"), &layout, 1, RectPt::new(300.0, 75.0, 200.0, 140.0), &[PointPt::new(72.0, 72.0)])
            .expect("layout intent");
        assert_eq!(intent.command_id, "layout.setSpec");
        let snapped_spec: LayoutSpec = serde_json::from_value(intent.params["spec"].clone()).expect("deserialize layout spec");
        assert_eq!(layout_item_bounds(&snapped_spec.items[1]).y, 72.0);
        assert!(!state.active_snap_guides.is_empty());

        let anchor = PointPt::new(300.0, 200.0);
        let world_before = state.screen_to_scene(anchor);
        state.zoom_by_at(2.0, anchor);
        let world_after = state.screen_to_scene(anchor);
        assert!((world_before.x - world_after.x).abs() < 1e-9);
        assert!((world_before.y - world_after.y).abs() < 1e-9);

        state.fit_scene(PointPt::new(400.0, 300.0), PointPt::new(820.0, 620.0), 10.0);
        assert!((state.zoom - 2.0).abs() < 1e-9);
        state.reset_viewport();
        assert_eq!(state.zoom, 1.0);
        assert_eq!(state.pan_pt, PointPt::default());
    }

    #[test]
    fn wave0_json_roundtrip_backward_compatible() {
        let wave0_json = r#"{
            "mode": "Bracket",
            "zoom": 1.5,
            "pan_pt": { "x": 12.0, "y": -4.0 },
            "selected_object_id": null,
            "drag_start_pt": null,
            "snap_to_grid": true
        }"#;
        let state: CanvasToolState = serde_json::from_str(wave0_json).expect("deserialize wave0");
        assert_eq!(state.mode, CanvasToolMode::Bracket);
        assert_eq!(state.cursor(), Cursor::Crosshair);
        assert_eq!(state.snap_grid_pt, DEFAULT_SNAP_GRID_PT);
    }

    #[test]
    fn model_equation_annotation_hit_tests_bounds() {
        let scene = sample_scene();
        let mut spec = broken_y_graph_spec();
        spec.annotations.push(GraphAnnotation::ModelEquation {
            result_sheet_id: SheetId::new("res-fit"),
            data_set_index: 0,
            mode: curvebook_doc::EquationDisplayMode::Substituted,
            bounds_pt: DocRectPt::new(80.0, 90.0, 140.0, 36.0),
            font_size_pt: 10.0,
            bordered: true,
        });
        let idx = spec.annotations.len() - 1;
        assert_eq!(hit_test_graph(&scene, &spec, PointPt::new(120.0, 108.0), 4.0), Some(CanvasHitTarget::Annotation { index: idx }));
        assert_ne!(hit_test_graph(&scene, &spec, PointPt::new(100.0, 200.0), 1.0), Some(CanvasHitTarget::Annotation { index: idx }));
    }

    #[test]
    fn bracket_click_preserves_arm_on_same_group_and_requires_result_sheet() {
        let g1 = SheetId::new("graph-1");
        let mut state = CanvasToolState { mode: CanvasToolMode::Bracket, ..CanvasToolState::default() };
        assert!(
            state
                .click_bracket(
                    &g1,
                    BracketAnchor { pt: PointPt::new(120.0, 90.0), group_index: Some(1), data_value: None, result_sheet_id: None },
                    BracketLabelMode::SummaryStars,
                )
                .is_none()
        );
        assert!(state.pending_bracket_start.is_some());

        // Second click on the same group must NOT clear `pending_bracket_start`.
        assert!(
            state
                .click_bracket(
                    &g1,
                    BracketAnchor {
                        pt: PointPt::new(125.0, 92.0),
                        group_index: Some(1),
                        data_value: None,
                        result_sheet_id: Some(SheetId::new("res-1"))
                    },
                    BracketLabelMode::SummaryStars,
                )
                .is_none()
        );
        assert_eq!(state.pending_bracket_start.as_ref().and_then(|a| a.group_index), Some(1));

        // Third click on a different group WITH a ResultSheet consumes the arm and emits flat params.
        let intent = state
            .click_bracket(
                &g1,
                BracketAnchor { pt: PointPt::new(220.0, 96.0), group_index: Some(3), data_value: None, result_sheet_id: Some(SheetId::new("res-1")) },
                BracketLabelMode::NumericPOrQ,
            )
            .expect("distinct group click emits flat bracket intent");
        assert!(state.pending_bracket_start.is_none());
        assert_eq!(intent.params["group_a"], 1);
        assert_eq!(intent.params["group_b"], 3);
        assert_eq!(intent.params["result_sheet_id"], "res-1");

        // Distinct group clicks without any backing ResultSheet must return None instead of substituting graph ID.
        assert!(
            state
                .click_bracket(
                    &g1,
                    BracketAnchor { pt: PointPt::new(120.0, 90.0), group_index: Some(0), data_value: None, result_sheet_id: None },
                    BracketLabelMode::SummaryStars,
                )
                .is_none()
        );
        assert!(
            state
                .click_bracket(
                    &g1,
                    BracketAnchor { pt: PointPt::new(220.0, 90.0), group_index: Some(2), data_value: None, result_sheet_id: None },
                    BracketLabelMode::SummaryStars,
                )
                .is_none()
        );
    }

    #[test]
    fn non_finite_fit_arrow_axis_segment_and_zoom_bounds_are_safe() {
        let mut state = CanvasToolState::default();
        state.fit_scene(PointPt::new(f64::NAN, 100.0), PointPt::new(800.0, 600.0), 10.0);
        assert_eq!(state.zoom, 1.0);
        state.fit_scene(PointPt::new(100.0, 100.0), PointPt::new(f64::INFINITY, 600.0), 10.0);
        assert_eq!(state.zoom, 1.0);

        state.set_mode(CanvasToolMode::ArrowCallout);
        state.begin_drag(PointPt::new(40.0, 50.0));
        assert!(state.end_drag(&SheetId::new("g-1"), PointPt::new(40.5, 50.5)).is_none(), "degenerate short arrow click ignored");
        state.begin_drag(PointPt::new(40.0, f64::NAN));
        assert!(state.end_drag(&SheetId::new("g-1"), PointPt::new(140.0, 80.0)).is_none(), "non-finite start arrow ignored");

        let ds = sample_data_sheet();
        let mut sheet = GraphSheet::new_uninitialized_for_data(SheetId::new("g-axis"), &ds).expect("graph sheet");
        sheet.spec = broken_y_graph_spec();
        sheet.spec.y_axis.segments[0].length_share = f64::NAN;
        assert!(state.apply_axis_break_resize(&sheet, AxisKind::Y, 0, 0.5, None).is_none());

        state.set_zoom(64.0);
        assert_eq!(state.zoom, super::MAX_ZOOM);
        assert_eq!(super::MIN_ZOOM, 0.1);
        assert_eq!(super::MAX_ZOOM, 32.0);
    }

    #[test]
    fn gap_04_06_grouped_category_slots_caps_large_and_overflowing_products() {
        use curvebook_doc::{GroupedArrangement, GroupedTable, SubcolumnMode};

        assert_eq!(checked_slot_count(usize::MAX, 2), None);
        assert_eq!(checked_slot_count(1_000, 100), None);
        assert_eq!(checked_slot_count(10, 4), Some(40));

        // Construct a valid GroupedTable whose `nrows * ncols` exceeds `MAX_CATEGORY_HIT_TEST_SLOTS`
        // (e.g. 2000 rows x 40 datasets = 80_000 > 65_536) without allocating 80_000 slots.
        let grouped = GroupedTable::new(SubcolumnMode::RawReplicates(1), 40, 2_000).expect("grouped table");

        assert!(grouped_category_slots(GroupedArrangement::Separated, &grouped).is_none());
        assert!(grouped_category_slots(GroupedArrangement::Interleaved, &grouped).is_none());
        // Stacked/Superimposed only allocates `nrows = 2000 <= 65_536`, so it succeeds cleanly.
        let stacked = grouped_category_slots(GroupedArrangement::Stacked, &grouped).expect("stacked slots fit cap");
        assert_eq!(stacked.slots.len(), 2_000);
    }
}
