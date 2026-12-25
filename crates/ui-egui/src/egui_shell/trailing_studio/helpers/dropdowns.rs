//! Two-column dropdown triggers, action-menu popups, and buffered scrub-unit spinner rows
//! for Trailing Studio Docks.

use curvebook_doc::SheetId;
use curvebook_math::SafeClamp;
use egui::{Color32, Pos2, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::egui_shell::form_ctx::FormCtx;
use crate::egui_shell::unit_spinners::{
    FONT_SIZE_STOPS, STROKE_WIDTH_STOPS, ScrubUnitFieldConfig, ScrubUnitFieldState, ScrubUnitKind, render_scrub_unit_field, studio_label_galley,
};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, ui_kit};
use crate::inspect::ZLayer;

use super::super::{PendingStudioEditOp, TrailingStudioEguiState};
use super::layout::{effective_disabled_reason, studio_two_col_widths};
use super::{StudioAxisTarget, StudioCtx, StudioEditCtx, StudioSeriesTarget};

#[derive(Clone, Copy)]
enum SwatchPreview {
    None,
    Single(Color32),
    Palette([Color32; 4]),
}

struct StudioTriggerShellSpec<'a> {
    id_salt: &'static str,
    widget_id: &'a str,
    label: &'a str,
    value_text: &'a str,
    is_mixed: bool,
    tooltip: &'a str,
    swatch: SwatchPreview,
    open: bool,
    enabled: bool,
    disabled_reason: Option<&'a str>,
    command_id: Option<&'a str>,
}

