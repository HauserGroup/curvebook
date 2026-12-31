//! Family-specific blank-by-default effect-size numeric + stepper inputs and ANOVA group-mean
//! synchronization for `power_studio` (`SP11.1`).

use std::borrow::Cow;

use curvebook_math::SafeClamp;
use curvebook_stats::power::{PowerSolveTarget, PowerTestFamily};
use egui::{CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::grid_view::format_localized_draft_f64;
use crate::i18n::{LocalePreset, tr};
use crate::power_wizard::{
    POWER_ENTER_CORRELATION_PROMPT, POWER_ENTER_EVENT_PROB_PROMPT, PowerEffectInputMode, PowerField, PowerFieldDomain, PowerWizardState, step_within,
};

use super::super::form_ctx::{FormCtx, NumericBounds, SegmentItem};
use super::super::ui_kit::{self, TooltipSpec};
use super::super::{FrameInspectEntryInput, PendingUiIntents};
use super::{PowerStudioEguiState, edit_power_state};

/// Synchronize `pw.group_means` length with `pw.anova_groups` without fabricating default means.
pub fn sync_anova_group_means(pw: &mut PowerWizardState) {
    pw.fit_group_means();
    if pw.family == PowerTestFamily::OneWayAnova && pw.effect_mode == PowerEffectInputMode::MeansAndSd {
        pw.standardized_effect = pw.derived_standardized_effect();
    }
}

/// Localized form of a guidance prompt from [`PowerWizardState::awaiting_effect_prompt`].
pub(super) fn localized_prompt(locale: &str, prompt: &'static str) -> &'static str {
    match prompt {
        POWER_ENTER_EVENT_PROB_PROMPT => tr(locale, "pw.prompt.event_prob"),
        POWER_ENTER_CORRELATION_PROMPT => tr(locale, "pw.prompt.correlation"),
        other => other,
    }
}

fn field_label(pw: &PowerWizardState, field: PowerField, locale: &str) -> Cow<'static, str> {
    let key = match field {
        PowerField::StandardizedEffect => return Cow::Borrowed(pw.family.default_effect_label()),
        PowerField::GroupMean(idx) => return Cow::Owned(format!("Group {} Mean", idx + 1)),
        PowerField::MeanDiff if pw.family == PowerTestFamily::TwoSamplePairedT => "pw.pilot.paired_diff",
        PowerField::MeanDiff => "pw.pilot.mean_diff",
        PowerField::Sd if pw.family == PowerTestFamily::OneWayAnova => "pw.pilot.within_group_sd",
        PowerField::Sd if pw.sd_group2.is_some() && pw.family != PowerTestFamily::OneSampleT => "pw.pilot.sd1",
        PowerField::Sd if pw.family == PowerTestFamily::TwoSamplePairedT => "pw.pilot.per_cond_sd",
        PowerField::Sd => "pw.pilot.common_sd",
        PowerField::SdGroup2 => "pw.pilot.sd2",
        PowerField::PairedSdDiff => "pw.pilot.paired_sdd",
        PowerField::Correlation => "pw.pilot.within_corr",
        PowerField::P1 => "pw.pilot.p1",
        PowerField::P2 => "pw.pilot.p2",
        PowerField::RSquared => "pw.pilot.r2",
        PowerField::Slope => "pw.pilot.slope",
        PowerField::SigmaX => "pw.pilot.pred_sd",
        PowerField::SigmaEps => "pw.pilot.resid_sd",
        PowerField::HazardRatio => "pw.pilot.hr",
        PowerField::EventProb => "pw.pilot.evprob",
        PowerField::EventProbGroup2 => "pw.pilot.evprob2",
        PowerField::TargetEvents => "pw.pilot.events",
    };
    Cow::Borrowed(tr(locale, key))
}

const fn field_hint(field: PowerField) -> &'static str {
    match field {
        PowerField::StandardizedEffect => "Value",
        PowerField::MeanDiff => "Δ",
        PowerField::Sd | PowerField::PairedSdDiff => "SD",
        PowerField::Correlation => "r",
        PowerField::GroupMean(_) => "Mean",
        PowerField::P1 => "p₁",
        PowerField::P2 => "p₂",
        PowerField::RSquared => "R²",
        PowerField::Slope => "β₁",
        PowerField::SigmaX => "σ_x",
        PowerField::SigmaEps => "σ_ε",
        PowerField::HazardRatio => "HR",
        PowerField::SdGroup2 | PowerField::EventProb | PowerField::EventProbGroup2 | PowerField::TargetEvents => "Optional",
    }
}

