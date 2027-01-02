//! Unified `R15.10`-token-backed widget & modal primitives for `egui_shell`.
//!
//! Centralizes repeated hand-painted elided text, styled buttons/pills/chips,
//! checkbox/radio choice rows, modal inspection recorders, and modal shells
//! while preserving exact [`FrameInspectMeta`] widget IDs and AccessKit roles.

use curvebook_math::SafeClamp;
use std::sync::Arc;

use egui::scroll_area::ScrollBarVisibility;
use egui::{Color32, Context, CornerRadius, FontId, Galley, Pos2, Rect, Response, Role, Sense, Stroke, StrokeKind, Ui, Vec2, WidgetInfo};
use serde_json::{Value, json};

use crate::control_enablement::ControlEnablement;
use crate::modal_capture::{ModalCaptureReport, ModalCaptureSpec, finalize_egui_modal_response};
use crate::tokens::ElevationSpec;
use crate::z_layer::ZLayer;
use crate::{ActionRank, FrameInspectEntryInput, FrameInspectMeta, Tokens};
use curvebook_i18n::tr;

mod action_menu;
mod controls;
mod focus_shortcuts;
mod gallery;
mod term_definitions;
#[cfg(test)]
mod tests;
mod tooltips;

#[allow(unused_imports)]
pub use action_menu::ActionMenuOutput;
pub use action_menu::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, ActionMenuSwatch, action_menu_popup};
#[allow(unused_imports)]
pub use controls::{
    SettingsRowSpec, SwitchRowSpec, TickSliderSpec, TickSliderStop, settings_card, settings_row, settings_row_divider, switch_row, tick_slider,
};
pub use controls::{
    StatusBadgeCue, StatusBadgeSpec, StatusBadgeTone, icon_button, icon_button_info, layout_button, orientation_button, paint_icon_button_named,
    paint_icon_button_state, paint_rail_toggle_button, status_badge,
};
#[allow(unused_imports)]
pub use controls::{paint_shortcut_pill_right_aligned, paint_status_badge_in_rect};
pub use focus_shortcuts::{
    ModalEnterGuard, capture_modal_opener_focus, capture_popover_opener, clear_popover_opener, is_text_edit_focused,
    mark_modal_enter_passthrough_focus, record_non_modal_focus, restore_modal_opener_focus, restore_modal_opener_focus_on_dismiss,
    restore_popover_opener, should_suppress_window_shortcut_for_focus,
};
#[allow(unused_imports)]
pub use gallery::{
    GalleryItemSpec, GalleryMoreSpec, GalleryOutput, GalleryWellSpec, PopoverGallerySpec, measure_gallery_more_width, popover_gallery,
    render_gallery_well,
};
pub use term_definitions::{
    MethodReferenceDrillUp, TERM_DEF_BODY_WIDGET_ID, TERM_DEF_MANUAL_LINK_WIDGET_ID, TERM_DEF_METHOD_REF_WIDGET_ID, TERM_DEF_POPOVER_WIDGET_ID,
    TERM_DEF_TITLE_WIDGET_ID, TermDefinitionSpec, active_term_popover_rect,
};
pub use term_definitions::{
    TermPopoverTriggerInput, TermTriggerSpec, dismiss_active_term_definition_popover, dismiss_workspace_term_definition_popover,
    drive_term_definition_popover, record_modal_option_placement_hint, render_active_term_definition_popover, request_term_manual_link,
    take_method_reference_drill_up, take_term_manual_link_request, term_definition_trigger,
};
pub use tooltips::{ControlTooltipSpec, TooltipMode, TooltipSpec};
#[allow(unused_imports)]
pub use tooltips::{is_echo_tooltip, should_dismiss_tooltip};
pub use tooltips::{
    register_pane_header_rect, show_domain_help_tooltip, show_domain_tooltip, show_floating_tooltip, show_menu_item_tooltip, show_tooltip,
    show_tooltip_for_control, show_tooltip_with_mode,
};
use tooltips::{show_resolved_tooltip, show_tooltip_for_control_with_mode};

