//! Family-specific blank-by-default effect-size numeric + stepper inputs and ANOVA group-mean
//! synchronization for `power_studio` (`SP11.1`).

use curvebook_math::SafeClamp;
use curvebook_stats::power::PowerTestFamily;
use egui::{CornerRadius, CursorIcon, FontId, Id, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};
use serde_json::json;

use crate::grid_view::{localize_decimal_str, parse_localized_number_input};
use crate::i18n::{LocalePreset, tr};
use crate::power_wizard::{PowerEffectInputMode, PowerWizardState};

use super::super::form_ctx::{FormCtx, SegmentItem};
use super::super::ui_kit::{self, TooltipSpec};
use super::super::{FrameInspectEntryInput, PendingUiIntents};
use super::{PowerStudioEguiState, edit_power_state};

/// Synchronize `pw.group_means` length with `pw.anova_groups` without fabricating default means.
pub fn sync_anova_group_means(pw: &mut PowerWizardState) {
    let k = pw.anova_groups.clamp_or_lo(2, 24);
    pw.anova_groups = k;
    if pw.group_means.len() > k {
        pw.group_means.truncate(k);
    } else if pw.group_means.len() < k {
        pw.group_means.resize(k, None);
    }
    if pw.family == PowerTestFamily::OneWayAnova && pw.effect_mode == PowerEffectInputMode::MeansAndSd {
        pw.standardized_effect = pw.derived_standardized_effect();
    }
}

pub(super) struct PilotNumericCfg<'a> {
    pub(super) id_prefix: &'a str,
    pub(super) label: &'a str,
    pub(super) value: Option<f64>,
    pub(super) decimals: usize,
    pub(super) hint: &'a str,
    pub(super) derive_eff: bool,
}

