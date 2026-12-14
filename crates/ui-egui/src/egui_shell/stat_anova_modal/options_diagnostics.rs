//! Options and Residuals / Diagnostics tabs for the One-Way ANOVA modal.

use curvebook_doc::PValueFormat;
use curvebook_math::SafeClamp;
use egui::{Align2, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r9_pvalue_precision_spinner};

use super::super::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use super::super::{DiagToggleFlag, PendingUiIntents, StatParamsIntent, UiIntent};
use super::helpers::{modal_clipped_text, render_alpha_stepper};
use super::{AnovaModalEguiState, TabRenderCtx};

pub(super) fn render_tab_options(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>, state: &mut AnovaModalEguiState, intents: &mut PendingUiIntents) {
    let tokens = form.tokens;
    let m = tokens.metrics;
    let meta = &mut *form.meta;

    super::super::ui_kit::settings_card(form.ui, tokens, Some("Significance Level & Confidence Intervals"), |ui| {
        let mut card = FormCtx::modal(ui, tokens, meta);
        render_alpha_stepper(&mut card, &rc, intents);

        if let Some(pct) = card.radio_grid(
            [("edit.conf.90", 90.0_f64, "90% CI (α=0.10)"), ("edit.conf.95", 95.0, "95% CI (α=0.05)"), ("edit.conf.99", 99.0, "99% CI (α=0.01)")]
                .into_iter()
                .map(|(wid, pct, lbl)| RadioItem::new(wid, lbl, pct)),
            |&p| (rc.conf_pct - p).abs() < 0.05,
        ) {
            state.confidence_percent_draft = pct;
            if let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(pct) {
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
        if let Some(slug) = card.segmented_row([
            SegmentItem::new("edit.pval.four_decimal", "0.0001", "four_decimal", matches!(rc.spec_p_fmt, PValueFormat::FourDecimal)),
            SegmentItem::new("edit.pval.apa", "APA", "apa", matches!(rc.spec_p_fmt, PValueFormat::Apa)),
            SegmentItem::new("edit.pval.nejm", "NEJM", "nejm", matches!(rc.spec_p_fmt, PValueFormat::Nejm)),
            SegmentItem::new("edit.pval.custom", "Custom", "custom", matches!(rc.spec_p_fmt, PValueFormat::Custom { .. })),
        ]) {
            intents.push(UiIntent::StatParams(StatParamsIntent::SetPValueFormat { slug: slug.to_owned() }));
        }

        let digits = match rc.spec_p_fmt {
            PValueFormat::FourDecimal => 4,
            PValueFormat::Apa | PValueFormat::Nejm => 3,
            PValueFormat::Custom { decimals, .. } => decimals,
        };
        let r9_en = r9_pvalue_precision_spinner(&rc.spec_p_fmt);
        let digits_txt = digits.to_string();
        let step = card.stepper_row(StepperRowSpec::new("edit.pvalue.digits", "Custom P-Value Decimal Digits", &digits_txt).with_enablement(r9_en));
        if step != 0 {
            intents.push(UiIntent::StatParams(StatParamsIntent::StepPValueDigits { delta: i32::from(step) }));
        }

        card.ui.add_space(m.space_xs);
        if card.modal_checkbox("edit.pval.show_stars", "Show significance stars (* / ns)", rc.spec_show_stars, &ControlEnablement::enabled()) {
            intents.push(UiIntent::StatParams(StatParamsIntent::SetShowSignificanceStars { show: !rc.spec_show_stars }));
        }
    });
}

pub(super) fn render_tab_residuals(form: &mut FormCtx<'_>, rc: TabRenderCtx<'_>, intents: &mut PendingUiIntents) {
    let st = &rc.app.canvas_dialogs.edit_params;
    form.section_title("Residual, Q-Q & Assumption Diagnostics");
    form.ui.label(
        egui::RichText::new("Client preview toggles: ResultSheet diagnostics tabs are generated automatically by the engine.")
            .small()
            .color(form.tokens.text_muted),
    );
    form.ui.add_space(4.0);

    form.check_list(
        [
            CheckItem::new("edit.diag.qq_plot", tr(rc.locale, "stat_params.label.qq_diagnostics"), st.diag_qq_plot, DiagToggleFlag::QqPlot),
            CheckItem::new(
                "edit.diag.residuals_table",
                tr(rc.locale, "stat_params.label.residuals_table"),
                st.diag_residuals_plot,
                DiagToggleFlag::Residuals,
            ),
            CheckItem::new(
                "edit.diag.homoscedasticity",
                "Test homogeneity of variances (Brown\u{2013}Forsythe / Bartlett)",
                st.diag_homoscedasticity,
                DiagToggleFlag::Homoscedasticity,
            ),
            CheckItem::new(
                "edit.diag.assumption_checklist",
                "Generate plain-language assumption diagnostic checklist",
                st.diag_assumption_checklist,
                DiagToggleFlag::Checklist,
            ),
            CheckItem::new("edit.diag.influence_leverage", "Leverage & influence diagnostics", st.diag_influence_leverage, DiagToggleFlag::Influence),
        ],
        |flag| intents.push(UiIntent::StatParams(StatParamsIntent::ToggleDiag { flag })),
    );

    form.ui.add_space(6.0);
    draw_residual_qq_schematic(form, &rc);

    form.ui.add_space(6.0);
    modal_clipped_text(
        form,
        "edit.diag.tabs_preview",
        "label",
        "Expected output tabs: Main ANOVA, Multiple Comparisons, Homogeneity / Sphericity, Diagnostics",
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

    let title = if rc.ep.assume_gaussian { "Normal Q-Q & Homoscedasticity Preview" } else { "Rank / Kruskal-Friedman Distribution Preview" };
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
    form.record_visible(&resp, "edit.diag.schematic", "image", title, None, None, true, None);
}
