//! Clean-room scrubbable numeric input and physical unit converter (`mm` <-> `in` <-> `pt`)
//! buffered for single-commit `Session::execute` (`Caller::Ui`) settlement (`R15.4`,
//! `gui-layout-spec.md` §9.3).

use curvebook_math::SafeClamp;
use egui::{Align2, CornerRadius, CursorIcon, FontId, Id, Key, Pos2, Rect, Sense, Stroke, Ui, Vec2};
use serde_json::json;

use crate::grid_view::parse_localized_number_input;
use crate::i18n::LocalePreset;
use crate::inspect::ZLayer;

use super::{FrameInspectEntryInput, FrameInspectMeta, Tokens};

const POINTS_PER_INCH: f64 = 72.0;
const MM_PER_INCH: f64 = 25.4;

/// Physical or dimensionless unit attached to a scrubbable numeric spinner.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum ScrubUnitKind {
    #[default]
    Points,
    Millimeters,
    Inches,
    Percent,
    Generic,
}

impl ScrubUnitKind {
    /// Length units offered by physical size converters (`Points`, `Millimeters`, `Inches`).
    pub const LENGTH_UNITS: [Self; 3] = [Self::Points, Self::Millimeters, Self::Inches];

    /// Display suffix rendered next to the numeric readout.
    #[must_use]
    pub const fn suffix(self) -> &'static str {
        match self {
            Self::Points => "pt",
            Self::Millimeters => "mm",
            Self::Inches => "in",
            Self::Percent => "%",
            Self::Generic => "",
        }
    }

    /// Return `true` when this unit converts freely among `pt`, `mm`, and `in`.
    #[must_use]
    pub const fn is_length(self) -> bool {
        matches!(self, Self::Points | Self::Millimeters | Self::Inches)
    }

    /// Parse a trailing unit suffix token (`pt`, `mm`, `in`, `%`) case-insensitively.
    #[must_use]
    pub fn parse_suffix(token: &str) -> Option<Self> {
        match token.trim().to_ascii_lowercase().as_str() {
            "pt" | "pts" | "point" | "points" => Some(Self::Points),
            "mm" | "millimeter" | "millimeters" => Some(Self::Millimeters),
            "in" | "inch" | "inches" | "\"" => Some(Self::Inches),
            "%" | "pct" | "percent" => Some(Self::Percent),
            _ => None,
        }
    }

    /// Convert a quantity expressed in `self` into typographic points (`pt`).
    #[must_use]
    pub fn to_points(self, value: f64) -> f64 {
        match self {
            Self::Points | Self::Percent | Self::Generic => value,
            Self::Millimeters => value * (POINTS_PER_INCH / MM_PER_INCH),
            Self::Inches => value * POINTS_PER_INCH,
        }
    }

    /// Convert a quantity expressed in typographic points (`pt`) into `self`.
    #[must_use]
    pub fn from_points(self, points: f64) -> f64 {
        match self {
            Self::Points | Self::Percent | Self::Generic => points,
            Self::Millimeters => points * (MM_PER_INCH / POINTS_PER_INCH),
            Self::Inches => points / POINTS_PER_INCH,
        }
    }

    /// Convert `value` from `self` to `target` (preserving dimensionless values when either is non-length).
    #[must_use]
    pub fn convert(self, value: f64, target: Self) -> f64 {
        if self == target || !self.is_length() || !target.is_length() {
            return value;
        }
        target.from_points(self.to_points(value))
    }

    /// Cycle to the next length unit (`Points` -> `Millimeters` -> `Inches` -> `Points`).
    #[must_use]
    pub const fn next_length_unit(self) -> Self {
        match self {
            Self::Points => Self::Millimeters,
            Self::Millimeters => Self::Inches,
            Self::Inches => Self::Points,
            other => other,
        }
    }
}

