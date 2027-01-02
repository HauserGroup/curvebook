//! Scoped self-recording form context (`FormCtx`) for `egui_shell` modals and inspectors (`R16.23`).
//!
//! Bundles `&mut egui::Ui`, `&Tokens`, `&mut FrameInspectMeta`, and `ZLayer` so screens can render
//! token-backed controls and record exact `FrameInspectMeta` entries without repeating manual
//! `FrameInspectEntryInput` boilerplate across nested layouts.

mod choices;

use std::borrow::Cow;
use std::collections::BTreeMap;

use curvebook_doc::{AnalysisKind, AnalysisSpec};
use curvebook_math::SafeClamp;
use egui::{CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Response, Sense, Stroke, StrokeKind, Ui, Vec2};
use serde_json::{Value, json};

use crate::egui_shell::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
pub use crate::egui_shell::ui_kit::ModalButtonSpec;
use crate::egui_shell::ui_kit::{self, ChoiceRowSpec, ClippedLabelSpec, SwitchRowSpec, TooltipMode, TooltipSpec};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};
use crate::grid_view::{format_localized_draft_f64, parse_localized_number_input};
use crate::i18n::{LocalePreset, tr};
use crate::inspect::ZLayer;
use crate::modal_predicates::ControlEnablement;

pub(super) use choices::{CheckItem, DropdownItem, RadioItem, SegmentItem};
#[cfg(test)]
#[allow(unused_imports)]
pub(super) use choices::{ChoiceGroupLayout, MAX_INLINE_CHOICE_OPTIONS, MAX_SEGMENTED_OPTIONS, resolve_choice_group_layout};

/// Clone `spec`, mutate its [`AnalysisKind`], and enqueue [`UiIntent::SetEditParamsDraft`].
pub(super) fn edit_analysis_draft(spec: &AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut AnalysisKind)) {
    let mut next = spec.clone();
    mutate(&mut next.kind);
    intents.push(UiIntent::SetEditParamsDraft { spec: Box::new(next) });
}

/// Declarative validation bounds for [`FormCtx::f64_input`] and [`FormCtx::u32_input`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum NumericBounds {
    AnyFinite,
    NonNegative,
    StrictlyPositive,
    OpenRange(f64, f64),
    HalfOpenRange(f64, f64),
    /// `lo < value <= hi`.
    LeftOpenRange(f64, f64),
    ClosedRange(f64, f64),
}

fn clean_validation_field_label(label: &str) -> &str {
    label.trim().trim_end_matches([':', '：', ' '])
}

pub(crate) fn attach_text_input_a11y(ui: &Ui, resp: &Response, label_id: Option<Id>, fallback_label: &str) {
    if let Some(lid) = label_id {
        let _ = resp.clone().labelled_by(lid);
        return;
    }
    let clean = clean_validation_field_label(fallback_label);
    if !clean.is_empty() {
        let owned = clean.to_owned();
        ui.ctx().accesskit_node_builder(resp.id, |node| node.set_label(owned));
    }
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
            Self::HalfOpenRange(lo, hi) => value >= lo && value < hi,
            Self::LeftOpenRange(lo, hi) => value > lo && value <= hi,
            Self::ClosedRange(lo, hi) => value >= lo && value <= hi,
        }
    }

    /// Validate a localized numeric draft string against `self` with a localized, descriptive error message.
    ///
    /// Never leaks raw internal `widget_id` strings (`I6.8`) and formats numeric bounds with
    /// `locale_preset` (`I6.10`).
    pub fn validate_draft(self, raw: &str, locale_preset: &LocalePreset, label: &str) -> Result<f64, String> {
        let clean_label = clean_validation_field_label(label);
        let with_label = |body: String| {
            if clean_label.is_empty() { body } else { format!("{clean_label}: {body}") }
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return Err(with_label(tr(&locale_preset.locale, "numeric_error.empty").to_owned()));
        }
        let Some(parsed) = parse_localized_number_input(trimmed, locale_preset).filter(|v| v.is_finite()) else {
            return Err(with_label(tr(&locale_preset.locale, "numeric_error.invalid").replace("{value}", trimmed)));
        };
        if self.contains_f64(parsed) {
            return Ok(parsed);
        }
        Err(self.range_message(locale_preset, clean_label))
    }

    /// Localized statement of the values this bound accepts, prefixed with `label` when it is not blank.
    pub fn range_message(self, locale_preset: &LocalePreset, label: &str) -> String {
        let locale = &locale_preset.locale;
        let with_limits = |key: &str, lo: f64, hi: f64| {
            tr(locale, key)
                .replace("{lo}", &format_localized_draft_f64(lo, locale_preset))
                .replace("{hi}", &format_localized_draft_f64(hi, locale_preset))
        };
        let body = match self {
            Self::AnyFinite => tr(locale, "numeric_error.empty").to_owned(),
            Self::NonNegative => tr(locale, "numeric_error.non_negative").to_owned(),
            Self::StrictlyPositive => tr(locale, "numeric_error.positive").to_owned(),
            Self::OpenRange(lo, hi) => with_limits("numeric_error.open_range", lo, hi),
            Self::HalfOpenRange(lo, hi) => with_limits("numeric_error.half_open_range", lo, hi),
            Self::LeftOpenRange(lo, hi) => with_limits("numeric_error.left_open_range", lo, hi),
            Self::ClosedRange(lo, hi) => with_limits("numeric_error.closed_range", lo, hi),
        };
        if label.is_empty() { body } else { format!("{label}: {body}") }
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
    pub label_width: Option<f32>,
}