mod buttons;
mod choices_tabs;
mod modal_kit;
pub mod surfaces;
mod working_indicator;

#[cfg(any(test, feature = "test-support"))]
pub use buttons::layout_toolbar_action_galley;
pub use buttons::{
    ButtonBorder, ButtonRole, ButtonSpec, ButtonTextAlign, ButtonWidth, InteractiveChromeSpec, ToolbarActionSpec, button, control_stroke,
    ghost_button, measure_button_fit_width, measure_toolbar_action_width, paint_interactive_chrome, paint_interactive_chrome_with_focus,
    picker_button, primary_button, secondary_button, toggle_button, toolbar_action_button,
};
pub use buttons::{egui_button, role_colors};

pub use choices_tabs::{ChoiceRowSpec, choice_row, choice_row_with_definition};
pub use choices_tabs::{
    MAX_SEGMENTED_OPTIONS, ModalUnderlineTabSpec, SegmentedOption, UnderlineTabSpec, modal_underline_tab_bar, segmented_control,
    segmented_control_with_rects, underline_tab_bar, underline_tab_bar_with_enabled,
};

use modal_kit::record_visible_viewport_ranked;
pub use modal_kit::{
    AnalysisParamFooterAction, AnalysisParamFooterSpec, ModalCloseSpec, ModalFrameCtx, ModalScrollMode, ModalShellSpec, render_analysis_param_footer,
    show_modal_shell,
};
pub use modal_kit::{LinkButtonSpec, link_button};
pub use modal_kit::{
    ModalButtonSpec, ScrolledModalCfg, TabButtonSpec, WidgetMetaSpec, choice_pill, modal_button, modal_tab, paint_dashed_rect,
    paint_dashed_rect_stroke, record_if_visible, record_modal_input, record_modal_text, record_visible_viewport, record_widget, show_scrolled_modal,
    show_scrolled_modal_with_close, underline_tab_button,
};

pub use surfaces::{
    PROSE_MAX_WIDTH_PT, apply_muted_scroll_visuals, apply_platform_scroll_style, card_edge_color, float_edge_color,
    paint_grid_horizontal_overflow_fade, paint_scroll_overflow_cue, paint_vertical_scroll_overflow_cue, show_card_frame, show_elevated_frame,
    show_float_frame, wrapped_prose,
};
pub use surfaces::{
    card_surface_shapes, nested_corner_radius, paint_card_surface, paint_elevation_shadows, paint_focus_ring_snapped, paint_hline_snapped,
    paint_rect_snapped, paint_rect_stroke_snapped, paint_scroll_overflow_cue_axes_for_platform, paint_scroll_overflow_cue_for_platform,
    paint_splitter_gutter, paint_vline_snapped, snap_line_center_px, snap_px, snap_rect_px, snap_stroke, snap_stroke_px,
};
pub use surfaces::{centered_singleline_text_y, elided_galley};
pub use working_indicator::{
    BusyCardResponse, BusyCardSpec, RIBBON_CYCLE_SECS, flexoki_brand_colors, paint_flexoki_ribbon_trace, ribbon_curve_window, show_busy_card,
};

/// Configuration for [`show_why_explanation_popup`] (`center_stage` and `results_view` warning banners).
pub struct WhyPopupSpec<'a> {
    pub area_id: egui::Id,
    pub close_widget_id: &'a str,
    pub pos: Pos2,
    pub width: f32,
    pub summary: &'a str,
    pub detail: &'a str,
    pub border_color: Color32,
    pub copy_label: &'a str,
    pub close_tooltip: &'a str,
    pub order: egui::Order,
}

#[derive(Clone, Copy, Debug)]
struct SavedWhyPopupLifecycle {
    opened_pass: u64,
    last_seen_pass: u64,
}

