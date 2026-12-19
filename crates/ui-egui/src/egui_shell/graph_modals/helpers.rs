//! Shared UI recording helpers and length spinners for `graph_modals`.

use curvebook_math::SafeClamp;
use curvebook_palette::Rgba8;
use egui::{Color32, FontId, Response, Ui};

use crate::UiApp;

use super::super::form_ctx::FormCtx;
use super::super::ui_kit::{ModalButtonSpec, TooltipMode, TooltipSpec, show_tooltip_with_mode};
use super::super::unit_spinners::{ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field};
use super::super::{FrameInspectMeta, PendingUiIntents, Tokens};
use super::state::{GraphModalEguiState, GraphTypeFamily};

pub(super) struct GraphModalCtx<'a> {
    pub(super) app: &'a UiApp,
    pub(super) tokens: &'a Tokens,
    pub(super) locale: &'a str,
    pub(super) meta: &'a mut FrameInspectMeta,
    pub(super) intents: &'a mut PendingUiIntents,
    pub(super) body_w: f32,
}

impl GraphModalCtx<'_> {
    pub(super) fn form<'b>(&'b mut self, ui: &'b mut Ui) -> FormCtx<'b> {
        FormCtx::modal(ui, self.tokens, self.meta)
    }
}

pub(super) struct ButtonEntry<'a> {
    pub(super) widget_id: &'a str,
    pub(super) label: &'a str,
    pub(super) command_id: Option<&'a str>,
    pub(super) selected: bool,
    pub(super) enabled: bool,
    pub(super) disabled_reason: Option<&'a str>,
}

pub(super) fn reset_all_graph_modal_transient_state(state: &mut GraphModalEguiState) {
    state.reset_all_spinners();
    state.page_callout_draft.clear();
    state.page_layout_last_sheet_id = None;
    state.graph_type_family = GraphTypeFamily::Recommended;
    state.graph_type_show_all = false;
    state.change_graph_type_last_sheet_id = None;
    state.graph_type_preview_cache = None;
}

pub(super) const fn rgba_to_color32(c: Rgba8) -> Color32 {
    crate::egui_shell::rgba8_to_color32(c)
}

pub(super) fn layout_elided(
    painter: &egui::Painter,
    text: &str,
    max_width: f32,
    color: Color32,
    font_size: f32,
) -> (std::sync::Arc<egui::Galley>, bool) {
    crate::egui_shell::ui_kit::elided_galley(painter, text, FontId::proportional(font_size), color, max_width, true)
}

pub(super) fn record_button(ui: &mut Ui, meta: &mut FrameInspectMeta, entry: ButtonEntry<'_>, tokens: &Tokens) -> Response {
    FormCtx::modal(ui, tokens, meta).modal_button(ModalButtonSpec {
        widget_id: entry.widget_id,
        label: entry.label,
        command_id: entry.command_id,
        selected: entry.selected,
        primary: entry.selected && entry.widget_id == "modal.ok",
        enabled: entry.enabled,
        disabled_reason: entry.disabled_reason,
        ranked: true,
    })
}

pub(super) fn record_button_with_tooltip(
    ui: &mut Ui,
    meta: &mut FrameInspectMeta,
    entry: ButtonEntry<'_>,
    tokens: &Tokens,
    tooltip: &str,
) -> Response {
    let enabled = entry.enabled;
    let label = entry.label;
    let resp = record_button(ui, meta, entry, tokens);
    if enabled && !tooltip.trim().is_empty() {
        show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(label).with_summary(tooltip), TooltipMode::ModalAlwaysOpen)
    } else {
        resp
    }
}

pub(super) fn modal_label_with_tooltip(ui: &mut Ui, tokens: &Tokens, label: &str, tooltip: &str) {
    let resp = ui.add(egui::Label::new(label).sense(egui::Sense::hover()));
    let title = label.trim_end_matches([':', '：', ' ']);
    let _ = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(title).with_summary(tooltip), TooltipMode::ModalAlwaysOpen);
}

pub(super) fn modal_strong_label_with_tooltip(ui: &mut Ui, tokens: &Tokens, label: &str, tooltip: &str) {
    let resp = ui.add(egui::Label::new(egui::RichText::new(label).strong()).sense(egui::Sense::hover()));
    let title = label.trim_end_matches([':', '：', ' ']);
    let _ = show_tooltip_with_mode(&resp, tokens, TooltipSpec::new(title).with_summary(tooltip), TooltipMode::ModalAlwaysOpen);
}

pub(in crate::egui_shell) struct LengthSpinnerSpec<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub value_pt: f64,
    pub min_pt: f64,
    pub max_pt: f64,
    pub step_pt: f64,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
}

pub(super) fn convert_committed_length_to_pt(committed_in_pre_toggle_unit: f64, pre_toggle_unit: ScrubUnitKind, min_pt: f64, max_pt: f64) -> f64 {
    let lo = min_pt.min(max_pt);
    let hi = min_pt.max(max_pt);
    pre_toggle_unit.to_points(committed_in_pre_toggle_unit).clamp_or_lo(lo, hi)
}

pub(in crate::egui_shell) fn render_length_spinner_pt(
    ui: &mut Ui,
    spec: LengthSpinnerSpec<'_>,
    state: &mut ScrubUnitFieldState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> Option<f64> {
    let unit = if state.unit.is_length() { state.unit } else { ScrubUnitKind::Points };
    let disp_in = unit.from_points(spec.value_pt);
    let disp_min = unit.from_points(spec.min_pt);
    let disp_max = unit.from_points(spec.max_pt);
    let step_disp = unit.from_points(spec.step_pt).max(0.001);
    let dec = match unit {
        ScrubUnitKind::Millimeters => 2,
        ScrubUnitKind::Inches => 3,
        _ => 1,
    };
    let cfg = ScrubUnitFieldConfig {
        step_per_pt: step_disp,
        decimals: dec,
        enabled: spec.enabled,
        disabled_reason: spec.disabled_reason,
        allow_unit_switch: true,
        ..ScrubUnitFieldConfig::new(spec.widget_id, spec.label, disp_min, disp_max)
    };
    let out = render_scrub_unit_field(ui, disp_in, state, cfg, tokens, meta);
    // `render_scrub_unit_field` parses and commits text/drag values in the pre-toggle `unit` before any
    // same-frame unit-badge click mutates `state.unit` (`AUD-10-11`).
    out.committed_value.map(|v| convert_committed_length_to_pt(v, unit, spec.min_pt, spec.max_pt))
}