impl<'a> StepperRowSpec<'a> {
    /// Construct an enabled `- [value] +` stepper row spec.
    #[must_use]
    pub fn new(id_prefix: &'a str, label: &'a str, value_text: &'a str) -> Self {
        Self { id_prefix, label, value_text, enablement: ControlEnablement::enabled(), label_width: None }
    }

    /// Override the default enabled state with an explicit [`ControlEnablement`].
    #[must_use]
    pub fn with_enablement(mut self, enablement: ControlEnablement) -> Self {
        self.enablement = enablement;
        self
    }

    /// Align the stepper's leading edge to an explicit two-column rail width (`V4.11`).
    #[must_use]
    pub fn with_label_width(mut self, width: f32) -> Self {
        self.label_width = Some(width);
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

/// Parameter bundle for [`FormCtx::modal_textbox_row`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct ModalTextboxSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub hint: &'a str,
    pub width: f32,
}

/// Parameter bundle for [`FormCtx::f64_input_validated`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct ValidatedF64Spec<'a> {
    pub widget_id: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub height_pt: f32,
    pub current_value: f64,
    pub bounds: NumericBounds,
}

/// Parameter bundle for [`FormCtx::f64_draft_textbox`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct DraftF64Spec<'a> {
    pub widget_id: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub current_value: f64,
}

/// Parameter bundle for [`FormCtx::optional_f64_input`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct OptionalF64Spec<'a> {
    pub widget_id: &'a str,
    pub error_key: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub hint: &'a str,
    pub width_pt: f32,
    pub current_value: Option<f64>,
}

/// Parameter bundle for [`FormCtx::optional_u64_input`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct OptionalU64Spec<'a> {
    pub widget_id: &'a str,
    pub error_key: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub current_value: Option<u64>,
    pub invalid_message: &'a str,
}

/// Parameter bundle for [`FormCtx::u32_input`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct U32InputSpec<'a> {
    pub widget_id: &'a str,
    pub error_key: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub current_value: u32,
    pub min: u32,
    pub max: u32,
    pub invalid_message: &'a str,
}