/// Per-widget buffered draft and pointer-scrub state for `render_scrub_unit_field`.
#[derive(Debug, Clone, PartialEq)]
pub struct ScrubUnitFieldState {
    pub unit: ScrubUnitKind,
    pub editing: bool,
    pub draft_text: String,
    pub dragging: bool,
    /// `true` while buffered keyboard arrow stepping is active (`R17.10`, `#125`).
    /// The widget owns no timer; callers own pause timing and boundary flushes.
    pub stepping: bool,
    pub drag_anchor_value: f64,
    pub drag_current_value: f64,
    pub drag_accum_dx_pt: f32,
    pub last_committed_value: Option<f64>,
}

impl Default for ScrubUnitFieldState {
    fn default() -> Self {
        Self::new(ScrubUnitKind::Points)
    }
}

impl ScrubUnitFieldState {
    /// Create a fresh buffered spinner state initialized with `unit`.
    #[must_use]
    pub const fn new(unit: ScrubUnitKind) -> Self {
        Self {
            unit,
            editing: false,
            draft_text: String::new(),
            dragging: false,
            stepping: false,
            drag_anchor_value: 0.0,
            drag_current_value: 0.0,
            drag_accum_dx_pt: 0.0,
            last_committed_value: None,
        }
    }

    /// Clear buffered keyboard stepping state after an external flush or cancel.
    pub const fn clear_stepping(&mut self) {
        self.stepping = false;
    }

