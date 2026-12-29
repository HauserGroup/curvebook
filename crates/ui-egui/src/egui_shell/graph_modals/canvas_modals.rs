//! R13 canvas modals: `Create Graph`, `Equalize Scaling`, `Format Embedded Table`, and `Format Image`.

use curvebook_doc::{CropInsetsPt, PhysicalUnit};
use curvebook_math::SafeClamp;
use curvebook_palette::{LineDashStyle, Rgba8};
use egui::Ui;

use crate::dialogs_canvas::FormatImageDialogState;
use crate::egui_shell::form_ctx::{FormCtx, ModalButtonSpec};
use crate::egui_shell::{FrameInspectMeta, UiIntent};
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{LocalePreset, format_localized_draft_f64, tr};
use crate::modal_predicates::ControlEnablement;

use super::helpers::{ButtonEntry, GraphModalCtx, record_button};

/// Format a numeric value for an `egui::DragValue` respecting `preset.decimal_separator` (`AUD-10-52`).
pub(super) fn format_drag_value_localized(val: f64, preset: &LocalePreset) -> String {
    let rounded = (val * 100.0).round() / 100.0;
    format_localized_draft_f64(rounded, preset)
}

/// Parse user input from a localized `egui::DragValue` (stripping any trailing unit suffix) (`AUD-10-52`).
pub(super) fn parse_drag_value_localized(raw: &str, suffix: &str, preset: &LocalePreset) -> Option<f64> {
    let trimmed_suffix = suffix.trim();
    let trimmed = raw.trim();
    let stripped = if !trimmed_suffix.is_empty() { trimmed.strip_suffix(trimmed_suffix).unwrap_or(trimmed).trim() } else { trimmed };
    parse_localized_number_input(stripped, preset)
}

/// Stepper button edge length (pt); matches the compact-control hit target.
const STEPPER_BTN_PT: f32 = 24.0;

struct LocalizedNumericStepper<'a> {
    val: &'a mut f64,
    range: std::ops::RangeInclusive<f64>,
    step: f64,
    suffix: &'a str,
    preset: LocalePreset,
    /// When `true`, text edits commit on focus loss / Enter instead of every keystroke (`CB-1920`).
    commit_on_blur: bool,
}

struct StepperOutput {
    response: egui::Response,
    committed: bool,
}

impl LocalizedNumericStepper<'_> {
    fn show(self, ui: &mut Ui) -> StepperOutput {
        let lo = *self.range.start();
        let hi = *self.range.end();
        let step = if self.step.is_finite() && self.step > 0.0 { self.step } else { 1.0 };
        let id = ui.next_auto_id().with("localized_stepper");
        let text_id = id.with("text");
        let focus_flag_id = id.with("was_focused");
        let opened_text_id = id.with("opened_text");
        let edited_flag_id = id.with("edited");
        let val_bits_id = id.with("val_bits");
        let formatted = format!("{}{}", format_drag_value_localized(*self.val, &self.preset), self.suffix);
        let has_focus = ui.ctx().memory(|m| m.has_focus(text_id));
        let val_bits = (*self.val).to_bits();
        let prev_val_bits = ui.ctx().data(|d| d.get_temp::<u64>(val_bits_id));
        let was_focused = ui.ctx().data(|d| d.get_temp::<bool>(focus_flag_id)).unwrap_or(false) && (has_focus || prev_val_bits == Some(val_bits));
        let (mut draft, mut opened_text, mut edited) = if has_focus || was_focused {
            let d_txt = ui.ctx().data(|d| d.get_temp::<String>(id)).unwrap_or_else(|| formatted.clone());
            let o_txt = ui.ctx().data(|d| d.get_temp::<String>(opened_text_id)).unwrap_or_else(|| formatted.clone());
            let ed = ui.ctx().data(|d| d.get_temp::<bool>(edited_flag_id)).unwrap_or(false);
            (d_txt, o_txt, ed)
        } else {
            (formatted.clone(), formatted.clone(), false)
        };

        let mut committed = false;
        let inner = ui.horizontal(|row| {
            row.spacing_mut().item_spacing.x = 2.0;
            let btn_sz = egui::vec2(STEPPER_BTN_PT, STEPPER_BTN_PT);
            let dec_resp =
                row.add(crate::egui_shell::ui_kit::egui_button(row, "−", crate::egui_shell::ui_kit::ButtonRole::Secondary, false).min_size(btn_sz));
            dec_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Decrease"));
            if dec_resp.clicked() {
                let next = (*self.val - step).clamp_or_lo(lo, hi);
                if (next - *self.val).abs() > f64::EPSILON {
                    *self.val = next;
                    draft = format!("{}{}", format_drag_value_localized(*self.val, &self.preset), self.suffix);
                    opened_text = draft.clone();
                    edited = false;
                    committed = true;
                }
            }

            // The decrement button (and its trailing spacing) is already laid out; reserve the
            // increment button plus the spacing before it so the stepper never overflows its slot.
            let text_w = (row.available_width() - STEPPER_BTN_PT - row.spacing().item_spacing.x).clamp_or_lo(72.0, 96.0);
            let te_resp = row.add_sized(
                egui::vec2(text_w, STEPPER_BTN_PT),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(text_id).clip_text(true),
            );
            if te_resp.changed() {
                edited = true;
            }
            let escaped = self.commit_on_blur && (te_resp.lost_focus() || was_focused) && row.input(|i| i.key_pressed(egui::Key::Escape));
            let blur_or_enter = te_resp.lost_focus()
                || (was_focused && !te_resp.has_focus())
                || (te_resp.has_focus() && row.input(|i| i.key_pressed(egui::Key::Enter)));
            let text_modified = edited && draft != opened_text;
            let should_commit_text = if self.commit_on_blur { !escaped && blur_or_enter && text_modified } else { te_resp.changed() };
            if escaped {
                draft = formatted.clone();
                opened_text = draft.clone();
                edited = false;
            } else if should_commit_text {
                if let Some(parsed) = parse_drag_value_localized(&draft, self.suffix, &self.preset) {
                    let clamped = parsed.clamp_or_lo(lo, hi);
                    if (clamped - *self.val).abs() > f64::EPSILON {
                        *self.val = clamped;
                        committed = true;
                    }
                    if self.commit_on_blur {
                        draft = format!("{}{}", format_drag_value_localized(*self.val, &self.preset), self.suffix);
                        opened_text = draft.clone();
                        edited = false;
                    }
                } else if self.commit_on_blur {
                    draft = formatted.clone();
                    opened_text = draft.clone();
                    edited = false;
                }
            } else if self.commit_on_blur && blur_or_enter {
                // Focusing and blurring without typing must never write rounded display text back over `*self.val`.
                draft = formatted.clone();
                opened_text = draft.clone();
                edited = false;
            }

            let inc_resp =
                row.add(crate::egui_shell::ui_kit::egui_button(row, "+", crate::egui_shell::ui_kit::ButtonRole::Secondary, false).min_size(btn_sz));
            inc_resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, true, "Increase"));
            if inc_resp.clicked() {
                let next = (*self.val + step).clamp_or_lo(lo, hi);
                if (next - *self.val).abs() > f64::EPSILON {
                    *self.val = next;
                    draft = format!("{}{}", format_drag_value_localized(*self.val, &self.preset), self.suffix);
                    opened_text = draft.clone();
                    edited = false;
                    committed = true;
                }
            }

            te_resp
        });
        let te_resp = inner.inner;
        crate::egui_shell::insert_temp_gc(ui.ctx(), id, draft);
        crate::egui_shell::insert_temp_gc(ui.ctx(), opened_text_id, opened_text);
        crate::egui_shell::insert_temp_gc(ui.ctx(), edited_flag_id, edited);
        crate::egui_shell::insert_temp_gc(ui.ctx(), val_bits_id, (*self.val).to_bits());
        crate::egui_shell::insert_temp_gc(ui.ctx(), focus_flag_id, te_resp.has_focus());
        StepperOutput { response: te_resp, committed }
    }
}