/// Floating **Why?** explanation popup card with `×` dismiss button, `Esc` / outside-click
/// dismissal (`I3.3`), opener focus restore (`I3.2`), instant appearance (`.fade_in(false)`,
/// `V9.1`), and `Copy` action (`V3.3`, `V3.6`).
///
/// Returns `true` when dismissed via `×`, `Esc`, or an outside click.
pub fn show_why_explanation_popup(ctx: &Context, tokens: &Tokens, meta: &mut FrameInspectMeta, spec: WhyPopupSpec<'_>) -> bool {
    capture_popover_opener(ctx, spec.area_id, None);
    let pass_nr = ctx.cumulative_pass_nr();
    let lifecycle_key = spec.area_id.with("why_popup_lifecycle");
    let opened_pass = ctx.data_mut(|d| {
        let prev = d.get_temp::<SavedWhyPopupLifecycle>(lifecycle_key).filter(|s| pass_nr.saturating_sub(s.last_seen_pass) <= 2);
        let opened_pass = prev.map_or(pass_nr, |s| s.opened_pass);
        d.insert_temp(lifecycle_key, SavedWhyPopupLifecycle { opened_pass, last_seen_pass: pass_nr });
        opened_pass
    });

    let mut close_x_clicked = false;
    let m = tokens.metrics;
    #[allow(clippy::cast_possible_truncation)]
    let pad = m.space_md as i8;
    let inner_w = (spec.width - f32::from(pad) * 2.0).max(160.0);
    let area_resp = egui::Area::new(spec.area_id).order(spec.order).fixed_pos(spec.pos).fade_in(false).show(ctx, |pop_ui| {
        let edge = if matches!(tokens.mode, crate::theme::UiThemeMode::Dark) { tokens.card_edge } else { spec.border_color };
        show_elevated_frame(pop_ui, tokens, egui::Margin::same(pad), CornerRadius::same(m.radius_lg), edge, tokens.elevation_float, |ui| {
            ui.set_width(inner_w);
            ui.set_max_width(inner_w);
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = m.space_xs;
                ui.horizontal(|top| {
                    let close_sz = m.min_hit_target_pt;
                    let text_w = (inner_w - close_sz - m.space_md).clamp_or_lo(80.0, PROSE_MAX_WIDTH_PT);
                    top.allocate_ui(Vec2::new(text_w, close_sz), |text_ui| {
                        text_ui.add(
                            egui::Label::new(
                                egui::RichText::new(spec.detail)
                                    .size(m.font_ui_body_pt)
                                    .line_height(Some(m.line_height_ui_body_pt))
                                    .color(tokens.text_primary),
                            )
                            .wrap()
                            .selectable(true),
                        );
                    });
                    top.with_layout(egui::Layout::right_to_left(egui::Align::Min), |btn_ui| {
                        let close_resp = controls::icon_button(btn_ui, super::icons::IconId::X, spec.close_tooltip, false, close_sz);
                        record_visible_viewport(
                            btn_ui,
                            meta,
                            &close_resp,
                            FrameInspectEntryInput {
                                widget_id: spec.close_widget_id,
                                role: "button",
                                label: spec.close_tooltip,
                                command_id: None,
                                value: None,
                                enabled: true,
                                disabled_reason: None,
                                z_layer: ZLayer::FloatingOverlay,
                                ellipsized: false,
                                full_label: None,
                            },
                        );
                        if close_resp.clicked() {
                            close_x_clicked = true;
                        }
                    });
                });
                let (_, copy_clicked) = ghost_button(
                    ui,
                    tokens,
                    Some(meta),
                    ButtonSpec {
                        width: ButtonWidth::FitText { min_w: 56.0, max_w: inner_w, pad_x: m.space_lg },
                        height: m.min_hit_target_pt,
                        font_size: m.font_ui_body_pt,
                        z_layer: ZLayer::FloatingOverlay,
                        ..ButtonSpec::new(spec.copy_label)
                    },
                );
                if copy_clicked {
                    ui.ctx().copy_text(format!("{}\n{}", spec.summary, spec.detail));
                }
            });
        });
    });

    let popup_rect = area_resp.response.rect;
    let a11y_label = if spec.summary.trim().is_empty() { spec.detail.to_owned() } else { spec.summary.to_owned() };
    area_resp.response.widget_info(move || WidgetInfo::labeled(Role::Dialog, true, a11y_label.clone()));

    let esc_pressed = consume_key_if_ctx(ctx, true, egui::Modifiers::NONE, egui::Key::Escape);
    let outside_clicked = pass_nr > opened_pass
        && ctx.input(|i| {
            i.pointer.primary_clicked() && i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()).is_some_and(|p| !popup_rect.contains(p))
        });

    let dismissed = close_x_clicked || esc_pressed || outside_clicked;
    if dismissed {
        ctx.data_mut(|d| d.remove::<SavedWhyPopupLifecycle>(lifecycle_key));
        if close_x_clicked || esc_pressed {
            let _ = restore_popover_opener(ctx, spec.area_id);
        } else {
            clear_popover_opener(ctx, spec.area_id);
        }
    }
    dismissed
}