    /// Reset transient draft when an external model value changes outside active drag/text/step editing.
    pub fn sync_external(&mut self, value: f64) {
        if !self.editing && !self.dragging && !self.stepping {
            self.drag_anchor_value = value;
            self.drag_current_value = value;
        }
    }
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

#[allow(clippy::too_many_arguments)]
fn render_scrub_text_editor(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
    step_cancelled: &mut bool,
) {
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
    if ui.ctx().data(|d| d.get_temp::<bool>(bounds.focus_edit_flag)).unwrap_or(false) {
        edit.request_focus();
        ui.ctx().data_mut(|d| d.remove::<bool>(bounds.focus_edit_flag));
    }
    let enter_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter);
    let escape_pressed = crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape);
    if escape_pressed {
        state.editing = false;
        state.draft_text.clear();
        state.drag_current_value = bounds.clamped_in;
        *step_cancelled = true;
        ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_chip_flag, true));
        ui.ctx().request_repaint();
    } else if enter_pressed || edit.lost_focus() {
        if let Some((parsed_val, typed_unit)) = parse_scrub_text_input(&state.draft_text, state.unit, preset) {
            let converted = match typed_unit {
                Some(u) if u.is_length() && state.unit.is_length() => u.convert(parsed_val, state.unit),
                _ => parsed_val,
            };
            if converted.is_finite() {
                let finalized = converted.clamp_or_lo(bounds.min_val, bounds.max_val);
                state.drag_current_value = finalized;
                state.last_committed_value = Some(finalized);
                *committed_value = Some(finalized);
            }
        }
        state.editing = false;
        if enter_pressed {
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_chip_flag, true));
            ui.ctx().request_repaint();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_scrub_value_chip(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
    pending_step_value: &mut Option<f64>,
    step_cancelled: &mut bool,
) {
    let m = tokens.metrics;
    let formatted = format_display_number(bounds.active_display, bounds.decimals, preset);
    let (chip_rect, val_btn) = ui.allocate_exact_size(Vec2::new(bounds.chip_w, m.min_hit_target_pt), Sense::click_and_drag());
    let just_focused = cfg.enabled && ui.ctx().data(|d| d.get_temp::<bool>(bounds.focus_chip_flag)).unwrap_or(false);
    if just_focused {
        val_btn.request_focus();
        ui.ctx().data_mut(|d| d.remove::<bool>(bounds.focus_chip_flag));
    }
    let chip_bg = if !cfg.enabled {
        tokens.panel_bg
    } else if state.dragging {
        tokens.active_bg
    } else if val_btn.hovered() {
        tokens.hover_bg
    } else {
        tokens.input_bg
    };
    let chip_border = if !cfg.enabled {
        tokens.divider
    } else if state.dragging || state.stepping || val_btn.has_focus() {
        tokens.focus_ring
    } else if val_btn.hovered() {
        tokens.border
    } else if matches!(tokens.mode, crate::theme::UiThemeMode::HighContrast) || cfg.z_layer != ZLayer::Workspace {
        tokens.input_border
    } else {
        tokens.divider
    };
    let stroke_w = if cfg.enabled && (state.dragging || state.stepping || val_btn.has_focus()) { m.stroke_focus_pt } else { m.stroke_thin_pt };
    let r_md = CornerRadius::same(m.radius_md);
    ui.painter().rect_filled(chip_rect, r_md, chip_bg);
    ui.painter().rect_stroke(chip_rect, r_md, Stroke::new(stroke_w, chip_border), egui::StrokeKind::Inside);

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
    let val_galley = ui.painter().layout_no_wrap(formatted.clone(), FontId::proportional(m.font_ui_body_pt), val_fg);
    let val_y = super::ui_kit::centered_singleline_text_y(ui.painter(), chip_rect, &val_galley);
    ui.painter().with_clip_rect(chip_rect.shrink(m.space_xxs).intersect(ui.clip_rect())).galley(
        Pos2::new(chip_rect.left() + m.space_sm, val_y),
        val_galley,
        val_fg,
    );

    if cfg.enabled {
        if val_btn.hovered() && !state.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        apply_drag_interaction(&val_btn, ui, cfg, bounds, state, committed_value, step_cancelled);

        let has_chip_focus = val_btn.has_focus() || just_focused;
        let kb_activate = has_chip_focus && ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space));
        if val_btn.clicked() && !kb_activate && !state.dragging {
            if state.stepping {
                state.stepping = false;
                *step_cancelled = true;
            }
            state.editing = true;
            state.draft_text = formatted;
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
        } else if has_chip_focus && !val_btn.lost_focus() {
            handle_chip_keyboard(ui, bounds, &cfg, preset, state, committed_value, pending_step_value, step_cancelled);
        } else if state.stepping {
            if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape) {
                state.drag_current_value = state.drag_anchor_value;
                state.stepping = false;
                *step_cancelled = true;
            } else {
                state.stepping = false;
                let finalized = state.drag_current_value.clamp_or_lo(bounds.min_val, bounds.max_val);
                if (finalized - bounds.clamped_in).abs() > 1e-9 {
                    state.last_committed_value = Some(finalized);
                    *committed_value = Some(finalized);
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
        let _ = super::ui_kit::show_tooltip(
            &val_btn,
            tokens,
            super::ui_kit::TooltipSpec::new(cfg.label.trim_end_matches([':', '：', ' '])).with_disabled_reason(reason),
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_chip_keyboard(
    ui: &Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
    pending_step_value: &mut Option<f64>,
    step_cancelled: &mut bool,
) {
    let mut total_step = 0.0_f64;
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
                    Key::ArrowUp | Key::ArrowRight => 1.0,
                    Key::ArrowDown | Key::ArrowLeft => -1.0,
                    _ => 0.0,
                };
                if dir != 0.0 {
                    had_arrow = true;
                    total_step += dir * if modifiers.shift { 0.2 } else { 2.0 };
                    return false;
                }
            }
            true
        });
    });

    if !cfg.buffer_keyboard_steps {
        if had_arrow {
            let next = (bounds.clamped_in + total_step * cfg.step_per_pt.max(1e-6)).clamp_or_lo(bounds.min_val, bounds.max_val);
            state.drag_current_value = next;
            state.last_committed_value = Some(next);
            *committed_value = Some(next);
        } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
        {
            state.editing = true;
            state.draft_text = format_display_number(bounds.clamped_in, bounds.decimals, preset);
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
        }
        return;
    }

    if had_arrow {
        if !state.stepping {
            state.drag_anchor_value = bounds.clamped_in;
            state.drag_current_value = bounds.clamped_in;
            state.stepping = true;
        }
        let next = (state.drag_current_value + total_step * cfg.step_per_pt.max(1e-6)).clamp_or_lo(bounds.min_val, bounds.max_val);
        state.drag_current_value = next;
        *pending_step_value = Some(next);
    } else if state.stepping {
        if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Escape) {
            state.drag_current_value = state.drag_anchor_value;
            state.stepping = false;
            *step_cancelled = true;
        } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
            || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
        {
            state.stepping = false;
            let finalized = state.drag_current_value.clamp_or_lo(bounds.min_val, bounds.max_val);
            if (finalized - bounds.clamped_in).abs() > 1e-9 {
                state.last_committed_value = Some(finalized);
                *committed_value = Some(finalized);
            }
        }
    } else if crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Enter)
        || crate::egui_shell::ui_kit::consume_key_if(ui, true, egui::Modifiers::NONE, Key::Space)
    {
        state.editing = true;
        state.draft_text = format_display_number(bounds.clamped_in, bounds.decimals, preset);
        ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
    }
}

