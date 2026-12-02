//! Scoped self-recording form context (`FormCtx`) for `egui_shell` modals and inspectors (`R16.23`).
//!
//! Bundles `&mut egui::Ui`, `&Tokens`, `&mut FrameInspectMeta`, and `ZLayer` so screens can render
//! token-backed controls and record exact `FrameInspectMeta` entries without repeating manual
//! `FrameInspectEntryInput` boilerplate across nested layouts.

use egui::{Response, Ui};
use serde_json::Value;

use crate::egui_shell::ui_kit::{self, ClippedLabelSpec, ModalButtonSpec, StyledButtonSpec};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

/// Scoped rendering and inspection-recording context for `egui_shell` forms and modals.
///
/// Use [`FormCtx::reborrow`] when entering nested `egui` layout closures (`ui.horizontal`,
/// `ui.vertical`, `egui::ScrollArea::show`, `egui::Frame::show`, `egui::Grid::show`, etc.).
pub(super) struct FormCtx<'a> {
    pub ui: &'a mut Ui,
    pub tokens: &'a Tokens,
    pub meta: &'a mut FrameInspectMeta,
    pub z_layer: ZLayer,
}

#[allow(dead_code)]
impl<'a> FormCtx<'a> {
    /// Construct a [`FormCtx`] with an explicit [`ZLayer`].
    #[must_use]
    pub fn new(ui: &'a mut Ui, tokens: &'a Tokens, meta: &'a mut FrameInspectMeta, z_layer: ZLayer) -> Self {
        Self { ui, tokens, meta, z_layer }
    }

    /// Construct a modal [`FormCtx`] using [`ZLayer::ModalDialog`].
    #[must_use]
    pub fn modal(ui: &'a mut Ui, tokens: &'a Tokens, meta: &'a mut FrameInspectMeta) -> Self {
        Self::new(ui, tokens, meta, ZLayer::ModalDialog)
    }

    /// Reborrow `self` with a child `sub_ui` inside a nested layout closure.
    #[must_use]
    pub fn reborrow<'b>(&'b mut self, sub_ui: &'b mut Ui) -> FormCtx<'b> {
        FormCtx { ui: sub_ui, tokens: self.tokens, meta: self.meta, z_layer: self.z_layer }
    }

