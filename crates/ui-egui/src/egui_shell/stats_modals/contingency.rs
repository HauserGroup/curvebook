//! Contingency, CMH, Competing Risks, and Fraction of Total design controls.

use curvebook_doc::{AnalysisKind, AnalysisSpec, ContingencyMethod, FractionDenominator, KappaWeighting, ProjectDocument, ProportionCiMethod};
use egui::Ui;

use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::i18n::tr;
use crate::modal_predicates::{
    r5_contingency_2x2_effect_sizes, r5_contingency_cochran_armitage_trend, r6_contingency_ci_selector, source_table_shape,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, edit_analysis_draft};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};

use super::helpers::render_dataset_checklist;

pub(super) struct ContingencyDesignCtx<'a> {
    pub(super) doc: &'a ProjectDocument,
    pub(super) ep: &'a EditAnalysisParametersState,
    pub(super) spec: &'a AnalysisSpec,
    pub(super) c: &'a curvebook_doc::ContingencySpec,
}

/// Return `true` when `method` is staged inside the collapsed "More methods" disclosure (`I5.6`, `R36.13`).
#[must_use]
pub(super) const fn is_specialist_contingency_method(method: ContingencyMethod) -> bool {
    !matches!(method, ContingencyMethod::FisherExact | ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::McNemarPaired)
}

/// Return the display label of an active specialist contingency method for the collapsed
/// `"More methods: <choice>"` disclosure header (`I5.6`, `R36.13`).
fn specialist_contingency_method_label(method: ContingencyMethod) -> Option<&'static str> {
    match method {
        ContingencyMethod::LikelihoodRatioG2 => Some("Likelihood Ratio G\u{00b2}"),
        ContingencyMethod::BarnardExact => Some("Barnard's exact test"),
        ContingencyMethod::CochranArmitageTrend => Some("Cochran\u{2013}Armitage trend"),
        ContingencyMethod::ExactBinomial => Some("Exact Binomial test"),
        ContingencyMethod::CohenKappa { .. } => Some("Cohen's Kappa"),
        ContingencyMethod::FleissKappa => Some("Fleiss' Kappa"),
        ContingencyMethod::FisherExact | ContingencyMethod::PearsonChiSquare { .. } | ContingencyMethod::McNemarPaired => None,
    }
}

