use curvebook_chart::PointPt;
use curvebook_doc::{RectPt, SheetId};
use curvebook_math::SafeClamp;
use curvebook_render::RenderTargetSpec;
use curvebook_tools::canvas::ResizeHandleCorner;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::editors::TextFieldBufferMap;

const MIN_SCALE_FACTOR: f64 = 0.5;
const MAX_SCALE_FACTOR: f64 = 8.0;

/// HiDPI logical <-> physical coordinate metrics for a workspace viewport (`1.0x`, `1.5x`, `2.0x`, `3.0x`).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ViewportMetrics {
    pub logical_width: f64,
    pub logical_height: f64,
    pub scale_factor: f64,
}

impl Default for ViewportMetrics {
    fn default() -> Self {
        Self { logical_width: 1024.0, logical_height: 640.0, scale_factor: 1.0 }
    }
}

impl ViewportMetrics {
    /// Construct validated [`ViewportMetrics`] from logical dimensions and HiDPI scale factor.
    #[must_use]
    pub fn new(logical_width: f64, logical_height: f64, scale_factor: f64) -> Self {
        let w = if logical_width.is_finite() { logical_width.max(1.0) } else { 1024.0 };
        let h = if logical_height.is_finite() { logical_height.max(1.0) } else { 640.0 };
        let scale = if scale_factor.is_finite() { scale_factor.clamp_or_lo(MIN_SCALE_FACTOR, MAX_SCALE_FACTOR) } else { 1.0 };
        Self { logical_width: w, logical_height: h, scale_factor: scale }
    }

    /// Construct [`ViewportMetrics`] from physical framebuffer pixels and scale factor.
    #[must_use]
    pub fn from_physical(physical_width_px: u32, physical_height_px: u32, scale_factor: f64) -> Self {
        let scale = if scale_factor.is_finite() { scale_factor.clamp_or_lo(MIN_SCALE_FACTOR, MAX_SCALE_FACTOR) } else { 1.0 };
        Self {
            logical_width: (f64::from(physical_width_px.max(1)) / scale).max(1.0),
            logical_height: (f64::from(physical_height_px.max(1)) / scale).max(1.0),
            scale_factor: scale,
        }
    }

    /// Sanitized scale factor clamped to `[0.5, 8.0]`.
    #[must_use]
    pub fn clamped_scale_factor(self) -> f64 {
        if self.scale_factor.is_finite() { self.scale_factor.clamp_or_lo(MIN_SCALE_FACTOR, MAX_SCALE_FACTOR) } else { 1.0 }
    }