impl egui::Widget for LocalizedNumericStepper<'_> {
    fn ui(self, ui: &mut Ui) -> egui::Response {
        let mut out = self.show(ui);
        if out.committed {
            out.response.mark_changed();
        }
        out.response
    }
}

fn localized_drag_value<'a>(
    val: &'a mut f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    suffix: &'a str,
    preset: &LocalePreset,
) -> LocalizedNumericStepper<'a> {
    LocalizedNumericStepper { val, range, step: speed, suffix, preset: preset.clone(), commit_on_blur: false }
}

fn localized_drag_value_on_blur<'a>(
    val: &'a mut f64,
    range: std::ops::RangeInclusive<f64>,
    speed: f64,
    suffix: &'a str,
    preset: &LocalePreset,
) -> LocalizedNumericStepper<'a> {
    LocalizedNumericStepper { val, range, step: speed, suffix, preset: preset.clone(), commit_on_blur: true }
}

fn localized_fixed1(val: f64, preset: &LocalePreset) -> String {
    crate::grid_view::localize_decimal_str(format!("{val:.1}"), preset)
}

/// Proportionally clamp `crop` insets whenever image bounds shrink so `left_pt + right_pt < width_pt`
/// and `top_pt + bottom_pt < height_pt`, preserving at least `2.0 pt` of interior (`AUD-10-36`).
pub(super) fn clamp_image_crop_to_bounds(crop: &mut CropInsetsPt, width_pt: f64, height_pt: f64) {
    let max_lr = (width_pt - 2.0).max(0.0);
    let left_pos = if crop.left_pt.is_finite() { crop.left_pt.max(0.0) } else { 0.0 };
    let right_pos = if crop.right_pt.is_finite() { crop.right_pt.max(0.0) } else { 0.0 };
    let lr_sum = left_pos + right_pos;
    if lr_sum > max_lr && lr_sum > 0.0 {
        let scale = max_lr / lr_sum;
        crop.left_pt = (left_pos * scale).min(max_lr);
        crop.right_pt = (right_pos * scale).min((max_lr - crop.left_pt).max(0.0));
    } else {
        crop.left_pt = left_pos.clamp_or_lo(0.0, max_lr);
        crop.right_pt = right_pos.clamp_or_lo(0.0, (max_lr - crop.left_pt).max(0.0));
    }

    let max_tb = (height_pt - 2.0).max(0.0);
    let top_pos = if crop.top_pt.is_finite() { crop.top_pt.max(0.0) } else { 0.0 };
    let bottom_pos = if crop.bottom_pt.is_finite() { crop.bottom_pt.max(0.0) } else { 0.0 };
    let tb_sum = top_pos + bottom_pos;
    if tb_sum > max_tb && tb_sum > 0.0 {
        let scale = max_tb / tb_sum;
        crop.top_pt = (top_pos * scale).min(max_tb);
        crop.bottom_pt = (bottom_pos * scale).min((max_tb - crop.top_pt).max(0.0));
    } else {
        crop.top_pt = top_pos.clamp_or_lo(0.0, max_tb);
        crop.bottom_pt = bottom_pos.clamp_or_lo(0.0, (max_tb - crop.top_pt).max(0.0));
    }
}