/// Muted placeholder hint ink for empty editable inputs (`V2.8`: `>= 4.5:1` on `surface_card`
/// while visually distinct from full-contrast `text_primary` entered values).
#[must_use]
pub fn placeholder_text_color(tokens: &Tokens) -> Color32 {
    tokens.placeholder_text_color()
}

/// Scope that temporarily restores `1 pt` `input_border` and `surface_card` fill for editable
/// [`egui::TextEdit`] / [`egui::DragValue`] controls (`V3.6`, `V6.3`).
pub fn input_border_scope<R>(ui: &mut Ui, tokens: &Tokens, add: impl FnOnce(&mut Ui) -> R) -> R {
    let ppp = ui.painter().pixels_per_point();
    let thin = snap_stroke_px(tokens.metrics.stroke_thin_pt, ppp);
    let border_stroke = Stroke::new(thin, tokens.input_border);
    let hover_stroke =
        Stroke::new(thin, if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) { tokens.hover_border } else { tokens.input_border });
    ui.scope(|ui| {
        let style = ui.style_mut();
        style.visuals.weak_text_color = Some(tokens.placeholder_text_color());
        style.visuals.extreme_bg_color = tokens.surface_card;
        style.visuals.widgets.inactive.bg_fill = tokens.surface_card;
        style.visuals.widgets.inactive.weak_bg_fill = tokens.surface_card;
        style.visuals.widgets.inactive.bg_stroke = border_stroke;
        style.visuals.widgets.hovered.bg_stroke = hover_stroke;
        style.visuals.widgets.active.bg_stroke = border_stroke;
        add(ui)
    })
    .inner
}

/// Single-line [`egui::TextEdit`] configured with vertical centring so both text and
/// placeholder hints sit centred on the face's cap height inside the control height (`V5.8`).
#[allow(clippy::disallowed_methods)]
pub fn singleline_text_edit<'t>(text: &'t mut dyn egui::TextBuffer) -> egui::TextEdit<'t> {
    egui::TextEdit::singleline(text).align(egui::Align2::LEFT_CENTER)
}

/// Multi-line [`egui::TextEdit`] wrapper paired with [`input_border_scope`] so resting
/// borders remain visible under `V3.6` transparent inactive visuals.
#[allow(clippy::disallowed_methods)]
pub fn multiline_text_edit<'t>(text: &'t mut dyn egui::TextBuffer) -> egui::TextEdit<'t> {
    egui::TextEdit::multiline(text)
}

/// Consume a key press from `ui`'s context only when both `enabled` and `ui.is_enabled()` hold.
///
/// Background widgets render before modals and can steal `Escape`/`Enter` if `ui.is_enabled()`
/// or the caller's enablement predicate is unchecked.
#[must_use]
pub fn consume_key_if(ui: &Ui, enabled: bool, modifiers: egui::Modifiers, key: egui::Key) -> bool {
    consume_key_if_ctx(ui.ctx(), enabled && ui.is_enabled(), modifiers, key)
}