/// Shared two-column Inspector dropdown trigger shell parameterized by [`SwatchPreview`].
fn studio_trigger_shell(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioTriggerShellSpec<'_>,
) -> (egui::Response, bool) {
    let m = tokens.metrics;
    let width = ui.available_width().max(110.0);
    let height = m.min_hit_target_pt;
    // Measure the label before the off-screen exit so a wrapped row keeps one height while scrolling.
    let clean_label = spec.label.trim_end_matches([':', '：', ' ']);
    let combined_label = format!("{clean_label}: {}", spec.value_text);
    let has_label = !clean_label.is_empty();
    let (label_w, trigger_w) = if !has_label { (0.0, width) } else { studio_two_col_widths(width, tokens) };
    let lbl_fg = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
    let (lbl_galley_opt, lbl_ellipsized, row_h) = if has_label {
        let (g, el, h) = studio_label_galley(ui.painter(), clean_label, lbl_fg, label_w, tokens);
        (Some(g), el, h)
    } else {
        (None, false, height)
    };
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !spec.open && (row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
        return (resp, false);
    }

    let (row_rect, _) = ui.allocate_exact_size(Vec2::new(width, row_h), Sense::hover());
    let trigger_rect = if has_label {
        egui::Rect::from_min_size(Pos2::new(row_rect.right() - trigger_w, row_rect.center().y - height * 0.5), Vec2::new(trigger_w, height))
    } else {
        row_rect
    };
    let resp = ui
        .interact(trigger_rect, ui.make_persistent_id((spec.id_salt, spec.widget_id)), if spec.enabled { Sense::click() } else { Sense::hover() })
        .on_hover_cursor(if spec.enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default });

    let mut val_ellipsized = false;
    if ui.is_rect_visible(row_rect) {
        if let Some(lbl_galley) = lbl_galley_opt {
            let lbl_rect = egui::Rect::from_min_size(row_rect.min, Vec2::new(label_w, row_h));
            let lbl_y = if lbl_galley.rows.len() <= 1 {
                ui_kit::centered_singleline_text_y(ui.painter(), trigger_rect, &lbl_galley)
            } else {
                lbl_rect.center().y - lbl_galley.size().y * 0.5
            };
            ui.painter().with_clip_rect(lbl_rect).galley(Pos2::new(lbl_rect.left(), lbl_y), lbl_galley, lbl_fg);
        }

        let fill = if !spec.enabled {
            tokens.panel_bg
        } else if resp.is_pointer_button_down_on() {
            tokens.pressed_bg
        } else if spec.open {
            tokens.active_bg
        } else if resp.hovered() {
            tokens.hover_bg
        } else {
            tokens.input_bg
        };
        let border_col = if !spec.enabled {
            tokens.divider
        } else if spec.open {
            tokens.accent
        } else if resp.hovered() {
            tokens.border
        } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            tokens.input_border
        } else {
            tokens.divider
        };
        let r = egui::CornerRadius::same(m.radius_md);
        ui_kit::paint_rect_snapped(ui.painter(), trigger_rect, r, fill, Stroke::new(m.stroke_thin_pt, border_col), StrokeKind::Inside);
        if spec.enabled && resp.has_focus() {
            ui_kit::paint_focus_ring_snapped(ui.painter(), trigger_rect, r, tokens);
        }

        let mut cursor_x = trigger_rect.left() + m.space_sm;
        match spec.swatch {
            SwatchPreview::None => {}
            SwatchPreview::Single(sw) => {
                let sw_side = m.space_md + m.space_xs;
                let sw_rect = egui::Rect::from_min_size(Pos2::new(cursor_x, trigger_rect.center().y - sw_side * 0.5), Vec2::splat(sw_side));
                ui.painter().rect_filled(sw_rect, egui::CornerRadius::same(m.radius_sm), sw);
                ui.painter().rect_stroke(
                    sw_rect,
                    egui::CornerRadius::same(m.radius_sm),
                    Stroke::new(m.stroke_thin_pt, tokens.border),
                    StrokeKind::Inside,
                );
                cursor_x += sw_side + m.space_sm;
            }
            SwatchPreview::Palette(swatches) => {
                let strip_cell_w = m.space_xs + 1.0;
                let strip_h = m.space_md + m.space_xxs;
                let strip_w = strip_cell_w * 4.0;
                let strip_min = Pos2::new(cursor_x, trigger_rect.center().y - strip_h * 0.5);
                for (i, &sw) in swatches.iter().enumerate() {
                    let cell =
                        egui::Rect::from_min_size(Pos2::new(strip_min.x + (i as f32) * strip_cell_w, strip_min.y), Vec2::new(strip_cell_w, strip_h));
                    ui.painter().rect_filled(cell, egui::CornerRadius::ZERO, if spec.enabled { sw } else { tokens.text_disabled });
                }
                let strip_rect = egui::Rect::from_min_size(strip_min, Vec2::new(strip_w, strip_h));
                ui.painter().rect_stroke(
                    strip_rect,
                    egui::CornerRadius::same(m.radius_sm),
                    Stroke::new(m.stroke_thin_pt, tokens.divider),
                    StrokeKind::Inside,
                );
                cursor_x = strip_rect.right() + m.space_sm;
            }
        }

        let ppp = ui.painter().pixels_per_point();
        let chev_x = ui_kit::snap_px(trigger_rect.right() - m.space_md, ppp);
        let chev_y = ui_kit::snap_px(trigger_rect.center().y, ppp);
        let chev_col = if spec.enabled { tokens.text_muted } else { tokens.text_disabled };
        let chev_stroke = Stroke::new(ui_kit::snap_stroke_px(m.stroke_thin_pt * 1.5, ppp), chev_col);
        ui.painter().line_segment([Pos2::new(chev_x - 3.0, chev_y - 1.5), Pos2::new(chev_x, chev_y + 2.0)], chev_stroke);
        ui.painter().line_segment([Pos2::new(chev_x, chev_y + 2.0), Pos2::new(chev_x + 3.0, chev_y - 1.5)], chev_stroke);

        let fg = if !spec.enabled {
            tokens.text_disabled
        } else if spec.is_mixed {
            tokens.text_muted
        } else {
            tokens.text_primary
        };
        let text_max_w = (chev_x - m.space_sm - cursor_x).max(m.space_xl);
        let (galley, elided) =
            ui_kit::elided_galley(ui.painter(), spec.value_text, egui::FontId::proportional(m.font_ui_body_pt), fg, text_max_w, false);
        val_ellipsized = elided;
        let text_y = ui_kit::centered_singleline_text_y(ui.painter(), trigger_rect, &galley);
        ui.painter().with_clip_rect(trigger_rect).galley(Pos2::new(cursor_x, text_y), galley, fg);
    }

    let any_ellipsized = lbl_ellipsized || val_ellipsized;
    let acc_lbl = combined_label.clone();
    let en = spec.enabled;
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::ComboBox, en, acc_lbl.clone()));
    ui.ctx().accesskit_node_builder(resp.id, |node| node.set_expanded(spec.open));
    let eff_disabled_reason = effective_disabled_reason(spec.enabled, spec.disabled_reason, tokens.locale);
    let tip_title = if has_label { clean_label } else { spec.value_text };
    let resp = ui_kit::show_domain_help_tooltip(
        tokens,
        resp,
        ui_kit::ControlTooltipSpec {
            enabled: spec.enabled,
            disabled_reason: eff_disabled_reason,
            ellipsized: any_ellipsized,
            label: tip_title,
            custom_tip: (!spec.tooltip.is_empty()).then_some(spec.tooltip),
            mode: ui_kit::TooltipMode::Standard,
        },
    );
    FormCtx::workspace(ui, tokens, meta).record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(spec.widget_id, "combobox", &combined_label)
            .command_id(spec.command_id)
            .value(Some(json!(spec.value_text)))
            .enabled(spec.enabled)
            .disabled_reason(eff_disabled_reason)
            .ellipsized(val_ellipsized),
    );
    let clicked = spec.enabled && resp.clicked();
    (resp, clicked)
}