pub(super) fn render_contingency_design(
    ui: &mut Ui,
    cx: ContingencyDesignCtx<'_>,
    state: &mut super::StatsModalsEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let ContingencyDesignCtx { doc, ep, spec, c } = cx;
    let (rows, cols, _) = source_table_shape(doc, spec.source_sheet_id.as_ref());
    let two_by_two_en = r5_contingency_2x2_effect_sizes(rows, cols);
    let trend_en = r5_contingency_cochran_armitage_trend(rows, cols);
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        "Categorical Test & Effect Sizes",
        "Select Fisher's exact or chi-square test for contingency tables, plus odds ratio, relative risk, and sensitivity/specificity.",
    );
    let cur_kappa_weighting = match c.method {
        ContingencyMethod::CohenKappa { weighting } => weighting,
        _ => state.toggle_memory.kappa_weighting.unwrap_or(KappaWeighting::Unweighted),
    };
    let is_selected = |m: &ContingencyMethod| match (c.method, *m) {
        (ContingencyMethod::CohenKappa { .. }, ContingencyMethod::CohenKappa { .. }) => true,
        _ => c.method == *m,
    };
    let mut picked_method = None;
    if let Some(method) = form.radio_grid(
        [
            RadioItem::new("edit.cont.fisher", "Fisher's exact test", ContingencyMethod::FisherExact),
            RadioItem::new("edit.cont.chisq", "Pearson Chi-square", ContingencyMethod::PearsonChiSquare { yates_continuity: false }),
            RadioItem::new("edit.cont.yates", "Chi-square + Yates", ContingencyMethod::PearsonChiSquare { yates_continuity: true })
                .with_enablement(two_by_two_en.clone()),
            RadioItem::new("edit.cont.mcnemar", "McNemar's paired test", ContingencyMethod::McNemarPaired).with_enablement(two_by_two_en.clone()),
        ],
        is_selected,
    ) {
        picked_method = Some(method);
    }

    if form.modal_method_disclosure_with_tooltip(
        "edit.cont.more_methods_toggle",
        tr(locale, "stat_params.post_hoc.more_methods"),
        state.contingency_more_methods_open,
        specialist_contingency_method_label(c.method),
        "Show likelihood ratio, Barnard's exact, Cochran\u{2013}Armitage trend, exact binomial, and inter-rater agreement tests.",
    ) {
        state.contingency_more_methods_open = !state.contingency_more_methods_open;
    }
    if state.contingency_more_methods_open {
        let card_tokens = form.tokens;
        let card_meta = &mut *form.meta;
        crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
            let mut sub = FormCtx::modal(ui, card_tokens, card_meta);
            sub.disclosure_subgroup_title(
                "Other tests",
                Some("Likelihood ratio G\u{00b2}, unconditional Barnard's exact, ordered trend, and exact binomial tests."),
                true,
            );
            if let Some(method) = sub.radio_two_col(
                [
                    RadioItem::new("edit.cont.g2", "Likelihood Ratio G\u{00b2}", ContingencyMethod::LikelihoodRatioG2),
                    RadioItem::new("edit.cont.barnard", "Barnard's exact test", ContingencyMethod::BarnardExact)
                        .with_enablement(two_by_two_en.clone()),
                    RadioItem::new("edit.cont.trend", "Cochran\u{2013}Armitage trend", ContingencyMethod::CochranArmitageTrend)
                        .with_enablement(trend_en),
                    RadioItem::new("edit.cont.exact_binomial", "Exact Binomial test", ContingencyMethod::ExactBinomial),
                ],
                is_selected,
            ) {
                picked_method = Some(method);
            }

            sub.disclosure_subgroup_title(
                "Agreement",
                Some("Inter-rater agreement statistics for square contingency tables and multiple raters."),
                false,
            );
            if let Some(method) = sub.radio_two_col(
                [
                    RadioItem::new("edit.cont.kappa", "Cohen's Kappa", ContingencyMethod::CohenKappa { weighting: cur_kappa_weighting }),
                    RadioItem::new("edit.cont.fleiss_kappa", "Fleiss' Kappa", ContingencyMethod::FleissKappa),
                ],
                is_selected,
            ) {
                picked_method = Some(method);
            }
            if let ContingencyMethod::CohenKappa { weighting } = c.method {
                sub.horizontal_wrapped(|row| {
                    row.ui.label(egui::RichText::new("Kappa Weighting:").small().color(row.tokens.text_muted));
                    if let Some(w) = row.segmented_row([
                        SegmentItem::new(
                            "edit.cont.kappa.unweighted",
                            "Unweighted",
                            KappaWeighting::Unweighted,
                            weighting == KappaWeighting::Unweighted,
                        ),
                        SegmentItem::new("edit.cont.kappa.linear", "Linear", KappaWeighting::Linear, weighting == KappaWeighting::Linear),
                        SegmentItem::new("edit.cont.kappa.quadratic", "Quadratic", KappaWeighting::Quadratic, weighting == KappaWeighting::Quadratic),
                    ]) {
                        picked_method = Some(ContingencyMethod::CohenKappa { weighting: w });
                    }
                });
            }
        });
    }
    if let Some(method) = picked_method {
        if let ContingencyMethod::CohenKappa { weighting } = c.method {
            state.toggle_memory.kappa_weighting = Some(weighting);
        }
        if let ContingencyMethod::CohenKappa { weighting } = method {
            state.toggle_memory.kappa_weighting = Some(weighting);
        }
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Contingency(cg) = kind {
                cg.method = method;
            }
        });
    }

    enum ContToggle {
        OrRr,
        SensSpec,
    }
    form.check_list(
        [
            CheckItem::new("edit.cont.or_rr", "Odds Ratio / Relative Risk + Attributable Risk", c.compute_odds_and_risk_ratios, ContToggle::OrRr)
                .with_enablement(two_by_two_en.clone()),
            CheckItem::new(
                "edit.cont.sens_spec",
                "Diagnostic Sensitivity / Specificity / PPV / NPV",
                c.compute_sensitivity_specificity,
                ContToggle::SensSpec,
            )
            .with_enablement(two_by_two_en),
        ],
        |opt| match opt {
            ContToggle::OrRr => edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Contingency(cg) = kind {
                    cg.compute_odds_and_risk_ratios = !c.compute_odds_and_risk_ratios;
                }
            }),
            ContToggle::SensSpec => edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Contingency(cg) = kind {
                    cg.compute_sensitivity_specificity = !c.compute_sensitivity_specificity;
                }
            }),
        },
    );

    let locale = tokens.locale;
    form.ui.add_space(6.0);
    form.section_title_with_tooltip(tr(locale, "stats.contingency.ci.section"), tr(locale, "stats.contingency.ci.section_tooltip"));
    let or_ci_en = r6_contingency_ci_selector(rows, cols, ep.contingency_odds_ratio_checked || c.compute_odds_and_risk_ratios, "Baptista-Pike");
    let rr_ci_en = r6_contingency_ci_selector(rows, cols, ep.contingency_relative_risk_checked || c.compute_odds_and_risk_ratios, "Koopman");
    let arr_ci_en = r6_contingency_ci_selector(
        rows,
        cols,
        ep.contingency_odds_ratio_checked || ep.contingency_relative_risk_checked || c.compute_odds_and_risk_ratios,
        "Newcombe-Wilson",
    );
    let diag_ci_en = r6_contingency_ci_selector(rows, cols, c.compute_sensitivity_specificity, "Wilson-Brown");
    let readonly_tip = tr(locale, "stats.contingency.ci.read_only_tooltip");
    form.horizontal_wrapped(|row| {
        for (widget_id, label, en) in [
            ("edit.contingency.ci.baptista_pike", tr(locale, "stats.contingency.ci.or"), or_ci_en),
            ("edit.contingency.ci.koopman", tr(locale, "stats.contingency.ci.rr"), rr_ci_en),
            ("edit.contingency.ci.newcombe_wilson", tr(locale, "stats.contingency.ci.arr"), arr_ci_en),
            ("edit.contingency.ci.wilson_brown", tr(locale, "stats.contingency.ci.diag"), diag_ci_en),
        ] {
            let text_color = if en.enabled { row.tokens.text_primary } else { row.tokens.text_disabled };
            let bg = if en.enabled { row.tokens.panel_bg } else { row.tokens.surface_recessed };
            let border = if en.enabled { row.tokens.border } else { row.tokens.divider };
            let inner = egui::Frame::NONE
                .fill(bg)
                .stroke(egui::Stroke::new(1.0, border))
                .corner_radius(egui::CornerRadius::same(row.tokens.metrics.radius_sm))
                .inner_margin(egui::Vec2::new(row.tokens.metrics.space_md, row.tokens.metrics.space_xs))
                .show(row.ui, |ui| {
                    ui.label(egui::RichText::new(label).size(row.tokens.metrics.font_ui_small_pt).color(text_color));
                });
            let tip = en.disabled_reason.as_deref().unwrap_or(readonly_tip);
            let resp = inner.response.on_hover_ui(|ui| {
                ui.add(egui::Label::new(tip).wrap());
            });
            row.record_response(
                &resp,
                FrameInspectEntryInput::new(widget_id, "status", label).enabled(en.enabled).disabled_reason(en.disabled_reason.as_deref()),
            );
        }
    });
}