/// Consume a key press from `ctx` only when `enabled` holds.
///
/// Prefer `ui_kit::consume_key_if` whenever an `&egui::Ui` is available so `ui.is_enabled()` is checked.
#[must_use]
#[allow(clippy::disallowed_methods)]
pub fn consume_key_if_ctx(ctx: &Context, enabled: bool, modifiers: egui::Modifiers, key: egui::Key) -> bool {
    enabled && ctx.input_mut(|i| i.consume_key(modifiers, key))
}

/// [`Sense`] for hand-painted static text: hover, plus drag-to-select when the style allows
/// selectable labels (matching `egui::Label`, which never takes keyboard focus for selection).
#[must_use]
pub fn static_text_sense(ui: &Ui) -> Sense {
    if ui.style().interaction.selectable_labels { Sense::click_and_drag() - Sense::FOCUSABLE } else { Sense::hover() }
}

/// Paint hand-laid-out static text so it can be selected and copied like an `egui::Label`.
///
/// `resp` must come from an allocation made with [`static_text_sense`].
pub fn paint_static_text(ui: &Ui, resp: &Response, pos: Pos2, galley: Arc<Galley>, color: Color32) {
    if ui.style().interaction.selectable_labels {
        egui::text_selection::LabelSelectionState::label_text_selection(ui, resp, pos, galley, color, Stroke::NONE);
    } else {
        ui.painter().galley(pos, galley, color);
    }
}

/// Check if an upcoming `size` slot intersects the visible clip rectangle.
#[must_use]
pub fn slot_visible_in_clip(ui: &Ui, meta: Option<&FrameInspectMeta>, size: Vec2) -> bool {
    let clip = match meta {
        Some(m) if m.viewport_rect.is_positive() => ui.clip_rect().intersect(m.viewport_rect),
        _ => ui.clip_rect(),
    };
    let top_left = ui.cursor().min;
    let rect = Rect::from_min_size(top_left, size);
    rect.bottom() >= clip.top() && rect.top() <= clip.bottom() && rect.right() >= clip.left() && rect.left() <= clip.right()
}

/// Configuration for [`plain_clipped_label_with_tooltip`].
pub struct PlainClippedLabelSpec<'a> {
    pub text: &'a str,
    pub max_w: f32,
    pub min_h: f32,
    pub font: FontId,
    pub color: Color32,
    pub skip_offscreen: bool,
    pub tooltip: Option<&'a str>,
    pub tooltip_mode: TooltipMode,
}

/// Paint a single-line plain elided, selectable label without `FrameInspectMeta` registration.
pub fn plain_clipped_label(ui: &mut Ui, text: &str, max_w: f32, min_h: f32, font: FontId, color: Color32, skip_offscreen: bool) {
    plain_clipped_label_with_tooltip(
        ui,
        PlainClippedLabelSpec { text, max_w, min_h, font, color, skip_offscreen, tooltip: None, tooltip_mode: TooltipMode::Standard },
    );
}

/// Paint a single-line plain elided label with an optional domain hover tooltip (`R31.10`).
pub fn plain_clipped_label_with_tooltip(ui: &mut Ui, spec: PlainClippedLabelSpec<'_>) {
    let PlainClippedLabelSpec { text, max_w, min_h, font, color, skip_offscreen, tooltip, tooltip_mode } = spec;
    let (galley, elided) = elided_galley(ui.painter(), text, font, color, max_w.max(12.0), false);
    let h = galley.size().y.max(min_h);
    let w = galley.size().x.min(max_w).max(4.0);
    let size = Vec2::new(w, h);
    if skip_offscreen && !slot_visible_in_clip(ui, None, size) {
        ui.allocate_space(size);
        return;
    }
    let has_tip = tooltip.is_some_and(|t| !t.trim().is_empty());
    let sense = if has_tip { static_text_sense(ui).union(Sense::hover()) } else { static_text_sense(ui) };
    let (rect, resp) = ui.allocate_exact_size(size, sense);
    paint_static_text(ui, &resp, Pos2::new(rect.left(), centered_singleline_text_y(ui.painter(), rect, &galley)), galley, color);
    if has_tip || elided {
        let tokens = Tokens::get(ui.ctx());
        let _ = show_domain_help_tooltip(
            &tokens,
            resp,
            ControlTooltipSpec { enabled: true, disabled_reason: None, ellipsized: elided, label: text, custom_tip: tooltip, mode: tooltip_mode },
        );
    }
}