pub(in crate::egui_shell::trailing_studio) struct StudioPaletteTriggerSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) value_text: &'a str,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) swatches: [Color32; 4],
    pub(in crate::egui_shell::trailing_studio) open: bool,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
}

/// Two-column Inspector Palette dropdown trigger with inline 4-color swatch strip and chevron.
pub(in crate::egui_shell::trailing_studio) fn studio_palette_menu_trigger(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioPaletteTriggerSpec<'_>,
) -> (egui::Response, bool) {
    studio_trigger_shell(
        ui,
        tokens,
        meta,
        &StudioTriggerShellSpec {
            id_salt: "egui_shell.studio_palette_menu_trigger",
            widget_id: spec.widget_id,
            label: spec.label,
            value_text: spec.value_text,
            is_mixed: false,
            tooltip: spec.tooltip,
            swatch: SwatchPreview::Palette(spec.swatches),
            open: spec.open,
            enabled: spec.enabled,
            disabled_reason: None,
            command_id: Some("graph.setSpec"),
        },
    )
}

pub(in crate::egui_shell::trailing_studio) struct StudioMenuTriggerSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) value_text: &'a str,
    pub(in crate::egui_shell::trailing_studio) is_mixed: bool,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) swatch: Option<Color32>,
    pub(in crate::egui_shell::trailing_studio) open: bool,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
}

/// Two-column Inspector property dropdown row (`24 pt` tall): muted label on the left,
/// input-styled dropdown trigger with optional color swatch and chevron flush right.
pub(in crate::egui_shell::trailing_studio) fn studio_menu_trigger(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioMenuTriggerSpec<'_>,
    disabled_reason: Option<&str>,
) -> (egui::Response, bool) {
    studio_trigger_shell(
        ui,
        tokens,
        meta,
        &StudioTriggerShellSpec {
            id_salt: "egui_shell.studio_menu_trigger",
            widget_id: spec.widget_id,
            label: spec.label,
            value_text: spec.value_text,
            is_mixed: spec.is_mixed,
            tooltip: spec.tooltip,
            swatch: spec.swatch.map_or(SwatchPreview::None, SwatchPreview::Single),
            open: spec.open,
            enabled: spec.enabled,
            disabled_reason,
            command_id: spec.command_id,
        },
    )
}

pub(in crate::egui_shell::trailing_studio) struct StudioDropdownOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) selected: bool,
    pub(in crate::egui_shell::trailing_studio) value: T,
}

impl<'a, T> StudioDropdownOption<'a, T> {
    pub(in crate::egui_shell::trailing_studio) const fn new(widget_id: &'a str, label: &'a str, selected: bool, value: T) -> Self {
        Self { widget_id, label, selected, value }
    }
}

pub(in crate::egui_shell::trailing_studio) struct StudioDropdownPopupSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) popup_id: egui::Id,
    pub(in crate::egui_shell::trailing_studio) popup_widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) popup_title: &'a str,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
}