fn format_opt_f64(value: Option<f64>, decimals: usize, preset: &LocalePreset) -> String {
    match value.filter(|v| v.is_finite()) {
        Some(v) => localize_decimal_str(format!("{v:.decimals$}"), preset),
        None => String::new(),
    }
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
pub(super) fn render_pilot_numeric_row(
    form: &mut FormCtx<'_>,
    ctx: &mut PilotRowCtx<'_>,
    cfg: PilotNumericCfg<'_>,
    on_set: impl FnOnce(&mut PowerWizardState, Option<f64>),
    on_step: impl FnOnce(&mut PowerWizardState, i32),
) {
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

    let draft_id = Id::unique(("power_pilot_draft", state.effect_input_generation, cfg.id_prefix));
    let canonical = format_opt_f64(cfg.value, cfg.decimals, preset);
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), draft_id);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
    let has_err = state.effect_input_errors.contains_key(cfg.id_prefix);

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
        let (lbl_galley, lbl_elided) = ui_kit::elided_galley(
            row.ui.painter(),
            cfg.label,
            FontId::proportional(m.font_ui_body_pt),
            row.tokens.text_primary,
            lbl_w.max(24.0),
            false,
        );
        let (lbl_rect, lbl_resp) = row.ui.allocate_exact_size(Vec2::new(lbl_w, row_h), ui_kit::static_text_sense(row.ui).union(Sense::hover()));
        let lbl_pos = Pos2::new(lbl_rect.left(), ui_kit::centered_singleline_text_y(row.ui.painter(), lbl_rect, &lbl_galley));
        ui_kit::paint_static_text(row.ui, &lbl_resp, lbl_pos, lbl_galley, row.tokens.text_primary);
        let clean_label = cfg.label.trim().trim_end_matches([':', '：', ' ']);
        let a11y_lbl = clean_label.to_owned();
        lbl_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, a11y_lbl.clone()));
        if lbl_elided && !cfg.label.trim().is_empty() {
            let _ = ui_kit::show_tooltip_with_mode(&lbl_resp, row.tokens, TooltipSpec::new(cfg.label), tip_mode);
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
        let dec_wid = format!("{}.dec", cfg.id_prefix);
        ui_kit::record_widget(row.ui, row.meta, &dec_resp, ui_kit::WidgetMetaSpec::new(&dec_wid, "button", &dec_name, row.z_layer));
        if dec_resp.clicked() {
            delta = -1;
        }

        // Editable blank-by-default numeric textbox
        let te_resp = ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(input_w, row_h), ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(cfg.hint))
        });
        let _ = te_resp.clone().labelled_by(lbl_resp.id);
        let input_wid = format!("{}.input", cfg.id_prefix);
        row.record_visible(&te_resp, FrameInspectEntryInput::new(&input_wid, "textbox", clean_label).value(Some(json!(draft))));
        text_changed = te_resp.changed();
        has_focus = te_resp.has_focus();

        // Increase button
        let (inc_rect, mut inc_resp) = row.ui.allocate_exact_size(Vec2::new(btn_w, row_h), Sense::click());
        inc_resp = inc_resp.on_hover_cursor(CursorIcon::PointingHand);
        paint_step_btn(row.ui, row.tokens, inc_rect, &inc_resp, "+");
        let inc_a11y = inc_name.clone();
        inc_resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Button, true, inc_a11y.clone()));
        let inc_wid = format!("{}.inc", cfg.id_prefix);
        ui_kit::record_widget(row.ui, row.meta, &inc_resp, ui_kit::WidgetMetaSpec::new(&inc_wid, "button", &inc_name, row.z_layer));
        if inc_resp.clicked() {
            delta = 1;
        }
    });

    if delta != 0 {
        state.effect_input_errors.remove(cfg.id_prefix);
        form.ui.ctx().data_mut(|d| d.remove::<String>(draft_id));
        edit_power_state(pw, intents, |next| {
            on_step(next, i32::from(delta));
            if cfg.derive_eff {
                next.standardized_effect = next.derived_standardized_effect();
            }
        });
    } else if text_changed {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        let trimmed = draft.trim();
        if trimmed.is_empty() {
            state.effect_input_errors.remove(cfg.id_prefix);
            edit_power_state(pw, intents, |next| {
                on_set(next, None);
                if cfg.derive_eff {
                    next.standardized_effect = next.derived_standardized_effect();
                }
            });
        } else if let Some(parsed) = parse_localized_number_input(trimmed, preset).filter(|v| v.is_finite()) {
            state.effect_input_errors.remove(cfg.id_prefix);
            edit_power_state(pw, intents, |next| {
                on_set(next, Some(parsed));
                if cfg.derive_eff {
                    next.standardized_effect = next.derived_standardized_effect();
                }
            });
        } else {
            let clean_label = cfg.label.trim().trim_end_matches([':', '：', ' ']);
            let body = tr(&preset.locale, "numeric_error.invalid").replace("{value}", trimmed);
            let msg = if clean_label.is_empty() { body } else { format!("{clean_label}: {body}") };
            state.effect_input_errors.insert(cfg.id_prefix.to_owned(), msg);
        }
    } else if !has_focus && !has_err && draft != canonical {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
    }

    if let Some(err) = state.effect_input_errors.get(cfg.id_prefix) {
        form.inline_field_error(&format!("{}.error", cfg.id_prefix), err);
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
    ui_kit::paint_rect_snapped(
        ui.painter(),
        rect,
        CornerRadius::same(m.radius_md),
        bg,
        Stroke::new(m.stroke_thin_pt, tokens.input_border),
        StrokeKind::Inside,
    );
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

pub(super) fn render_stage2_log_rank_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    preset: &LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let mut ctx = PilotRowCtx { pw, state, preset, intents };
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.hr",
            label: tr(form.tokens.locale, "pw.pilot.hr"),
            value: pw.survival_hazard_ratio,
            decimals: 2,
            hint: "HR",
            derive_eff: false,
        },
        |next, val| {
            next.survival_hazard_ratio = val.map(|v| v.clamp_or_lo(0.10, 5.0));
            next.sync_survival_proportions();
        },
        |next, d| {
            let base = next.survival_hazard_ratio.unwrap_or(1.0);
            next.survival_hazard_ratio = Some((base + f64::from(d) * 0.05).clamp_or_lo(0.10, 5.0));
            next.sync_survival_proportions();
        },
    );
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.evprob",
            label: tr(form.tokens.locale, "pw.pilot.evprob"),
            value: pw.survival_event_prob_set.then_some(pw.survival_event_prob).flatten(),
            decimals: 2,
            hint: "Optional",
            derive_eff: false,
        },
        |next, val| match val {
            Some(v) => {
                next.survival_event_prob_set = true;
                next.survival_event_prob = Some(v.clamp_or_lo(0.05, 0.95));
                next.sync_survival_proportions();
            }
            None => {
                next.survival_event_prob_set = false;
                next.survival_event_prob = None;
                next.survival_event_prob_group2 = None;
            }
        },
        |next, d| {
            next.survival_event_prob_set = true;
            let base = next.survival_event_prob.unwrap_or(0.0);
            next.survival_event_prob = Some((base + f64::from(d) * 0.05).clamp_or_lo(0.05, 0.95));
            next.sync_survival_proportions();
        },
    );
    if form.modal_checkbox(
        "power.pilot.evprob.events_only",
        "Events-only mode (do not convert required events to total subjects)",
        !pw.survival_event_prob_set,
        &crate::modal_predicates::ControlEnablement::enabled(),
    ) {
        edit_power_state(pw, ctx.intents, |next| {
            next.survival_event_prob_set = !next.survival_event_prob_set;
            if next.survival_event_prob_set {
                next.sync_survival_proportions();
            } else {
                next.survival_event_prob_group2 = None;
            }
        });
    }
}

