//! Clean-room scrubbable numeric input and physical unit converter (`mm` <-> `in` <-> `pt`)
//! buffered for single-commit `Session::execute` (`Caller::Ui`) settlement (`R15.4`,
//! `gui-layout-spec.md` §9.3).

pub mod stepper;
mod types;

use curvebook_math::SafeClamp;
use egui::{Align2, CornerRadius, CursorIcon, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::json;

use crate::i18n::{LocalePreset, tr};
use crate::inspect::ZLayer;
use crate::power_wizard::without_rounding_dust;

use super::form_ctx::NumericBounds;
use super::icons::{ICON_INLINE_PT, IconId, IconWeight, paint_icon_at};
use super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};

pub use stepper::{
    FONT_SIZE_STOPS, MARKER_SIZE_STOPS, MAX_STEP_COUNT, STROKE_WIDTH_STOPS, parse_relative_percent_draft, step_through_stops, step_to_multiple,
};
use types::format_display_number;
pub use types::{ScrubUnitFieldState, ScrubUnitKind, parse_scrub_text_input};

const fn scrub_tooltip_mode(z_layer: ZLayer) -> super::ui_kit::TooltipMode {
    if matches!(z_layer, ZLayer::ModalDialog) { super::ui_kit::TooltipMode::ModalAlwaysOpen } else { super::ui_kit::TooltipMode::Standard }
}

fn scrub_invalid_err_key(widget_id: &str) -> Id {
    Id::unique(("scrub_unit_invalid_err", widget_id))
}

fn scrub_owner_scope_key() -> Id {
    Id::unique("scrub_unit_owner_scope")
}

/// Record which sheet, dialog, and selected object this pass's spinners edit.
///
/// Spinner widget ids are shared by every sheet, so an "invalid value" message is only shown while
/// the owner and the value it was raised for are both unchanged.
pub(crate) fn set_scrub_owner_scope(ctx: &egui::Context, owner: impl std::hash::Hash + std::fmt::Debug) {
    let scope = Id::unique(("scrub_unit_owner", owner));
    ctx.data_mut(|d| d.insert_temp(scrub_owner_scope_key(), scope));
}

fn scrub_owner_scope(ctx: &egui::Context) -> Option<Id> {
    ctx.data(|d| d.get_temp::<Id>(scrub_owner_scope_key()))
}

#[derive(Clone)]
struct ScrubInvalidError {
    message: String,
    owner: Option<Id>,
    value_bits: u64,
}

fn clear_scrub_invalid_error(ctx: &egui::Context, widget_id: &str) {
    ctx.data_mut(|d| d.remove::<ScrubInvalidError>(scrub_invalid_err_key(widget_id)));
}

fn set_scrub_invalid_error(ctx: &egui::Context, widget_id: &str, value: f64, message: String) {
    let err = ScrubInvalidError { message, owner: scrub_owner_scope(ctx), value_bits: value.to_bits() };
    ctx.data_mut(|d| d.insert_temp(scrub_invalid_err_key(widget_id), err));
}

fn get_scrub_invalid_error(ctx: &egui::Context, widget_id: &str, value: f64) -> Option<String> {
    let err = ctx.data(|d| d.get_temp::<ScrubInvalidError>(scrub_invalid_err_key(widget_id)))?;
    if err.owner == scrub_owner_scope(ctx) && err.value_bits == value.to_bits() {
        return Some(err.message);
    }
    clear_scrub_invalid_error(ctx, widget_id);
    None
}

/// Visual and behavioral configuration for `render_scrub_unit_field`.
#[derive(Debug, Clone, Copy)]
pub struct ScrubUnitFieldConfig<'a> {
    pub widget_id: &'a str,
    pub label: &'a str,
    pub command_id: Option<&'a str>,
    pub min: f64,
    pub max: f64,
    pub step_per_pt: f64,
    pub decimals: usize,
    pub enabled: bool,
    pub disabled_reason: Option<&'a str>,
    pub allow_unit_switch: bool,
    /// Opt-in buffered keyboard arrow stepping (`R17.10`, `#125`). Defaults to `false` so
    /// non-live modal/preferences spinners keep immediate local stepping.
    pub buffer_keyboard_steps: bool,
    /// Optional sorted preset stops (e.g., [`STROKE_WIDTH_STOPS`], [`MARKER_SIZE_STOPS`],
    /// [`FONT_SIZE_STOPS`]) snapped to by discrete keyboard arrow stepping via [`step_through_stops`].
    pub preset_stops: &'static [f64],
    pub z_layer: ZLayer,
}

impl<'a> ScrubUnitFieldConfig<'a> {
    /// Construct a bounded scrubbable unit configuration with sane defaults.
    #[must_use]
    pub const fn new(widget_id: &'a str, label: &'a str, min: f64, max: f64) -> Self {
        Self {
            widget_id,
            label,
            command_id: None,
            min,
            max,
            step_per_pt: 0.5,
            decimals: 2,
            enabled: true,
            disabled_reason: None,
            allow_unit_switch: true,
            buffer_keyboard_steps: false,
            preset_stops: &[],
            z_layer: ZLayer::ModalDialog,
        }
    }
}

/// Output produced by `render_scrub_unit_field` for one settled/layout frame.
#[derive(Debug, Clone)]
pub struct ScrubUnitFieldOutput {
    pub response: egui::Response,
    pub display_value: f64,
    pub display_unit: ScrubUnitKind,
    /// `Some(value)` strictly once on drag release, `Enter`/`Space`, focus-loss, or unbuffered
    /// discrete arrow step (never during active pointer drag or buffered arrow stepping).
    pub committed_value: Option<f64>,
    /// `Some(value)` when `buffer_keyboard_steps` is enabled and an arrow step updated the
    /// live display value this frame without committing yet.
    pub pending_step_value: Option<f64>,
    /// `true` when `Escape` cancelled an active buffered keyboard step burst this frame.
    pub step_cancelled: bool,
}

