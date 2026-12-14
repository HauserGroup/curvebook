//! Scoped self-recording form context (`FormCtx`) for `egui_shell` modals and inspectors (`R16.23`).
//!
//! Bundles `&mut egui::Ui`, `&Tokens`, `&mut FrameInspectMeta`, and `ZLayer` so screens can render
//! token-backed controls and record exact `FrameInspectMeta` entries without repeating manual
//! `FrameInspectEntryInput` boilerplate across nested layouts.

use std::borrow::Cow;
use std::collections::BTreeMap;

use curvebook_doc::{AnalysisKind, AnalysisSpec};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, FontId, Id, Pos2, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};

use crate::egui_shell::ui_kit::{self, ButtonSpec, ButtonWidth, ChoiceRowSpec, ClippedLabelSpec, ModalButtonSpec, SwitchRowSpec, TooltipMode};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::LocalePreset;
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

/// Clone `spec`, mutate its [`AnalysisKind`], and enqueue [`UiIntent::SetEditParamsDraft`].
pub(super) fn edit_analysis_draft(spec: &AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut AnalysisKind)) {
    let mut next = spec.clone();
    mutate(&mut next.kind);
    intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(next) });
}

/// Declarative option item for [`FormCtx::radio_grid`].
pub(super) struct RadioItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub value: T,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
}

impl<'a, T> RadioItem<'a, T> {
    /// Construct an enabled radio option.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, value: T) -> Self {
        Self { widget_id: widget_id.into(), label: label.into(), value, enablement: ControlEnablement::enabled(), tooltip: None }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Declarative button item for [`FormCtx::segmented_row`].
pub(super) struct SegmentItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub value: T,
    pub selected: bool,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
}

impl<'a, T> SegmentItem<'a, T> {
    /// Construct an enabled segmented button option.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, value: T, selected: bool) -> Self {
        Self { widget_id: widget_id.into(), label: label.into(), value, selected, enablement: ControlEnablement::enabled(), tooltip: None }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Declarative checkbox item for [`FormCtx::check_list`].
pub(super) struct CheckItem<'a, T> {
    pub widget_id: Cow<'a, str>,
    pub label: Cow<'a, str>,
    pub checked: bool,
    pub tag: T,
    pub enablement: ControlEnablement,
    pub tooltip: Option<&'a str>,
}

impl<'a, T> CheckItem<'a, T> {
    /// Construct an enabled checkbox item.
    #[must_use]
    pub fn new(widget_id: impl Into<Cow<'a, str>>, label: impl Into<Cow<'a, str>>, checked: bool, tag: T) -> Self {
        Self { widget_id: widget_id.into(), label: label.into(), checked, tag, enablement: ControlEnablement::enabled(), tooltip: None }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Attach an explicit hover tooltip.
    #[must_use]
    pub fn with_tooltip(mut self, tooltip: &'a str) -> Self {
        self.tooltip = Some(tooltip);
        self
    }
}

/// Declarative validation bounds for [`FormCtx::f64_input`] and [`FormCtx::u32_input`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum NumericBounds {
    AnyFinite,
    NonNegative,
    StrictlyPositive,
    OpenRange(f64, f64),
    ClosedRange(f64, f64),
}

impl NumericBounds {
    /// Return `true` when `value` is finite and satisfies this bound.
    #[must_use]
    pub fn contains_f64(self, value: f64) -> bool {
        if !value.is_finite() {
            return false;
        }
        match self {
            Self::AnyFinite => true,
            Self::NonNegative => value >= 0.0,
            Self::StrictlyPositive => value > 0.0,
            Self::OpenRange(lo, hi) => value > lo && value < hi,
            Self::ClosedRange(lo, hi) => value >= lo && value <= hi,
        }
    }

    /// Validate a localized numeric draft string against `self` with a descriptive error message.
    pub fn validate_draft(self, raw: &str, locale_preset: &LocalePreset, label: &str) -> Result<f64, String> {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(format!("{label}: enter a finite number."));
        }
        let Some(parsed) = parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite()) else {
            return Err(format!("{label}: invalid number `{trimmed}`."));
        };
        if self.contains_f64(parsed) {
            return Ok(parsed);
        }
        match self {
            Self::AnyFinite => Ok(parsed),
            Self::NonNegative => Err(format!("{label}: value must be >= 0.")),
            Self::StrictlyPositive => Err(format!("{label}: value must be > 0.")),
            Self::OpenRange(lo, hi) => Err(format!("{label}: value must be strictly between {lo} and {hi}.")),
            Self::ClosedRange(lo, hi) => Err(format!("{label}: value must be between {lo} and {hi}.")),
        }
    }
}

/// Declarative configuration for a localized, self-recording numeric modal field.
pub(super) struct NumericFieldSpec<'a> {
    pub widget_id: &'a str,
    pub error_key: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub bounds: NumericBounds,
    pub invalid_message: Cow<'a, str>,
}