pub(super) const IMAGE_POS_MIN_PT: f64 = -5000.0;
pub(super) const IMAGE_POS_MAX_PT: f64 = 5000.0;
pub(super) const IMAGE_SIZE_MIN_PT: f64 = 8.0;
pub(super) const IMAGE_SIZE_MAX_PT: f64 = 2000.0;

/// Convert a signed typographic-point coordinate or length into `unit` without clamping negatives.
#[must_use]
pub(super) fn signed_points_to_unit(pt: f64, unit: PhysicalUnit) -> f64 {
    if !pt.is_finite() || pt == 0.0 {
        return 0.0;
    }
    match unit {
        PhysicalUnit::Points => pt,
        PhysicalUnit::Millimeters => pt * (25.4 / 72.0),
        PhysicalUnit::Centimeters => pt * (2.54 / 72.0),
        PhysicalUnit::Inches => pt / 72.0,
    }
}

/// Convert a signed coordinate or length in `unit` back to typographic points without clamping negatives.
#[must_use]
pub(super) fn signed_unit_to_points(val: f64, unit: PhysicalUnit) -> f64 {
    if !val.is_finite() || val == 0.0 {
        return 0.0;
    }
    match unit {
        PhysicalUnit::Points => val,
        PhysicalUnit::Millimeters => val * (72.0 / 25.4),
        PhysicalUnit::Centimeters => val * (72.0 / 2.54),
        PhysicalUnit::Inches => val * 72.0,
    }
}

/// Drag-value suffix for an image physical unit.
#[must_use]
pub(super) const fn format_image_unit_suffix(unit: PhysicalUnit) -> &'static str {
    match unit {
        PhysicalUnit::Points => " pt",
        PhysicalUnit::Millimeters => " mm",
        PhysicalUnit::Centimeters => " cm",
        PhysicalUnit::Inches => " in",
    }
}

const fn format_image_unit_short(unit: PhysicalUnit) -> &'static str {
    match unit {
        PhysicalUnit::Points => "pt",
        PhysicalUnit::Millimeters => "mm",
        PhysicalUnit::Centimeters => "cm",
        PhysicalUnit::Inches => "in",
    }
}

const fn format_image_unit_speed(unit: PhysicalUnit) -> f64 {
    match unit {
        PhysicalUnit::Points => 1.0,
        PhysicalUnit::Millimeters => 0.5,
        PhysicalUnit::Centimeters => 0.05,
        PhysicalUnit::Inches => 0.02,
    }
}

const fn format_image_crop_speed(unit: PhysicalUnit) -> f64 {
    match unit {
        PhysicalUnit::Points => 0.5,
        PhysicalUnit::Millimeters => 0.25,
        PhysicalUnit::Centimeters => 0.025,
        PhysicalUnit::Inches => 0.01,
    }
}

/// Apply a signed X coordinate update (in points) to `draft`, clamping to finite bounds.
pub(super) fn apply_format_image_x(draft: &mut FormatImageDialogState, new_x_pt: f64) {
    if new_x_pt.is_finite() {
        draft.bounds_pt.x = new_x_pt.clamp_or_lo(IMAGE_POS_MIN_PT, IMAGE_POS_MAX_PT);
    }
}

/// Apply a signed Y coordinate update (in points) to `draft`, clamping to finite bounds.
pub(super) fn apply_format_image_y(draft: &mut FormatImageDialogState, new_y_pt: f64) {
    if new_y_pt.is_finite() {
        draft.bounds_pt.y = new_y_pt.clamp_or_lo(IMAGE_POS_MIN_PT, IMAGE_POS_MAX_PT);
    }
}

/// Apply a width update to `draft` respecting pre-mutation `aspect_h_over_w()` and clamping `crop` (`AUD-10-36`).
pub(super) fn apply_format_image_width(draft: &mut FormatImageDialogState, new_width_pt: f64) {
    if !new_width_pt.is_finite() {
        return;
    }
    let ratio = draft.aspect_h_over_w();
    draft.bounds_pt.width = new_width_pt.clamp_or_lo(IMAGE_SIZE_MIN_PT, IMAGE_SIZE_MAX_PT);
    if draft.lock_aspect_ratio && ratio.is_finite() && ratio > 0.0 {
        draft.bounds_pt.height = (draft.bounds_pt.width * ratio).clamp_or_lo(IMAGE_SIZE_MIN_PT, IMAGE_SIZE_MAX_PT);
    }
    clamp_image_crop_to_bounds(&mut draft.crop, draft.bounds_pt.width, draft.bounds_pt.height);
}

/// Apply a height update to `draft` respecting pre-mutation `aspect_h_over_w()` and clamping `crop` (`AUD-10-36`).
pub(super) fn apply_format_image_height(draft: &mut FormatImageDialogState, new_height_pt: f64) {
    if !new_height_pt.is_finite() {
        return;
    }
    let ratio = draft.aspect_h_over_w();
    draft.bounds_pt.height = new_height_pt.clamp_or_lo(IMAGE_SIZE_MIN_PT, IMAGE_SIZE_MAX_PT);
    if draft.lock_aspect_ratio && ratio.is_finite() && ratio > 0.0 {
        draft.bounds_pt.width = (draft.bounds_pt.height / ratio.max(1e-9)).clamp_or_lo(IMAGE_SIZE_MIN_PT, IMAGE_SIZE_MAX_PT);
    }
    clamp_image_crop_to_bounds(&mut draft.crop, draft.bounds_pt.width, draft.bounds_pt.height);
}