    /// Physical pixel width of the framebuffer (`round(logical_width * scale_factor)`).
    #[must_use]
    pub fn physical_width_px(self) -> u32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let w = (self.logical_width.max(1.0) * self.clamped_scale_factor()).round().clamp_or_lo(1.0, 16_384.0) as u32;
        w
    }

    /// Physical pixel height of the framebuffer (`round(logical_height * scale_factor)`).
    #[must_use]
    pub fn physical_height_px(self) -> u32 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let h = (self.logical_height.max(1.0) * self.clamped_scale_factor()).round().clamp_or_lo(1.0, 16_384.0) as u32;
        h
    }

    /// Convert a logical coordinate `[x, y]` into physical framebuffer pixels.
    #[must_use]
    pub fn logical_to_physical_px(self, logical: [f64; 2]) -> [f64; 2] {
        let s = self.clamped_scale_factor();
        let x = if logical[0].is_finite() { logical[0] * s } else { 0.0 };
        let y = if logical[1].is_finite() { logical[1] * s } else { 0.0 };
        [x, y]
    }

    /// Convert a physical pixel coordinate `[x, y]` back into logical coordinates.
    #[must_use]
    pub fn physical_to_logical_px(self, physical: [f64; 2]) -> [f64; 2] {
        let s = self.clamped_scale_factor();
        let x = if physical[0].is_finite() { physical[0] / s } else { 0.0 };
        let y = if physical[1].is_finite() { physical[1] / s } else { 0.0 };
        [x, y]
    }

    /// Scale a logical span into physical pixels.
    #[must_use]
    pub fn logical_to_physical_scalar(self, val: f64) -> f64 {
        if val.is_finite() { val * self.clamped_scale_factor() } else { 0.0 }
    }

    /// Convert a physical pixel span into logical units.
    #[must_use]
    pub fn physical_to_logical_scalar(self, val: f64) -> f64 {
        if val.is_finite() { val / self.clamped_scale_factor() } else { 0.0 }
    }

    /// Effective physical DPI for a baseline logical DPI (default `72` or `96`), clamped to `[72, 1200]`.
    #[must_use]
    pub fn dpi_for_base(self, base_dpi: u16) -> u16 {
        let base = f64::from(base_dpi.max(72));
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let dpi = (base * self.clamped_scale_factor()).round().clamp_or_lo(72.0, 1200.0) as u16;
        dpi
    }

    /// Build a [`RenderTargetSpec`] matching physical pixel dimensions and HiDPI density.
    #[must_use]
    pub fn to_render_target_spec(self, base_dpi: u16) -> RenderTargetSpec {
        RenderTargetSpec { width_px: self.physical_width_px(), height_px: self.physical_height_px(), dpi: self.dpi_for_base(base_dpi) }
    }
}

/// Mouse / pointer button identifier for [`UiInputEvent`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum PointerButton {
    #[default]
    Primary,
    Secondary,
    Middle,
}

/// Active modifier key flags carried on pointer and key events.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct KeyModifiers {
    pub shift: bool,
    pub ctrl: bool,
    pub alt: bool,
    pub meta: bool,
}

/// Platform-agnostic interactive input events dispatched to [`crate::UiApp`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum UiInputEvent {
    PointerDown { x: f64, y: f64, button: PointerButton, modifiers: KeyModifiers },
    PointerMove { x: f64, y: f64, modifiers: KeyModifiers },
    PointerUp { x: f64, y: f64, button: PointerButton, modifiers: KeyModifiers },
    DoubleClick { x: f64, y: f64, button: PointerButton, modifiers: KeyModifiers },
    WheelZoom { x: f64, y: f64, delta_y: f64, modifiers: KeyModifiers },
    PinchZoom { x: f64, y: f64, scale_delta: f64 },
    InertialPan { delta_x: f64, delta_y: f64, dt_sec: f64, step_coast: bool },
    KeyDown { key: String, modifiers: KeyModifiers },
    TextInput { text: String },
    CommitInlineEdit,
    CancelInlineEdit,
}

/// Supported zoom presets exposed in the canvas viewport Zoom-% selector.
pub const CANVAS_ZOOM_PRESETS: &[f64] = &[0.5, 0.75, 1.0, 1.25, 1.5, 2.0];

/// Cycle to the next standard zoom percentage in [`CANVAS_ZOOM_PRESETS`].
#[must_use]
pub fn next_zoom_preset(current_zoom: f64) -> f64 {
    for &preset in CANVAS_ZOOM_PRESETS {
        if preset > current_zoom + 0.05 {
            return preset;
        }
    }
    CANVAS_ZOOM_PRESETS[0]
}

/// Active layout item resize corner or edge handle tracked during live pointer resize drags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LayoutResizeHandle {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    Left,
    Right,
    Top,
    Bottom,
}

impl From<ResizeHandleCorner> for LayoutResizeHandle {
    fn from(value: ResizeHandleCorner) -> Self {
        match value {
            ResizeHandleCorner::TopLeft => Self::TopLeft,
            ResizeHandleCorner::TopRight => Self::TopRight,
            ResizeHandleCorner::BottomLeft => Self::BottomLeft,
            ResizeHandleCorner::BottomRight => Self::BottomRight,
            ResizeHandleCorner::Left => Self::Left,
            ResizeHandleCorner::Right => Self::Right,
            ResizeHandleCorner::Top => Self::Top,
            ResizeHandleCorner::Bottom => Self::Bottom,
        }
    }
}