/// Declarative configuration for [`FormCtx::stepper_row`].
pub(super) struct StepperRowSpec<'a> {
    pub id_prefix: &'a str,
    pub label: &'a str,
    pub value_text: &'a str,
    pub enablement: ControlEnablement,
}

impl<'a> StepperRowSpec<'a> {
    /// Construct an enabled `- [value] +` stepper row spec.
    #[must_use]
    pub fn new(id_prefix: &'a str, label: &'a str, value_text: &'a str) -> Self {
        Self { id_prefix, label, value_text, enablement: ControlEnablement::enabled() }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }
}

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

    /// Construct a workspace/inspector [`FormCtx`] using [`ZLayer::Workspace`].
    #[must_use]
    pub fn workspace(ui: &'a mut Ui, tokens: &'a Tokens, meta: &'a mut FrameInspectMeta) -> Self {
        Self::new(ui, tokens, meta, ZLayer::Workspace)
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
        self.record_modal_ellipsized(resp, widget_id, role, label, command_id, value, enabled, disabled_reason, false);
    }

    /// Record an already-rendered modal widget response with explicit `ellipsized` metadata.
    #[allow(clippy::too_many_arguments)]
    pub fn record_modal_ellipsized(
        &mut self,
        resp: &Response,
        widget_id: &str,
        role: &str,
        label: &str,
        command_id: Option<&str>,
        value: Option<Value>,
        enabled: bool,
        disabled_reason: Option<&str>,
        ellipsized: bool,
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
                ellipsized,
                full_label: ellipsized.then_some(label),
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
        self.record_visible_ellipsized(resp, widget_id, role, label, command_id, value, enabled, disabled_reason, false);
    }

    /// Record an already-rendered widget response when visible within the viewport clip rect,
    /// preserving `ellipsized` / `full_label` metadata for elided labels.
    #[allow(clippy::too_many_arguments)]
    pub fn record_visible_ellipsized(
        &mut self,
        resp: &Response,
        widget_id: &str,
        role: &str,
        label: &str,
        command_id: Option<&str>,
        value: Option<Value>,
        enabled: bool,
        disabled_reason: Option<&str>,
        ellipsized: bool,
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
                ellipsized,
                full_label: ellipsized.then_some(label),
            },
        );
    }

    /// Record an already-rendered widget response when its interaction rect intersects `ui.clip_rect()`.
    #[allow(clippy::too_many_arguments)]
    pub fn record_if_visible(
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
        ui_kit::record_if_visible(
            self.ui,
            resp,
            self.meta,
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

    /// Render a token-styled [`ui_kit::modal_button`] with automatic `FrameInspectMeta` recording.
    pub fn modal_button(&mut self, spec: ModalButtonSpec<'_>) -> Response {
        ui_kit::modal_button(self.ui, self.meta, spec, self.tokens)
    }

    /// Render a token-styled [`ui_kit::modal_tab`] with automatic `FrameInspectMeta` recording.
    pub fn modal_tab(&mut self, widget_id: &str, label: &str, selected: bool) -> Response {
        ui_kit::modal_tab(self.ui, self.meta, widget_id, label, selected, self.tokens)
    }

    /// Render a self-recording modal checkbox row.
    pub fn modal_checkbox(&mut self, widget_id: &str, label: &str, checked: bool, enablement: &ControlEnablement) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: None },
        )
    }

    /// Render a self-recording modal checkbox row with an explicit domain hover tooltip (`R31.10`).
    pub fn modal_checkbox_with_tooltip(
        &mut self,
        widget_id: &str,
        label: &str,
        checked: bool,
        enablement: &ControlEnablement,
        tooltip: &str,
    ) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            ModalChoiceSpec { widget_id, label, checked, is_radio: false, enablement, tooltip: Some(tooltip) },
        )
    }

    /// Render a self-recording modal radio row.
    pub fn modal_radio(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: None },
        )
    }

    /// Render a self-recording modal radio row with an explicit domain hover tooltip (`R31.10`).
    pub fn modal_radio_with_tooltip(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement, tooltip: &str) -> bool {
        render_modal_choice_row(
            self.ui,
            self.tokens,
            self.meta,
            ModalChoiceSpec { widget_id, label, checked: selected, is_radio: true, enablement, tooltip: Some(tooltip) },
        )
    }

    /// Render a self-recording modal segmented button.
    pub fn modal_seg_btn(&mut self, widget_id: &str, label: &str, selected: bool, enablement: &ControlEnablement) -> bool {
        render_modal_seg_btn_inner(self.ui, self.tokens, self.meta, widget_id, label, selected, enablement, None)
    }

    /// Render a self-recording modal textbox row aligned to shared two-column lines (`V4.11`).
    #[allow(clippy::too_many_arguments)]
    pub fn modal_textbox_row(&mut self, intents: &mut PendingUiIntents, widget_id: &str, label: &str, hint: &str, draft: &mut String, width: f32) {
        let avail_w = self.ui.available_width();
        let row_h = self.tokens.metrics.min_hit_target_pt;
        self.ui.horizontal(|ui| {
            let te_id = egui::Id::unique(widget_id);
            if avail_w >= 260.0 {
                let gap = self.tokens.metrics.space_md;
                let label_w = (avail_w - width - gap).clamp_or_lo(80.0, 280.0);
                ui.allocate_ui_with_layout(Vec2::new(label_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |lbl_ui| {
                    lbl_ui.add(egui::Label::new(egui::RichText::new(label).color(self.tokens.text_primary)).truncate());
                });
            } else {
                ui.label(egui::RichText::new(label).color(self.tokens.text_primary));
            }
            let resp = ui_kit::input_border_scope(ui, self.tokens, |ui| {
                ui.add_sized(Vec2::new(width, 22.0), super::ui_kit::singleline_text_edit(draft).id(te_id).hint_text(hint))
            });
            if resp.changed() {
                intents.push(UiIntent::SetTextFieldBuffer { widget_id: widget_id.into(), text: draft.clone() });
            }
            ui_kit::record_widget(
                ui,
                self.meta,
                &resp,
                ui_kit::WidgetMetaSpec {
                    value: Some(json!(draft.as_str())),
                    ..ui_kit::WidgetMetaSpec::new(widget_id, "textbox", label, ZLayer::ModalDialog)
                },
            );
        });
    }

    /// Record a modal text input response via [`ui_kit::record_modal_input`].
    pub fn record_input(&mut self, resp: &Response, widget_id: &str, label: &str, text: &str, enabled: bool) {
        ui_kit::record_modal_input(self.ui, resp, self.meta, widget_id, label, text, enabled);
    }

    /// Record a modal static text response via [`ui_kit::record_modal_text`].
    pub fn record_text(&mut self, resp: &Response, widget_id: &str, text: &str) {
        ui_kit::record_modal_text(self.ui, resp, self.meta, widget_id, text);
    }

    /// Render prose text capped at [`ui_kit::PROSE_MAX_WIDTH_PT`] (`540 pt`, `V5.9`).
    pub fn wrapped_prose(&mut self, text: impl Into<egui::WidgetText>) -> Response {
        ui_kit::wrapped_prose(self.ui, text)
    }

    /// Render a self-recording clipped label via [`ui_kit::clipped_label`].
    pub fn clipped_label(&mut self, spec: ClippedLabelSpec<'_>) -> Option<Response> {
        ui_kit::clipped_label(self.ui, self.meta, spec)
    }

    /// Render a section title matching panel/modal section headings (`type.section`).
    pub fn section_title(&mut self, title: &str) {
        ui_kit::plain_clipped_label(
            self.ui,
            title,
            self.ui.available_width().max(40.0),
            18.0,
            super::fonts::section_heading_font_id(self.ui.ctx(), self.tokens),
            self.tokens.text_strong,
            false,
        );
    }

    /// Render a section title with a domain hover tooltip (`R31.10`).
    pub fn section_title_with_tooltip(&mut self, title: &str, tooltip: &str) {
        let mode = if self.z_layer == ZLayer::ModalDialog { TooltipMode::ModalAlwaysOpen } else { TooltipMode::Standard };
        ui_kit::plain_clipped_label_with_tooltip(
            self.ui,
            title,
            self.ui.available_width().max(40.0),
            18.0,
            super::fonts::section_heading_font_id(self.ui.ctx(), self.tokens),
            self.tokens.text_strong,
            false,
            Some(tooltip),
            mode,
        );
    }

    /// Render a full-width chevron disclosure header (`▸ Label` / `▾ Label`) for progressive
    /// disclosure inside modal dialogs with an explicit domain hover tooltip (`R31.10`), recording
    /// `FrameInspectMeta` with `expanded` and `modified` state. Returns `true` when clicked.
    pub fn modal_disclosure_with_tooltip(&mut self, widget_id: &str, label: &str, open: bool, modified_count: usize, tooltip: &str) -> bool {
        let tooltip = Some(tooltip);
        let m = self.tokens.metrics;
        self.ui.add_space(m.space_xs);
        let width = self.ui.available_width().max(48.0);
        let height = m.min_hit_target_pt;
        let (rect, resp) = self.ui.allocate_exact_size(Vec2::new(width, height), Sense::click());
        let display_label: Cow<'_, str> =
            if !open && modified_count > 0 { Cow::Owned(format!("{label} ({modified_count} modified)")) } else { Cow::Borrowed(label) };
        let mut ellipsized = false;
        if self.ui.is_rect_visible(rect) {
            ui_kit::paint_hline_snapped(self.ui.painter(), rect.left(), rect.right(), rect.top(), Stroke::new(m.stroke_thin_pt, self.tokens.divider));
            let high_contrast = matches!(self.tokens.mode, crate::theme::UiThemeMode::HighContrast);
            let fill = if resp.hovered() { self.tokens.hover_bg } else { egui::Color32::TRANSPARENT };
            let stroke = if high_contrast { Stroke::new(m.stroke_thin_pt, self.tokens.divider) } else { Stroke::NONE };
            ui_kit::paint_rect_snapped(self.ui.painter(), rect, CornerRadius::same(m.radius_md), fill, stroke, StrokeKind::Inside);
            if resp.has_focus() {
                ui_kit::paint_focus_ring_snapped(self.ui.painter(), rect, CornerRadius::same(m.radius_md), self.tokens);
            }

            let chev_cx = rect.left() + m.space_md;
            let chev_cy = rect.center().y;
            let chev_stroke = Stroke::new(m.stroke_thin_pt * 1.5, self.tokens.text_muted);
            if open {
                let p0 = Pos2::new(chev_cx - 3.5, chev_cy - 2.0);
                let p1 = Pos2::new(chev_cx, chev_cy + 2.0);
                let p2 = Pos2::new(chev_cx + 3.5, chev_cy - 2.0);
                self.ui.painter().line_segment([p0, p1], chev_stroke);
                self.ui.painter().line_segment([p1, p2], chev_stroke);
            } else {
                let p0 = Pos2::new(chev_cx - 2.0, chev_cy - 3.5);
                let p1 = Pos2::new(chev_cx + 2.0, chev_cy);
                let p2 = Pos2::new(chev_cx - 2.0, chev_cy + 3.5);
                self.ui.painter().line_segment([p0, p1], chev_stroke);
                self.ui.painter().line_segment([p1, p2], chev_stroke);
            }

            let fg = self.tokens.text_strong;
            let text_x = rect.left() + m.space_xl + m.space_xs;
            let max_w = (rect.right() - text_x - m.space_sm).max(16.0);
            let (galley, was_elided) =
                ui_kit::elided_galley(self.ui.painter(), &display_label, FontId::proportional(m.font_ui_body_pt), fg, max_w, false);
            ellipsized = was_elided;
            self.ui.painter().with_clip_rect(rect).galley(Pos2::new(text_x, rect.center().y - galley.size().y * 0.5), galley, fg);
        }

        let acc_lbl = display_label.to_string();
        resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::DisclosureTriangle, true, acc_lbl.clone()));
        self.ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(open));
        let tip = tooltip.map(str::trim).filter(|t| !t.is_empty());
        if tip.is_some() || ellipsized {
            let mut spec = ui_kit::TooltipSpec::new(&display_label);
            if let Some(body) = tip {
                spec = spec.with_summary(body);
            }
            let _ = ui_kit::show_tooltip_with_mode(&resp, self.tokens, spec, TooltipMode::ModalAlwaysOpen);
        }
        self.record_modal_ellipsized(
            &resp,
            widget_id,
            "button",
            &display_label,
            None,
            Some(json!({ "expanded": open, "modified": modified_count })),
            true,
            None,
            ellipsized,
        );
        resp.clicked()
    }

    /// Render a wrapped grid of self-recording modal radio options, returning the clicked item's value.
    pub fn radio_grid<'b, T>(&mut self, items: impl IntoIterator<Item = RadioItem<'b, T>>, is_selected: impl Fn(&T) -> bool) -> Option<T> {
        let mut picked = None;
        self.horizontal_wrapped(|form| {
            for item in items {
                let active = is_selected(&item.value);
                let clicked = match item.tooltip {
                    Some(tip) => render_modal_choice_row(
                        form.ui,
                        form.tokens,
                        form.meta,
                        ModalChoiceSpec {
                            widget_id: &item.widget_id,
                            label: &item.label,
                            checked: active,
                            is_radio: true,
                            enablement: &item.enablement,
                            tooltip: Some(tip),
                        },
                    ),
                    None => form.modal_radio(&item.widget_id, &item.label, active, &item.enablement),
                };
                if clicked {
                    picked = Some(item.value);
                }
            }
        });
        picked
    }

    /// Render a wrapped row of self-recording modal segmented buttons, returning the clicked item's value.
    pub fn segmented_row<'b, T>(&mut self, items: impl IntoIterator<Item = SegmentItem<'b, T>>) -> Option<T> {
        let mut picked = None;
        self.horizontal_wrapped(|form| {
            for item in items {
                let clicked = match item.tooltip {
                    Some(tip) => render_modal_seg_btn_inner(
                        form.ui,
                        form.tokens,
                        form.meta,
                        &item.widget_id,
                        &item.label,
                        item.selected,
                        &item.enablement,
                        Some(tip),
                    ),
                    None => form.modal_seg_btn(&item.widget_id, &item.label, item.selected, &item.enablement),
                };
                if clicked {
                    picked = Some(item.value);
                }
            }
        });
        picked
    }

    /// Render a wrapped list of self-recording modal checkboxes, invoking `on_toggle` for each clicked item.
    pub fn check_list<'b, T>(&mut self, items: impl IntoIterator<Item = CheckItem<'b, T>>, mut on_toggle: impl FnMut(T)) {
        self.horizontal_wrapped(|form| {
            for item in items {
                let clicked = match item.tooltip {
                    Some(tip) => render_modal_choice_row(
                        form.ui,
                        form.tokens,
                        form.meta,
                        ModalChoiceSpec {
                            widget_id: &item.widget_id,
                            label: &item.label,
                            checked: item.checked,
                            is_radio: false,
                            enablement: &item.enablement,
                            tooltip: Some(tip),
                        },
                    ),
                    None => form.modal_checkbox(&item.widget_id, &item.label, item.checked, &item.enablement),
                };
                if clicked {
                    on_toggle(item.tag);
                }
            }
        });
    }

    /// Render a self-recording modal `- [value] +` stepper row, returning `-1`, `0`, or `+1`.
    pub fn stepper_row(&mut self, spec: StepperRowSpec<'_>) -> i8 {
        let enabled = spec.enablement.enabled;
        let mut delta: i8 = 0;
        let avail_w = self.ui.available_width();
        let row_h = self.tokens.metrics.min_hit_target_pt;
        self.horizontal(|row| {
            row.ui.spacing_mut().item_spacing.x = 4.0;
            let text_col = if enabled { row.tokens.text_strong } else { row.tokens.text_disabled };
            let val_font = FontId::monospace(row.tokens.metrics.font_ui_small_pt);
            let natural_galley = row.ui.painter().layout_no_wrap(spec.value_text.to_owned(), val_font.clone(), text_col);
            let val_w = (natural_galley.size().x + 12.0).clamp_or_lo(42.0, 96.0);
            let controls_w = val_w + 72.0;
            let gap = row.tokens.metrics.space_md;
            let lbl_w = if avail_w >= 260.0 {
                (avail_w - controls_w - gap).clamp_or_lo(80.0, 280.0)
            } else {
                (row.ui.available_width() - controls_w).max(60.0)
            };
            let z_layer = row.z_layer;
            let tokens = row.tokens;
            let meta = &mut *row.meta;
            row.ui.allocate_ui_with_layout(Vec2::new(lbl_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |sub_ui| {
                let _ = ui_kit::clipped_label(
                    sub_ui,
                    meta,
                    ClippedLabelSpec {
                        widget_id: &format!("{}.label", spec.id_prefix),
                        role: "label",
                        text: spec.label,
                        max_w: sub_ui.available_width().max(24.0),
                        fixed_width: false,
                        min_h: 18.0,
                        font: FontId::proportional(tokens.metrics.font_ui_body_pt),
                        color: if enabled { tokens.text_primary } else { tokens.text_disabled },
                        z_layer,
                        tooltip: spec.enablement.disabled_reason.as_deref(),
                        record_meta: false,
                        record_value: true,
                        skip_offscreen: false,
                    },
                );
            });
            if row.modal_seg_btn(&format!("{}.dec", spec.id_prefix), "-", false, &spec.enablement) {
                delta = -1;
            }
            let (val_rect, val_resp) = row.ui.allocate_exact_size(Vec2::new(val_w, row_h), Sense::hover());
            let val_border = if enabled { row.tokens.input_border } else { row.tokens.divider };
            ui_kit::paint_rect_snapped(
                row.ui.painter(),
                val_rect,
                CornerRadius::same(row.tokens.metrics.radius_md),
                row.tokens.input_bg,
                Stroke::new(row.tokens.metrics.stroke_thin_pt, val_border),
                StrokeKind::Inside,
            );
            let (galley, ellipsized) = ui_kit::elided_galley(row.ui.painter(), spec.value_text, val_font, text_col, (val_w - 6.0).max(16.0), true);
            let text_pos = Pos2::new(val_rect.center().x - galley.size().x * 0.5, ui_kit::centered_singleline_text_y(val_rect, &galley));
            row.ui.painter().with_clip_rect(val_rect.shrink(2.0)).galley(text_pos, galley, text_col);
            let val_name = format!("{}: {}", spec.label, spec.value_text);
            val_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, enabled, val_name.clone()));
            let val_resp = if let Some(reason) = spec.enablement.disabled_reason.as_deref() {
                val_resp.on_hover_text(reason)
            } else if ellipsized {
                val_resp.on_hover_text(spec.value_text)
            } else {
                val_resp
            };
            ui_kit::record_widget(
                row.ui,
                row.meta,
                &val_resp,
                ui_kit::WidgetMetaSpec {
                    value: Some(json!(spec.value_text)),
                    enabled,
                    disabled_reason: spec.enablement.disabled_reason.as_deref(),
                    ellipsized,
                    full_label: ellipsized.then_some(spec.value_text),
                    ..ui_kit::WidgetMetaSpec::new(&format!("{}.val", spec.id_prefix), "textbox", spec.label, row.z_layer)
                },
            );
            if row.modal_seg_btn(&format!("{}.inc", spec.id_prefix), "+", false, &spec.enablement) {
                delta = 1;
            }
        });
        delta
    }

    /// Render a labeled, localized `f64` text input with temp-draft persistence, bounds validation,
    /// `numeric_field_errors` management, and `FrameInspectMeta` recording.
    ///
    /// Returns `Some(parsed)` when the user edited the field to a valid finite value within `spec.bounds`.
    pub fn f64_input(
        &mut self,
        spec: NumericFieldSpec<'_>,
        current_value: f64,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<f64> {
        self.f64_input_with_formatter(spec, current_value, locale_preset, numeric_field_errors, format_localized_draft_f64)
    }

    /// Variant of [`FormCtx::f64_input`] accepting a custom canonical formatter (for example,
    /// scientific-notation preservation on JZS Cauchy prior scale `r`).
    pub fn f64_input_with_formatter(
        &mut self,
        spec: NumericFieldSpec<'_>,
        current_value: f64,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
        format_canonical: fn(f64, &LocalePreset) -> String,
    ) -> Option<f64> {
        let canonical = format_canonical(current_value, locale_preset);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(spec.draft_id)).unwrap_or_else(|| canonical.clone());
        if !spec.label.is_empty() {
            self.ui.label(spec.label);
        }
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(spec.width_pt, 22.0), ui_kit::singleline_text_edit(&mut draft).id(spec.draft_id))
        });
        self.record_visible(&resp, spec.widget_id, "textbox", spec.label, None, Some(json!(draft)), true, None);
        let mut accepted = None;
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(spec.draft_id, draft.clone()));
            if let Some(parsed) = parse_localized_number_input(&draft, locale_preset).filter(|&v| spec.bounds.contains_f64(v)) {
                numeric_field_errors.remove(spec.error_key);
                accepted = Some(parsed);
            } else {
                numeric_field_errors.insert(String::from(spec.error_key), spec.invalid_message.into_owned());
            }
        } else if !resp.has_focus() && !numeric_field_errors.contains_key(spec.error_key) && draft != canonical {
            self.ui.ctx().data_mut(|d| d.insert_temp(spec.draft_id, canonical));
        }
        accepted
    }

    /// Render a labeled, localized `f64` text input whose validation uses [`NumericBounds::validate_draft`]
    /// on change, focus, and idle sync (for multi-bound fields in `stats_modals`).
    #[allow(clippy::too_many_arguments)]
    pub fn f64_input_validated(
        &mut self,
        widget_id: &str,
        draft_id: Id,
        label: &str,
        width_pt: f32,
        height_pt: f32,
        current_value: f64,
        bounds: NumericBounds,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<f64> {
        let canonical = format_localized_draft_f64(current_value, locale_preset);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let mut updated = None;
        let err_label = if label.is_empty() { widget_id } else { label };
        if !label.is_empty() {
            self.ui.label(label);
        }
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, height_pt), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        self.record_visible(&resp, widget_id, "textbox", label, None, Some(json!(draft)), true, None);
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            match bounds.validate_draft(&draft, locale_preset, err_label) {
                Ok(parsed) => {
                    numeric_field_errors.remove(widget_id);
                    updated = Some(parsed);
                }
                Err(err) => {
                    numeric_field_errors.insert(widget_id.to_owned(), err);
                }
            }
        } else if resp.has_focus() || resp.lost_focus() {
            match bounds.validate_draft(&draft, locale_preset, err_label) {
                Ok(parsed) => {
                    numeric_field_errors.remove(widget_id);
                    if (parsed - current_value).abs() > 1e-12 {
                        updated = Some(parsed);
                    }
                }
                Err(err) => {
                    numeric_field_errors.insert(widget_id.to_owned(), err);
                }
            }
        } else if let Err(err) = bounds.validate_draft(&draft, locale_preset, err_label) {
            numeric_field_errors.insert(widget_id.to_owned(), err);
        } else {
            numeric_field_errors.remove(widget_id);
            if draft != canonical {
                self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
            }
        }
        updated
    }

    /// Render a labeled, localized `f64` draft textbox for paired cross-field validation (such as
    /// TOST lower/upper bounds), managing temp-draft storage and canonical sync when `!has_error`.
    #[allow(clippy::too_many_arguments)]
    pub fn f64_draft_textbox(
        &mut self,
        widget_id: &str,
        draft_id: Id,
        label: &str,
        width_pt: f32,
        current_value: f64,
        locale_preset: &LocalePreset,
        has_error: bool,
    ) -> (String, bool) {
        let canonical = format_localized_draft_f64(current_value, locale_preset);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        if !label.is_empty() {
            self.ui.label(label);
        }
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, 22.0), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        self.record_visible(&resp, widget_id, "textbox", label, None, Some(json!(draft)), true, None);
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            return (draft, true);
        }
        if !resp.has_focus() && !has_error && draft != canonical {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical.clone()));
            draft = canonical;
        }
        (draft, false)
    }

    /// Render an optional localized `f64` text input (`empty => Some(None)`, valid finite =>
    /// `Some(Some(v))`, invalid non-empty => records error in `numeric_field_errors`) (`CB-395`, `CB-498`).
    #[allow(clippy::too_many_arguments)]
    pub fn optional_f64_input(
        &mut self,
        widget_id: &str,
        error_key: &str,
        draft_id: Id,
        label: &str,
        hint: &str,
        width_pt: f32,
        current_value: Option<f64>,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<Option<f64>> {
        let canonical = current_value.map_or_else(String::new, |v| format_localized_draft_f64(v, locale_preset));
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let mut updated = None;
        let err_label = if label.is_empty() { widget_id } else { label };
        if !label.is_empty() {
            self.ui.label(label);
        }
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add(ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(hint).desired_width(width_pt))
        });
        self.record_visible(&resp, widget_id, "textbox", label, None, Some(json!(draft)), true, None);
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            let trimmed = draft.trim();
            if trimmed.is_empty() {
                numeric_field_errors.remove(error_key);
                updated = Some(None);
            } else if let Some(parsed) = parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite()) {
                numeric_field_errors.remove(error_key);
                updated = Some(Some(parsed));
            } else {
                numeric_field_errors.insert(error_key.to_owned(), format!("{err_label}: invalid number `{trimmed}`."));
            }
        } else if !resp.has_focus() && !numeric_field_errors.contains_key(error_key) && draft != canonical {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
        }
        updated
    }

    /// Render an optional `u64` integer text input (`empty => Some(None)`, valid `u64` =>
    /// `Some(Some(v))`, invalid => records `invalid_message` in `numeric_field_errors`) (`CB-498`).
    #[allow(clippy::too_many_arguments)]
    pub fn optional_u64_input(
        &mut self,
        widget_id: &str,
        error_key: &str,
        draft_id: Id,
        label: &str,
        width_pt: f32,
        current_value: Option<u64>,
        invalid_message: &str,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<Option<u64>> {
        let canonical = current_value.map_or_else(String::new, |v| format!("{v}"));
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        if !label.is_empty() {
            self.ui.label(label);
        }
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, 22.0), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        self.record_visible(&resp, widget_id, "textbox", label, None, Some(json!(draft)), true, None);
        let mut accepted = None;
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            let trimmed = draft.trim();
            if trimmed.is_empty() {
                numeric_field_errors.remove(error_key);
                accepted = Some(None);
            } else if let Ok(parsed) = trimmed.parse::<u64>() {
                numeric_field_errors.remove(error_key);
                accepted = Some(Some(parsed));
            } else {
                numeric_field_errors.insert(String::from(error_key), String::from(invalid_message));
            }
        } else if !resp.has_focus() && !numeric_field_errors.contains_key(error_key) && draft != canonical {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
        }
        accepted
    }

    /// Render a labeled `u32` integer text input bounded to `min..=max` with temp-draft persistence,
    /// `numeric_field_errors` management, and `FrameInspectMeta` recording.
    #[allow(clippy::too_many_arguments)]
    pub fn u32_input(
        &mut self,
        widget_id: &str,
        error_key: &str,
        draft_id: Id,
        label: &str,
        width_pt: f32,
        current_value: u32,
        min: u32,
        max: u32,
        invalid_message: &str,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<u32> {
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| format!("{current_value}"));
        self.ui.label(label);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, 22.0), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        self.record_visible(&resp, widget_id, "textbox", label, None, Some(json!(draft)), true, None);
        let mut accepted = None;
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            if let Ok(parsed) = draft.trim().parse::<u32>()
                && (min..=max).contains(&parsed)
            {
                numeric_field_errors.remove(error_key);
                accepted = Some(parsed);
            } else {
                numeric_field_errors.insert(String::from(error_key), String::from(invalid_message));
            }
        } else if !resp.has_focus() && !numeric_field_errors.contains_key(error_key) {
            let canonical = format!("{current_value}");
            if draft != canonical {
                self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
            }
        }
        accepted
    }

    /// Render an inline validation alert label with a one-click Copy icon button and record it with `"alert"` metadata.
    pub fn inline_field_error(&mut self, widget_id: &str, message: &str) {
        let copy_tip = crate::i18n::tr(self.tokens.locale, "status.copy_message");
        let resp = self.ui.add(egui::Label::new(egui::RichText::new(message).small().color(self.tokens.error)).wrap().selectable(true));
        self.record_visible(&resp, widget_id, "alert", message, None, None, true, None);
        let copy_resp = ui_kit::icon_button(self.ui, super::icons::IconId::Copy, copy_tip, false, self.tokens.metrics.min_hit_target_pt);
        let copy_wid = format!("{widget_id}.copy");
        self.record_visible(&copy_resp, &copy_wid, "button", copy_tip, None, None, true, None);
        if copy_resp.clicked() {
            self.ui.ctx().copy_text(message.to_owned());
        }
    }

    /// Render a self-recording workspace switch row with standard modal-active disabled reason.
    pub fn workspace_switch_row(&mut self, widget_id: &str, label: &str, checked: bool, tooltip: Option<&str>, enabled: bool) -> bool {
        let disabled_reason = (!enabled).then_some(crate::i18n::tr(self.tokens.locale, "studio.disabled.modal_dialog_active"));
        ui_kit::switch_row(
            self.ui,
            self.tokens,
            self.meta,
            SwitchRowSpec {
                widget_id,
                label,
                checked,
                tooltip,
                enabled,
                disabled_reason,
                font_size: self.tokens.metrics.font_ui_body_pt,
                row_height: self.tokens.metrics.min_hit_target_pt,
                z_layer: self.z_layer,
                value: Value::Bool(checked),
                tooltip_mode: TooltipMode::Standard,
            },
        )
    }

    /// Render a self-recording workspace checkbox row with standard modal-active disabled reason.
    pub fn workspace_checkbox_row(&mut self, widget_id: &str, label: &str, checked: bool, enabled: bool) -> bool {
        let disabled_reason = (!enabled).then_some(crate::i18n::tr(self.tokens.locale, "studio.disabled.modal_dialog_active"));
        ui_kit::choice_row(
            self.ui,
            self.tokens,
            self.meta,
            ChoiceRowSpec {
                widget_id,
                label,
                checked,
                is_radio: false,
                enabled,
                disabled_reason,
                font_size: self.tokens.metrics.font_ui_body_pt,
                row_height: self.tokens.metrics.min_hit_target_pt,
                z_layer: self.z_layer,
                value: Value::Bool(checked),
                tooltip_mode: TooltipMode::Standard,
            },
        )
    }
}

