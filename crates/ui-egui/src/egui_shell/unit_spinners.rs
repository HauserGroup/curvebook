//! Clean-room scrubbable numeric input and physical unit converter (`mm` <-> `in` <-> `pt`)
//! buffered for single-commit `Session::execute` (`Caller::Ui`) settlement (`R15.4`,
//! `gui-layout-spec.md` §9.3).

use egui::{Align2, CornerRadius, CursorIcon, FontId, Id, Key, Pos2, Rect, Sense, Stroke, TextEdit, Ui, Vec2};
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
            drag_anchor_value: 0.0,
            drag_current_value: 0.0,
            drag_accum_dx_pt: 0.0,
            last_committed_value: None,
        }
    }

    /// Reset transient draft when an external model value changes outside active drag/text editing.
    pub fn sync_external(&mut self, value: f64) {
        if !self.editing && !self.dragging {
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
    /// `Some(value)` strictly once on drag release, `Enter`, focus-loss, or discrete arrow step
    /// (never during active pointer drag).
    pub committed_value: Option<f64>,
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
}

fn render_scrub_text_editor(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
) {
    let edit_id = Id::unique(("scrub_unit_edit", cfg.widget_id));
    let row_h = tokens.metrics.min_hit_target_pt;
    let edit = ui
        .allocate_ui_with_layout(Vec2::new(bounds.chip_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.add(
                TextEdit::singleline(&mut state.draft_text)
                    .id(edit_id)
                    .desired_width(bounds.chip_w)
                    .min_size(Vec2::new(bounds.chip_w, row_h))
                    .align(Align2::CENTER_CENTER),
            )
        })
        .inner;
    if ui.ctx().data(|d| d.get_temp::<bool>(bounds.focus_edit_flag)).unwrap_or(false) {
        edit.request_focus();
        ui.ctx().data_mut(|d| d.remove::<bool>(bounds.focus_edit_flag));
    }
    let enter_pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Enter));
    let escape_pressed = ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape));
    if escape_pressed {
        state.editing = false;
        state.draft_text.clear();
    } else if enter_pressed || edit.lost_focus() {
        if let Some((parsed_val, typed_unit)) = parse_scrub_text_input(&state.draft_text, state.unit, preset) {
            let converted = match typed_unit {
                Some(u) if u.is_length() && state.unit.is_length() => u.convert(parsed_val, state.unit),
                _ => parsed_val,
            };
            if converted.is_finite() {
                let finalized = converted.clamp(bounds.min_val, bounds.max_val);
                state.drag_current_value = finalized;
                state.last_committed_value = Some(finalized);
                *committed_value = Some(finalized);
            }
        }
        state.editing = false;
    }
}

fn render_scrub_value_chip(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
) {
    let m = tokens.metrics;
    let formatted = format_display_number(bounds.active_display, bounds.decimals, preset);
    let (chip_rect, val_btn) = ui.allocate_exact_size(Vec2::new(bounds.chip_w, m.min_hit_target_pt), Sense::click_and_drag());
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
    } else if state.dragging || val_btn.has_focus() {
        tokens.focus_ring
    } else if val_btn.hovered() {
        tokens.text_muted
    } else {
        tokens.input_border
    };
    let stroke_w = if cfg.enabled && (state.dragging || val_btn.has_focus()) { m.stroke_focus_pt } else { m.stroke_thin_pt };
    let r_md = CornerRadius::same(m.radius_md);
    ui.painter().rect_filled(chip_rect, r_md, chip_bg);
    ui.painter().rect_stroke(chip_rect, r_md, Stroke::new(stroke_w, chip_border), egui::StrokeKind::Inside);

    if cfg.enabled && state.dragging && bounds.max_val > bounds.min_val {
        let frac = ((bounds.active_display - bounds.min_val) / (bounds.max_val - bounds.min_val)).clamp(0.0, 1.0) as f32;
        let fill_w = (chip_rect.width() * frac).max(m.space_xxs);
        let bar = Rect::from_min_max(
            Pos2::new(chip_rect.left() + m.stroke_thin_pt, chip_rect.bottom() - m.space_xxs - m.stroke_thin_pt),
            Pos2::new((chip_rect.left() + fill_w).min(chip_rect.right() - m.stroke_thin_pt), chip_rect.bottom() - m.stroke_thin_pt),
        );
        ui.painter().rect_filled(bar, CornerRadius::same(1), tokens.accent);
    }

    ui.painter().with_clip_rect(chip_rect.shrink(m.space_xxs)).text(
        chip_rect.center(),
        Align2::CENTER_CENTER,
        &formatted,
        FontId::proportional(m.font_ui_body_pt),
        if cfg.enabled { tokens.text_primary } else { tokens.text_disabled },
    );

    if cfg.enabled {
        if val_btn.hovered() && !state.dragging {
            ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        }
        apply_drag_interaction(&val_btn, ui, cfg, bounds, state, committed_value);

        if val_btn.clicked() && !state.dragging {
            state.editing = true;
            state.draft_text = formatted;
            ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
        } else if val_btn.has_focus() {
            handle_chip_keyboard(ui, bounds, &cfg, preset, state, committed_value);
        }
    } else if let Some(reason) = cfg.disabled_reason {
        val_btn.on_hover_text(reason);
    }
}