/// Render an open dropdown `action_menu_popup` for `options`, clearing `active_popup` on selection
/// or dismissal and returning the picked value.
pub(in crate::egui_shell::trailing_studio) fn show_studio_dropdown_popup<P: Copy + PartialEq, T: Copy>(
    ctx: &egui::Context,
    sctx: &mut StudioCtx<'_>,
    trigger_rect: egui::Rect,
    active_popup: &mut Option<P>,
    popup_tag: P,
    popup: &StudioDropdownPopupSpec<'_>,
    options: &[StudioDropdownOption<'_, T>],
) -> Option<T> {
    use crate::egui_shell::ui_kit::{ActionMenuAnchor, ActionMenuEntry, ActionMenuIcon, ActionMenuItem, ActionMenuSpec, action_menu_popup};
    if *active_popup != Some(popup_tag) || !popup.enabled {
        return None;
    }
    let entries: Vec<ActionMenuEntry<'_>> = options
        .iter()
        .map(|opt| {
            ActionMenuEntry::Item(
                ActionMenuItem::menu_item(opt.widget_id, opt.label)
                    .command_id(popup.command_id)
                    .selected(opt.selected)
                    .icon(Some(ActionMenuIcon::Check(opt.selected))),
            )
        })
        .collect();
    let out = action_menu_popup(
        ctx,
        sctx.tokens,
        Some(sctx.meta),
        ActionMenuSpec::dropdown(popup.popup_id, popup.popup_widget_id, popup.popup_title, ActionMenuAnchor::Trigger(trigger_rect)),
        &entries,
    );
    if let Some(hit) = out.clicked_entry
        && let Some(opt) = options.get(hit)
    {
        *active_popup = None;
        return Some(opt.value);
    }
    if out.dismissed {
        *active_popup = None;
    }
    None
}

fn studio_dropdown_menu<P: Copy + PartialEq, T: Copy>(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    popup_state: (&mut Option<P>, P),
    trigger: &StudioMenuTriggerSpec<'_>,
    popup: &StudioDropdownPopupSpec<'_>,
    options: &[StudioDropdownOption<'_, T>],
    disabled_reason: Option<&str>,
) -> Option<T> {
    let (active_popup, popup_tag) = popup_state;
    let is_open = *active_popup == Some(popup_tag);
    let (resp, clicked) = studio_menu_trigger(ui, sctx.tokens, sctx.meta, trigger, disabled_reason);
    if clicked {
        *active_popup = if is_open { None } else { Some(popup_tag) };
    }
    show_studio_dropdown_popup(ui.ctx(), sctx, resp.rect, active_popup, popup_tag, popup, options)
}

pub(in crate::egui_shell::trailing_studio) struct StudioMenuPatchSpec<'a, P> {
    pub(in crate::egui_shell::trailing_studio) popup_tag: P,
    pub(in crate::egui_shell::trailing_studio) popup_id: egui::Id,
    pub(in crate::egui_shell::trailing_studio) popup_widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) popup_title: &'a str,
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) value_text: &'a str,
    pub(in crate::egui_shell::trailing_studio) is_mixed: bool,
    pub(in crate::egui_shell::trailing_studio) tooltip: &'a str,
    pub(in crate::egui_shell::trailing_studio) swatch: Option<Color32>,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
}

/// Two-column dropdown trigger + popup menu that invokes `on_pick(value)` on selection,
/// with an optional domain-specific `disabled_reason` (`I4.7`).
pub(in crate::egui_shell::trailing_studio) fn studio_menu_patch_row<P: Copy + PartialEq, T: Copy>(
    ui: &mut egui::Ui,
    sctx: &mut StudioCtx<'_>,
    active_popup: &mut Option<P>,
    spec: &StudioMenuPatchSpec<'_, P>,
    options: &[StudioDropdownOption<'_, T>],
    disabled_reason: Option<&str>,
    on_pick: impl FnOnce(T),
) {
    let is_open = *active_popup == Some(spec.popup_tag);
    if let Some(picked) = studio_dropdown_menu(
        ui,
        sctx,
        (active_popup, spec.popup_tag),
        &StudioMenuTriggerSpec {
            widget_id: spec.widget_id,
            label: spec.label,
            value_text: spec.value_text,
            is_mixed: spec.is_mixed,
            tooltip: spec.tooltip,
            swatch: spec.swatch,
            open: is_open,
            enabled: spec.enabled,
            command_id: spec.command_id,
        },
        &StudioDropdownPopupSpec {
            popup_id: spec.popup_id,
            popup_widget_id: spec.popup_widget_id,
            popup_title: spec.popup_title,
            command_id: spec.command_id,
            enabled: spec.enabled,
        },
        options,
        disabled_reason,
    ) {
        on_pick(picked);
    }
}

fn preset_stops_for_field(field: &str) -> &'static [f64] {
    match field {
        "line_width_pt"
        | "stroke_width_pt"
        | "border_width_pt"
        | "outer_border_width_pt"
        | "gridline_width_pt"
        | "axis_line_width_pt"
        | "tick_width_pt" => STROKE_WIDTH_STOPS,
        "font_size_pt" | "title_font_size_pt" | "label_font_size_pt" => FONT_SIZE_STOPS,
        _ => &[],
    }
}