/// Render a clean-room horizontal drag-to-scrub & text-editable unit spinner with single-commit buffering.
///
/// The returned `committed_value` fires only once when editing finishes (drag release, `Enter`, or focus loss)
/// so callers enqueue `PendingUiIntents` once per gesture rather than spamming undo history.
struct ScrubChipBounds {
    min_val: f64,
    max_val: f64,
    active_display: f64,
    clamped_in: f64,
    decimals: usize,
    chip_w: f32,
    unit_w: f32,
    focus_edit_flag: Id,
    focus_chip_flag: Id,
}

struct ScrubFrameCtx<'a> {
    bounds: &'a ScrubChipBounds,
    cfg: ScrubUnitFieldConfig<'a>,
    preset: &'a LocalePreset,
    tokens: &'a Tokens,
}

#[derive(Default)]
struct ScrubInteractionOutcome {
    committed_value: Option<f64>,
    pending_step_value: Option<f64>,
    step_cancelled: bool,
}

fn render_scrub_text_editor(ui: &mut Ui, ctx: &ScrubFrameCtx<'_>, state: &mut ScrubUnitFieldState, out: &mut ScrubInteractionOutcome) {
    let ScrubFrameCtx { bounds, cfg, preset, tokens } = *ctx;
    let edit_id = Id::unique(("scrub_unit_edit", cfg.widget_id));
    let row_h = tokens.metrics.min_hit_target_pt;
    let edit = ui
        .allocate_ui_with_layout(Vec2::new(bounds.chip_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            super::ui_kit::input_border_scope(ui, tokens, |ui| {
                ui.add(
                    super::ui_kit::singleline_text_edit(&mut state.draft_text)
                        .id(edit_id)
                        .desired_width(bounds.chip_w)
                        .min_size(Vec2::new(bounds.chip_w, row_h))
                        .align(Align2::CENTER_CENTER),
                )
            })
        })
        .inner;
    let clean_lbl = cfg.label.trim_end_matches([':', '：', ' ']);
    let edit_a11y = if state.unit.suffix().is_empty() { clean_lbl.to_owned() } else { format!("{clean_lbl} ({})", state.unit.suffix()) };
    if !edit_a11y.trim().is_empty() {
        ui.ctx().accesskit_node_builder(edit.id, |node| node.set_label(edit_a11y));
    }
    if ui.ctx().data(|d| d.get_temp::<bool>(bounds.focus_edit_flag)).unwrap_or(false) {
        edit.request_focus();
        ui.ctx().data_mut(|d| d.remove::<bool>(bounds.focus_edit_flag));
    }
    let enter_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter);
    let escape_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape);
    if escape_pressed {
        state.editing = false;
        state.opened_draft_text.clear();
        state.draft_text.clear();
        state.drag_current_value = bounds.clamped_in;
        clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
        out.step_cancelled = true;
        ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_chip_flag, true));
        ui.ctx().request_repaint();
    } else if enter_pressed || edit.lost_focus() {
        let was_dirty = state.draft_text != state.opened_draft_text;
        state.opened_draft_text.clear();
        if was_dirty {
            let (typed_min, typed_max) = if state.refuse_out_of_range { (f64::MIN, f64::MAX) } else { (bounds.min_val, bounds.max_val) };
            let typed = (state.unit != ScrubUnitKind::Percent)
                .then(|| parse_relative_percent_draft(&state.draft_text, state.drag_anchor_value, preset, typed_min, typed_max))
                .flatten()
                .or_else(|| {
                    let (parsed_val, typed_unit) = parse_scrub_text_input(&state.draft_text, state.unit, preset)?;
                    let converted = match typed_unit {
                        Some(u) if u.is_length() && state.unit.is_length() => u.convert(parsed_val, state.unit),
                        _ => parsed_val,
                    };
                    converted.is_finite().then(|| converted.clamp_or_lo(typed_min, typed_max))
                });
            let (range_min, range_max) = (cfg.min.min(cfg.max), cfg.max.max(cfg.min));
            let out_of_range = typed.is_some_and(|v| v < range_min || v > range_max);
            let parsed_ok = typed.is_some() && !out_of_range;
            if let Some(finalized) = typed.filter(|_| parsed_ok) {
                state.drag_current_value = finalized;
                state.last_committed_value = Some(finalized);
                out.committed_value = Some(finalized);
            }
            if parsed_ok || state.draft_text.trim().is_empty() {
                clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
            } else {
                let raw = state.draft_text.trim();
                let err_msg = if out_of_range {
                    NumericBounds::ClosedRange(range_min, range_max).range_message(preset, clean_lbl)
                } else if clean_lbl.is_empty() {
                    tr(tokens.locale, "scrub.err.invalid_value").replace("{value}", raw)
                } else {
                    // Fill the label first: `raw` is user text and may itself contain `{name}`.
                    tr(tokens.locale, "scrub.err.invalid_value_named").replace("{name}", clean_lbl).replace("{value}", raw)
                };
                set_scrub_invalid_error(ui.ctx(), cfg.widget_id, bounds.clamped_in, err_msg);
            }
        }
        state.editing = false;
        if enter_pressed {
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_chip_flag, true));
            ui.ctx().request_repaint();
        }
    }
}