    /// Run a nested `ui.horizontal_wrapped` layout with a scoped child [`FormCtx`].
    pub fn horizontal_wrapped<R>(&mut self, add: impl FnOnce(&mut FormCtx<'_>) -> R) -> egui::InnerResponse<R> {
        let tokens = self.tokens;
        let meta = &mut *self.meta;
        let z_layer = self.z_layer;
        self.ui.horizontal_wrapped(|sub_ui| {
            let mut child = FormCtx { ui: sub_ui, tokens, meta, z_layer };
            add(&mut child)
        })
    }

    /// Run a nested `ui.horizontal` layout with a scoped child [`FormCtx`].
    pub fn horizontal<R>(&mut self, add: impl FnOnce(&mut FormCtx<'_>) -> R) -> egui::InnerResponse<R> {
        let tokens = self.tokens;
        let meta = &mut *self.meta;
        let z_layer = self.z_layer;
        self.ui.horizontal(|sub_ui| {
            let mut child = FormCtx { ui: sub_ui, tokens, meta, z_layer };
            add(&mut child)
        })
    }

    /// Record an already-rendered modal widget response using the standard
    /// [`FrameInspectEntryInput::modal`] metadata contract and modal clip-extent filter.
    pub fn record_modal(&mut self, resp: &Response, widget_id: &str, role: &str, label: &str, value: Option<String>, enabled: bool) {
        self.meta.record_modal_response(
            self.ui,
            resp,
            FrameInspectEntryInput { z_layer: self.z_layer, ..FrameInspectEntryInput::modal(widget_id, role, label, value, enabled) },
        );
    }

    /// Record an already-rendered modal button response (`role: "button"`, `value: None`).
    pub fn record_modal_button(&mut self, resp: &Response, widget_id: &str, label: &str, enabled: bool) {
        self.record_modal(resp, widget_id, "button", label, None, enabled);
    }

    /// Record an already-rendered modal widget response with explicit `command_id`, JSON `value`,
    /// and `disabled_reason`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_modal_full(
        &mut self,
        resp: &Response,
        widget_id: &str,
        role: &str,
        label: &str,
        command_id: Option<&str>,
        value: Option<Value>,
        enabled: bool,
        disabled_reason: Option<&str>,
    ) {
        self.meta.record_modal_response(
            self.ui,
            resp,
            FrameInspectEntryInput {
                widget_id,
                role,
                label,
                command_id,
                value,
                enabled,
                disabled_reason,
                z_layer: self.z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    /// Record an already-rendered widget response directly via `FrameInspectMeta::record_response`
    /// using the current `ui.clip_rect()`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_response(
        &mut self,
        resp: &Response,
        widget_id: &str,
        role: &str,
        label: &str,
        command_id: Option<&str>,
        value: Option<Value>,
        enabled: bool,
        disabled_reason: Option<&str>,
    ) {
        self.meta.record_response(
            self.ui,
            resp,
            FrameInspectEntryInput {
                widget_id,
                role,
                label,
                command_id,
                value,
                enabled,
                disabled_reason,
                z_layer: self.z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    /// Record an already-rendered widget response only when visible within the viewport clip rect.
    #[allow(clippy::too_many_arguments)]
    pub fn record_visible(
        &mut self,
        resp: &Response,
        widget_id: &str,
        role: &str,
        label: &str,
        command_id: Option<&str>,
        value: Option<Value>,
        enabled: bool,
        disabled_reason: Option<&str>,
    ) {
        ui_kit::record_visible_viewport(
            self.ui,
            self.meta,
            resp,
            FrameInspectEntryInput {
                widget_id,
                role,
                label,
                command_id,
                value,
                enabled,
                disabled_reason,
                z_layer: self.z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    /// Render a token-styled [`ui_kit::choice_pill`] and record it with `selected.to_string()` value.
    pub fn choice_pill(&mut self, widget_id: &str, role: &str, label: &str, selected: bool, enabled: bool) -> Response {
        let resp = ui_kit::choice_pill(self.ui, self.tokens, label, selected, enabled);
        self.record_modal(&resp, widget_id, role, label, Some(selected.to_string()), enabled);
        resp
    }

    /// Render a token-styled [`ui_kit::choice_pill`] and record it with an explicit optional value.
    pub fn choice_pill_value(&mut self, widget_id: &str, role: &str, label: &str, selected: bool, enabled: bool, value: Option<String>) -> Response {
        let resp = ui_kit::choice_pill(self.ui, self.tokens, label, selected, enabled);
        self.record_modal(&resp, widget_id, role, label, value, enabled);
        resp
    }

    /// Render a native `egui::Checkbox` (respecting `enabled`) and record it in [`FrameInspectMeta`].
    pub fn checkbox(&mut self, widget_id: &str, meta_label: &str, display_label: &str, checked: &mut bool, enabled: bool) -> Response {
        let resp = self.ui.add_enabled(enabled, egui::Checkbox::new(checked, display_label));
        self.record_modal(&resp, widget_id, "checkbox", meta_label, Some(checked.to_string()), enabled);
        resp
    }

    /// Render a token-styled [`ui_kit::modal_button`] with automatic `FrameInspectMeta` recording.
    pub fn modal_button(&mut self, spec: ModalButtonSpec<'_>) -> Response {
        ui_kit::modal_button(self.ui, self.meta, spec, self.tokens)
    }

    /// Render a token-styled [`ui_kit::styled_button`] with automatic `FrameInspectMeta` recording.
    pub fn styled_button(&mut self, spec: StyledButtonSpec<'_>) -> (Option<Response>, bool) {
        ui_kit::styled_button(self.ui, self.tokens, self.meta, spec)
    }

    /// Render a token-styled [`ui_kit::modal_tab`] with automatic `FrameInspectMeta` recording.
    pub fn modal_tab(&mut self, widget_id: &str, label: &str, selected: bool) -> Response {
        ui_kit::modal_tab(self.ui, self.meta, widget_id, label, selected, self.tokens)
    }

    /// Render a self-recording modal checkbox row backed by [`ui_kit::render_modal_checkbox`].
    pub fn modal_checkbox(&mut self, widget_id: &str, label: &str, checked: bool, enablement: &ControlEnablement) -> bool {
        ui_kit::render_modal_checkbox(self.ui, self.tokens, self.meta, widget_id, label, checked, enablement)
    }

    /// Render a self-recording modal radio row backed by [`ui_kit::render_modal_radio`].
    pub fn modal_radio(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        ui_kit::render_modal_radio(self.ui, self.tokens, self.meta, widget_id, label, selected, enablement)
    }

    /// Render a self-recording modal segmented button backed by [`ui_kit::render_modal_seg_btn`].
    pub fn modal_seg_btn(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        ui_kit::render_modal_seg_btn(self.ui, self.tokens, self.meta, widget_id, label, selected, enablement)
    }

    /// Render a self-recording modal textbox row backed by [`ui_kit::render_modal_textbox_row`].
    #[allow(clippy::too_many_arguments)]
    pub fn modal_textbox_row(&mut self, intents: &mut PendingUiIntents, widget_id: &str, label: &str, hint: &str, draft: &mut String, width: f32) {
        ui_kit::render_modal_textbox_row(self.ui, self.tokens, self.meta, intents, widget_id, label, hint, draft, width);
    }

    /// Record a modal text input response via [`ui_kit::record_modal_input`].
    pub fn record_input(&mut self, resp: &Response, widget_id: &str, label: &str, text: &str, enabled: bool) {
        ui_kit::record_modal_input(self.ui, resp, self.meta, widget_id, label, text, enabled);
    }

    /// Record a modal static text response via [`ui_kit::record_modal_text`].
    pub fn record_text(&mut self, resp: &Response, widget_id: &str, text: &str) {
        ui_kit::record_modal_text(self.ui, resp, self.meta, widget_id, text);
    }

    /// Render a self-recording clipped label via [`ui_kit::clipped_label`].
    pub fn clipped_label(&mut self, spec: ClippedLabelSpec<'_>) -> Option<Response> {
        ui_kit::clipped_label(self.ui, self.meta, spec)
    }
}