pub(super) fn render_create_graph_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.create_graph.clone();
    let mut dirty = false;

    let locale = gctx.locale;
    gctx.form(ui).section_title_with_tooltip(tr(locale, "r13.create_graph.source"), tr(locale, "tooltip.graph.create.source"));
    if draft.source_candidates.is_empty() {
        ui.label(egui::RichText::new(tr(gctx.locale, "r13.create_graph.no_source")).color(gctx.tokens.text_muted));
    } else {
        let candidates = draft.source_candidates.clone();
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (idx, (id, title)) in candidates.iter().enumerate() {
                let selected = draft.source_sheet_id.as_ref() == Some(id);
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("create_graph.source.{idx}"),
                        label: title,
                        command_id: None,
                        selected,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.source_sheet_id = Some(id.clone());
                    dirty = true;
                }
            }
        });
    }

    ui.add_space(6.0);
    gctx.form(ui).section_title_with_tooltip(tr(locale, "r13.create_graph.kind"), tr(locale, "tooltip.graph.create.kind"));
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        for (slug, lbl) in [
            ("auto", "Auto"),
            ("xy", "XY"),
            ("column", "Column"),
            ("grouped", "Grouped"),
            ("contingency", "Contingency"),
            ("survival", "Survival"),
            ("parts_of_whole", "Parts of Whole"),
            ("multiple_variables", "Multiple Variables"),
            ("heatmap", "Heatmap"),
        ] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("create_graph.kind.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: draft.kind_slug == slug,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.kind_slug = slug.to_owned();
                dirty = true;
            }
        }
    });

    ui.add_space(6.0);
    let per_lbl = tr(gctx.locale, "r13.create_graph.one_per_ds");
    if gctx.form(ui).modal_checkbox_with_tooltip(
        "create_graph.one_per_data_set",
        per_lbl,
        draft.one_per_data_set,
        &ControlEnablement::enabled(),
        tr(locale, "tooltip.graph.create.one_per_ds"),
    ) {
        draft.one_per_data_set = !draft.one_per_data_set;
        dirty = true;
    }

    let field_w = (gctx.body_w - 110.0).clamp_or_lo(120.0, 320.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(tr(gctx.locale, "r13.create_graph.y_title"));
        let r = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut draft.y_axis_title).desired_width(field_w))
        });
        gctx.form(ui).record_input(&r, "create_graph.y_axis_title", "Y-axis Title", &draft.y_axis_title, true);
        if r.changed() {
            dirty = true;
        }
    });

    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(tr(gctx.locale, "r13.create_graph.title"));
        let r = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.add(crate::egui_shell::ui_kit::singleline_text_edit(&mut draft.graph_title).desired_width(field_w))
        });
        gctx.form(ui).record_input(&r, "create_graph.title", "Graph Title", &draft.graph_title, true);
        if r.changed() {
            dirty = true;
        }
    });

    if dirty {
        gctx.intents.push(UiIntent::UpdateCreateGraphState(Box::new(draft)));
    }
}

pub(super) fn render_equalize_scaling_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.equalize_scaling.clone();
    let mut dirty = false;
    let session_id = (draft.layout_sheet_id.clone(), draft.open_session_seq);
    ui.push_id(session_id, |ui| {
        let locale = gctx.locale;
        gctx.form(ui).section_title_with_tooltip(tr(locale, "r13.equalize.mode"), tr(locale, "tooltip.graph.equalize.mode"));
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (mode_slug, btn_slug, lbl_key, tip_key) in [
                ("match_smallest", "smallest", "r13.equalize.match_smallest", "tooltip.graph.equalize.smallest"),
                ("match_largest", "largest", "r13.equalize.match_largest", "tooltip.graph.equalize.largest"),
                ("explicit_percent", "explicit", "r13.equalize.explicit_pct", "tooltip.graph.equalize.explicit"),
            ] {
                let lbl = tr(gctx.locale, lbl_key);
                if FormCtx::modal(ui, gctx.tokens, gctx.meta)
                    .modal_button_with_tooltip(
                        ModalButtonSpec {
                            widget_id: &format!("equalize_scaling.mode.{btn_slug}"),
                            label: lbl,
                            command_id: None,
                            selected: draft.mode == mode_slug,
                            enabled: true,
                            disabled_reason: None,
                            primary: false,
                            ranked: true,
                        },
                        tr(gctx.locale, tip_key),
                    )
                    .clicked()
                {
                    draft.mode = mode_slug.to_owned();
                    dirty = true;
                }
            }
        });

        if draft.mode == "explicit_percent" {
            ui.add_space(6.0);
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(gctx.body_w);
                ui.label(tr(gctx.locale, "r13.equalize.scale_pct"));
                for pct in [50.0_f64, 75.0, 100.0, 125.0] {
                    let lbl = format!("{}%", pct as i32);
                    if record_button(
                        ui,
                        gctx.meta,
                        ButtonEntry {
                            widget_id: &format!("equalize_scaling.percent.{}", pct as i32),
                            label: &lbl,
                            command_id: None,
                            selected: (draft.explicit_percent - pct).abs() < 0.05,
                            enabled: true,
                            disabled_reason: None,
                        },
                        gctx.tokens,
                    )
                    .clicked()
                    {
                        draft.explicit_percent = pct;
                        dirty = true;
                    }
                }
                let mut cur_pct = draft.explicit_percent;
                let dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
                    ui.add(localized_drag_value(&mut cur_pct, 5.0..=500.0, 1.0, "%", &gctx.app.locale_preset))
                });
                let rec_val = localized_fixed1(cur_pct, &gctx.app.locale_preset);
                gctx.form(ui).record_input(&dv, "equalize_scaling.percent", "Scale %", &rec_val, true);
                if dv.changed() {
                    draft.explicit_percent = cur_pct.clamp_or_lo(5.0, 500.0);
                    dirty = true;
                }
            });
        }

        ui.add_space(6.0);
        gctx.form(ui).section_title_with_tooltip(tr(locale, "r13.equalize.panels"), tr(locale, "tooltip.graph.equalize.panels"));
        if draft.available_panels.is_empty() {
            ui.label(egui::RichText::new(tr(gctx.locale, "r13.equalize.no_panels")).color(gctx.tokens.text_muted));
        } else {
            let panels = draft.available_panels.clone();
            ui.horizontal_wrapped(|ui| {
                ui.set_max_width(gctx.body_w);
                for (idx, (pid, label)) in panels.iter().enumerate() {
                    let selected = draft.selected_panel_ids.contains(pid);
                    if record_button(
                        ui,
                        gctx.meta,
                        ButtonEntry {
                            widget_id: &format!("equalize_scaling.panel.{idx}"),
                            label,
                            command_id: None,
                            selected,
                            enabled: true,
                            disabled_reason: None,
                        },
                        gctx.tokens,
                    )
                    .clicked()
                    {
                        if let Some(pos) = draft.selected_panel_ids.iter().position(|id| id == pid) {
                            draft.selected_panel_ids.remove(pos);
                        } else {
                            draft.selected_panel_ids.push(pid.clone());
                        }
                        dirty = true;
                    }
                }
            });
        }
    });

    if dirty {
        gctx.intents.push(UiIntent::UpdateEqualizeScalingState(Box::new(draft)));
    }
}