fn render_scrub_value_chip(ui: &mut Ui, ctx: &ScrubFrameCtx<'_>, state: &mut ScrubUnitFieldState, out: &mut ScrubInteractionOutcome) {
    let ScrubFrameCtx { bounds, cfg, preset, tokens } = *ctx;
    let m = tokens.metrics;
    let formatted = format_display_number(bounds.active_display, bounds.decimals, preset);
    let clean_label = cfg.label.trim_end_matches([':', '：', ' ']);
    let has_invalid_err = get_scrub_invalid_error(ui.ctx(), cfg.widget_id, bounds.clamped_in).is_some();
    let (chip_rect, val_btn) = ui.allocate_exact_size(Vec2::new(bounds.chip_w, m.min_hit_target_pt), Sense::click_and_drag());
    let just_focused = cfg.enabled && ui.ctx().data(|d| d.get_temp::<bool>(bounds.focus_chip_flag)).unwrap_or(false);
    if just_focused {
        val_btn.request_focus();
        ui.ctx().data_mut(|d| d.remove::<bool>(bounds.focus_chip_flag));
    }
    let chip_bg = if !cfg.enabled {
        tokens.panel_bg
    } else if state.dragging || state.stepping {
        tokens.active_bg
    } else if val_btn.hovered() {
        tokens.hover_bg
    } else {
        tokens.input_bg
    };
    let chip_border = if !cfg.enabled {
        tokens.divider
    } else if has_invalid_err {
        tokens.error
    } else if state.dragging || state.stepping {
        tokens.accent
    } else if val_btn.hovered() {
        tokens.border
    } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) || cfg.z_layer != ZLayer::Workspace {
        tokens.input_border
    } else {
        tokens.divider
    };
    let r_md = CornerRadius::same(m.radius_md);
    super::ui_kit::paint_rect_snapped(ui.painter(), chip_rect, r_md, chip_bg, Stroke::new(m.stroke_thin_pt, chip_border), egui::StrokeKind::Inside);
    if cfg.enabled && val_btn.has_focus() {
        super::ui_kit::paint_focus_ring_snapped(ui.painter(), chip_rect, r_md, tokens);
    }

    if cfg.enabled && state.dragging && bounds.max_val > bounds.min_val {
        let frac = ((bounds.active_display - bounds.min_val) / (bounds.max_val - bounds.min_val)).clamp_or_lo(0.0, 1.0) as f32;
        let fill_w = (chip_rect.width() * frac).max(m.space_xxs);
        let bar = Rect::from_min_max(
            Pos2::new(chip_rect.left() + m.stroke_thin_pt, chip_rect.bottom() - m.space_xxs - m.stroke_thin_pt),
            Pos2::new((chip_rect.left() + fill_w).min(chip_rect.right() - m.stroke_thin_pt), chip_rect.bottom() - m.stroke_thin_pt),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(1), tokens.accent);
    }

    let val_fg = if cfg.enabled { tokens.text_primary } else { tokens.text_disabled };
    let val_font = super::fonts::aligned_numeral_font_id(ui.ctx(), tokens);
    let val_galley = ui.painter().layout_no_wrap(formatted.clone(), val_font, val_fg);
    let val_y = super::ui_kit::centered_singleline_text_y(ui.painter(), chip_rect, &val_galley);
    ui.painter().with_clip_rect(chip_rect.shrink(m.space_xxs).intersect(ui.clip_rect())).galley(
        Pos2::new(chip_rect.left() + m.space_xs, val_y),
        val_galley,
        val_fg,
    );

    let unit_sfx = state.unit.suffix();
    let val_a11y = match (clean_label.is_empty(), unit_sfx.is_empty()) {
        (true, true) => formatted.clone(),
        (true, false) => format!("{formatted} {unit_sfx}"),
        (false, true) => format!("{clean_label}: {formatted}"),
        (false, false) => format!("{clean_label}: {formatted} {unit_sfx}"),
    };
    val_btn.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, cfg.enabled, val_a11y.clone()));
    if !cfg.enabled
        && let Some(reason) = cfg.disabled_reason
    {
        ui.ctx().accesskit_node_builder(val_btn.id, |node| node.set_description(reason.to_owned()));
    }

    if cfg.enabled {
        if val_btn.hovered() && !state.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        apply_drag_interaction(&val_btn, ui, cfg, bounds, state, &mut out.committed_value, &mut out.step_cancelled);

        let has_chip_focus = val_btn.has_focus() || just_focused;
        let kb_activate = has_chip_focus && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
        if val_btn.clicked() && !kb_activate && !state.dragging {
            if state.stepping {
                state.stepping = false;
                out.step_cancelled = true;
            }
            state.drag_anchor_value = bounds.active_display;
            state.editing = true;
            state.opened_draft_text = formatted.clone();
            state.draft_text = formatted;
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
        } else if has_chip_focus && !val_btn.lost_focus() {
            handle_chip_keyboard(ui, ctx, state, out);
        } else if state.stepping {
            if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape) {
                state.drag_current_value = state.drag_anchor_value;
                state.stepping = false;
                out.step_cancelled = true;
            } else {
                state.stepping = false;
                let finalized = state.drag_current_value.clamp_or_lo(bounds.min_val, bounds.max_val);
                if (finalized - bounds.clamped_in).abs() > 1e-9 {
                    state.last_committed_value = Some(finalized);
                    out.committed_value = Some(finalized);
                }
            }
        }
        if has_chip_focus && !val_btn.lost_focus() && !state.editing {
            // Lock arrow keys (and Escape while stepping) onto this chip for the next frame so
            // egui's directional focus navigation does not steal focus mid-burst (`R17.10`, `#125`).
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    val_btn.id,
                    egui::EventFilter { tab: false, horizontal_arrows: true, vertical_arrows: true, escape: state.stepping },
                );
            });
        }
    } else if let Some(reason) = cfg.disabled_reason {
        let _ = super::ui_kit::show_tooltip_with_mode(
            &val_btn,
            tokens,
            super::ui_kit::TooltipSpec::new(clean_label).with_disabled_reason(reason),
            scrub_tooltip_mode(cfg.z_layer),
        );
    }
}