pub(in crate::egui_shell::trailing_studio) struct StudioLengthSpinnerSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'a str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) value_pt: f64,
    pub(in crate::egui_shell::trailing_studio) min_pt: f64,
    pub(in crate::egui_shell::trailing_studio) max_pt: f64,
    pub(in crate::egui_shell::trailing_studio) step_pt: f64,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) allow_unit_switch: bool,
    pub(in crate::egui_shell::trailing_studio) preset_stops: &'static [f64],
}

/// Outcome reported by buffered Studio spinners (`R17.10`, `#125`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::egui_shell::trailing_studio) enum StudioSpinnerOutcome {
    Idle,
    Pending(f64),
    Committed(f64),
    Cancelled,
}

fn studio_length_spinner_pt(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioLengthSpinnerSpec<'_>,
    state: &mut ScrubUnitFieldState,
    disabled_reason: Option<&str>,
) -> StudioSpinnerOutcome {
    let unit = if spec.allow_unit_switch && state.unit.is_length() { state.unit } else { ScrubUnitKind::Points };
    if !spec.allow_unit_switch && state.unit != ScrubUnitKind::Points {
        state.unit = ScrubUnitKind::Points;
    }
    let disp_in = unit.from_points(spec.value_pt);
    let disp_min = unit.from_points(spec.min_pt);
    let disp_max = unit.from_points(spec.max_pt);
    let step_disp = unit.from_points(spec.step_pt).max(0.001);
    let dec = match unit {
        ScrubUnitKind::Millimeters => 2,
        ScrubUnitKind::Inches => 3,
        _ => 1,
    };
    let eff_reason = effective_disabled_reason(spec.enabled, disabled_reason, tokens.locale);
    let cfg = ScrubUnitFieldConfig {
        command_id: spec.command_id,
        step_per_pt: step_disp,
        decimals: dec,
        enabled: spec.enabled,
        disabled_reason: eff_reason,
        allow_unit_switch: spec.allow_unit_switch,
        buffer_keyboard_steps: true,
        preset_stops: if unit == ScrubUnitKind::Points { spec.preset_stops } else { &[] },
        z_layer: ZLayer::Workspace,
        ..ScrubUnitFieldConfig::new(spec.widget_id, spec.label, disp_min, disp_max)
    };
    let out = render_scrub_unit_field(ui, disp_in, state, cfg, tokens, meta);
    let lo = spec.min_pt.min(spec.max_pt);
    let hi = spec.min_pt.max(spec.max_pt);
    if out.step_cancelled {
        StudioSpinnerOutcome::Cancelled
    } else if let Some(v) = out.committed_value {
        StudioSpinnerOutcome::Committed(out.display_unit.to_points(v).clamp_or_lo(lo, hi))
    } else if let Some(v) = out.pending_step_value {
        StudioSpinnerOutcome::Pending(out.display_unit.to_points(v).clamp_or_lo(lo, hi))
    } else {
        StudioSpinnerOutcome::Idle
    }
}

/// Workspace-layer dimensionless numeric spinner with buffered keyboard arrow stepping.
pub(in crate::egui_shell::trailing_studio) fn studio_numeric_spinner(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    value: f64,
    state: &mut ScrubUnitFieldState,
    cfg: ScrubUnitFieldConfig<'_>,
) -> StudioSpinnerOutcome {
    let ws_cfg = ScrubUnitFieldConfig { buffer_keyboard_steps: true, z_layer: ZLayer::Workspace, ..cfg };
    let out = render_scrub_unit_field(ui, value, state, ws_cfg, tokens, meta);
    if out.step_cancelled {
        StudioSpinnerOutcome::Cancelled
    } else if let Some(v) = out.committed_value {
        StudioSpinnerOutcome::Committed(v)
    } else if let Some(v) = out.pending_step_value {
        StudioSpinnerOutcome::Pending(v)
    } else {
        StudioSpinnerOutcome::Idle
    }
}

#[derive(Debug, Clone, Copy)]
pub(in crate::egui_shell::trailing_studio) enum StudioSpinnerKind {
    LengthPt { allow_unit_switch: bool },
    Numeric { decimals: usize },
}