pub(super) fn render_format_embedded_table_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.format_embedded_table.clone();
    let mut dirty = false;

    ui.push_id((draft.sheet_id.clone(), draft.target_index, draft.is_layout, draft.open_session_seq), |ui| {
        if !draft.source_label.is_empty() {
            ui.label(egui::RichText::new(format!("{}: {}", tr(gctx.locale, "r13.table.source"), draft.source_label)).color(gctx.tokens.text_muted));
            ui.add_space(4.0);
        }

        for (wid, lbl_key, tip_key, val_ref) in [
            (
                "embedded_table.show_column_titles",
                "r13.table.show_col_titles",
                "tooltip.graph.embedded_table.show_col_titles",
                &mut draft.style.show_column_titles,
            ),
            (
                "embedded_table.show_row_titles",
                "r13.table.show_row_titles",
                "tooltip.graph.embedded_table.show_row_titles",
                &mut draft.style.show_row_titles,
            ),
            ("embedded_table.transpose", "r13.table.transpose", "tooltip.graph.embedded_table.transpose", &mut draft.style.transpose),
            ("embedded_table.bold_headers", "r13.table.bold_headers", "tooltip.graph.embedded_table.bold_headers", &mut draft.style.bold_headers),
        ] {
            let lbl = tr(gctx.locale, lbl_key);
            let tip = tr(gctx.locale, tip_key);
            if gctx.form(ui).modal_checkbox_with_tooltip(wid, lbl, *val_ref, &ControlEnablement::enabled(), tip) {
                *val_ref = !*val_ref;
                dirty = true;
            }
        }

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            ui.label(tr(gctx.locale, "r13.table.font_size"));
            for (slug, sz) in [("6", 6.0_f64), ("75", 7.5), ("9", 9.0), ("11", 11.0)] {
                let lbl = if (sz - 7.5).abs() < 0.05 { String::from("7.5 pt") } else { format!("{} pt", sz as i32) };
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("embedded_table.font_size.{slug}"),
                        label: &lbl,
                        command_id: None,
                        selected: (draft.style.font_size_pt - sz).abs() < 0.1,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.style.font_size_pt = sz;
                    dirty = true;
                }
            }
            let mut cur_sz = draft.style.font_size_pt;
            let dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
                ui.add(localized_drag_value(&mut cur_sz, 4.0..=36.0, 0.5, " pt", &gctx.app.locale_preset))
            });
            let rec_val = localized_fixed1(cur_sz, &gctx.app.locale_preset);
            gctx.form(ui).record_input(&dv, "embedded_table.font_size", "Font pt", &rec_val, true);
            if dv.changed() {
                draft.style.font_size_pt = cur_sz.clamp_or_lo(4.0, 36.0);
                dirty = true;
            }
        });

        render_embedded_table_border_and_fill(ui, gctx, &mut draft.style, &mut dirty);
    });

    if dirty {
        gctx.intents.push(UiIntent::UpdateFormatEmbeddedTableState(Box::new(draft)));
    }
}