fn apply_keyboard_step(
    cur: f64,
    normal_steps: i32,
    total_step: f64,
    has_fine: bool,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
) -> f64 {
    let raw_next = if !cfg.preset_stops.is_empty() && normal_steps != 0 && !has_fine {
        let base_step = (2.0 * cfg.step_per_pt).max(1e-6);
        step_through_stops(cur, base_step, normal_steps, cfg.preset_stops, |a, b| {
            format_display_number(a, bounds.decimals, preset) == format_display_number(b, bounds.decimals, preset)
        })
    } else {
        cur + total_step * cfg.step_per_pt.max(1e-6)
    };
    raw_next.clamp_or_lo(bounds.min_val, bounds.max_val)
}

fn handle_chip_keyboard(ui: &Ui, ctx: &ScrubFrameCtx<'_>, state: &mut ScrubUnitFieldState, out: &mut ScrubInteractionOutcome) {
    let ScrubFrameCtx { bounds, cfg, preset, .. } = *ctx;
    let mut total_step = 0.0_f64;
    let mut normal_steps: i32 = 0;
    let mut has_fine = false;
    let mut had_arrow = false;
    ui.input_mut(|i| {
        i.events.retain(|ev| {
            if let egui::Event::Key { key, pressed: true, modifiers, .. } = ev
                && !modifiers.ctrl
                && !modifiers.command
                && !modifiers.mac_cmd
                && !modifiers.alt
            {
                let dir = match key {
                    Key::ArrowUp | Key::ArrowRight => 1,
                    Key::ArrowDown | Key::ArrowLeft => -1,
                    _ => 0,
                };
                if dir != 0 {
                    had_arrow = true;
                    if modifiers.shift {
                        has_fine = true;
                        total_step += f64::from(dir) * 0.2;
                    } else {
                        normal_steps = normal_steps.saturating_add(dir);
                        total_step += f64::from(dir) * 2.0;
                    }
                    return false;
                }
            }
            true
        });
    });

    if !cfg.buffer_keyboard_steps {
        if had_arrow {
            clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
            let next = apply_keyboard_step(bounds.clamped_in, normal_steps, total_step, has_fine, bounds, &cfg, preset);
            state.drag_current_value = next;
            state.last_committed_value = Some(next);
            out.committed_value = Some(next);
        } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
        {
            clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
            state.drag_anchor_value = bounds.clamped_in;
            state.editing = true;
            state.draft_text = format_display_number(bounds.clamped_in, bounds.decimals, preset);
            state.opened_draft_text = state.draft_text.clone();
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
        }
        return;
    }

    if had_arrow {
        clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
        if !state.stepping {
            state.drag_anchor_value = bounds.clamped_in;
            state.drag_current_value = bounds.clamped_in;
            state.stepping = true;
        }
        let next = apply_keyboard_step(state.drag_current_value, normal_steps, total_step, has_fine, bounds, &cfg, preset);
        state.drag_current_value = next;
        out.pending_step_value = Some(next);
    } else if state.stepping {
        if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape) {
            state.drag_current_value = state.drag_anchor_value;
            state.stepping = false;
            out.step_cancelled = true;
        } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
        {
            state.stepping = false;
            let finalized = state.drag_current_value.clamp_or_lo(bounds.min_val, bounds.max_val);
            if (finalized - bounds.clamped_in).abs() > 1e-9 {
                state.last_committed_value = Some(finalized);
                out.committed_value = Some(finalized);
            }
        }
    } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
        || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
    {
        state.drag_anchor_value = bounds.clamped_in;
        state.editing = true;
        state.draft_text = format_display_number(bounds.clamped_in, bounds.decimals, preset);
        state.opened_draft_text = state.draft_text.clone();
        ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
    }
}