impl From<PowerFieldDomain> for NumericBounds {
    fn from(domain: PowerFieldDomain) -> Self {
        match domain {
            PowerFieldDomain::AnyFinite => Self::AnyFinite,
            PowerFieldDomain::NonNegative => Self::NonNegative,
            PowerFieldDomain::Positive => Self::StrictlyPositive,
            PowerFieldDomain::Open(lo, hi) => Self::OpenRange(lo, hi),
            PowerFieldDomain::ClosedOpen(lo, hi) => Self::HalfOpenRange(lo, hi),
            PowerFieldDomain::OpenClosed(lo, hi) => Self::LeftOpenRange(lo, hi),
            PowerFieldDomain::Closed(lo, hi) => Self::ClosedRange(lo, hi),
        }
    }
}

/// Store typed text in `field` exactly, or blank the field and return the reason it was refused.
pub(crate) fn apply_typed_effect_value(pw: &mut PowerWizardState, field: PowerField, raw: &str, preset: &LocalePreset) -> Result<(), String> {
    if raw.trim().is_empty() {
        pw.set_field(field, None);
        return Ok(());
    }
    let label = field_label(pw, field, &preset.locale);
    let parsed = NumericBounds::from(field.domain(pw)).validate_draft(raw, preset, &label);
    pw.set_field(field, parsed.as_ref().ok().copied());
    parsed.map(|_| ())
}

pub(super) struct PilotRowCtx<'a> {
    pub(super) pw: &'a PowerWizardState,
    pub(super) state: &'a mut PowerStudioEguiState,
    pub(super) preset: &'a LocalePreset,
    pub(super) intents: &'a mut PendingUiIntents,
}