fn render_embedded_table_border_and_fill(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, style: &mut curvebook_doc::EmbeddedTableStyle, dirty: &mut bool) {
    ui.add_space(6.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "r13.table.outer_border"), tr(gctx.locale, "tooltip.graph.embedded_table.outer_border"));
        for (slug, lbl, w) in [("0", "0 pt", 0.0_f64), ("05", "0.5 pt", 0.5), ("075", "0.75 pt", 0.75), ("15", "1.5 pt", 1.5)] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("embedded_table.outer_border.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: (style.outer_border_width_pt - w).abs() < 0.05,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                style.outer_border_width_pt = w;
                *dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "r13.table.gridlines"), tr(gctx.locale, "tooltip.graph.embedded_table.gridlines"));
        for (slug, lbl, w) in [("0", "0 pt", 0.0_f64), ("05", "0.5 pt", 0.5), ("1", "1 pt", 1.0)] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("embedded_table.gridline.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: (style.gridline_width_pt - w).abs() < 0.05,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                style.gridline_width_pt = w;
                *dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "r13.table.fill"), tr(gctx.locale, "tooltip.graph.embedded_table.fill"));
        for (slug, lbl_key, fill) in [
            ("white", "r13.fg.paper_white", Some(Rgba8::WHITE)),
            ("cream", "r13.fg.paper_cream", Some(Rgba8::rgb(250, 248, 242))),
            ("transparent", "r13.common.none", None),
        ] {
            let lbl = tr(gctx.locale, lbl_key);
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("embedded_table.fill.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: style.fill_color == fill,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                style.fill_color = fill;
                *dirty = true;
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "r13.table.border_color"), tr(gctx.locale, "tooltip.graph.embedded_table.border_color"));
        for (slug, lbl, col) in
            [("black", "Black", Rgba8::BLACK), ("slate", "Slate", Rgba8::rgb(71, 85, 105)), ("navy", "Navy", Rgba8::rgb(30, 58, 138))]
        {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("embedded_table.border_color.{slug}"),
                    label: lbl,
                    command_id: None,
                    selected: style.border_color == col,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                style.border_color = col;
                *dirty = true;
            }
        }
    });
}

pub(super) fn render_format_image_body(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>) {
    let mut draft = gctx.app.canvas_dialogs.format_image.clone();
    let mut dirty = false;
    let active_unit = draft.display_unit;
    let mut next_unit: Option<PhysicalUnit> = None;

    ui.push_id((draft.sheet_id.clone(), draft.target_index, draft.is_layout, draft.open_session_seq), |ui| {
        if let Some((pw, ph)) = draft.pixel_size {
            let image_label = gctx.app.document().image_assets.iter().find(|a| a.asset_id == draft.asset_id).map_or_else(
                || tr(gctx.locale, "inspector.annotations.kind.image").to_owned(),
                |asset| {
                    let fmt = match asset.media_type {
                        curvebook_doc::ImageMimeKind::Png => "PNG",
                        curvebook_doc::ImageMimeKind::Jpeg => "JPEG",
                        curvebook_doc::ImageMimeKind::Tiff => "TIFF",
                    };
                    format!("{} ({fmt})", tr(gctx.locale, "inspector.annotations.kind.image"))
                },
            );
            ui.label(egui::RichText::new(format!("{image_label} · {pw}×{ph} px")).small().color(gctx.tokens.text_muted));
            ui.add_space(4.0);
        }
        render_format_image_geometry(ui, gctx, &mut draft, active_unit, &mut next_unit, &mut dirty);
        ui.add_space(6.0);
        render_format_image_crop(ui, gctx, &mut draft, active_unit, &mut dirty);
        ui.add_space(6.0);
        render_format_image_border(ui, gctx, &mut draft, &mut dirty);
    });

    if let Some(u) = next_unit
        && u != draft.display_unit
    {
        draft.display_unit = u;
        dirty = true;
    }

    if dirty {
        gctx.intents.push(UiIntent::UpdateFormatImageState(Box::new(draft)));
    }
}