pub(in crate::egui_shell::trailing_studio) struct StudioSpinnerRowSpec<'a> {
    pub(in crate::egui_shell::trailing_studio) widget_id: &'static str,
    pub(in crate::egui_shell::trailing_studio) label: &'a str,
    pub(in crate::egui_shell::trailing_studio) command_id: Option<&'a str>,
    pub(in crate::egui_shell::trailing_studio) field: &'static str,
    pub(in crate::egui_shell::trailing_studio) value: f64,
    pub(in crate::egui_shell::trailing_studio) min: f64,
    pub(in crate::egui_shell::trailing_studio) max: f64,
    pub(in crate::egui_shell::trailing_studio) step: f64,
    pub(in crate::egui_shell::trailing_studio) enabled: bool,
    pub(in crate::egui_shell::trailing_studio) kind: StudioSpinnerKind,
}

fn render_studio_spinner_row(
    ui: &mut egui::Ui,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    spec: &StudioSpinnerRowSpec<'_>,
    spinner_state: &mut ScrubUnitFieldState,
    disabled_reason: Option<&str>,
) -> StudioSpinnerOutcome {
    match spec.kind {
        StudioSpinnerKind::LengthPt { allow_unit_switch } => studio_length_spinner_pt(
            ui,
            tokens,
            meta,
            &StudioLengthSpinnerSpec {
                widget_id: spec.widget_id,
                label: spec.label,
                command_id: spec.command_id,
                value_pt: spec.value,
                min_pt: spec.min,
                max_pt: spec.max,
                step_pt: spec.step,
                enabled: spec.enabled,
                allow_unit_switch,
                preset_stops: preset_stops_for_field(spec.field),
            },
            spinner_state,
            disabled_reason,
        ),
        StudioSpinnerKind::Numeric { decimals } => {
            let eff_reason = effective_disabled_reason(spec.enabled, disabled_reason, tokens.locale);
            let cfg = ScrubUnitFieldConfig {
                command_id: spec.command_id,
                step_per_pt: spec.step,
                decimals,
                enabled: spec.enabled,
                disabled_reason: eff_reason,
                allow_unit_switch: false,
                preset_stops: preset_stops_for_field(spec.field),
                ..ScrubUnitFieldConfig::new(spec.widget_id, spec.label, spec.min, spec.max)
            };
            studio_numeric_spinner(ui, tokens, meta, spec.value, spinner_state, cfg)
        }
    }
}

/// Route a [`StudioSpinnerOutcome`] through buffered `stage_pending_edit`, direct commit, or cancel.
fn handle_studio_spinner_outcome(
    ui: &egui::Ui,
    ectx: &mut StudioEditCtx<'_>,
    control_id: &'static str,
    outcome: StudioSpinnerOutcome,
    make_op: impl FnOnce(f64) -> PendingStudioEditOp,
    on_commit: impl FnOnce(&mut TrailingStudioEguiState, f64, &mut PendingUiIntents),
) {
    match outcome {
        StudioSpinnerOutcome::Pending(val) => {
            ectx.state.stage_pending_edit(ui, ectx.app, control_id, make_op(val), false, ectx.intents);
        }
        StudioSpinnerOutcome::Committed(val) => {
            ectx.state.retain_pending_for_direct_commit(control_id);
            on_commit(ectx.state, val, ectx.intents);
        }
        StudioSpinnerOutcome::Cancelled => {
            ectx.state.clear_pending_for_control(control_id);
        }
        StudioSpinnerOutcome::Idle => {}
    }
}

/// Declarative series spinner row combining spinner rendering, pending-edit staging, and commit routing,
/// with an optional domain-specific `disabled_reason` (`I4.7`).
pub(in crate::egui_shell::trailing_studio) fn studio_series_spinner_row(
    ui: &mut egui::Ui,
    ectx: &mut StudioEditCtx<'_>,
    target: StudioSeriesTarget<'_>,
    spec: &StudioSpinnerRowSpec<'_>,
    disabled_reason: Option<&str>,
    spinner_state: impl FnOnce(&mut TrailingStudioEguiState) -> &mut ScrubUnitFieldState,
    on_commit: impl FnOnce(&mut TrailingStudioEguiState, f64, &mut PendingUiIntents),
) {
    let outcome = render_studio_spinner_row(ui, ectx.tokens, ectx.meta, spec, spinner_state(ectx.state), disabled_reason);
    handle_studio_spinner_outcome(
        ui,
        ectx,
        spec.widget_id,
        outcome,
        |value| PendingStudioEditOp::GraphSeries {
            sheet_id: target.sheet_id.clone(),
            series_index: target.series_index,
            apply_all: target.apply_all,
            field: spec.field,
            value,
            anchor: spec.value,
        },
        on_commit,
    );
}