#[allow(clippy::too_many_arguments)]
fn render_scrub_unit_badge(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
    pending_step_value: &mut Option<f64>,
) -> bool {
    let m = tokens.metrics;
    let mut converted = false;
    if state.unit.is_length() && cfg.allow_unit_switch {
        let unit_lbl = state.unit.suffix();
        let (u_rect, unit_btn) = ui.allocate_exact_size(Vec2::new(bounds.unit_w, m.min_hit_target_pt), Sense::click());
        let u_bg = if !cfg.enabled {
            egui::Color32::TRANSPARENT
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
        let unit_fg = if cfg.enabled { tokens.text_primary } else { tokens.text_disabled };
        let unit_galley = ui.painter().layout_no_wrap(unit_lbl.to_owned(), FontId::proportional(m.font_ui_small_pt), unit_fg);
        let unit_x = super::ui_kit::snap_px(u_rect.center().x - unit_galley.size().x * 0.5, ui.painter().pixels_per_point());
        let unit_y = super::ui_kit::centered_singleline_text_y(ui.painter(), u_rect, &unit_galley);
        ui.painter().with_clip_rect(u_rect.intersect(ui.clip_rect())).galley(Pos2::new(unit_x, unit_y), unit_galley, unit_fg);
        if cfg.enabled && unit_btn.clicked() {
            let prev = state.unit;
            let next = prev.next_length_unit();
            state.drag_anchor_value = prev.convert(state.drag_anchor_value, next);
            state.drag_current_value = prev.convert(state.drag_current_value, next);
            if let Some(prev_last) = state.last_committed_value {
                state.last_committed_value = Some(prev.convert(prev_last, next));
            }
            if let Some(prev_commit) = *committed_value {
                *committed_value = Some(prev.convert(prev_commit, next));
            }
            if let Some(prev_pending) = *pending_step_value {
                *pending_step_value = Some(prev.convert(prev_pending, next));
            }
            state.unit = next;
            converted = true;
            if state.editing {
                let display_val = committed_value.unwrap_or_else(|| prev.convert(bounds.clamped_in, next));
                state.draft_text = format_display_number(display_val, bounds.decimals, preset);
            }
        } else if !cfg.enabled
            && let Some(reason) = cfg.disabled_reason
        {
            let _ = super::ui_kit::show_tooltip(
                &unit_btn,
                tokens,
                super::ui_kit::TooltipSpec::new(cfg.label.trim_end_matches([':', '：', ' '])).with_disabled_reason(reason),
            );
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

/// Shared right-hand control-column width for 2-column Inspector property rows (`V4.11`, `R10.65`).
///
/// Used identically by [`render_scrub_unit_field`] and `trailing_studio::helpers::studio_two_col_widths`
/// so sibling dropdowns, segmented pickers, and scrub-unit spinners share one vertical leading edge
/// with zero horizontal jumps while giving 2–3-segment controls (`Orientation`, `Direction`) room to
/// render without truncation at the default `280 pt` inspector width.
#[must_use]
pub fn studio_control_col_width(avail_w: f32, tokens: &Tokens) -> f32 {
    let min_right = (tokens.metrics.min_hit_target_pt * 4.25).max(102.0);
    (avail_w * 0.55).clamp_or_lo(min_right, 148.0)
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
    let min_val = cfg.min.min(cfg.max);
    let max_val = cfg.max.max(cfg.min);
    let clamped_in = if value_in_unit.is_finite() { value_in_unit.clamp_or_lo(min_val, max_val) } else { min_val };
    state.sync_external(clamped_in);

    let preset = LocalePreset::for_locale(tokens.locale);
    let decimals = cfg.decimals.min(6);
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
    }

    let active_display = if state.dragging || state.stepping { state.drag_current_value } else { committed_value.unwrap_or(clamped_in) };

    let focus_edit_flag = Id::unique(("scrub_unit_request_focus", cfg.widget_id));
    let focus_chip_flag = Id::unique(("scrub_unit_request_chip_focus", cfg.widget_id));
    let avail_w = ui.available_width().max(110.0);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !state.editing && !state.dragging && (row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top()) {
        if state.stepping && !cfg.buffer_keyboard_steps {
            state.stepping = false;
            let finalized = state.drag_current_value.clamp_or_lo(min_val, max_val);
            if (finalized - clamped_in).abs() > 1e-9 {
                state.last_committed_value = Some(finalized);
                committed_value = Some(finalized);
            }
        }
        let (_, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::hover());
        return ScrubUnitFieldOutput {
            response: resp,
            display_value: committed_value.unwrap_or(clamped_in),
            display_unit: state.unit,
            committed_value,
            pending_step_value: None,
            step_cancelled: false,
        };
    }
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
    let bounds = ScrubChipBounds { min_val, max_val, active_display, clamped_in, decimals, chip_w, unit_w, focus_edit_flag, focus_chip_flag };

    let mut label_ellipsized = false;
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
                if ellipsized {
                    let _ = super::ui_kit::show_tooltip(&label_btn, tokens, super::ui_kit::TooltipSpec::new(clean_label));
                }
                apply_drag_interaction(&label_btn, ui, cfg, &bounds, state, &mut committed_value, &mut step_cancelled);
                if cfg.enabled && label_btn.clicked() && !state.dragging {
                    if state.stepping {
                        state.stepping = false;
                        step_cancelled = true;
                    }
                    state.editing = true;
                    state.draft_text = format_display_number(bounds.active_display, bounds.decimals, &preset);
                    ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
                }
                ui.add_space(col_gap);
            }

            if state.editing && cfg.enabled {
                render_scrub_text_editor(ui, &bounds, &cfg, &preset, tokens, state, &mut committed_value, &mut step_cancelled);
            } else {
                render_scrub_value_chip(ui, &bounds, cfg, &preset, tokens, state, &mut committed_value, &mut pending_step_value, &mut step_cancelled);
            }

            if has_unit_widget {
                ui.add_space(gap);
                unit_switched_conversion =
                    render_scrub_unit_badge(ui, &bounds, &cfg, &preset, tokens, state, &mut committed_value, &mut pending_step_value);
            }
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
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        }
        if let Some(reason) = cfg.disabled_reason {
            final_resp = super::ui_kit::show_tooltip(&final_resp, tokens, super::ui_kit::TooltipSpec::new(clean_label).with_disabled_reason(reason));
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
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        }
        if let Some(reason) = cfg.disabled_reason {
            let tokens = Tokens::get(ui.ctx());
            let _ = super::ui_kit::show_tooltip(
                resp,
                &tokens,
                super::ui_kit::TooltipSpec::new(cfg.label.trim_end_matches([':', '：', ' '])).with_disabled_reason(reason),
            );
        }
        return;
    }

    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.drag_started() {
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

/// Parse localized numeric text plus an optional unit suffix (`pt`, `mm`, `in`, `%`).
#[must_use]
pub fn parse_scrub_text_input(raw: &str, default_unit: ScrubUnitKind, preset: &LocalePreset) -> Option<(f64, Option<ScrubUnitKind>)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let suffix_candidates = ["points", "point", "pts", "pt", "millimeters", "millimeter", "mm", "inches", "inch", "in", "percent", "pct", "%", "\""];
    let lower = trimmed.to_ascii_lowercase();
    for sfx in suffix_candidates {
        if let Some(prefix_len) = lower.strip_suffix(sfx).map(str::len)
            && let Some(unit) = ScrubUnitKind::parse_suffix(sfx)
            && let Some(num_raw) = trimmed.get(..prefix_len)
        {
            let num_part = num_raw.trim();
            if let Some(val) = parse_localized_number_input(num_part, preset).filter(|v| v.is_finite()) {
                return Some((val, Some(unit)));
            }
        }
    }

    if let Some(val) = parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()) {
        return Some((val, None));
    }

    // Fall back to the locale-safe unit & arithmetic expression evaluator (e.g. `89 mm`, `3,5 in`, `180 / 2`).
    let dec_locale = if preset.decimal_separator == ',' {
        curvebook_tools::unit_expr::DecimalLocale::CommaSemicolon
    } else {
        curvebook_tools::unit_expr::DecimalLocale::DotComma
    };
    let expr_default_unit = match default_unit {
        ScrubUnitKind::Points | ScrubUnitKind::Percent | ScrubUnitKind::Generic => curvebook_tools::unit_expr::DimensionUnit::Points,
        ScrubUnitKind::Millimeters => curvebook_tools::unit_expr::DimensionUnit::Millimeters,
        ScrubUnitKind::Inches => curvebook_tools::unit_expr::DimensionUnit::Inches,
    };
    if let Ok(pt_val) = curvebook_tools::unit_expr::eval_dimension_pt(
        trimmed,
        curvebook_tools::unit_expr::UnitExprOptions { locale: dec_locale, default_unit: expr_default_unit, dpi: 96.0 },
    ) {
        let converted = ScrubUnitKind::Points.convert(pt_val, default_unit);
        if converted.is_finite() {
            return Some((converted, Some(default_unit)));
        }
    }
    None
}