fn render_scrub_unit_badge(
    ui: &mut Ui,
    ctx: &ScrubFrameCtx<'_>,
    meta: &mut FrameInspectMeta,
    state: &mut ScrubUnitFieldState,
    out: &mut ScrubInteractionOutcome,
) -> bool {
    let ScrubFrameCtx { bounds, cfg, preset, tokens } = *ctx;
    let m = tokens.metrics;
    let tip_mode = scrub_tooltip_mode(cfg.z_layer);
    let clean_label = cfg.label.trim_end_matches([':', '：', ' ']);
    let mut converted = false;
    if state.unit.is_length() && cfg.allow_unit_switch {
        let unit_lbl = state.unit.suffix();
        let next_unit_lbl = state.unit.next_length_unit().suffix();
        let (u_rect, unit_btn) =
            ui.allocate_exact_size(Vec2::new(bounds.unit_w, m.min_hit_target_pt), if cfg.enabled { Sense::click() } else { Sense::hover() });
        let mut unit_btn = unit_btn.on_hover_cursor(if cfg.enabled { CursorIcon::PointingHand } else { CursorIcon::Default });
        let u_bg = if !cfg.enabled {
            egui::Color32::TRANSPARENT
        } else if unit_btn.is_pointer_button_down_on() {
            tokens.pressed_bg
        } else if unit_btn.hovered() {
            tokens.hover_bg
        } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) {
            tokens.surface_card
        } else {
            egui::Color32::TRANSPARENT
        };
        let r_md = CornerRadius::same(m.radius_md);
        super::ui_kit::paint_rect_snapped(
            ui.painter(),
            u_rect,
            r_md,
            u_bg,
            super::ui_kit::control_stroke(tokens, cfg.enabled, false, unit_btn.hovered()),
            egui::StrokeKind::Inside,
        );
        if cfg.enabled && unit_btn.has_focus() {
            super::ui_kit::paint_focus_ring_snapped(ui.painter(), u_rect, r_md, tokens);
        }
        let unit_fg = if cfg.enabled { tokens.text_primary } else { tokens.text_disabled };
        let unit_galley = ui.painter().layout_no_wrap(unit_lbl.to_owned(), FontId::proportional(m.font_ui_small_pt), unit_fg);
        let unit_x = super::ui_kit::snap_px(u_rect.center().x - unit_galley.size().x * 0.5, ui.painter().pixels_per_point());
        let unit_y = super::ui_kit::centered_singleline_text_y(ui.painter(), u_rect, &unit_galley);
        ui.painter().with_clip_rect(u_rect.intersect(ui.clip_rect())).galley(Pos2::new(unit_x, unit_y), unit_galley, unit_fg);

        let unit_a11y = if clean_label.is_empty() { format!("Unit: {unit_lbl}") } else { format!("{clean_label} unit: {unit_lbl}") };
        let ak_lbl = unit_a11y.clone();
        let unit_enabled = cfg.enabled;
        unit_btn.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, unit_enabled, ak_lbl.clone()));
        if !cfg.enabled
            && let Some(reason) = cfg.disabled_reason
        {
            ui.ctx().accesskit_node_builder(unit_btn.id, |node| node.set_description(reason.to_owned()));
        }

        if cfg.enabled {
            let tip_title = if clean_label.is_empty() { format!("Unit ({unit_lbl})") } else { format!("{clean_label} ({unit_lbl})") };
            let tip_summary = format!("Click to switch unit to {next_unit_lbl}");
            unit_btn = super::ui_kit::show_tooltip_with_mode(
                &unit_btn,
                tokens,
                super::ui_kit::TooltipSpec::new(&tip_title).with_summary(&tip_summary),
                tip_mode,
            );
        } else if let Some(reason) = cfg.disabled_reason {
            unit_btn = super::ui_kit::show_tooltip_with_mode(
                &unit_btn,
                tokens,
                super::ui_kit::TooltipSpec::new(clean_label).with_disabled_reason(reason),
                tip_mode,
            );
        }

        let unit_wid = format!("{}.unit", cfg.widget_id);
        super::ui_kit::record_visible_viewport(
            ui,
            meta,
            &unit_btn,
            FrameInspectEntryInput {
                widget_id: &unit_wid,
                role: "button",
                label: &unit_a11y,
                command_id: None,
                value: Some(json!(unit_lbl)),
                enabled: cfg.enabled,
                disabled_reason: cfg.disabled_reason,
                z_layer: cfg.z_layer,
                ellipsized: false,
                full_label: None,
            },
        );

        if cfg.enabled && unit_btn.clicked() {
            let prev = state.unit;
            let next = prev.next_length_unit();
            state.drag_anchor_value = prev.convert(state.drag_anchor_value, next);
            state.drag_current_value = prev.convert(state.drag_current_value, next);
            if let Some(prev_last) = state.last_committed_value {
                state.last_committed_value = Some(prev.convert(prev_last, next));
            }
            if let Some(prev_commit) = out.committed_value {
                out.committed_value = Some(prev.convert(prev_commit, next));
            }
            if let Some(prev_pending) = out.pending_step_value {
                out.pending_step_value = Some(prev.convert(prev_pending, next));
            }
            state.unit = next;
            converted = true;
            if state.editing {
                let display_val = out.committed_value.unwrap_or_else(|| prev.convert(bounds.clamped_in, next));
                state.draft_text = format_display_number(display_val, bounds.decimals, preset);
                state.opened_draft_text = state.draft_text.clone();
            }
        }
    } else if !state.unit.suffix().is_empty() {
        let color = if cfg.enabled { tokens.text_muted } else { tokens.text_disabled };
        ui.add_sized(Vec2::new(bounds.unit_w, m.min_hit_target_pt), egui::Label::new(egui::RichText::new(state.unit.suffix()).small().color(color)));
    }
    converted
}

/// Shared horizontal gap between the label and control columns in 2-column Inspector rows (`V4.2`, `V4.11`).
#[must_use]
pub const fn studio_two_col_gap(tokens: &Tokens) -> f32 {
    tokens.metrics.space_xs
}

/// Shared right-hand control-column width for 2-column Inspector and modal settings rows (`V4.11`, `R10.65`).
///
/// Used identically by [`render_scrub_unit_field`], `studio_two_col_widths`, and wide modal
/// settings cards (`Export Figure`, `Page Layout Composer`) so sibling dropdowns, segmented
/// pickers, and scrub-unit spinners share one vertical leading edge with zero horizontal jumps.
#[must_use]
pub fn studio_control_col_width(avail_w: f32, tokens: &Tokens) -> f32 {
    let min_right = (tokens.metrics.min_hit_target_pt * 4.25).max(102.0);
    if avail_w > 340.0 { (avail_w * 0.54).clamp_or_lo(148.0, 310.0) } else { (avail_w * 0.55).clamp_or_lo(min_right, 148.0) }
}

/// Shared two-column `(label_w, control_w)` split matching [`render_scrub_unit_field`] (`V4.11`, `V7.8`).
#[must_use]
pub(crate) fn studio_two_col_widths(avail_w: f32, tokens: &Tokens) -> (f32, f32) {
    let m = tokens.metrics;
    let gap = studio_two_col_gap(tokens);
    let right = studio_control_col_width(avail_w, tokens);
    let left = (avail_w - right - gap).max(40.0);
    let final_right = (avail_w - left - gap).max(m.min_hit_target_pt * 3.0);
    (left, final_right)
}