fn handle_chip_keyboard(
    ui: &Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
) {
    let step_dir = if ui.input(|i| i.key_pressed(Key::ArrowUp) || i.key_pressed(Key::ArrowRight)) {
        1.0
    } else if ui.input(|i| i.key_pressed(Key::ArrowDown) || i.key_pressed(Key::ArrowLeft)) {
        -1.0
    } else {
        0.0
    };
    if step_dir != 0.0 {
        let factor = if ui.input(|i| i.modifiers.shift) { 0.2 } else { 2.0 };
        let next = (bounds.clamped_in + step_dir * cfg.step_per_pt.max(1e-6) * factor).clamp(bounds.min_val, bounds.max_val);
        state.drag_current_value = next;
        state.last_committed_value = Some(next);
        *committed_value = Some(next);
    } else if ui.input(|i| i.key_pressed(Key::Enter) || i.key_pressed(Key::Space)) {
        state.editing = true;
        state.draft_text = format_display_number(bounds.clamped_in, bounds.decimals, preset);
        ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
    }
}

fn render_scrub_unit_badge(
    ui: &mut Ui,
    bounds: &ScrubChipBounds,
    cfg: &ScrubUnitFieldConfig<'_>,
    preset: &LocalePreset,
    tokens: &Tokens,
    state: &mut ScrubUnitFieldState,
    committed_value: &mut Option<f64>,
) -> bool {
    let m = tokens.metrics;
    let mut converted = false;
    if state.unit.is_length() && cfg.allow_unit_switch {
        let unit_lbl = state.unit.suffix();
        let (u_rect, unit_btn) = ui.allocate_exact_size(Vec2::new(bounds.unit_w, m.min_hit_target_pt), Sense::click());
        let u_bg = if !cfg.enabled {
            tokens.panel_bg
        } else if unit_btn.hovered() {
            tokens.hover_bg
        } else {
            tokens.button_bg
        };
        let u_border = if !cfg.enabled {
            tokens.divider
        } else if unit_btn.hovered() {
            tokens.hover_border
        } else {
            tokens.button_border
        };
        let r_md = CornerRadius::same(m.radius_md);
        ui.painter().rect_filled(u_rect, r_md, u_bg);
        ui.painter().rect_stroke(u_rect, r_md, Stroke::new(m.stroke_thin_pt, u_border), egui::StrokeKind::Inside);
        ui.painter().text(
            u_rect.center(),
            Align2::CENTER_CENTER,
            unit_lbl,
            FontId::proportional(m.font_ui_small_pt),
            if cfg.enabled { tokens.text_primary } else { tokens.text_disabled },
        );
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
            state.unit = next;
            converted = true;
            if state.editing {
                let display_val = committed_value.unwrap_or_else(|| prev.convert(bounds.clamped_in, next));
                state.draft_text = format_display_number(display_val, bounds.decimals, preset);
            }
        } else if !cfg.enabled
            && let Some(reason) = cfg.disabled_reason
        {
            unit_btn.on_hover_text(reason);
        }
    } else if !state.unit.suffix().is_empty() {
        let color = if cfg.enabled { tokens.text_muted } else { tokens.text_disabled };
        ui.add_sized(Vec2::new(bounds.unit_w, m.min_hit_target_pt), egui::Label::new(egui::RichText::new(state.unit.suffix()).small().color(color)));
    }
    converted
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
    let clamped_in = if value_in_unit.is_finite() { value_in_unit.clamp(min_val, max_val) } else { min_val };
    state.sync_external(clamped_in);

    let preset = LocalePreset::for_locale(tokens.locale);
    let decimals = cfg.decimals.min(6);
    let mut committed_value: Option<f64> = None;
    let mut unit_switched_conversion = false;
    let active_display = if state.dragging { state.drag_current_value } else { clamped_in };

    let focus_edit_flag = Id::unique(("scrub_unit_request_focus", cfg.widget_id));
    let avail_w = ui.available_width().max(110.0);
    let vis_clip = if meta.viewport_rect.is_positive() { ui.clip_rect().intersect(meta.viewport_rect) } else { ui.clip_rect() };
    let row_top = ui.cursor().top();
    if !state.editing && !state.dragging && (row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top()) {
        let (_, resp) = ui.allocate_exact_size(Vec2::new(avail_w, row_h), Sense::hover());
        return ScrubUnitFieldOutput { response: resp, display_value: clamped_in, display_unit: state.unit, committed_value: None };
    }
    let has_unit_widget = (state.unit.is_length() && cfg.allow_unit_switch) || !state.unit.suffix().is_empty();
    let unit_w = if state.unit.is_length() && cfg.allow_unit_switch {
        30.0
    } else if !state.unit.suffix().is_empty() {
        22.0
    } else {
        0.0
    };
    let unit_slot = if has_unit_widget { unit_w + gap } else { 0.0 };
    let has_label = !cfg.label.trim().is_empty();

    // Align the value+unit group to the trailing edge on the same 36% / 64% two-column grid as
    // `studio_menu_trigger`, letting longer labels borrow width gracefully without clipping the value box.
    let (label_w, chip_w) = if !has_label {
        (0.0, (avail_w - unit_slot).max(48.0))
    } else {
        let min_chip = 56.0_f32;
        let min_right = min_chip + unit_slot;
        let ideal_right = (avail_w * 0.62).clamp(min_right, 160.0);
        let ideal_label = (avail_w - ideal_right - m.space_sm).max(40.0);
        let natural_lbl_w = ui
            .painter()
            .layout_no_wrap(cfg.label.to_owned(), FontId::proportional(m.font_ui_body_pt), tokens.text_muted)
            .size()
            .x;
        let max_label = (avail_w - min_right - m.space_sm).max(40.0);
        let chosen_label = natural_lbl_w.ceil().clamp(ideal_label.min(max_label), max_label);
        let chosen_chip = (avail_w - chosen_label - m.space_sm - unit_slot).max(min_chip);
        (chosen_label, chosen_chip)
    };
    let bounds = ScrubChipBounds { min_val, max_val, active_display, clamped_in, decimals, chip_w, unit_w, focus_edit_flag };

    let resp = ui
        .allocate_ui_with_layout(Vec2::new(avail_w, row_h), egui::Layout::left_to_right(egui::Align::Center), |ui| {
            ui.spacing_mut().item_spacing.x = 0.0;

            if has_label {
                let (lbl_rect, label_btn) = ui.allocate_exact_size(Vec2::new(label_w, row_h), Sense::click_and_drag());
                let lbl_fg = if !cfg.enabled {
                    tokens.text_disabled
                } else if state.dragging || label_btn.hovered() {
                    tokens.text_primary
                } else {
                    tokens.text_muted
                };
                let (galley, ellipsized) = super::ui_kit::elided_galley(
                    ui.painter(),
                    cfg.label,
                    FontId::proportional(m.font_ui_body_pt),
                    lbl_fg,
                    label_w,
                    false,
                );
                ui.painter().with_clip_rect(lbl_rect).galley(
                    Pos2::new(lbl_rect.left(), lbl_rect.center().y - galley.size().y * 0.5),
                    galley,
                    lbl_fg,
                );
                if ellipsized {
                    let _ = super::ui_kit::show_tooltip(&label_btn, tokens, super::ui_kit::TooltipSpec::new(cfg.label));
                }
                apply_drag_interaction(&label_btn, ui, cfg, &bounds, state, &mut committed_value);
                if cfg.enabled && label_btn.clicked() && !state.dragging {
                    state.editing = true;
                    state.draft_text = format_display_number(bounds.active_display, bounds.decimals, &preset);
                    ui.ctx().data_mut(|d| d.insert_temp(bounds.focus_edit_flag, true));
                }
                ui.add_space(m.space_sm);
            }

            if state.editing && cfg.enabled {
                render_scrub_text_editor(ui, &bounds, &cfg, &preset, tokens, state, &mut committed_value);
            } else {
                render_scrub_value_chip(ui, &bounds, cfg, &preset, tokens, state, &mut committed_value);
            }

            if has_unit_widget {
                ui.add_space(gap);
                unit_switched_conversion = render_scrub_unit_badge(ui, &bounds, &cfg, &preset, tokens, state, &mut committed_value);
            }
        })
        .response;

    let display_after = if state.dragging || unit_switched_conversion { state.drag_current_value } else { committed_value.unwrap_or(clamped_in) };
    let val_json = json!({
        "value": display_after,
        "unit": state.unit.suffix(),
        "dragging": state.dragging,
        "editing": state.editing,
    });
    let mut final_resp = resp;
    if !cfg.enabled {
        if final_resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        }
        if let Some(reason) = cfg.disabled_reason {
            final_resp = final_resp.on_hover_text(reason).on_disabled_hover_text(reason);
        }
    }
    let a11y_label = cfg.label.to_owned();
    final_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::SpinButton, cfg.enabled, a11y_label.clone()));
    if final_resp.interact_rect.intersect(vis_clip).is_positive() {
        meta.record_response(
            ui,
            &final_resp,
            FrameInspectEntryInput {
                widget_id: cfg.widget_id,
                role: "spinbutton",
                label: cfg.label,
                command_id: cfg.command_id,
                value: Some(val_json),
                enabled: cfg.enabled,
                disabled_reason: cfg.disabled_reason,
                z_layer: cfg.z_layer,
                ellipsized: false,
                full_label: None,
            },
        );
    }

    ScrubUnitFieldOutput { response: final_resp, display_value: display_after, display_unit: state.unit, committed_value }
}