/// Render an aligned `[ Label | [ − ] [ blank/editable textbox ] [ + ] ]` numeric effect input row.
///
/// Blank inputs map cleanly to `None` (`PowerEffectSpec::Unspecified`, never an error); invalid
/// non-numeric text records a per-field error in `state.effect_input_errors`.
pub(super) fn render_effect_row(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>, field: PowerField) {
    let pw = ctx.pw;
    let state = &mut *ctx.state;
    let preset = ctx.preset;
    let intents = &mut *ctx.intents;
    let m = form.tokens.metrics;
    let row_h = m.min_hit_target_pt;
    let btn_w = m.min_hit_target_pt.max(26.0);
    let input_w = 78.0_f32;
    let controls_w = btn_w * 2.0 + input_w + m.space_xs * 2.0;
    let gap = m.space_md;
    let avail_w = form.ui.available_width();
    let vis_clip = if form.meta.viewport_rect.is_positive() { form.ui.clip_rect().intersect(form.meta.viewport_rect) } else { form.ui.clip_rect() };
    let row_top = form.ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top() {
        form.ui.allocate_space(Vec2::new(avail_w.max(64.0), row_h));
        return;
    }

    let prefix = field.widget_prefix();
    let label = field_label(pw, field, form.tokens.locale);
    let draft_id = Id::unique(("power_pilot_draft", state.effect_input_generation, prefix.as_str()));
    let canonical = pw.field_value(field).filter(|v| v.is_finite()).map_or_else(String::new, |v| format_localized_draft_f64(v, preset));
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), draft_id);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
    let has_err = state.effect_input_errors.contains_key(&prefix);

    let mut delta: i8 = 0;
    let mut text_changed = false;
    let mut has_focus = false;

    form.horizontal(|row| {
        let tip_mode = row.tooltip_mode();
        row.ui.spacing_mut().item_spacing.x = gap;
        let lbl_w = if avail_w >= 260.0 {
            (avail_w - controls_w - gap).clamp_or_lo(80.0, 280.0)
        } else {
            (row.ui.available_width() - controls_w - gap).max(60.0)
        };
        let (lbl_galley, lbl_elided) =
            ui_kit::elided_galley(row.ui.painter(), &label, FontId::proportional(m.font_ui_body_pt), row.tokens.text_primary, lbl_w.max(24.0), false);
        let (lbl_rect, lbl_resp) = row.ui.allocate_exact_size(Vec2::new(lbl_w, row_h), ui_kit::static_text_sense(row.ui).union(Sense::hover()));
        let lbl_pos = Pos2::new(lbl_rect.left(), ui_kit::centered_singleline_text_y(row.ui.painter(), lbl_rect, &lbl_galley));
        ui_kit::paint_static_text(row.ui, &lbl_resp, lbl_pos, lbl_galley, row.tokens.text_primary);
        let clean_label = label.trim().trim_end_matches([':', '：', ' ']);
        let a11y_lbl = clean_label.to_owned();
        lbl_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y_lbl.clone()));
        if lbl_elided && !label.trim().is_empty() {
            let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, row.tokens, TooltipSpec::new(&label), tip_mode);
        }

        row.ui.spacing_mut().item_spacing.x = m.space_xs;
        let locale = row.tokens.locale;
        let step_name = |plain: &str, named: &str| {
            if clean_label.is_empty() { tr(locale, plain).to_owned() } else { tr(locale, named).replace("{name}", clean_label) }
        };
        let dec_name = step_name("a11y.stepper.decrease", "a11y.stepper.decrease_named");
        let inc_name = step_name("a11y.stepper.increase", "a11y.stepper.increase_named");

        // Decrease button
        let (dec_rect, mut dec_resp) = row.ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        dec_resp = dec_resp.on_hover_cursor(CursorIcon::PointingHand);
        paint_step_btn(row.ui, row.tokens, dec_rect, &dec_resp, "\u{2212}");
        let dec_a11y = dec_name.clone();
        dec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, dec_a11y.clone()));
        let dec_wid = format!("{}.dec", prefix);
        ui_kit::record_widget(row.ui, row.meta, &dec_resp, ui_kit::WidgetMetaSpec::new(&dec_wid, "button", &dec_name, row.z_layer));
        if dec_resp.clicked() {
            delta = -1;
        }

        // Editable blank-by-default numeric textbox
        let te_resp = ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(input_w, row_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(field_hint(field)))
        });
        let _ = te_resp.clone().labelled_by(lbl_resp.id);
        let input_wid = format!("{}.input", prefix);
        row.record_visible(&te_resp, FrameInspectEntryInput::new(&input_wid, "textbox", clean_label).value(Some(json!(draft))));
        text_changed = te_resp.changed();
        has_focus = te_resp.has_focus();

        // Increase button
        let (inc_rect, mut inc_resp) = row.ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        inc_resp = inc_resp.on_hover_cursor(CursorIcon::PointingHand);
        paint_step_btn(row.ui, row.tokens, inc_rect, &inc_resp, "+");
        let inc_a11y = inc_name.clone();
        inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, inc_a11y.clone()));
        let inc_wid = format!("{}.inc", prefix);
        ui_kit::record_widget(row.ui, row.meta, &inc_resp, ui_kit::WidgetMetaSpec::new(&inc_wid, "button", &inc_name, row.z_layer));
        if inc_resp.clicked() {
            delta = 1;
        }
    });

    if delta != 0 {
        state.effect_input_errors.remove(&prefix);
        form.ui.ctx().data_mut(|d| d.remove::<String>(draft_id));
        edit_power_state(pw, intents, |next| next.step_field(field, i32::from(delta)));
    } else if text_changed {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        let mut outcome = Ok(());
        edit_power_state(pw, intents, |next| outcome = apply_typed_effect_value(next, field, &draft, preset));
        match outcome {
            Ok(()) => {
                state.effect_input_errors.remove(&prefix);
            }
            Err(reason) => {
                state.effect_input_errors.insert(prefix.clone(), reason);
            }
        }
    } else if !has_focus && !has_err && draft != canonical {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
    }

    if let Some(err) = state.effect_input_errors.get(&prefix) {
        form.inline_field_error(&format!("{}.error", prefix), err);
    }
}