/// Lay out a 2-column Inspector label in `label_w`, wrapping up to 2 lines before eliding (`V4.11`, `V5.7`).
///
/// Returns `(galley, ellipsized, row_height)` so normal labels stay `min_hit_target_pt` (`24 pt`)
/// tall while longer labels (such as `Horizontal Nudge` or localized German labels) wrap cleanly
/// without shifting the shared right-hand control rail.
pub(crate) fn studio_label_galley(
    painter: &egui::Painter,
    label: &str,
    fg: egui::Color32,
    label_w: f32,
    tokens: &Tokens,
) -> (std::sync::Arc<egui::Galley>, bool, f32) {
    let m = tokens.metrics;
    let font = FontId::proportional(m.font_ui_body_pt);
    let single = painter.layout_no_wrap(label.to_owned(), font.clone(), fg);
    if single.size().x <= label_w + 0.5 {
        return (single, false, m.min_hit_target_pt);
    }
    let wrapped = painter.layout(label.to_owned(), font.clone(), fg, label_w);
    if wrapped.rows.len() <= 2 && wrapped.size().x <= label_w + 1.0 {
        let row_h = m.min_hit_target_pt.max(wrapped.size().y + m.space_xs);
        return (wrapped, false, row_h);
    }
    let (elided, was_elided) = super::ui_kit::elided_galley(painter, label, font, fg, label_w, false);
    (elided, was_elided, m.min_hit_target_pt)
}