pub(super) fn render_cmh_design(
    ui: &mut Ui,
    spec: &AnalysisSpec,
    cmh: &curvebook_doc::CmhSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Cochran\u{2013}Mantel\u{2013}Haenszel Chi-Square Test",
        "Test association across stratified 2×2 tables while controlling for a confounding stratum variable.",
    );
    if let Some(cc) = form.radio_grid(
        [
            RadioItem::new("edit.cmh.cc.true", "Apply 0.5 continuity correction (Mantel & Haenszel 1959)", true),
            RadioItem::new("edit.cmh.cc.false", "Uncorrected CMH statistic (M^2)", false),
        ],
        |&val| cmh.continuity_correction == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::CochranMantelHaenszel(c) = kind {
                c.continuity_correction = cc;
            }
        });
    }
    form.ui.add_space(4.0);
    form.ui.label(
        egui::RichText::new(
            "Reports both corrected and uncorrected CMH chi-square, common Mantel\u{2013}Haenszel OR with Robins\u{2013}Breslow\u{2013}Greenland CI, and Breslow\u{2013}Day/Tarone homogeneity test.",
        )
        .small()
        .color(form.tokens.text_muted),
    );
}

pub(super) fn render_competing_risks_design(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    cr: &curvebook_doc::CompetingRisksSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Confidence Interval Transformation",
        "Scale used to compute asymmetric survival/CIF confidence intervals (log-log keeps bounds strictly within 0..1).",
    );
    if let Some(ll) = form.radio_grid(
        [
            RadioItem::new("edit.cr.ci.loglog", "Complementary log-log CI (Choudhury 2002; recommended)", true),
            RadioItem::new("edit.cr.ci.linear", "Linear Wald CI clipped to [0, 1]", false),
        ],
        |&val| cr.log_log_ci == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::CompetingRisks(c) = kind {
                c.log_log_ci = ll;
            }
        });
    }
    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Gray's K-Sample Weight Exponent (rho)",
        "Weight early vs. late competing-risk events in Gray's test (rho = 0 weights all time points equally).",
    );
    if let Some(rho) = form.segmented_row([
        SegmentItem::new("edit.cr.rho.0", "rho = 0 (Gray log-rank)", 0.0_f64, (cr.gray_rho - 0.0).abs() < 1e-9),
        SegmentItem::new("edit.cr.rho.1", "rho = 1 (early-time weight)", 1.0_f64, (cr.gray_rho - 1.0).abs() < 1e-9),
        SegmentItem::new("edit.cr.rho.neg1", "rho = -1 (late-time weight)", -1.0_f64, (cr.gray_rho + 1.0).abs() < 1e-9),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::CompetingRisks(c) = kind {
                c.gray_rho = rho;
            }
        });
    }
    form.ui.add_space(4.0);
    form.ui.label(
        egui::RichText::new(format!(
            "Event status codes: censored = {}, primary event = {}, competing = {}.",
            cr.censored_code,
            cr.primary_event_code,
            cr.competing_event_code.map_or_else(|| String::from("all other non-censored"), |v| format!("{v}"))
        ))
        .small()
        .color(form.tokens.text_muted),
    );
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_fraction_of_total_design(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    fot: &curvebook_doc::FractionOfTotalSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        tr(locale, "fraction_total.section.denominator"),
        "Choose whether each cell is divided by its row total, column total, or the grand table total.",
    );
    if let Some(denom) = form.radio_grid(
        [
            RadioItem::new("edit.fraction_total.denom.column", tr(locale, "fraction_total.denom.column"), FractionDenominator::ColumnTotal),
            RadioItem::new("edit.fraction_total.denom.row", tr(locale, "fraction_total.denom.row"), FractionDenominator::RowTotal),
            RadioItem::new("edit.fraction_total.denom.grand", tr(locale, "fraction_total.denom.grand"), FractionDenominator::GrandTotal),
            RadioItem::new("edit.fraction_total.denom.all_three", tr(locale, "fraction_total.denom.all_three"), FractionDenominator::AllThree),
        ],
        |&d| fot.denominator == d,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FractionOfTotal(f) = kind {
                f.denominator = denom;
            }
        });
    }
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(tr(locale, "fraction_total.section.scale"), "Express proportions as fractions (0–1) or percentages (0–100%).");
    if let Some(is_pct) = form.segmented_row([
        SegmentItem::new("edit.fraction_total.scale.percent", tr(locale, "fraction_total.scale.percent"), true, fot.output_percent),
        SegmentItem::new("edit.fraction_total.scale.fraction", tr(locale, "fraction_total.scale.fraction"), false, !fot.output_percent),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FractionOfTotal(f) = kind {
                f.output_percent = is_pct;
            }
        });
    }
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        tr(locale, "fraction_total.section.ci"),
        "Choose the binomial confidence interval method (e.g., Wilson-Brown or Clopper-Pearson) for each proportion.",
    );
    if let Some(ci) = form.radio_grid(
        [
            RadioItem::new("edit.fraction_total.ci.none", tr(locale, "fraction_total.ci.none"), ProportionCiMethod::None),
            RadioItem::new("edit.fraction_total.ci.wilson", tr(locale, "fraction_total.ci.wilson"), ProportionCiMethod::Wilson),
            RadioItem::new(
                "edit.fraction_total.ci.clopper_pearson",
                tr(locale, "fraction_total.ci.clopper_pearson"),
                ProportionCiMethod::ClopperPearson,
            ),
        ],
        |&m| fot.ci_method == m,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FractionOfTotal(f) = kind {
                f.ci_method = ci;
            }
        });
    }
    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}