/// Configuration for [`clipped_label`].
pub struct ClippedLabelSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub text: &'a str,
    pub max_w: f32,
    pub fixed_width: bool,
    pub min_h: f32,
    pub font: FontId,
    pub color: Color32,
    pub z_layer: ZLayer,
    pub tooltip: Option<&'a str>,
    pub record_meta: bool,
    pub record_value: bool,
    pub skip_offscreen: bool,
}

/// Render a single-line elided, selectable label with AccessKit role, truncation tooltip, and optional `FrameInspectMeta`.
pub fn clipped_label(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedLabelSpec<'_>) -> Option<Response> {
    let max_w = spec.max_w.max(16.0);
    let (galley, ellipsized) = elided_galley(ui.painter(), spec.text, spec.font, spec.color, max_w, false);
    let h = if spec.fixed_width { spec.min_h } else { galley.size().y.max(spec.min_h) };
    let w = if spec.fixed_width { max_w } else { galley.size().x.min(max_w) };
    let size = Vec2::new(w, h);
    if spec.skip_offscreen && !slot_visible_in_clip(ui, None, size) {
        ui.allocate_space(size);
        return None;
    }
    let (rect, resp) = ui.allocate_exact_size(size, static_text_sense(ui));
    paint_static_text(ui, &resp, Pos2::new(rect.left(), centered_singleline_text_y(ui.painter(), rect, &galley)), galley, spec.color);
    let full = spec.text.to_owned();
    let enabled = ui.is_enabled();
    resp.widget_info(move || WidgetInfo::labeled(Role::Label, enabled, full.clone()));
    let tokens = Tokens::get(ui.ctx());
    let resp = show_resolved_tooltip(
        &tokens,
        resp,
        ControlTooltipSpec { enabled, disabled_reason: None, ellipsized, label: spec.text, custom_tip: spec.tooltip, mode: TooltipMode::Standard },
    );
    if spec.record_meta {
        let value = spec.record_value.then(|| json!(spec.text));
        record_visible_viewport(
            ui,
            meta,
            &resp,
            FrameInspectEntryInput {
                widget_id: spec.widget_id,
                role: spec.role,
                label: spec.text,
                command_id: None,
                value,
                enabled,
                disabled_reason: None,
                z_layer: spec.z_layer,
                ellipsized,
                full_label: ellipsized.then_some(spec.text),
            },
        );
    }
    Some(resp)
}

/// Configuration for [`render_clipped_text`].
pub struct ClippedTextSpec<'a> {
    pub widget_id: &'a str,
    pub role: &'a str,
    pub text: &'a str,
    pub font_size: f32,
    pub color: Color32,
    pub z_layer: ZLayer,
    pub tooltip: Option<&'a str>,
    pub record_meta: bool,
}

/// Render a single-line clipped text label using proportional font sizing and inspect recording.
pub fn render_clipped_text(ui: &mut Ui, meta: &mut FrameInspectMeta, spec: ClippedTextSpec<'_>) -> Response {
    clipped_label(
        ui,
        meta,
        ClippedLabelSpec {
            widget_id: spec.widget_id,
            role: spec.role,
            text: spec.text,
            max_w: ui.available_width().max(24.0),
            fixed_width: false,
            min_h: 18.0,
            font: FontId::proportional(spec.font_size),
            color: spec.color,
            z_layer: spec.z_layer,
            tooltip: spec.tooltip,
            record_meta: spec.record_meta,
            record_value: true,
            skip_offscreen: false,
        },
    )
    .unwrap_or_else(|| ui.allocate_exact_size(Vec2::ZERO, Sense::hover()).1)
}