fn render_format_image_geometry(
    ui: &mut Ui,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut FormatImageDialogState,
    active_unit: PhysicalUnit,
    next_unit: &mut Option<PhysicalUnit>,
    dirty: &mut bool,
) {
    let suffix = format_image_unit_suffix(active_unit);
    let speed = format_image_unit_speed(active_unit);
    let pos_min = signed_points_to_unit(IMAGE_POS_MIN_PT, active_unit);
    let pos_max = signed_points_to_unit(IMAGE_POS_MAX_PT, active_unit);
    let size_min = signed_points_to_unit(IMAGE_SIZE_MIN_PT, active_unit);
    let size_max = signed_points_to_unit(IMAGE_SIZE_MAX_PT, active_unit);

    let locale = gctx.locale;
    gctx.form(ui).section_title_with_tooltip(tr(locale, "r13.image.position_size"), tr(locale, "tooltip.graph.format_image.position_size"));
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label(tr(gctx.locale, "export.unit"));
        for (slug, unit) in
            [("pt", PhysicalUnit::Points), ("mm", PhysicalUnit::Millimeters), ("cm", PhysicalUnit::Centimeters), ("in", PhysicalUnit::Inches)]
        {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("format_image.unit.{slug}"),
                    label: slug,
                    command_id: None,
                    selected: active_unit == unit,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                *next_unit = Some(unit);
            }
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label("X:");
        let mut x_val = signed_points_to_unit(draft.bounds_pt.x, active_unit);
        let x_dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.add_sized(egui::vec2(136.0, 24.0), localized_drag_value(&mut x_val, pos_min..=pos_max, speed, suffix, &gctx.app.locale_preset))
        });
        let x_rec = format!("{}{suffix}", format_drag_value_localized(x_val, &gctx.app.locale_preset));
        gctx.form(ui).record_input(&x_dv, "format_image.x_pt", "X", &x_rec, true);
        if x_dv.changed() {
            apply_format_image_x(draft, signed_unit_to_points(x_val, active_unit));
            *dirty = true;
        }

        ui.label("Y:");
        let mut y_val = signed_points_to_unit(draft.bounds_pt.y, active_unit);
        let y_dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.add_sized(egui::vec2(136.0, 24.0), localized_drag_value(&mut y_val, pos_min..=pos_max, speed, suffix, &gctx.app.locale_preset))
        });
        let y_rec = format!("{}{suffix}", format_drag_value_localized(y_val, &gctx.app.locale_preset));
        gctx.form(ui).record_input(&y_dv, "format_image.y_pt", "Y", &y_rec, true);
        if y_dv.changed() {
            apply_format_image_y(draft, signed_unit_to_points(y_val, active_unit));
            *dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        ui.label("W:");
        let mut w_val = signed_points_to_unit(draft.bounds_pt.width, active_unit);
        let w_out = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(136.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |slot| {
                localized_drag_value_on_blur(&mut w_val, size_min..=size_max, speed, suffix, &gctx.app.locale_preset).show(slot)
            })
            .inner
        });
        let w_rec = format!("{}{suffix}", format_drag_value_localized(w_val, &gctx.app.locale_preset));
        gctx.form(ui).record_input(&w_out.response, "format_image.width_pt", "Width", &w_rec, true);
        if w_out.committed {
            apply_format_image_width(draft, signed_unit_to_points(w_val, active_unit));
            *dirty = true;
        }

        ui.label("H:");
        let mut h_val = signed_points_to_unit(draft.bounds_pt.height, active_unit);
        let h_out = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.allocate_ui_with_layout(egui::vec2(136.0, 24.0), egui::Layout::left_to_right(egui::Align::Center), |slot| {
                localized_drag_value_on_blur(&mut h_val, size_min..=size_max, speed, suffix, &gctx.app.locale_preset).show(slot)
            })
            .inner
        });
        let h_rec = format!("{}{suffix}", format_drag_value_localized(h_val, &gctx.app.locale_preset));
        gctx.form(ui).record_input(&h_out.response, "format_image.height_pt", "Height", &h_rec, true);
        if h_out.committed {
            apply_format_image_height(draft, signed_unit_to_points(h_val, active_unit));
            *dirty = true;
        }

        let lock_lbl = tr(locale, "r13.image.lock_aspect_chk");
        if gctx.form(ui).modal_checkbox_with_tooltip(
            "format_image.lock_aspect_ratio",
            lock_lbl,
            draft.lock_aspect_ratio,
            &ControlEnablement::enabled(),
            tr(locale, "tooltip.graph.format_image.lock_aspect"),
        ) {
            draft.lock_aspect_ratio = !draft.lock_aspect_ratio;
            *dirty = true;
        }
    });

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        FormCtx::modal(ui, gctx.tokens, &mut FrameInspectMeta::default())
            .label_with_tooltip(tr(gctx.locale, "r13.image.rotation"), tr(gctx.locale, "tooltip.graph.format_image.rotation"));
        for deg in [0.0_f64, 90.0, 180.0, 270.0] {
            let lbl = format!("{}°", deg as i32);
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("format_image.rotation.{}", deg as i32),
                    label: &lbl,
                    command_id: None,
                    selected: (draft.rotation_deg - deg).abs() < 0.25,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                draft.rotation_deg = deg;
                *dirty = true;
            }
        }
        let mut rot = draft.rotation_deg;
        let rot_dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
            ui.add_sized(egui::vec2(136.0, 24.0), localized_drag_value(&mut rot, -360.0..=360.0, 1.0, "°", &gctx.app.locale_preset))
        });
        let rot_rec = localized_fixed1(rot, &gctx.app.locale_preset);
        gctx.form(ui).record_input(&rot_dv, "format_image.rotation_deg", "Angle", &rot_rec, true);
        if rot_dv.changed() {
            draft.rotation_deg = rot.clamp_or_lo(-360.0, 360.0);
            *dirty = true;
        }
    });
}