/// Private configuration for [`render_modal_choice_row`].
struct ModalChoiceSpec<'a> {
    widget_id: &'a str,
    label: &'a str,
    checked: bool,
    is_radio: bool,
    enablement: &'a ControlEnablement,
    tooltip: Option<&'a str>,
}

/// Render a self-recording modal checkbox or radio row (private to [`FormCtx`]).
fn render_modal_choice_row(ui: &mut Ui, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: ModalChoiceSpec<'_>) -> bool {
    ui_kit::choice_row_with_tooltip(
        ui,
        tokens,
        meta,
        ChoiceRowSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            checked: spec.checked,
            is_radio: spec.is_radio,
            enabled: spec.enablement.enabled,
            disabled_reason: spec.enablement.disabled_reason.as_deref(),
            font_size: tokens.metrics.font_ui_body_pt,
            row_height: tokens.metrics.min_hit_target_pt,
            z_layer: ZLayer::ModalDialog,
            value: json!(spec.checked),
            tooltip_mode: TooltipMode::ModalAlwaysOpen,
        },
        spec.tooltip,
    )
}

/// Render a self-recording modal segmented button (private to [`FormCtx`]).
#[allow(clippy::too_many_arguments)]
fn render_modal_seg_btn_inner(
    ui: &mut Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    widget_id: &str,
    label: &str,
    selected: bool,
    enablement: &ControlEnablement,
    tooltip: Option<&str>,
) -> bool {
    let max_w = (ui.available_width() - 2.0).max(32.0);
    let role = if selected { ui_kit::ButtonRole::Toggle } else { ui_kit::ButtonRole::Secondary };
    let (_, clicked) = ui_kit::button(
        ui,
        tokens,
        Some(meta),
        role,
        ButtonSpec {
            widget_id,
            a11y_selectable: true,
            tooltip,
            width: ButtonWidth::FitText { min_w: 24.0, max_w, pad_x: 14.0 },
            height: tokens.metrics.min_hit_target_pt,
            font_size: 11.5,
            radius: Some(tokens.metrics.radius_md),
            selected,
            enabled: enablement.enabled,
            value: Some(json!(selected)),
            disabled_reason: enablement.disabled_reason.as_deref(),
            z_layer: ZLayer::ModalDialog,
            skip_offscreen: true,
            tooltip_mode: TooltipMode::ModalAlwaysOpen,
            domain_help: true,
            ..ButtonSpec::new(label)
        },
    );
    clicked
}

#[cfg(test)]
mod tests {
    use super::NumericBounds;

    #[test]
    fn numeric_bounds_reject_non_finite_and_out_of_range_values() {
        assert!(NumericBounds::AnyFinite.contains_f64(0.0));
        assert!(NumericBounds::AnyFinite.contains_f64(-42.5));
        assert!(!NumericBounds::AnyFinite.contains_f64(f64::NAN));
        assert!(!NumericBounds::AnyFinite.contains_f64(f64::INFINITY));

        assert!(NumericBounds::StrictlyPositive.contains_f64(1e-12));
        assert!(!NumericBounds::StrictlyPositive.contains_f64(0.0));
        assert!(!NumericBounds::StrictlyPositive.contains_f64(-1.0));
    }
}
