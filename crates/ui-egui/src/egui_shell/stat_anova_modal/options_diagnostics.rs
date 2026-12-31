//! Options and Residuals / Diagnostics tabs for the One-Way ANOVA modal.

use curvebook_math::SafeClamp;
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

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
    draw_residual_qq_schematic(form, &rc);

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

fn draw_residual_qq_schematic(form: &mut FormCtx<'_>, rc: &TabRenderCtx<'_>) {
    let w = form.ui.available_width().clamp_or_lo(140.0, 340.0);
    let (rect, resp) = form.ui.allocate_exact_size(Vec2::new(w, 72.0), Sense::hover());
    form.ui.painter().rect_filled(rect, CornerRadius::same(6), form.tokens.panel_bg);
    form.ui.painter().rect_stroke(rect, CornerRadius::same(6), Stroke::new(1.0, form.tokens.border), StrokeKind::Inside);

    let title = if rc.ep.assume_gaussian { "Homogeneity of Variances Preview" } else { "Rank / Kruskal–Friedman Distribution Preview" };
    form.ui.painter().with_clip_rect(rect.shrink(4.0)).text(
        Pos2::new(rect.left() + 8.0, rect.top() + 5.0),
        Align2::LEFT_TOP,
        title,
        FontId::proportional(form.tokens.metrics.font_ui_small_pt),
        form.tokens.text_muted,
    );

    let plot = Rect::from_min_max(Pos2::new(rect.left() + 14.0, rect.top() + 22.0), Pos2::new(rect.right() - 14.0, rect.bottom() - 8.0));
    form.ui.painter().line_segment([plot.left_bottom(), plot.right_top()], Stroke::new(1.2, form.tokens.accent));
    for (idx, frac) in [0.15_f32, 0.30, 0.45, 0.60, 0.75, 0.90].iter().enumerate() {
        let px = plot.left() + plot.width() * *frac;
        let jitter = if idx % 2 == 0 { -2.5 } else { 2.5 };
        let py = plot.bottom() - plot.height() * *frac + jitter;
        form.ui.painter().circle_filled(Pos2::new(px, py.clamp_or_lo(plot.top() + 3.0, plot.bottom() - 3.0)), 2.8, form.tokens.accent);
    }
    let ak_title = title.to_owned();
    resp.widget_info(move || egui::WidgetInfo::labeled(egui::Role::Image, true, ak_title.clone()));
    form.record_visible(&resp, crate::egui_shell::FrameInspectEntryInput::new("edit.diag.schematic", "image", title));
}