pub(super) fn render_stage2_paired_t_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    preset: &LocalePreset,
    intents: &mut PendingUiIntents,
) {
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
        edit_power_state(pw, intents, |next| {
            next.effect_mode = mode;
            if mode == PowerEffectInputMode::MeansAndSd
                && let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff)
            {
                next.pilot_mean2 = Some(m1 + md);
            }
        });
    }
    let locale = form.tokens.locale;
    let one_sided_less = !pw.two_tailed && !pw.one_sided_greater && pw.family.supports_one_sided();
    let mut ctx = PilotRowCtx { pw, state, preset, intents };
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.mean_diff",
            label: tr(locale, "pw.pilot.paired_diff"),
            value: pw.mean_diff,
            decimals: 2,
            hint: "Δ",
            derive_eff: true,
        },
        |next, val| {
            next.mean_diff = val;
            if let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff) {
                next.pilot_mean2 = Some(m1 + md);
            }
        },
        move |next, d| {
            let raw = next.mean_diff.unwrap_or(0.0) + f64::from(d) * 0.5;
            next.mean_diff = Some(if one_sided_less { raw.min(-0.05) } else { raw.max(0.05) });
            if let (Some(m1), Some(md)) = (next.pilot_mean1, next.mean_diff) {
                next.pilot_mean2 = Some(m1 + md);
            }
        },
    );
    if pw.effect_mode == PowerEffectInputMode::PairedDiffDirect {
        render_pilot_numeric_row(
            form,
            &mut ctx,
            PilotNumericCfg {
                id_prefix: "power.pilot.paired_sd",
                label: tr(locale, "pw.pilot.paired_sdd"),
                value: pw.paired_sd_diff,
                decimals: 2,
                hint: "SD",
                derive_eff: true,
            },
            |next, val| next.paired_sd_diff = val,
            |next, d| {
                let raw = next.paired_sd_diff.unwrap_or(0.0) + f64::from(d) * 0.5;
                next.paired_sd_diff = Some(raw.max(0.05));
            },
        );
    } else {
        render_pilot_numeric_row(
            form,
            &mut ctx,
            PilotNumericCfg {
                id_prefix: "power.pilot.sd",
                label: tr(locale, "pw.pilot.per_cond_sd"),
                value: pw.sd,
                decimals: 2,
                hint: "SD",
                derive_eff: true,
            },
            |next, val| next.sd = val,
            |next, d| {
                let raw = next.sd.unwrap_or(0.0) + f64::from(d) * 0.5;
                next.sd = Some(raw.max(0.05));
            },
        );
        render_pilot_numeric_row(
            form,
            &mut ctx,
            PilotNumericCfg {
                id_prefix: "power.pilot.corr",
                label: tr(locale, "pw.pilot.within_corr"),
                value: pw.within_pair_correlation,
                decimals: 2,
                hint: "r",
                derive_eff: true,
            },
            |next, val| next.within_pair_correlation = val.map(|v| v.clamp_or_lo(-0.90, 0.95)),
            |next, d| {
                let raw = next.within_pair_correlation.unwrap_or(0.0) + f64::from(d) * 0.05;
                next.within_pair_correlation = Some(raw.clamp_or_lo(-0.90, 0.95));
            },
        );
    }
}