fn format_display_number(value: f64, decimals: usize, preset: &LocalePreset) -> String {
    let min_fixed = 0.5 * 10f64.powi(-(decimals.min(12) as i32));
    let raw = if value != 0.0 && value.is_finite() && value.abs() < min_fixed {
        curvebook_math::format::format_sig_figs_trimmed(value, decimals.max(3))
    } else {
        format!("{value:.prec$}", prec = decimals)
    };
    crate::grid_view::localize_decimal_str(raw, preset)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unit_conversion_roundtrips_pt_mm_and_inches() {
        let one_inch_pt = ScrubUnitKind::Inches.convert(1.0, ScrubUnitKind::Points);
        assert!((one_inch_pt - 72.0).abs() < 1e-9);

        let one_inch_mm = ScrubUnitKind::Inches.convert(1.0, ScrubUnitKind::Millimeters);
        assert!((one_inch_mm - 25.4).abs() < 1e-9);

        let roundtrip_pt = ScrubUnitKind::Millimeters.convert(one_inch_mm, ScrubUnitKind::Points);
        assert!((roundtrip_pt - 72.0).abs() < 1e-9);

        // Percent and Generic pass values unchanged across conversions.
        assert!((ScrubUnitKind::Percent.convert(42.5, ScrubUnitKind::Points) - 42.5).abs() < 1e-12);
    }

    #[test]
    fn parse_scrub_text_supports_localized_numbers_and_unit_suffixes() {
        let de = LocalePreset::for_locale("de-DE");
        let (v, u) = parse_scrub_text_input("25,4 mm", ScrubUnitKind::Points, &de).expect("de-DE mm input");
        assert!((v - 25.4).abs() < 1e-9);
        assert_eq!(u, Some(ScrubUnitKind::Millimeters));

        let en = LocalePreset::for_locale("en-US");
        let (v2, u2) = parse_scrub_text_input("1.5in", ScrubUnitKind::Millimeters, &en).expect("en-US inch input");
        assert!((v2 - 1.5).abs() < 1e-9);
        assert_eq!(u2, Some(ScrubUnitKind::Inches));
        let in_mm = ScrubUnitKind::Inches.convert(v2, ScrubUnitKind::Millimeters);
        assert!((in_mm - 38.1).abs() < 1e-9);
    }

    #[test]
    fn unit_badge_click_converts_committed_value_into_next_unit() {
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
        state.last_committed_value = Some(72.0);
        let cfg = ScrubUnitFieldConfig {
            widget_id: "test.width",
            label: "Width",
            command_id: None,
            min: 0.0,
            max: 720.0,
            step_per_pt: 1.0,
            decimals: 2,
            enabled: true,
            disabled_reason: None,
            allow_unit_switch: true,
            buffer_keyboard_steps: false,
            z_layer: ZLayer::Workspace,
        };

        // Pass 1: locate unit badge rect on the trailing edge of the spinbutton widget.
        let mut meta = FrameInspectMeta::default();
        let mut badge_center = Pos2::ZERO;
        ctx.run_ui(egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), ..Default::default() }, |ui| {
            let _ = render_scrub_length_pt_field(ui, 72.0, &mut state, cfg, &tokens, &mut meta);
            if let Some(node) = meta.find_by_widget_id("test.width") {
                badge_center = Pos2::new(node.clipped_rect.right() - 15.0, node.clipped_rect.center().y);
            }
        })
        .drop_without_applying_deltas();
        assert!(badge_center.x > 0.0, "expected spinbutton widget in meta");

        // Pass 2: enter editing mode with 72.0 pt, then click the unit badge so text commit + unit switch happen in one frame.
        state.editing = true;
        state.draft_text = String::from("72");
        let mut committed_pt = None;
        ctx.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))),
                events: vec![
                    egui::Event::PointerMoved(badge_center),
                    egui::Event::PointerButton {
                        pos: badge_center,
                        button: egui::PointerButton::Primary,
                        pressed: true,
                        modifiers: egui::Modifiers::NONE,
                    },
                    egui::Event::PointerButton {
                        pos: badge_center,
                        button: egui::PointerButton::Primary,
                        pressed: false,
                        modifiers: egui::Modifiers::NONE,
                    },
                ],
                ..Default::default()
            },
            |ui| {
                let out = render_scrub_length_pt_field(ui, 72.0, &mut state, cfg, &tokens, &mut meta);
                committed_pt = out.committed_value;
            },
        )
        .drop_without_applying_deltas();
        assert_eq!(state.unit, ScrubUnitKind::Millimeters, "unit badge click must cycle Points -> Millimeters");
        let last_mm = state.last_committed_value.expect("last_committed_value converted to mm");
        assert!((last_mm - 25.4).abs() < 1e-6, "72 pt must convert to 25.4 mm, got {last_mm}");
        if let Some(pt_val) = committed_pt {
            assert!((pt_val - 72.0).abs() < 1e-6, "committed pt must preserve 72.0 pt, got {pt_val}");
        }
    }

    #[test]
    fn buffered_keyboard_steps_count_multi_press_shift_enter_space_escape_and_focus_loss() {
        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let mut state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
        let cfg = ScrubUnitFieldConfig {
            command_id: Some("graph.setSeries"),
            step_per_pt: 0.5,
            decimals: 1,
            allow_unit_switch: false,
            buffer_keyboard_steps: true,
            z_layer: ZLayer::Workspace,
            ..ScrubUnitFieldConfig::new("test.buffered_size", "Size", 1.0, 24.0)
        };

        let run_frame = |ctx: &egui::Context, val: f64, st: &mut ScrubUnitFieldState, c: ScrubUnitFieldConfig<'_>, events: Vec<egui::Event>| {
            let mut meta = FrameInspectMeta::default();
            let mut out_opt = None;
            let mut leftover_keys = Vec::new();
            ctx.run_ui(
                egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, Vec2::new(320.0, 80.0))), events, ..Default::default() },
                |ui| {
                    // Add a dummy focusable button at the end so Tab can move focus away.
                    out_opt = Some(render_scrub_unit_field(ui, val, st, c, &tokens, &mut meta));
                    let _ = ui.button("After");
                    leftover_keys = ui.input(|i| {
                        i.events
                            .iter()
                            .filter_map(|e| match e {
                                egui::Event::Key { key, pressed: true, .. } => Some(*key),
                                _ => None,
                            })
                            .collect()
                    });
                },
            )
            .drop_without_applying_deltas();
            (out_opt.expect("output"), leftover_keys)
        };

        let key_press = |key: Key, modifiers: egui::Modifiers| egui::Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers };

        // Focus the value chip via Tab (label_btn then val_btn).
        let _ = run_frame(&ctx, 6.0, &mut state, cfg, Vec::new());
        let _ = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
        let _ = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);

        // Multi-event in one frame: 2x ArrowUp (2.0 each) + 1x Shift+ArrowUp (0.2) = 4.2 * 0.5 = +2.1 -> 8.1.
        let (out1, leftover1) = run_frame(
            &ctx,
            6.0,
            &mut state,
            cfg,
            vec![
                key_press(Key::ArrowUp, egui::Modifiers::NONE),
                key_press(Key::ArrowUp, egui::Modifiers::NONE),
                key_press(Key::ArrowUp, egui::Modifiers::SHIFT),
            ],
        );
        assert!(state.stepping, "buffered arrow burst must set stepping=true");
        assert!(out1.committed_value.is_none(), "buffered arrow burst must not commit yet");
        assert!((out1.pending_step_value.expect("pending step") - 8.1).abs() < 1e-6);
        assert!((out1.display_value - 8.1).abs() < 1e-6);
        assert!(leftover1.is_empty(), "arrow keys must be consumed");

        // Enter mid-burst consumes Key::Enter, commits once, and does not open text edit.
        let (out2, leftover2) = run_frame(&ctx, 6.0, &mut state, cfg, vec![key_press(Key::Enter, egui::Modifiers::NONE)]);
        assert!(!state.stepping && !state.editing);
        assert!((out2.committed_value.expect("commit on Enter") - 8.1).abs() < 1e-6);
        assert!(leftover2.is_empty(), "Enter must be consumed mid-burst");

        // Space mid-burst also consumes Key::Space and commits once without entering text edit.
        let (out3, _) = run_frame(&ctx, 8.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
        assert!(state.stepping && out3.committed_value.is_none());
        let (out4, leftover4) = run_frame(&ctx, 8.1, &mut state, cfg, vec![key_press(Key::Space, egui::Modifiers::NONE)]);
        assert!(!state.stepping && !state.editing);
        assert!((out4.committed_value.expect("commit on Space") - 9.1).abs() < 1e-6);
        assert!(leftover4.is_empty(), "Space must be consumed mid-burst");

        // Escape mid-burst consumes Key::Escape, reverts display to anchor, sets step_cancelled=true, 0 commits.
        let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
        assert!(state.stepping);
        let (out5, leftover5) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Escape, egui::Modifiers::NONE)]);
        assert!(!state.stepping);
        assert!(out5.step_cancelled);
        assert!(out5.committed_value.is_none());
        assert!((out5.display_value - 9.1).abs() < 1e-6);
        assert!(leftover5.is_empty(), "Escape must be consumed mid-burst");

        // Stepping back to anchor + Enter commits nothing (no-op).
        // Focus stays on value chip after Escape because focus lock captured Escape mid-burst.
        let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
        let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowDown, egui::Modifiers::NONE)]);
        let (out6, _) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Enter, egui::Modifiers::NONE)]);
        assert!(!state.stepping && out6.committed_value.is_none());

        // Focus loss (Tab away) mid-burst commits once.
        let _ = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
        assert!(state.stepping);
        let (out7, _) = run_frame(&ctx, 9.1, &mut state, cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
        assert!(!state.stepping);
        assert!((out7.committed_value.expect("commit on focus loss") - 10.1).abs() < 1e-6);

        // Unbuffered default (`buffer_keyboard_steps: false`) commits immediately on arrow press.
        let mut unbuf_state = ScrubUnitFieldState::new(ScrubUnitKind::Points);
        let unbuf_cfg = ScrubUnitFieldConfig { buffer_keyboard_steps: false, ..cfg };
        let ctx2 = egui::Context::default();
        let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, Vec::new());
        let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
        let _ = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::Tab, egui::Modifiers::NONE)]);
        let (out_unbuf, _) = run_frame(&ctx2, 5.0, &mut unbuf_state, unbuf_cfg, vec![key_press(Key::ArrowUp, egui::Modifiers::NONE)]);
        assert!(!unbuf_state.stepping);
        assert!((out_unbuf.committed_value.expect("immediate commit when unbuffered") - 6.0).abs() < 1e-6);
    }
}