/// Parameter bundle for [`FormCtx::u64_input`].
#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell) struct U64InputSpec<'a> {
    pub widget_id: &'a str,
    pub error_key: &'a str,
    pub draft_id: Id,
    pub label: &'a str,
    pub width_pt: f32,
    pub current_value: u64,
    pub min: u64,
    pub max: u64,
    pub invalid_message: &'a str,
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

    /// Record an already-rendered modal widget response using a [`FrameInspectEntryInput`].
    pub fn record_modal_entry(&mut self, resp: &Response, mut input: FrameInspectEntryInput<'_>) {
        input.z_layer = self.z_layer;
        self.meta.record_modal_response(self.ui, resp, input);
    }

    /// Record an already-rendered widget response directly via `FrameInspectMeta::record_response`
    /// using the current `ui.clip_rect()`.
    pub fn record_response(&mut self, resp: &Response, mut input: FrameInspectEntryInput<'_>) {
        input.z_layer = self.z_layer;
        self.meta.record_response(self.ui, resp, input);
    }

    /// Record an already-rendered widget response only when visible within the viewport clip rect.
    pub fn record_visible(&mut self, resp: &Response, mut input: FrameInspectEntryInput<'_>) {
        input.z_layer = self.z_layer;
        ui_kit::record_visible_viewport(self.ui, self.meta, resp, input);
    }

    /// Record an already-rendered widget response when its interaction rect intersects `ui.clip_rect()`.
    pub fn record_if_visible(&mut self, resp: &Response, mut input: FrameInspectEntryInput<'_>) {
        input.z_layer = self.z_layer;
        ui_kit::record_if_visible(self.ui, resp, self.meta, input);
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

    /// Render a self-recording modal textbox row aligned to shared two-column lines (`V4.11`).
    pub fn modal_textbox_row(&mut self, intents: &mut PendingUiIntents, spec: ModalTextboxSpec<'_>, draft: &mut String) -> Response {
        let ModalTextboxSpec { widget_id, label, hint, width } = spec;
        let avail_w = self.ui.available_width();
        let row_h = self.tokens.metrics.min_hit_target_pt;
        let tip_mode = self.tooltip_mode();
        let z_layer = self.z_layer;
        self.ui
            .horizontal(|ui| {
                let te_id = egui::Id::unique(widget_id);
                let lbl_id = if avail_w >= 260.0 {
                    let gap = self.tokens.metrics.space_md;
                    let label_w = (avail_w - width - gap).clamp_or_lo(80.0, 280.0);
                    let font = FontId::proportional(self.tokens.metrics.font_ui_body_pt);
                    let fg = self.tokens.text_primary;
                    let (galley, ellipsized) = ui_kit::elided_galley(ui.painter(), label, font, fg, label_w, false);
                    let (lbl_rect, lbl_resp) = ui.allocate_exact_size(Vec2::new(label_w, row_h), ui_kit::static_text_sense(ui).union(Sense::hover()));
                    let text_pos = Pos2::new(lbl_rect.left(), ui_kit::centered_singleline_text_y(ui.painter(), lbl_rect, &galley));
                    ui_kit::paint_static_text(ui, &lbl_resp, text_pos, galley, fg);
                    let a11y_lbl = label.to_owned();
                    lbl_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y_lbl.clone()));
                    if ellipsized && !label.trim().is_empty() {
                        let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, self.tokens, TooltipSpec::new(label), tip_mode);
                    }
                    (!label.trim().is_empty()).then_some(lbl_resp.id)
                } else {
                    let lbl_resp = ui.add(egui::Label::new(egui::RichText::new(label).color(self.tokens.text_primary)).wrap());
                    (!label.trim().is_empty()).then_some(lbl_resp.id)
                };
                let resp = ui_kit::input_border_scope(ui, self.tokens, |ui| {
                    ui.add_sized(Vec2::new(width, row_h), super::ui_kit::singleline_text_edit(draft).id(te_id).hint_text(hint))
                });
                attach_text_input_a11y(ui, &resp, lbl_id, if label.trim().is_empty() { hint } else { label });
                if resp.changed() {
                    intents.push(UiIntent::SetTextFieldBuffer { widget_id: widget_id.into(), text: draft.clone() });
                }
                ui_kit::record_widget(
                    ui,
                    self.meta,
                    &resp,
                    ui_kit::WidgetMetaSpec {
                        value: Some(json!(draft.as_str())),
                        ..ui_kit::WidgetMetaSpec::new(widget_id, "textbox", label, z_layer)
                    },
                );
                resp
            })
            .inner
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
        let mode = self.tooltip_mode();
        ui_kit::plain_clipped_label_with_tooltip(
            self.ui,
            ui_kit::PlainClippedLabelSpec {
                text: title,
                max_w: self.ui.available_width().max(40.0),
                min_h: 18.0,
                font: super::fonts::section_heading_font_id(self.ui.ctx(), self.tokens),
                color: self.tokens.text_strong,
                skip_offscreen: false,
                tooltip: Some(tooltip),
                tooltip_mode: mode,
            },
        );
    }

    /// Tooltip popup mode matching this form context's Z-layer.
    #[must_use]
    pub(crate) const fn tooltip_mode(&self) -> TooltipMode {
        if matches!(self.z_layer, ZLayer::ModalDialog) { TooltipMode::ModalAlwaysOpen } else { TooltipMode::Standard }
    }

    /// Render a label with a domain hover tooltip, trimming trailing colons from the tooltip title.
    pub fn label_with_tooltip(&mut self, label: &str, tooltip: &str) {
        let resp = self.ui.add(egui::Label::new(label).sense(egui::Sense::hover()));
        let title = label.trim_end_matches([':', '：', ' ']);
        let _ = ui_kit::show_tooltip_with_mode(&resp, self.tokens, TooltipSpec::new(title).with_summary(tooltip), self.tooltip_mode());
    }

    /// Render a strong label with a domain hover tooltip, trimming trailing colons from the tooltip title.
    pub fn strong_label_with_tooltip(&mut self, label: &str, tooltip: &str) {
        let font = super::fonts::section_heading_font_id(self.ui.ctx(), self.tokens);
        let resp = self.ui.add(egui::Label::new(egui::RichText::new(label).font(font).color(self.tokens.text_strong)).sense(egui::Sense::hover()));
        let title = label.trim_end_matches([':', '：', ' ']);
        let _ = ui_kit::show_tooltip_with_mode(&resp, self.tokens, TooltipSpec::new(title).with_summary(tooltip), self.tooltip_mode());
    }

    /// Attach a summary tooltip to an enabled control response using this context's tooltip mode.
    #[must_use]
    pub fn attach_button_tooltip(&self, resp: egui::Response, label: &str, enabled: bool, tooltip: &str) -> egui::Response {
        if enabled && !tooltip.trim().is_empty() {
            ui_kit::show_tooltip_with_mode(&resp, self.tokens, TooltipSpec::new(label).with_summary(tooltip), self.tooltip_mode())
        } else {
            resp
        }
    }

    /// Render a self-recording modal button with a summary tooltip attached when enabled.
    pub fn modal_button_with_tooltip(&mut self, spec: ModalButtonSpec<'_>, tooltip: &str) -> Response {
        let (label, enabled) = (spec.label, spec.enabled);
        let resp = self.modal_button(spec);
        self.attach_button_tooltip(resp, label, enabled, tooltip)
    }

    /// Render a self-recording unified §7 `[ − | value | + ]` stepper row, returning `-1`, `0`, or `+1`.
    pub fn stepper_row(&mut self, spec: StepperRowSpec<'_>) -> i8 {
        let enabled = spec.enablement.enabled;
        let mut delta: i8 = 0;
        let avail_w = self.ui.available_width();
        let m = self.tokens.metrics;
        let row_h = m.min_hit_target_pt;
        let vis_clip =
            if self.meta.viewport_rect.is_positive() { self.ui.clip_rect().intersect(self.meta.viewport_rect) } else { self.ui.clip_rect() };
        let row_top = self.ui.cursor().top();
        if row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top() {
            self.ui.allocate_space(Vec2::new(avail_w.max(64.0), row_h));
            return 0;
        }
        let btn_w = m.min_hit_target_pt.max(26.0);
        let clean_label = clean_validation_field_label(spec.label);
        self.horizontal(|row| {
            let tip_mode = row.tooltip_mode();
            let text_col = if enabled { row.tokens.text_strong } else { row.tokens.text_disabled };
            let val_font = super::fonts::aligned_numeral_font_id(row.ui.ctx(), row.tokens);
            let natural_galley = row.ui.painter().layout_no_wrap(spec.value_text.to_owned(), val_font.clone(), text_col);
            let val_w = (natural_galley.size().x + m.space_md * 2.0).clamp_or_lo(44.0, 104.0);
            let stepper_w = val_w + btn_w * 2.0;
            let gap = if spec.label_width.is_some() { super::unit_spinners::studio_two_col_gap(row.tokens) } else { m.space_md };
            row.ui.spacing_mut().item_spacing.x = gap;
            let lbl_w = if let Some(explicit_w) = spec.label_width {
                explicit_w.min((avail_w - stepper_w - gap).max(40.0))
            } else if avail_w >= 260.0 {
                (avail_w - stepper_w - gap).clamp_or_lo(80.0, 280.0)
            } else {
                (row.ui.available_width() - stepper_w - gap).max(60.0)
            };
            let lbl_fg = if enabled { row.tokens.text_primary } else { row.tokens.text_disabled };
            let (lbl_galley, lbl_elided) =
                ui_kit::elided_galley(row.ui.painter(), spec.label, FontId::proportional(m.font_ui_body_pt), lbl_fg, lbl_w.max(24.0), false);
            let (lbl_rect, lbl_resp) = row.ui.allocate_exact_size(Vec2::new(lbl_w, row_h), ui_kit::static_text_sense(row.ui).union(Sense::hover()));
            let lbl_pos = Pos2::new(lbl_rect.left(), ui_kit::centered_singleline_text_y(row.ui.painter(), lbl_rect, &lbl_galley));
            ui_kit::paint_static_text(row.ui, &lbl_resp, lbl_pos, lbl_galley, lbl_fg);
            if let Some(reason) = spec.enablement.disabled_reason.as_deref() {
                let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, row.tokens, TooltipSpec::new(clean_label).with_disabled_reason(reason), tip_mode);
            } else if lbl_elided {
                let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, row.tokens, TooltipSpec::new(spec.label), tip_mode);
            }

            let (stepper_rect, _) = row.ui.allocate_exact_size(Vec2::new(stepper_w, row_h), Sense::hover());
            let dec_rect = Rect::from_min_size(stepper_rect.min, Vec2::new(btn_w, row_h));
            let inc_rect = Rect::from_min_size(Pos2::new(stepper_rect.right() - btn_w, stepper_rect.top()), Vec2::new(btn_w, row_h));
            let val_rect = Rect::from_min_max(Pos2::new(dec_rect.right(), stepper_rect.top()), Pos2::new(inc_rect.left(), stepper_rect.bottom()));

            let btn_sense = if enabled { Sense::click() } else { Sense::hover() };
            let mut dec_resp = row.ui.interact(dec_rect, row.ui.make_persistent_id(("form_ctx.stepper.dec", spec.id_prefix)), btn_sense);
            let mut inc_resp = row.ui.interact(inc_rect, row.ui.make_persistent_id(("form_ctx.stepper.inc", spec.id_prefix)), btn_sense);
            let val_resp = row.ui.interact(val_rect, row.ui.make_persistent_id(("form_ctx.stepper.val", spec.id_prefix)), Sense::hover());
            dec_resp = dec_resp.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
            inc_resp = inc_resp.on_hover_cursor(if enabled { CursorIcon::PointingHand } else { CursorIcon::Default });

            if row.ui.is_rect_visible(stepper_rect) {
                let outer_r = CornerRadius::same(m.radius_md);
                let inner_r = m.radius_md.saturating_sub(1);
                let outer_bg = if enabled { row.tokens.input_bg } else { row.tokens.panel_bg };
                let outer_border = if enabled { row.tokens.input_border } else { row.tokens.divider };
                ui_kit::paint_rect_snapped(
                    row.ui.painter(),
                    stepper_rect,
                    outer_r,
                    outer_bg,
                    Stroke::new(m.stroke_thin_pt, outer_border),
                    StrokeKind::Inside,
                );

                let dec_bg = if !enabled {
                    row.tokens.panel_bg
                } else if dec_resp.is_pointer_button_down_on() {
                    row.tokens.pressed_bg
                } else if dec_resp.hovered() {
                    row.tokens.hover_bg
                } else {
                    row.tokens.surface_recessed
                };
                ui_kit::paint_rect_snapped(
                    row.ui.painter(),
                    dec_rect.shrink(m.stroke_thin_pt),
                    CornerRadius { nw: inner_r, sw: inner_r, ne: 0, se: 0 },
                    dec_bg,
                    Stroke::NONE,
                    StrokeKind::Inside,
                );

                let inc_bg = if !enabled {
                    row.tokens.panel_bg
                } else if inc_resp.is_pointer_button_down_on() {
                    row.tokens.pressed_bg
                } else if inc_resp.hovered() {
                    row.tokens.hover_bg
                } else {
                    row.tokens.surface_recessed
                };
                ui_kit::paint_rect_snapped(
                    row.ui.painter(),
                    inc_rect.shrink(m.stroke_thin_pt),
                    CornerRadius { nw: 0, sw: 0, ne: inner_r, se: inner_r },
                    inc_bg,
                    Stroke::NONE,
                    StrokeKind::Inside,
                );

                let div_stroke = Stroke::new(m.stroke_thin_pt, row.tokens.divider);
                ui_kit::paint_vline_snapped(row.ui.painter(), dec_rect.right(), stepper_rect.top() + 1.0, stepper_rect.bottom() - 1.0, div_stroke);
                ui_kit::paint_vline_snapped(row.ui.painter(), inc_rect.left(), stepper_rect.top() + 1.0, stepper_rect.bottom() - 1.0, div_stroke);

                let btn_fg = if enabled { row.tokens.text_primary } else { row.tokens.text_disabled };
                let sym_font = FontId::proportional(m.font_ui_body_pt);
                let minus_galley = row.ui.painter().layout_no_wrap(String::from("\u{2212}"), sym_font.clone(), btn_fg);
                let plus_galley = row.ui.painter().layout_no_wrap(String::from("+"), sym_font, btn_fg);
                let ppp = row.ui.painter().pixels_per_point();
                row.ui.painter().galley(
                    Pos2::new(
                        ui_kit::snap_px(dec_rect.center().x - minus_galley.size().x * 0.5, ppp),
                        ui_kit::centered_singleline_text_y(row.ui.painter(), dec_rect, &minus_galley),
                    ),
                    minus_galley,
                    btn_fg,
                );
                row.ui.painter().galley(
                    Pos2::new(
                        ui_kit::snap_px(inc_rect.center().x - plus_galley.size().x * 0.5, ppp),
                        ui_kit::centered_singleline_text_y(row.ui.painter(), inc_rect, &plus_galley),
                    ),
                    plus_galley,
                    btn_fg,
                );

                let (val_galley, _) =
                    ui_kit::elided_galley(row.ui.painter(), spec.value_text, val_font.clone(), text_col, (val_w - m.space_xs).max(16.0), true);
                let text_pos = Pos2::new(
                    ui_kit::snap_px(val_rect.center().x - val_galley.size().x * 0.5, ppp),
                    ui_kit::centered_singleline_text_y(row.ui.painter(), val_rect, &val_galley),
                );
                row.ui.painter().with_clip_rect(val_rect.shrink(m.stroke_thin_pt)).galley(text_pos, val_galley, text_col);

                if enabled && dec_resp.has_focus() {
                    ui_kit::paint_focus_ring_snapped(
                        row.ui.painter(),
                        dec_rect,
                        CornerRadius { nw: m.radius_md, sw: m.radius_md, ne: 0, se: 0 },
                        row.tokens,
                    );
                }
                if enabled && inc_resp.has_focus() {
                    ui_kit::paint_focus_ring_snapped(
                        row.ui.painter(),
                        inc_rect,
                        CornerRadius { nw: 0, sw: 0, ne: m.radius_md, se: m.radius_md },
                        row.tokens,
                    );
                }
            }

            let (_, val_ellipsized) =
                ui_kit::elided_galley(row.ui.painter(), spec.value_text, val_font, text_col, (val_w - m.space_xs).max(16.0), true);
            let locale = row.tokens.locale;
            let step_name = |plain: &str, named: &str| {
                if clean_label.is_empty() { tr(locale, plain).to_owned() } else { tr(locale, named).replace("{name}", clean_label) }
            };
            let dec_name = step_name("a11y.stepper.decrease", "a11y.stepper.decrease_named");
            let inc_name = step_name("a11y.stepper.increase", "a11y.stepper.increase_named");
            let val_name = if clean_label.is_empty() { spec.value_text.to_owned() } else { format!("{clean_label}: {}", spec.value_text) };

            let dec_a11y = dec_name.clone();
            dec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, dec_a11y.clone()));
            let inc_a11y = inc_name.clone();
            inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, enabled, inc_a11y.clone()));
            val_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, enabled, val_name.clone()));

            if let Some(reason) = spec.enablement.disabled_reason.as_deref() {
                dec_resp = ui_kit::show_tooltip_with_mode(&dec_resp, row.tokens, TooltipSpec::new(&dec_name).with_disabled_reason(reason), tip_mode);
                inc_resp = ui_kit::show_tooltip_with_mode(&inc_resp, row.tokens, TooltipSpec::new(&inc_name).with_disabled_reason(reason), tip_mode);
            }
            let val_resp = if let Some(reason) = spec.enablement.disabled_reason.as_deref() {
                ui_kit::show_tooltip_with_mode(&val_resp, row.tokens, TooltipSpec::new(clean_label).with_disabled_reason(reason), tip_mode)
            } else if val_ellipsized {
                ui_kit::show_tooltip_with_mode(&val_resp, row.tokens, TooltipSpec::new(spec.value_text), tip_mode)
            } else {
                val_resp
            };

            let dec_wid = format!("{}.dec", spec.id_prefix);
            let inc_wid = format!("{}.inc", spec.id_prefix);
            let val_wid = format!("{}.val", spec.id_prefix);
            ui_kit::record_widget(
                row.ui,
                row.meta,
                &dec_resp,
                ui_kit::WidgetMetaSpec {
                    enabled,
                    disabled_reason: spec.enablement.disabled_reason.as_deref(),
                    ..ui_kit::WidgetMetaSpec::new(&dec_wid, "button", &dec_name, row.z_layer)
                },
            );
            ui_kit::record_widget(
                row.ui,
                row.meta,
                &val_resp,
                ui_kit::WidgetMetaSpec {
                    value: Some(json!(spec.value_text)),
                    enabled,
                    disabled_reason: spec.enablement.disabled_reason.as_deref(),
                    ellipsized: val_ellipsized,
                    full_label: val_ellipsized.then_some(spec.value_text),
                    ..ui_kit::WidgetMetaSpec::new(&val_wid, "label", spec.label, row.z_layer)
                },
            );
            ui_kit::record_widget(
                row.ui,
                row.meta,
                &inc_resp,
                ui_kit::WidgetMetaSpec {
                    enabled,
                    disabled_reason: spec.enablement.disabled_reason.as_deref(),
                    ..ui_kit::WidgetMetaSpec::new(&inc_wid, "button", &inc_name, row.z_layer)
                },
            );

            if enabled && dec_resp.clicked() {
                delta = -1;
            } else if enabled && inc_resp.clicked() {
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
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), spec.draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(spec.draft_id)).unwrap_or_else(|| canonical.clone());
        let min_h = self.tokens.metrics.min_hit_target_pt;
        let lbl_id = (!spec.label.is_empty()).then(|| self.ui.label(spec.label).id);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(spec.width_pt, min_h), ui_kit::singleline_text_edit(&mut draft).id(spec.draft_id))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, spec.label);
        self.record_visible(&resp, FrameInspectEntryInput::new(spec.widget_id, "textbox", spec.label).value(Some(json!(draft))));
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
    pub fn f64_input_validated(
        &mut self,
        spec: ValidatedF64Spec<'_>,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<f64> {
        let ValidatedF64Spec { widget_id, draft_id, label, width_pt, height_pt, current_value, bounds } = spec;
        let canonical = if current_value.is_finite() { format_localized_draft_f64(current_value, locale_preset) } else { String::new() };
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let mut updated = None;
        let err_label = clean_validation_field_label(label);
        let lbl_id = (!label.is_empty()).then(|| self.ui.label(label).id);
        let eff_h = height_pt.max(self.tokens.metrics.min_hit_target_pt);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, eff_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, err_label);
        self.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(json!(draft))));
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
                    if draft != canonical && (parsed - current_value).abs() > 1e-12 {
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
    pub fn f64_draft_textbox(&mut self, spec: DraftF64Spec<'_>, locale_preset: &LocalePreset, has_error: bool) -> (String, bool) {
        let DraftF64Spec { widget_id, draft_id, label, width_pt, current_value } = spec;
        let canonical = if current_value.is_finite() { format_localized_draft_f64(current_value, locale_preset) } else { String::new() };
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let min_h = self.tokens.metrics.min_hit_target_pt;
        let lbl_id = (!label.is_empty()).then(|| self.ui.label(label).id);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, min_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, label);
        self.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(json!(draft))));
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
    pub fn optional_f64_input(
        &mut self,
        spec: OptionalF64Spec<'_>,
        locale_preset: &LocalePreset,
        numeric_field_errors: &mut BTreeMap<String, String>,
    ) -> Option<Option<f64>> {
        let OptionalF64Spec { widget_id, error_key, draft_id, label, hint, width_pt, current_value } = spec;
        let canonical = current_value.map_or_else(String::new, |v| format_localized_draft_f64(v, locale_preset));
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let mut updated = None;
        let err_label = clean_validation_field_label(label);
        let min_h = self.tokens.metrics.min_hit_target_pt;
        let lbl_id = (!label.is_empty()).then(|| self.ui.label(label).id);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, min_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(hint))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, if err_label.is_empty() { hint } else { err_label });
        self.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(json!(draft))));
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            let trimmed = draft.trim();
            if trimmed.is_empty() {
                numeric_field_errors.remove(error_key);
                updated = Some(None);
            } else {
                match NumericBounds::AnyFinite.validate_draft(trimmed, locale_preset, err_label) {
                    Ok(parsed) => {
                        numeric_field_errors.remove(error_key);
                        updated = Some(Some(parsed));
                    }
                    Err(err) => {
                        numeric_field_errors.insert(error_key.to_owned(), err);
                    }
                }
            }
        } else if !resp.has_focus() && !numeric_field_errors.contains_key(error_key) && draft != canonical {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
        }
        updated
    }

    /// Render an optional `u64` integer text input (`empty => Some(None)`, valid `u64` =>
    /// `Some(Some(v))`, invalid => records `invalid_message` in `numeric_field_errors`) (`CB-498`).
    pub fn optional_u64_input(&mut self, spec: OptionalU64Spec<'_>, numeric_field_errors: &mut BTreeMap<String, String>) -> Option<Option<u64>> {
        let OptionalU64Spec { widget_id, error_key, draft_id, label, width_pt, current_value, invalid_message } = spec;
        let canonical = current_value.map_or_else(String::new, |v| format!("{v}"));
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
        let min_h = self.tokens.metrics.min_hit_target_pt;
        let lbl_id = (!label.is_empty()).then(|| self.ui.label(label).id);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, min_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, label);
        self.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(json!(draft))));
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
    pub fn u32_input(&mut self, spec: U32InputSpec<'_>, numeric_field_errors: &mut BTreeMap<String, String>) -> Option<u32> {
        let U32InputSpec { widget_id, error_key, draft_id, label, width_pt, current_value, min, max, invalid_message } = spec;
        let accepted = self.u64_input(
            U64InputSpec {
                widget_id,
                error_key,
                draft_id,
                label,
                width_pt,
                current_value: u64::from(current_value),
                min: u64::from(min),
                max: u64::from(max),
                invalid_message,
            },
            numeric_field_errors,
        );
        accepted.and_then(|v| u32::try_from(v).ok())
    }

    /// Render a labeled `u64` integer text input bounded to `min..=max` with temp-draft persistence,
    /// AccessKit labeling, `numeric_field_errors` management, and `FrameInspectMeta` recording.
    pub fn u64_input(&mut self, spec: U64InputSpec<'_>, numeric_field_errors: &mut BTreeMap<String, String>) -> Option<u64> {
        let U64InputSpec { widget_id, error_key, draft_id, label, width_pt, current_value, min, max, invalid_message } = spec;
        crate::egui_shell::keep_alive_temp::<String>(self.ui.ctx(), draft_id);
        let mut draft: String = self.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| format!("{current_value}"));
        let min_h = self.tokens.metrics.min_hit_target_pt;
        let lbl_id = (!label.is_empty()).then(|| self.ui.label(label).id);
        let resp = ui_kit::input_border_scope(self.ui, self.tokens, |ui| {
            ui.add_sized(Vec2::new(width_pt, min_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id))
        });
        attach_text_input_a11y(self.ui, &resp, lbl_id, label);
        self.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "textbox", label).value(Some(json!(draft))));
        let mut accepted = None;
        if resp.changed() {
            self.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
            if let Ok(parsed) = draft.trim().parse::<u64>()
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

    /// Render an inline validation alert with a status icon (`V2.5`), `540 pt` prose width cap
    /// (`V5.9`), AccessKit `Role::Alert` + `Live::Polite` (`I9.4`), and a one-click Copy icon button.
    pub fn inline_field_error(&mut self, widget_id: &str, message: &str) {
        let m = self.tokens.metrics;
        let copy_tip = crate::i18n::tr(self.tokens.locale, "status.copy_message");
        let avail_w = self.ui.available_width();
        let copy_sz = m.min_hit_target_pt;
        let icon_slot = ICON_INLINE_PT + m.space_xs;
        let prose_w = (avail_w - icon_slot - copy_sz - m.space_md).clamp_or_lo(120.0, ui_kit::PROSE_MAX_WIDTH_PT);
        self.horizontal(|row| {
            row.ui.spacing_mut().item_spacing.x = m.space_xs;
            let (icon_rect, _) = row.ui.allocate_exact_size(Vec2::new(ICON_INLINE_PT, copy_sz), Sense::hover());
            if row.ui.is_rect_visible(icon_rect) {
                paint_icon_at(row.ui.painter(), icon_rect.center(), ICON_INLINE_PT, IconId::XCircle, IconWeight::Fill, row.tokens.error);
            }
            let resp = row
                .ui
                .allocate_ui_with_layout(Vec2::new(prose_w, copy_sz), egui::Layout::left_to_right(egui::Align::Center), |text_ui| {
                    text_ui.set_max_width(prose_w);
                    text_ui
                        .add(egui::Label::new(egui::RichText::new(message).size(m.font_ui_small_pt).color(row.tokens.error)).wrap().selectable(true))
                })
                .inner;
            let ak_msg = message.to_owned();
            resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Alert, true, ak_msg.clone()));
            row.ui.ctx().accesskit_node_builder(resp.id, |node| {
                node.set_role(egui::accesskit::Role::Alert);
                node.set_live(egui::accesskit::Live::Polite);
            });
            row.record_visible(&resp, FrameInspectEntryInput::new(widget_id, "alert", message));
            let copy_resp = ui_kit::icon_button(row.ui, IconId::Copy, copy_tip, false, copy_sz);
            let copy_wid = format!("{widget_id}.copy");
            row.record_visible(&copy_resp, FrameInspectEntryInput::new(&copy_wid, "button", copy_tip));
            if copy_resp.clicked() {
                row.ui.ctx().copy_text(message.to_owned());
            }
        });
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

#[cfg(test)]
mod tests;