/// Active canvas annotation or layout panel drag state (`G6`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum CanvasDragTarget {
    LayoutItem {
        sheet_id: SheetId,
        item_index: usize,
        start_scene_pt: PointPt,
        initial_bounds_pt: RectPt,
        current_bounds_pt: RectPt,
        #[serde(default)]
        resize_handle: Option<LayoutResizeHandle>,
        #[serde(default)]
        preview_rect_pt: Option<RectPt>,
    },
    GraphAnnotation {
        sheet_id: SheetId,
        annotation_index: usize,
        start_scene_pt: PointPt,
        initial_bounds_pt: RectPt,
        current_bounds_pt: RectPt,
    },
}

/// Sub-target for active spreadsheet header divider drags.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum GridDividerDragKind {
    RowTitles,
    XCol(usize),
    DataCol(usize, usize),
}

/// Active chrome widget drag (floating note card header or grid column divider).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum ActiveDragHandle {
    FloatingNote { sheet_id: String, note_id: String, start_logical: [f64; 2], orig_pos_pt: [f64; 2], moved: bool },
    GridDivider { slot_tag: String, kind: GridDividerDragKind, last_logical_x: f64, is_rtl: bool, moved: bool },
}

/// Ephemeral pointer drag, hover, scroll, and overlay tracking across frames (`G6`, `R10.16`).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct InteractionControllerState {
    pub pointer_down: bool,
    pub last_logical_pos: Option<[f64; 2]>,
    pub dragging_grid_sheet: Option<SheetId>,
    pub dragging_split_divider: bool,
    pub dragging_navigator_sheet: Option<SheetId>,
    pub canvas_drag: Option<CanvasDragTarget>,
    #[serde(default)]
    pub active_drag_handle: Option<ActiveDragHandle>,
    #[serde(default)]
    pub context_menu_target: Option<String>,
    #[serde(default)]
    pub hovered_widget_id: Option<String>,
    #[serde(default)]
    pub pressed_widget_id: Option<String>,
    #[serde(default)]
    pub open_menu: Option<String>,
    #[serde(default)]
    pub text_field_buffers: TextFieldBufferMap,
    /// Info-sheet notes widget whose buffered edits have not yet been committed (`CB-1004`).
    #[serde(skip)]
    pub pending_info_notes_commit: Option<String>,
    /// Originating InfoSheet bound to `pending_info_notes_commit` (`F23`).
    #[serde(skip)]
    pub pending_info_notes_sheet_id: Option<SheetId>,
    /// Originating InfoSheet bound to each info-notes entry in `text_field_buffers` (`F23`).
    #[serde(skip)]
    pub info_notes_buffer_sheets: std::collections::HashMap<String, SheetId>,
    #[serde(default)]
    pub last_clipboard_text: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_clipboard_bundle: Option<crate::os_integration::ClipboardBundle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_copied_result_table: Option<ResultTableClipboard>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_clipboard_image_png: Option<Vec<u8>>,
}

/// Structured copy reference to a [`curvebook_doc::ResultSheet`] selection for graph pasting (`WF-58`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ResultTableClipboard {
    pub source_sheet_id: SheetId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tab_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_rows: Option<Vec<usize>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub selected_cols: Option<Vec<usize>>,
    /// The copied text contains holes that a live table's row and column lists cannot represent.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub has_unselected_cells: bool,
    /// Exact TSV payload placed on the clipboard when this result table was copied (`CB-1884`).
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub copied_tsv: String,
}

/// Structured outcome emitted by [`super::dispatch_ui_event`].
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct UiEventOutcome {
    pub handled: bool,
    pub action: String,
    pub command_id: Option<String>,
    pub command_result: Option<Value>,
}
