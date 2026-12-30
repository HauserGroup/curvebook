//! Options and Residuals / Diagnostics tabs for the One-Way ANOVA modal.

use curvebook_math::SafeClamp;
use egui::{CornerRadius, Stroke, Vec2};

use crate::i18n::tr;
use crate::modal_predicates::ControlEnablement;

use super::super::form_ctx::FormCtx;
use super::super::stats_modals::{AnovaTerm, anova_term_definition};
use super::super::ui_kit::{TermTriggerSpec, term_definition_trigger};
use super::super::{PendingUiIntents, StatParamsIntent, UiIntent};
use super::helpers::{modal_clipped_text, render_alpha_stepper};
use super::{AnovaModalEguiState, TabRenderCtx};

pub(super) fn render_tab_options(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>, state: &mut AnovaModalEguiState, intents: &mut PendingUiIntents) {
    let tokens = form.tokens;
    let m = tokens.metrics;
    let meta = &mut *form.meta;

    super::super::ui_kit::settings_card(form.ui, tokens, Some("Significance Level & Confidence Intervals"), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        render_alpha_stepper(&mut card, &rc, intents);

        if let Ok(cur_level) = curvebook_doc::ConfidenceLevel::from_percent(rc.conf_pct) {
            let outcome = super::super::ui_kit::render_confidence_level_control(
                &mut card,
                &super::super::ui_kit::ConfidenceLevelControlSpec {
                    prefix: "edit.conf",
                    session_seq: state.last_open_session_seq,
                    current: cur_level,
                    decimal_separator: rc.locale_preset.decimal_separator,
                    preset_labels: ["90% CI (α=0.10)", "95% CI (α=0.05)", "99% CI (α=0.01)"],
                    preset_tooltips: [None, None, None],
                },
            );
            if let Some(err) = outcome.error {
                state.numeric_field_errors.insert(String::from("edit.conf.input"), err);
            } else {
                state.numeric_field_errors.remove("edit.conf.input");
            }
            if let Some(level) = outcome.chosen {
                intents.push(UiIntent::SetEditParamsConfidence { level });
            }
        }
    });

    form.ui.add_space(m.space_md);
    super::super::ui_kit::settings_card(form.ui, tokens, Some("ANOVA Options"), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        if card.modal_checkbox(
            "edit.compute_effect_sizes",
            "Compute effect sizes (eta-squared / omega-squared)",
            rc.anova.compute_effect_sizes,
            &ControlEnablement::enabled(),
        ) {
            intents.push(UiIntent::StatParams(StatParamsIntent::ToggleEffectSizes));
        }
    });

    form.ui.add_space(m.space_md);
    super::super::ui_kit::settings_card(form.ui, tokens, Some("P-Value Display Formatting"), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        super::super::stats_modals::render_pvalue_format_controls(&mut card, rc.spec_p_fmt, rc.spec_show_stars, intents);
    });
}

pub(super) fn render_tab_residuals(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>) {
    let section_title = tr(rc.locale, "stat_params.tab.diagnostics");
    let auto_note = if rc.ep.assume_gaussian {
        "Variance homogeneity (Brown–Forsythe / Bartlett) and sphericity diagnostics are reported automatically in the result sheet."
    } else {
        "Nonparametric rank-based diagnostics are reported automatically in the result sheet."
    };
    form.section_title_with_tooltip(section_title, auto_note);
    modal_clipped_text(form, "edit.diag.auto_note", "status", auto_note, form.tokens.metrics.font_ui_small_pt, form.tokens.text_muted, true);

    form.ui.add_space(4.0);
    let tokens = form.tokens;
    let z_layer = form.z_layer;
    let scent_w = tokens.metrics.min_hit_target_pt + tokens.metrics.space_xxs;
    let def = anova_term_definition(rc.locale, AnovaTerm::BrownForsythe);
    let label = def.term;
    form.horizontal(|row| {
        row.ui.spacing_mut().item_spacing.x = tokens.metrics.space_xxs;
        let max_text_w = (row.ui.available_width() - scent_w).max(80.0);
        let lbl_inner = row.ui.allocate_ui(Vec2::new(max_text_w, tokens.metrics.min_hit_target_pt), |text_ui| {
            text_ui.add(egui::Label::new(egui::RichText::new(label).small().color(tokens.text_muted)).wrap())
        });
        let lbl_resp = lbl_inner.inner;
        row.record_modal(&lbl_resp, "edit.diag.homoscedasticity", "status", label, None, true);
        let _ = term_definition_trigger(
            row.ui,
            tokens,
            row.meta,
            TermTriggerSpec { widget_id: "edit.diag.homoscedasticity.info", control_rect: lbl_resp.rect, def, parent_enabled: true, z_layer },
        );
    });

    form.ui.add_space(6.0);
    render_residual_diagnostics_summary(form, &rc);

    form.ui.add_space(6.0);
    modal_clipped_text(
        form,
        "edit.diag.tabs_preview",
        "label",
        "Expected output tabs: Main ANOVA, Multiple Comparisons, Homogeneity / Sphericity",
        11.5,
        form.tokens.text_muted,
        true,
    );
}

fn render_residual_diagnostics_summary(form: &mut FormCtx<'_>, rc: &TabRenderCtx<'_>) {
    let summary = if rc.ep.assume_gaussian {
        "Linked diagnostic plots (Normal Q-Q, Residuals vs Predicted, |Residual| vs Predicted, Actual vs Predicted) are opened from the result sheet after running the analysis."
    } else {
        "Nonparametric rank-based diagnostics are reported in the result sheet after running the analysis; Gaussian residual Q-Q plots are not fabricated ahead of time."
    };
    let w = form.ui.available_width().clamp_or_lo(140.0, 340.0);
    let resp = egui::Frame::new()
        .fill(form.tokens.panel_bg)
        .stroke(Stroke::new(1.0, form.tokens.border))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(egui::Margin::same(8))
        .show(form.ui, |ui| {
            ui.set_min_width((w - 16.0).max(80.0));
            ui.add(egui::Label::new(egui::RichText::new(summary).size(form.tokens.metrics.font_ui_small_pt).color(form.tokens.text_muted)).wrap());
        })
        .response;
    let ak_summary = summary.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Label, true, ak_summary.clone()));
    form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new("edit.diag.schematic", "status", summary));
}