fn paint_step_btn(ui: &egui::Ui, tokens: &super::super::Tokens, rect: Rect, resp: &egui::Response, sym: &str) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let m = tokens.metrics;
    let bg = if resp.is_pointer_button_down_on() {
        tokens.pressed_bg
    } else if resp.hovered() {
        tokens.hover_bg
    } else {
        tokens.surface_recessed
    };
    let stroke = if matches!(tokens.mode, curvebook_ui_kit::UiThemeMode::HighContrast) {
        Stroke::new(m.stroke_thin_pt, tokens.button_border)
    } else if resp.hovered() || resp.is_pointer_button_down_on() {
        Stroke::new(m.stroke_thin_pt, tokens.hover_border)
    } else {
        Stroke::NONE
    };
    ui_kit::paint_rect_snapped(ui.painter(), rect, CornerRadius::same(m.radius_md), bg, stroke, StrokeKind::Inside);
    let font = FontId::proportional(m.font_ui_body_pt);
    let galley = ui.painter().layout_no_wrap(sym.to_owned(), font, tokens.text_primary);
    let ppp = ui.painter().pixels_per_point();
    ui.painter().galley(
        Pos2::new(ui_kit::snap_px(rect.center().x - galley.size().x * 0.5, ppp), ui_kit::centered_singleline_text_y(ui.painter(), rect, &galley)),
        galley,
        tokens.text_primary,
    );
    if resp.has_focus() {
        ui_kit::paint_focus_ring_snapped(ui.painter(), rect, CornerRadius::same(m.radius_md), tokens);
    }
}

/// Event probabilities, events-only mode, and a planned number of events; shown in both input modes.
pub(super) fn render_log_rank_event_inputs(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>) {
    render_effect_row(form, ctx, PowerField::EventProb);
    render_effect_row(form, ctx, PowerField::EventProbGroup2);
    let pw = ctx.pw;
    if form.modal_checkbox(
        "power.pilot.evprob.events_only",
        "Events-only mode (do not convert required events to total subjects)",
        !pw.survival_event_prob_set,
        &crate::modal_predicates::ControlEnablement::enabled(),
    ) {
        for field in [PowerField::EventProb, PowerField::EventProbGroup2] {
            ctx.state.effect_input_errors.remove(&field.widget_prefix());
        }
        ctx.state.effect_input_generation = ctx.state.effect_input_generation.wrapping_add(1);
        edit_power_state(pw, ctx.intents, |next| next.survival_event_prob_set = !next.survival_event_prob_set);
    }
    if pw.solve_target != PowerSolveTarget::SampleSize {
        render_effect_row(form, ctx, PowerField::TargetEvents);
    }
}

pub(super) fn render_stage2_paired_t_inputs(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>) {
    let pw = ctx.pw;
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "power.effect_mode.means_and_sd",
            "Means + SD + Correlation r",
            PowerEffectInputMode::MeansAndSd,
            pw.effect_mode == PowerEffectInputMode::MeansAndSd,
        ),
        SegmentItem::new(
            "power.effect_mode.paired_diff",
            "Direct Paired Diff (Δ, SD_d)",
            PowerEffectInputMode::PairedDiffDirect,
            pw.effect_mode == PowerEffectInputMode::PairedDiffDirect,
        ),
    ]) {
        edit_power_state(pw, ctx.intents, |next| {
            next.effect_mode = mode;
            if mode == PowerEffectInputMode::MeansAndSd
                && let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff)
            {
                next.pilot_mean2 = Some(m1 + md);
            }
        });
    }
    render_effect_row(form, ctx, PowerField::MeanDiff);
    if pw.effect_mode == PowerEffectInputMode::PairedDiffDirect {
        render_effect_row(form, ctx, PowerField::PairedSdDiff);
    } else {
        for field in [PowerField::Sd, PowerField::SdGroup2, PowerField::Correlation] {
            render_effect_row(form, ctx, field);
        }
    }
}