pub fn render_scrub_unit_field(
    ui: &mut Ui,
    value_in_unit: f64,
    state: &mut ScrubUnitFieldState,
    cfg: ScrubUnitFieldConfig<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> ScrubUnitFieldOutput {
    let m = tokens.metrics;
    let row_h = m.min_hit_target_pt;
    let gap = m.space_xs;
    let (mut min_val, mut max_val) = (cfg.min.min(cfg.max), cfg.max.max(cfg.min));
    if state.refuse_out_of_range && value_in_unit.is_finite() {
        // A stored value beyond the range is kept, and steps and drags start from it.
        min_val = min_val.min(value_in_unit);
        max_val = max_val.max(value_in_unit);
    }
    let clamped_in = if value_in_unit.is_finite() { value_in_unit.clamp_or_lo(min_val, max_val) } else { min_val };
    state.sync_external(clamped_in);

    let preset = LocalePreset::for_locale(tokens.locale);
    let decimals = if state.refuse_out_of_range {
        let exact = without_rounding_dust(value_in_unit).to_string().split_once('.').map_or(0, |(_, frac)| frac.len());
        cfg.decimals.max(exact).min(12)
    } else {
        cfg.decimals.min(6)
    };
    let mut committed_value: Option<f64> = None;
    let mut pending_step_value: Option<f64> = None;
    let mut step_cancelled = false;
    let mut unit_switched_conversion = false;

    if !cfg.enabled {
        if state.stepping {
            state.stepping = false;
            let finalized = state.drag_current_value.clamp_or_lo(min_val, max_val);
            if (finalized - clamped_in).abs() > 1e-9 {
                state.last_committed_value = Some(finalized);
                committed_value = Some(finalized);
            }
        }
        if state.dragging {
            state.dragging = false;
            state.drag_current_value = clamped_in;
            state.drag_accum_dx_pt = 0.0;
        }
        if state.editing {
            state.editing = false;
            state.draft_text.clear();
        }
        clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
    }

    let active_display = if state.dragging || state.stepping { state.drag_current_value } else { committed_value.unwrap_or(clamped_in) };

    let focus_edit_flag = Id::unique(("scrub_unit_request_focus", cfg.widget_id));
    let focus_chip_flag = Id::unique(("scrub_unit_request_chip_focus", cfg.widget_id));
    let avail_w = ui.available_width().max(110.0);
    let has_unit_widget = (state.unit.is_length() && cfg.allow_unit_switch) || !state.unit.suffix().is_empty();
    let unit_w = if has_unit_widget { 26.0 } else { 0.0 };
    let unit_slot = if has_unit_widget { unit_w + gap } else { 0.0 };
    let clean_label = cfg.label.trim_end_matches([':', '：', ' ']);
    let has_label = !clean_label.is_empty();

    // Unified two-column inspector rail (`V4.11`, `R10.65`): shares `studio_control_col_width`
    // and `studio_two_col_gap` with `studio_two_col_widths` so dropdowns, segmented pickers, and
    // scrub-unit spinners align on one vertical leading edge without truncating labels.
    let col_gap = studio_two_col_gap(tokens);
    let (label_w, chip_w) = if !has_label {
        (0.0, (avail_w - unit_slot).max(48.0))
    } else {
        let min_chip = 56.0_f32;
        let min_right = min_chip + unit_slot;
        let shared_right = studio_control_col_width(avail_w, tokens).max(min_right);
        let chosen_label = (avail_w - shared_right - col_gap).max(40.0);
        let chosen_chip = (avail_w - chosen_label - col_gap - unit_slot).max(min_chip);
        (chosen_label, chosen_chip)
    };
    // Measure the label before the off-screen exit so a wrapped row keeps one height while scrolling.
    let pre_lbl_fg = if !cfg.enabled {
        tokens.text_disabled
    } else if state.dragging {
        tokens.text_primary
    } else {
        tokens.text_muted
    };
    let (pre_galley, pre_ellip, eff_row_h) = if has_label {
        let (g, el, h) = studio_label_galley(ui.painter(), clean_label, pre_lbl_fg, label_w, tokens);
        (Some(g), el, h)
    } else {
        (None, false, row_h)
    };
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !state.editing && !state.dragging && (row_top >= vis_clip.bottom() || row_top + eff_row_h <= vis_clip.top()) {
        if state.stepping && !cfg.buffer_keyboard_steps {
            state.stepping = false;
            let finalized = state.drag_current_value.clamp_or_lo(min_val, max_val);
            if (finalized - clamped_in).abs() > 1e-9 {
                state.last_committed_value = Some(finalized);
                committed_value = Some(finalized);
            }
        }
        let (_, resp) = ui.allocate_exact_size(Vec2::new(avail_w, eff_row_h), Sense::hover());
        return ScrubUnitFieldOutput {
            response: resp,
            display_value: committed_value.unwrap_or(clamped_in),
            display_unit: state.unit,
            committed_value,
            pending_step_value: None,
            step_cancelled: false,
        };
    }
    let bounds = ScrubChipBounds { min_val, max_val, active_display, clamped_in, decimals, chip_w, unit_w, focus_edit_flag, focus_chip_flag };

    let mut label_ellipsized = false;
    let resp = ui
        .allocate_ui_with_layout(Vec2::new(avail_w, eff_row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            if has_label {
                let (lbl_rect, label_btn) = ui.allocate_exact_size(Vec2::new(label_w, eff_row_h), Sense::click_and_drag());
                let lbl_fg = if !cfg.enabled {
                    tokens.text_disabled
                } else if state.dragging || label_btn.hovered() {
                    tokens.text_primary
                } else {
                    tokens.text_muted
                };
                let (galley, ellipsized) = if lbl_fg == pre_lbl_fg
                    && let Some(g) = pre_galley
                {
                    (g, pre_ellip)
                } else {
                    let (g, el, _) = studio_label_galley(ui.painter(), clean_label, lbl_fg, label_w, tokens);
                    (g, el)
                };
                label_ellipsized = ellipsized;
                let lbl_y = if galley.rows.len() <= 1 {
                    super::ui_kit::centered_singleline_text_y(ui.painter(), lbl_rect, &galley)
                } else {
                    lbl_rect.center().y - galley.size().y * 0.5
                };
                ui.painter().with_clip_rect(lbl_rect).galley(Pos2::new(lbl_rect.left(), lbl_y), galley, lbl_fg);
                let lbl_a11y = clean_label.to_owned();
                label_btn.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, cfg.enabled, lbl_a11y.clone()));
                if !cfg.enabled
                    && let Some(reason) = cfg.disabled_reason
                {
                    ui.ctx().accesskit_node_builder(label_btn.id, |node| node.set_description(reason.to_owned()));
                }
                if ellipsized {
                    let _ = super::ui_kit::show_tooltip_with_mode(
                        &label_btn,
                        tokens,
                        super::ui_kit::TooltipSpec::new(clean_label),
                        scrub_tooltip_mode(cfg.z_layer),
                    );
                }
                apply_drag_interaction(&label_btn, ui, cfg, &bounds, state, &mut committed_value, &mut step_cancelled);
                if cfg.enabled && label_btn.clicked() && !state.dragging {
                    clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
                    if state.stepping {
                        state.stepping = false;
                        step_cancelled = true;
                    }
                    state.drag_anchor_value = bounds.active_display;
                    state.editing = true;
                    state.draft_text = format_display_number(bounds.active_display, bounds.decimals, &preset);
                    state.opened_draft_text = state.draft_text.clone();
                    ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
                }
                ui.add_space(col_gap);
            }

            let scrub_ctx = ScrubFrameCtx { bounds: &bounds, cfg, preset: &preset, tokens };
            let mut outcome = ScrubInteractionOutcome { committed_value, pending_step_value, step_cancelled };
            if state.editing && cfg.enabled {
                render_scrub_text_editor(ui, &scrub_ctx, state, &mut outcome);
            } else {
                render_scrub_value_chip(ui, &scrub_ctx, state, &mut outcome);
            }

            if has_unit_widget {
                ui.add_space(gap);
                unit_switched_conversion = render_scrub_unit_badge(ui, &scrub_ctx, meta, state, &mut outcome);
            }
            committed_value = outcome.committed_value;
            pending_step_value = outcome.pending_step_value;
            step_cancelled = outcome.step_cancelled;
        })
        .response;

    let display_after =
        if state.dragging || state.stepping || unit_switched_conversion { state.drag_current_value } else { committed_value.unwrap_or(clamped_in) };
    let val_json = json!({
        "value": display_after,
        "unit": state.unit.suffix(),
        "dragging": state.dragging,
        "editing": state.editing,
        "stepping": state.stepping,
    });
    let mut final_resp = resp;
    if !cfg.enabled {
        if final_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        if let Some(reason) = cfg.disabled_reason {
            final_resp = super::ui_kit::show_tooltip_with_mode(
                &final_resp,
                tokens,
                super::ui_kit::TooltipSpec::new(clean_label).with_disabled_reason(reason),
                scrub_tooltip_mode(cfg.z_layer),
            );
        }
    }
    let a11y_label = clean_label.to_owned();
    final_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, cfg.enabled, a11y_label.clone()));
    if final_resp.interact_rect.intersect(vis_clip).is_positive() {
        meta.record_response(
            ui,
            &final_resp,
            FrameInspectEntryInput {
                widget_id: cfg.widget_id,
                role: "spinbutton",
                label: clean_label,
                command_id: cfg.command_id,
                value: Some(val_json),
                enabled: cfg.enabled,
                disabled_reason: cfg.disabled_reason,
                z_layer: cfg.z_layer,
                ellipsized: label_ellipsized,
                full_label: label_ellipsized.then_some(clean_label),
            },
        );
    }

    if cfg.enabled
        && !state.editing
        && let Some(err_msg) = get_scrub_invalid_error(ui.ctx(), cfg.widget_id, clamped_in)
    {
        ui.horizontal(|err_ui| {
            err_ui.spacing_mut().item_spacing.x = m.space_xs;
            let (icon_rect, _) = err_ui.allocate_exact_size(Vec2::new(ICON_INLINE_PT, m.line_height_ui_small_pt), Sense::hover());
            if err_ui.is_rect_visible(icon_rect) {
                paint_icon_at(err_ui.painter(), icon_rect.center(), ICON_INLINE_PT, IconId::XCircle, IconWeight::Fill, tokens.error);
            }
            let max_err_w = (avail_w - ICON_INLINE_PT - m.space_xs).clamp_or_lo(80.0, super::ui_kit::PROSE_MAX_WIDTH_PT);
            let err_resp = err_ui
                .allocate_ui(Vec2::new(max_err_w, m.line_height_ui_small_pt), |t_ui| {
                    t_ui.add(egui::Label::new(egui::RichText::new(&err_msg).size(m.font_ui_small_pt).color(tokens.error)).wrap())
                })
                .inner;
            let ak_err = err_msg.clone();
            err_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Alert, true, ak_err.clone()));
            err_ui.ctx().accesskit_node_builder(err_resp.id, |node| {
                node.set_role(egui::accesskit::Role::Alert);
                node.set_live(egui::accesskit::Live::Polite);
            });
            let err_wid = format!("{}.error", cfg.widget_id);
            super::ui_kit::record_visible_viewport(
                err_ui,
                meta,
                &err_resp,
                FrameInspectEntryInput {
                    widget_id: &err_wid,
                    role: "alert",
                    label: &err_msg,
                    command_id: None,
                    value: None,
                    enabled: true,
                    disabled_reason: None,
                    z_layer: cfg.z_layer,
                    ellipsized: false,
                    full_label: None,
                },
            );
        });
    }

    ScrubUnitFieldOutput {
        response: final_resp,
        display_value: display_after,
        display_unit: state.unit,
        committed_value,
        pending_step_value,
        step_cancelled,
    }
}