fn render_format_image_crop(
    ui: &mut Ui,
    gctx: &mut GraphModalCtx<'_>,
    draft: &mut FormatImageDialogState,
    active_unit: PhysicalUnit,
    dirty: &mut bool,
) {
    let unit_short = format_image_unit_short(active_unit);
    let suffix = format_image_unit_suffix(active_unit);
    let speed = format_image_crop_speed(active_unit);
    let locale = gctx.locale;
    let crop_heading = format!("{} ({unit_short})", tr(locale, "r13.image.crop_insets"));
    gctx.form(ui).section_title_with_tooltip(&crop_heading, tr(locale, "tooltip.graph.format_image.crop"));
    let max_lr = (draft.bounds_pt.width - 2.0).max(0.0);
    let max_tb = (draft.bounds_pt.height - 2.0).max(0.0);
    let prev_crop = draft.crop;
    let mut crop = draft.crop;
    let mut changed = false;

    for pair in [
        [
            ("format_image.crop.left", "L", crop.left_pt, (max_lr - prev_crop.right_pt).max(0.0), 0usize),
            ("format_image.crop.right", "R", crop.right_pt, (max_lr - prev_crop.left_pt).max(0.0), 1usize),
        ],
        [
            ("format_image.crop.top", "T", crop.top_pt, (max_tb - prev_crop.bottom_pt).max(0.0), 2usize),
            ("format_image.crop.bottom", "B", crop.bottom_pt, (max_tb - prev_crop.top_pt).max(0.0), 3usize),
        ],
    ] {
        ui.horizontal(|ui| {
            ui.set_max_width(gctx.body_w);
            for (wid, lbl, cur_pt, cap_pt, slot) in pair {
                ui.label(format!("{lbl}:"));
                let mut disp = signed_points_to_unit(cur_pt, active_unit).max(0.0);
                let cap_disp = signed_points_to_unit(cap_pt, active_unit).max(0.0);
                let dv = crate::egui_shell::ui_kit::input_border_scope(ui, gctx.tokens, |ui| {
                    ui.add_sized(egui::vec2(136.0, 24.0), localized_drag_value(&mut disp, 0.0..=cap_disp, speed, suffix, &gctx.app.locale_preset))
                });
                let rec_val = format!("{}{suffix}", format_drag_value_localized(disp, &gctx.app.locale_preset));
                gctx.form(ui).record_input(&dv, wid, lbl, &rec_val, true);
                if dv.changed() {
                    let next_pt = signed_unit_to_points(disp, active_unit).max(0.0);
                    match slot {
                        0 => crop.left_pt = next_pt,
                        1 => crop.right_pt = next_pt,
                        2 => crop.top_pt = next_pt,
                        _ => crop.bottom_pt = next_pt,
                    }
                    changed = true;
                }
            }
        });
    }
    if changed {
        clamp_image_crop_to_bounds(&mut crop, draft.bounds_pt.width, draft.bounds_pt.height);
        draft.crop = crop;
        *dirty = true;
    }

    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.set_max_width(gctx.body_w);
        for (edge, lbl) in [("left", "L +4"), ("right", "R +4"), ("top", "T +4"), ("bottom", "B +4")] {
            if record_button(
                ui,
                gctx.meta,
                ButtonEntry {
                    widget_id: &format!("format_image.crop.{edge}_plus4"),
                    label: lbl,
                    command_id: None,
                    selected: false,
                    enabled: true,
                    disabled_reason: None,
                },
                gctx.tokens,
            )
            .clicked()
            {
                match edge {
                    "left" => draft.crop.left_pt = (draft.crop.left_pt + 4.0).min((draft.bounds_pt.width - draft.crop.right_pt - 2.0).max(0.0)),
                    "right" => draft.crop.right_pt = (draft.crop.right_pt + 4.0).min((draft.bounds_pt.width - draft.crop.left_pt - 2.0).max(0.0)),
                    "top" => draft.crop.top_pt = (draft.crop.top_pt + 4.0).min((draft.bounds_pt.height - draft.crop.bottom_pt - 2.0).max(0.0)),
                    _ => draft.crop.bottom_pt = (draft.crop.bottom_pt + 4.0).min((draft.bounds_pt.height - draft.crop.top_pt - 2.0).max(0.0)),
                }
                *dirty = true;
            }
        }
        let reset_lbl = tr(gctx.locale, "r13.image.crop_reset");
        if record_button(
            ui,
            gctx.meta,
            ButtonEntry {
                widget_id: "format_image.crop.reset",
                label: reset_lbl,
                command_id: None,
                selected: false,
                enabled: true,
                disabled_reason: None,
            },
            gctx.tokens,
        )
        .clicked()
        {
            draft.crop = CropInsetsPt::default();
            *dirty = true;
        }
    });
}

fn render_format_image_border(ui: &mut Ui, gctx: &mut GraphModalCtx<'_>, draft: &mut FormatImageDialogState, dirty: &mut bool) {
    let locale = gctx.locale;
    let border_lbl = tr(locale, "r13.image.border");
    if gctx.form(ui).modal_checkbox_with_tooltip(
        "format_image.border.enabled",
        border_lbl,
        draft.border_enabled,
        &ControlEnablement::enabled(),
        tr(locale, "tooltip.graph.format_image.border"),
    ) {
        draft.border_enabled = !draft.border_enabled;
        *dirty = true;
    }

    if draft.border_enabled {
        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (slug, lbl, w) in [("05", "0.5 pt", 0.5_f64), ("1", "1 pt", 1.0), ("2", "2 pt", 2.0)] {
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("format_image.border.width.{slug}"),
                        label: lbl,
                        command_id: None,
                        selected: (draft.border_width_pt - w).abs() < 0.05,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.border_width_pt = w;
                    *dirty = true;
                }
            }
        });

        ui.add_space(4.0);
        ui.horizontal_wrapped(|ui| {
            ui.set_max_width(gctx.body_w);
            for (slug, lbl, col) in
                [("black", "Black", Rgba8::BLACK), ("slate", "Slate", Rgba8::rgb(71, 85, 105)), ("accent", "Blue", Rgba8::rgb(37, 99, 235))]
            {
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("format_image.border.color.{slug}"),
                        label: lbl,
                        command_id: None,
                        selected: draft.border_color == col,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.border_color = col;
                    *dirty = true;
                }
            }
            for (slug, lbl, dash) in
                [("solid", "Solid", LineDashStyle::Solid), ("dashed", "Dashed", LineDashStyle::Dashed), ("dotted", "Dotted", LineDashStyle::Dotted)]
            {
                if record_button(
                    ui,
                    gctx.meta,
                    ButtonEntry {
                        widget_id: &format!("format_image.border.dash.{slug}"),
                        label: lbl,
                        command_id: None,
                        selected: draft.border_dash == dash,
                        enabled: true,
                        disabled_reason: None,
                    },
                    gctx.tokens,
                )
                .clicked()
                {
                    draft.border_dash = dash;
                    *dirty = true;
                }
            }
        });
    }
}