pub(super) fn render_stage2_anova_inputs(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>) {
    let k = ctx.pw.group_means.len();
    let render_group_rows = |sub: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>| {
        for idx in 0..k {
            render_effect_row(sub, ctx, PowerField::GroupMean(idx));
        }
    };
    if k > 8 {
        let tokens = form.tokens;
        egui::ScrollArea::vertical().id_salt("power.anova.groups_scroll").max_height(220.0).auto_shrink([false, true]).show(form.ui, |ui| {
            let mut scroll_form = FormCtx::modal(ui, tokens, form.meta);
            render_group_rows(&mut scroll_form, ctx);
        });
    } else {
        render_group_rows(form, ctx);
    }
    render_effect_row(form, ctx, PowerField::Sd);
}

pub(super) fn render_stage2_regression_inputs(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>) {
    let pw = ctx.pw;
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "power.effect_mode.slope",
            "Slope (β₁, σ_x, σ_ε)",
            PowerEffectInputMode::RegressionSlope,
            pw.effect_mode == PowerEffectInputMode::RegressionSlope,
        ),
        SegmentItem::new(
            "power.effect_mode.r_squared",
            "Target R²",
            PowerEffectInputMode::RegressionRSquared,
            pw.effect_mode == PowerEffectInputMode::RegressionRSquared,
        ),
    ]) {
        edit_power_state(pw, ctx.intents, |next| next.effect_mode = mode);
    }
    if pw.effect_mode == PowerEffectInputMode::RegressionRSquared {
        render_effect_row(form, ctx, PowerField::RSquared);
    } else {
        for field in [PowerField::Slope, PowerField::SigmaX, PowerField::SigmaEps] {
            render_effect_row(form, ctx, field);
        }
    }
}

const ALLOCATION_RATIO_WIDGET_ID: &str = "power.design.allocation_ratio";

/// Validate and store typed allocation ratio (`n2 / n1 > 0`), leaving the current ratio untouched on error.
pub(crate) fn apply_typed_allocation_ratio(pw: &mut PowerWizardState, raw: &str, preset: &LocalePreset) -> Result<(), String> {
    let label = tr(&preset.locale, "pw.design.allocation_ratio");
    let value = NumericBounds::StrictlyPositive.validate_draft(raw, preset, label)?;
    pw.allocation_ratio = value;
    Ok(())
}