/// Convenience wrapper over [`render_scrub_unit_field`] when the underlying model value and
/// `[min_pt, max_pt]` bounds are stored canonically in typographic points (`pt`).
///
/// Displays and edits values in `state.unit` (`pt` / `mm` / `in`) and converts any finalized
/// `committed_value` and `pending_step_value` back into points (`pt`) for single-commit
/// `PendingUiIntents` updates.
pub fn render_scrub_length_pt_field(
    ui: &mut Ui,
    value_pt: f64,
    state: &mut ScrubUnitFieldState,
    mut cfg_in_pt: ScrubUnitFieldConfig<'_>,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
) -> ScrubUnitFieldOutput {
    let min_pt = cfg_in_pt.min.min(cfg_in_pt.max);
    let max_pt = cfg_in_pt.min.max(cfg_in_pt.max);
    let unit = if state.unit.is_length() { state.unit } else { ScrubUnitKind::Points };
    if state.unit != unit {
        state.unit = unit;
    }
    let unit_per_pt = unit.from_points(1.0);
    cfg_in_pt.min = unit.from_points(min_pt);
    cfg_in_pt.max = unit.from_points(max_pt);
    cfg_in_pt.step_per_pt *= unit_per_pt;
    if unit != ScrubUnitKind::Points {
        cfg_in_pt.preset_stops = &[];
    }

    let mut out = render_scrub_unit_field(ui, unit.from_points(value_pt), state, cfg_in_pt, tokens, meta);
    if let Some(committed_in_unit) = out.committed_value {
        let clamped_pt = out.display_unit.to_points(committed_in_unit).clamp_or_lo(min_pt, max_pt);
        out.committed_value = Some(clamped_pt);
    }
    if let Some(pending_in_unit) = out.pending_step_value {
        let clamped_pt = out.display_unit.to_points(pending_in_unit).clamp_or_lo(min_pt, max_pt);
        out.pending_step_value = Some(clamped_pt);
    }
    out
}

fn apply_drag_interaction(
    resp: &egui::Response,
    ui: &Ui,
    cfg: ScrubUnitFieldConfig<'_>,
    bounds: &ScrubChipBounds,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
    step_cancelled: &mut bool,
) {
    let ScrubChipBounds { min_val, max_val, clamped_in, .. } = *bounds;
    if !cfg.enabled {
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::Default);
        }
        if let Some(reason) = cfg.disabled_reason {
            let tokens = Tokens::get(ui.ctx());
            let _ = super::ui_kit::show_tooltip_with_mode(
                resp,
                &tokens,
                super::ui_kit::TooltipSpec::new(cfg.label.trim_end_matches([':', '：', ' '])).with_disabled_reason(reason),
                scrub_tooltip_mode(cfg.z_layer),
            );
        }
        return;
    }

    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.drag_started() {
        clear_scrub_invalid_error(ui.ctx(), cfg.widget_id);
        let start_val = if state.stepping { state.drag_current_value.clamp_or_lo(min_val, max_val) } else { clamped_in };
        if state.stepping {
            state.stepping = false;
            *step_cancelled = true;
        }
        state.dragging = true;
        state.editing = false;
        state.drag_anchor_value = start_val;
        state.drag_current_value = start_val;
        state.drag_accum_dx_pt = 0.0;
    }
    if state.dragging && resp.dragged() {
        let dx = resp.drag_delta().x;
        state.drag_accum_dx_pt += dx;
        let factor = ui.input(|i| {
            if i.modifiers.shift {
                0.1
            } else if i.modifiers.alt {
                10.0
            } else {
                1.0
            }
        });
        let next = (state.drag_anchor_value + f64::from(state.drag_accum_dx_pt) * cfg.step_per_pt * factor).clamp_or_lo(min_val, max_val);
        state.drag_current_value = next;
    }
    if state.dragging && resp.drag_stopped() {
        let finalized = state.drag_current_value.clamp_or_lo(min_val, max_val);
        state.dragging = false;
        state.last_committed_value = Some(finalized);
        *committed_value = Some(finalized);
    }
}

#[cfg(test)]
mod tests;