/// Convenience wrapper over [`render_scrub_unit_field`] when the underlying model value and
/// `[min_pt, max_pt]` bounds are stored canonically in typographic points (`pt`).
///
/// Displays and edits values in `state.unit` (`pt` / `mm` / `in`) and converts any finalized
/// `committed_value` back into points (`pt`) for single-commit `PendingUiIntents` updates.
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
        let clamped_pt = out.display_unit.to_points(committed_in_unit).clamp(min_pt, max_pt);
        out.committed_value = Some(clamped_pt);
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
) {
    let ScrubChipBounds { min_val, max_val, clamped_in, .. } = *bounds;
    if !cfg.enabled {
        if resp.hovered() {
            ui.ctx().set_cursor_icon(CursorIcon::NotAllowed);
        }
        if let Some(reason) = cfg.disabled_reason {
            resp.clone().on_hover_text(reason);
        }
        return;
    }

    if resp.hovered() || resp.dragged() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
    }
    if resp.drag_started() {
        state.dragging = true;
        state.editing = false;
        state.drag_anchor_value = clamped_in;
        state.drag_current_value = clamped_in;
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
        let next = (state.drag_anchor_value + f64::from(state.drag_accum_dx_pt) * cfg.step_per_pt * factor).clamp(min_val, max_val);
        state.drag_current_value = next;
    }
    if state.dragging && resp.drag_stopped() {
        let finalized = state.drag_current_value.clamp(min_val, max_val);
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

    let _ = default_unit;
    parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()).map(|v| (v, None))
}

fn format_display_number(value: f64, decimals: usize, preset: &LocalePreset) -> String {
    let raw = format!("{value:.prec$}", prec = decimals);
    if preset.decimal_separator == '.' { raw } else { raw.replace('.', &preset.decimal_separator.to_string()) }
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
}