pub(super) fn render_stage2_anova_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    preset: &LocalePreset,
    intents: &mut PendingUiIntents,
) {
    let k = pw.anova_groups.clamp_or_lo(2, 24);
    let mut cur_means = pw.group_means.clone();
    cur_means.resize(k, None);
    let mut ctx = PilotRowCtx { pw, state, preset, intents };
    let render_group_rows = |sub: &mut FormCtx<'_>, ctx: &mut PilotRowCtx<'_>| {
        for (g_idx, &g_val) in cur_means.iter().take(k).enumerate() {
            let pid = format!("power.pilot.group_{g_idx}");
            let lbl = format!("Group {} Mean", g_idx + 1);
            let means_set = cur_means.clone();
            let means_step = cur_means.clone();
            render_pilot_numeric_row(
                sub,
                ctx,
                PilotNumericCfg { id_prefix: &pid, label: &lbl, value: g_val, decimals: 2, hint: "Mean", derive_eff: true },
                |next, val| {
                    next.group_means = means_set;
                    if let Some(slot) = next.group_means.get_mut(g_idx) {
                        *slot = val;
                    }
                    next.effect_mode = PowerEffectInputMode::MeansAndSd;
                },
                |next, d| {
                    next.group_means = means_step;
                    if let Some(slot) = next.group_means.get_mut(g_idx) {
                        *slot = Some(slot.unwrap_or(0.0) + f64::from(d) * 0.5);
                    }
                    next.effect_mode = PowerEffectInputMode::MeansAndSd;
                },
            );
        }
    };
    if k > 8 {
        let tokens = form.tokens;
        egui::ScrollArea::vertical().id_salt("power.anova.groups_scroll").max_height(220.0).auto_shrink([false, true]).show(form.ui, |ui| {
            let mut scroll_form = FormCtx::modal(ui, tokens, form.meta);
            render_group_rows(&mut scroll_form, &mut ctx);
        });
    } else {
        render_group_rows(form, &mut ctx);
    }
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.sd",
            label: tr(form.tokens.locale, "pw.pilot.within_group_sd"),
            value: pw.sd,
            decimals: 2,
            hint: "SD",
            derive_eff: true,
        },
        |next, val| next.sd = val,
        |next, d| {
            let raw = next.sd.unwrap_or(0.0) + f64::from(d) * 0.5;
            next.sd = Some(raw.max(0.05));
        },
    );
}

pub(super) fn render_stage2_regression_inputs(
    form: &mut FormCtx<'_>,
    pw: &PowerWizardState,
    state: &mut PowerStudioEguiState,
    preset: &LocalePreset,
    intents: &mut PendingUiIntents,
) {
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
        edit_power_state(pw, intents, |next| next.effect_mode = mode);
    }
    let locale = form.tokens.locale;
    let mut ctx = PilotRowCtx { pw, state, preset, intents };
    if pw.effect_mode == PowerEffectInputMode::RegressionRSquared {
        render_pilot_numeric_row(
            form,
            &mut ctx,
            PilotNumericCfg {
                id_prefix: "power.pilot.r2",
                label: tr(locale, "pw.pilot.r2"),
                value: pw.r_squared,
                decimals: 3,
                hint: "R²",
                derive_eff: true,
            },
            |next, val| next.r_squared = val.map(|v| v.clamp_or_lo(0.001, 0.999)),
            |next, d| {
                let raw = next.r_squared.unwrap_or(0.0) + f64::from(d) * 0.05;
                next.r_squared = Some(raw.clamp_or_lo(0.01, 0.95));
            },
        );
        return;
    }
    let one_sided_less = !pw.two_tailed && !pw.one_sided_greater && pw.family.supports_one_sided();
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.beta1",
            label: tr(locale, "pw.pilot.slope"),
            value: pw.beta1,
            decimals: 2,
            hint: "β₁",
            derive_eff: true,
        },
        |next, val| {
            next.beta1 = val;
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
        move |next, d| {
            let raw = next.beta1.unwrap_or(0.0) + f64::from(d) * 0.2;
            next.beta1 = Some(if one_sided_less { raw.min(-0.05) } else { raw.max(0.05) });
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.sigma_x",
            label: tr(locale, "pw.pilot.pred_sd"),
            value: pw.sigma_x,
            decimals: 2,
            hint: "σ_x",
            derive_eff: true,
        },
        |next, val| {
            next.sigma_x = val;
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
        |next, d| {
            let raw = next.sigma_x.unwrap_or(0.0) + f64::from(d) * 0.25;
            next.sigma_x = Some(raw.max(0.05));
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
    render_pilot_numeric_row(
        form,
        &mut ctx,
        PilotNumericCfg {
            id_prefix: "power.pilot.sigma_eps",
            label: tr(locale, "pw.pilot.resid_sd"),
            value: pw.sigma_eps,
            decimals: 2,
            hint: "σ_ε",
            derive_eff: true,
        },
        |next, val| {
            next.sigma_eps = val;
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
        |next, d| {
            let raw = next.sigma_eps.unwrap_or(0.0) + f64::from(d) * 0.25;
            next.sigma_eps = Some(raw.max(0.05));
            next.effect_mode = PowerEffectInputMode::RegressionSlope;
        },
    );
}