/// Render the editable Stage 1 allocation ratio (`n2 / n1`) row with `−`/`+` steppers and inline validation.
pub(super) fn render_allocation_ratio_row(form: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>) {
    let pw = ctx.pw;
    let state = &mut *ctx.state;
    let preset = ctx.preset;
    let intents = &mut *ctx.intents;
    let m = form.tokens.metrics;
    let row_h = m.min_hit_target_pt;
    let btn_w = m.min_hit_target_pt.max(26.0);
    let input_w = 78.0_f32;
    let controls_w = btn_w * 2.0 + input_w + m.space_xs * 2.0;
    let gap = m.space_md;
    let avail_w = form.ui.available_width();
    let vis_clip = if form.meta.viewport_rect.is_positive() { form.ui.clip_rect().intersect(form.meta.viewport_rect) } else { form.ui.clip_rect() };
    let row_top = form.ui.cursor().top();
    if row_top >= vis_clip.bottom() || row_top + row_h <= vis_clip.top() {
        form.ui.allocate_space(Vec2::new(avail_w.max(64.0), row_h));
        return;
    }

    let label = tr(form.tokens.locale, "pw.design.allocation_ratio");
    let draft_id = Id::unique(("power_alloc_ratio_draft", state.effect_input_generation));
    let canonical = if pw.allocation_ratio.is_finite() { format_localized_draft_f64(pw.allocation_ratio, preset) } else { String::new() };
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), draft_id);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
    let has_err = state.effect_input_errors.contains_key(ALLOCATION_RATIO_WIDGET_ID);

    let mut delta: i8 = 0;
    let mut text_changed = false;
    let mut has_focus = false;

    form.horizontal(|row| {
        let tip_mode = row.tooltip_mode();
        row.ui.spacing_mut().item_spacing.x = gap;
        let lbl_w = if avail_w >= 260.0 {
            (avail_w - controls_w - gap).clamp_or_lo(80.0, 280.0)
        } else {
            (row.ui.available_width() - controls_w - gap).max(60.0)
        };
        let (lbl_galley, lbl_elided) =
            ui_kit::elided_galley(row.ui.painter(), label, FontId::proportional(m.font_ui_body_pt), row.tokens.text_primary, lbl_w.max(24.0), false);
        let (lbl_rect, lbl_resp) = row.ui.allocate_exact_size(Vec2::new(lbl_w, row_h), ui_kit::static_text_sense(row.ui).union(Sense::hover()));
        let lbl_pos = Pos2::new(lbl_rect.left(), ui_kit::centered_singleline_text_y(row.ui.painter(), lbl_rect, &lbl_galley));
        ui_kit::paint_static_text(row.ui, &lbl_resp, lbl_pos, lbl_galley, row.tokens.text_primary);
        let clean_label = label.trim().trim_end_matches([':', '：', ' ']);
        let a11y_lbl = clean_label.to_owned();
        lbl_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y_lbl.clone()));
        if lbl_elided && !label.trim().is_empty() {
            let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, row.tokens, TooltipSpec::new(label), tip_mode);
        }

        row.ui.spacing_mut().item_spacing.x = m.space_xs;
        let locale = row.tokens.locale;
        let dec_name = tr(locale, "a11y.stepper.decrease_named").replace("{name}", clean_label);
        let inc_name = tr(locale, "a11y.stepper.increase_named").replace("{name}", clean_label);

        let (dec_rect, mut dec_resp) = row.ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        dec_resp = dec_resp.on_hover_cursor(CursorIcon::PointingHand);
        paint_step_btn(row.ui, row.tokens, dec_rect, &dec_resp, "\u{2212}");
        let dec_a11y = dec_name.clone();
        dec_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, dec_a11y.clone()));
        ui_kit::record_widget(
            row.ui,
            row.meta,
            &dec_resp,
            ui_kit::WidgetMetaSpec::new("power.design.allocation_ratio.dec", "button", &dec_name, row.z_layer),
        );
        if dec_resp.clicked() {
            delta = -1;
        }

        let te_resp = ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(input_w, row_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text("1"))
        });
        let _ = te_resp.clone().labelled_by(lbl_resp.id);
        row.record_visible(&te_resp, FrameInspectEntryInput::new(ALLOCATION_RATIO_WIDGET_ID, "textbox", clean_label).value(Some(json!(draft))));
        text_changed = te_resp.changed();
        has_focus = te_resp.has_focus();

        let (inc_rect, mut inc_resp) = row.ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        inc_resp = inc_resp.on_hover_cursor(CursorIcon::PointingHand);
        paint_step_btn(row.ui, row.tokens, inc_rect, &inc_resp, "+");
        let inc_a11y = inc_name.clone();
        inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, inc_a11y.clone()));
        ui_kit::record_widget(
            row.ui,
            row.meta,
            &inc_resp,
            ui_kit::WidgetMetaSpec::new("power.design.allocation_ratio.inc", "button", &inc_name, row.z_layer),
        );
        if inc_resp.clicked() {
            delta = 1;
        }
    });

    if delta != 0 {
        state.effect_input_errors.remove(ALLOCATION_RATIO_WIDGET_ID);
        form.ui.ctx().data_mut(|d| d.remove::<String>(draft_id));
        edit_power_state(pw, intents, |next| {
            next.allocation_ratio = step_within(Some(next.allocation_ratio), 0.0, f64::from(delta) * 0.5, 0.1, 100.0);
        });
    } else if text_changed {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        let mut outcome = Ok(());
        edit_power_state(pw, intents, |next| outcome = apply_typed_allocation_ratio(next, &draft, preset));
        match outcome {
            Ok(()) => {
                state.effect_input_errors.remove(ALLOCATION_RATIO_WIDGET_ID);
            }
            Err(reason) => {
                state.effect_input_errors.insert(ALLOCATION_RATIO_WIDGET_ID.to_owned(), reason);
            }
        }
    } else if !has_focus && !has_err && draft != canonical {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
    }

    if let Some(err) = state.effect_input_errors.get(ALLOCATION_RATIO_WIDGET_ID) {
        form.inline_field_error("power.design.allocation_ratio.error", err);
    }
}