/// Declarative graph-spec spinner row combining spinner rendering, value normalization, pending-edit staging, and commit routing.
pub(in crate::egui_shell::trailing_studio) fn studio_spec_spinner_row(
    ui: &mut egui::Ui,
    ectx: &mut StudioEditCtx<'_>,
    sheet_id: &SheetId,
    spec: &StudioSpinnerRowSpec<'_>,
    spinner_state: impl FnOnce(&mut TrailingStudioEguiState) -> &mut ScrubUnitFieldState,
    normalize: impl FnOnce(f64) -> f64,
    on_commit: impl FnOnce(&mut TrailingStudioEguiState, f64, &mut PendingUiIntents),
) {
    let outcome = match render_studio_spinner_row(ui, ectx.tokens, ectx.meta, spec, spinner_state(ectx.state), None) {
        StudioSpinnerOutcome::Pending(val) => StudioSpinnerOutcome::Pending(normalize(val)),
        StudioSpinnerOutcome::Committed(val) => StudioSpinnerOutcome::Committed(normalize(val)),
        other => other,
    };
    handle_studio_spinner_outcome(
        ui,
        ectx,
        spec.widget_id,
        outcome,
        |value| PendingStudioEditOp::GraphSpec { sheet_id: sheet_id.clone(), field: spec.field, value, anchor: spec.value },
        on_commit,
    );
}

/// Declarative axis spinner row combining spinner rendering, pending-edit staging, and commit routing.
pub(in crate::egui_shell::trailing_studio) fn studio_axis_spinner_row(
    ui: &mut egui::Ui,
    ectx: &mut StudioEditCtx<'_>,
    target: StudioAxisTarget<'_>,
    spec: &StudioSpinnerRowSpec<'_>,
    spinner_state: impl FnOnce(&mut TrailingStudioEguiState) -> &mut ScrubUnitFieldState,
    on_commit: impl FnOnce(&mut TrailingStudioEguiState, f64, &mut PendingUiIntents),
) {
    let outcome = render_studio_spinner_row(ui, ectx.tokens, ectx.meta, spec, spinner_state(ectx.state), None);
    handle_studio_spinner_outcome(
        ui,
        ectx,
        spec.widget_id,
        outcome,
        |value| PendingStudioEditOp::GraphAxis {
            sheet_id: target.sheet_id.clone(),
            axis_target: target.axis_target,
            segment_index: target.segment_index,
            field: spec.field,
            value,
            anchor: spec.value,
        },
        on_commit,
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wrapped_dropdown_row_keeps_its_height_when_scrolled_off_screen() {
        let tokens = Tokens::default();
        let spec = StudioTriggerShellSpec {
            id_salt: "test",
            widget_id: "test.wrapped",
            label: "Outline thickness",
            value_text: "Solid",
            is_mixed: false,
            tooltip: "",
            swatch: SwatchPreview::None,
            open: false,
            enabled: true,
            disabled_reason: None,
            command_id: None,
        };
        let height_at = |top: f32| {
            let ctx = egui::Context::default();
            let mut meta = FrameInspectMeta::default();
            let mut height = 0.0;
            let screen = egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(220.0, 120.0));
            ctx.run_ui(egui::RawInput { screen_rect: Some(screen), ..Default::default() }, |ui| {
                let row = egui::Rect::from_min_size(Pos2::new(0.0, top), Vec2::new(220.0, 200.0));
                ui.scope_builder(egui::UiBuilder::new().max_rect(row), |ui| {
                    let start = ui.cursor().top();
                    let _ = studio_trigger_shell(ui, &tokens, &mut meta, &spec);
                    height = ui.min_rect().bottom() - start;
                });
            })
            .drop_without_applying_deltas();
            height
        };
        let on_screen = height_at(10.0);
        assert!(on_screen > tokens.metrics.min_hit_target_pt, "label must wrap for this test, got {on_screen}");
        assert!((height_at(400.0) - on_screen).abs() < 0.01);
    }
}
