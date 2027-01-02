//! Contingency, CMH, Competing Risks, and Fraction of Total design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ContingencyMethod, ExpectedInputMode, FractionDenominator, KappaWeighting, ProjectDocument, ProportionCiMethod,
    TableArchetype,
};
use egui::{Id, Ui};

use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::i18n::{LocalePreset, format_localized_draft_f64, tr};
use crate::modal_predicates::{
    r5_contingency_2x2_effect_sizes, r5_contingency_cochran_armitage_trend, r6_contingency_ci_selector, source_table_shape,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, NumericBounds, RadioItem, SegmentItem, ValidatedF64Spec, edit_analysis_draft};
use crate::egui_shell::{FrameInspectEntryInput, FrameInspectMeta, PendingUiIntents, Tokens};

use super::helpers::render_dataset_checklist;
use super::term_glossary::{
    cmh_term_definition, competing_risks_ci_definition, competing_risks_rho_definition, contingency_method_definition, kappa_weighting_definition,
    proportion_ci_definition,
};

pub(super) struct ContingencyDesignCtx<'a> {
    pub(super) doc: &'a ProjectDocument,
    pub(super) ep: &'a EditAnalysisParametersState,
    pub(super) spec: &'a AnalysisSpec,
    pub(super) c: &'a curvebook_doc::ContingencySpec,
    pub(super) locale_preset: &'a LocalePreset,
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
    let ContingencyDesignCtx { doc, ep, spec, c, locale_preset } = cx;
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
            RadioItem::new("edit.cont.fisher", "Fisher's exact test", ContingencyMethod::FisherExact)
                .with_definition(contingency_method_definition(locale, ContingencyMethod::FisherExact)),
            RadioItem::new("edit.cont.chisq", "Pearson Chi-square", ContingencyMethod::PearsonChiSquare { yates_continuity: false })
                .with_definition(contingency_method_definition(locale, ContingencyMethod::PearsonChiSquare { yates_continuity: false })),
            RadioItem::new("edit.cont.yates", "Chi-square + Yates", ContingencyMethod::PearsonChiSquare { yates_continuity: true })
                .with_enablement(two_by_two_en.clone())
                .with_definition(contingency_method_definition(locale, ContingencyMethod::PearsonChiSquare { yates_continuity: true })),
            RadioItem::new("edit.cont.mcnemar", "McNemar's paired test", ContingencyMethod::McNemarPaired)
                .with_enablement(two_by_two_en.clone())
                .with_definition(contingency_method_definition(locale, ContingencyMethod::McNemarPaired)),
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
                    RadioItem::new("edit.cont.g2", "Likelihood Ratio G\u{00b2}", ContingencyMethod::LikelihoodRatioG2)
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::LikelihoodRatioG2)),
                    RadioItem::new("edit.cont.barnard", "Barnard's exact test", ContingencyMethod::BarnardExact)
                        .with_enablement(two_by_two_en.clone())
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::BarnardExact)),
                    RadioItem::new("edit.cont.trend", "Cochran\u{2013}Armitage trend", ContingencyMethod::CochranArmitageTrend)
                        .with_enablement(trend_en)
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::CochranArmitageTrend)),
                    RadioItem::new("edit.cont.exact_binomial", "Exact Binomial test", ContingencyMethod::ExactBinomial)
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::ExactBinomial)),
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
                    RadioItem::new("edit.cont.kappa", "Cohen's Kappa", ContingencyMethod::CohenKappa { weighting: cur_kappa_weighting })
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::CohenKappa { weighting: cur_kappa_weighting })),
                    RadioItem::new("edit.cont.fleiss_kappa", "Fleiss' Kappa", ContingencyMethod::FleissKappa)
                        .with_definition(contingency_method_definition(locale, ContingencyMethod::FleissKappa)),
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
                        )
                        .with_definition(kappa_weighting_definition(locale, KappaWeighting::Unweighted)),
                        SegmentItem::new("edit.cont.kappa.linear", "Linear", KappaWeighting::Linear, weighting == KappaWeighting::Linear)
                            .with_definition(kappa_weighting_definition(locale, KappaWeighting::Linear)),
                        SegmentItem::new("edit.cont.kappa.quadratic", "Quadratic", KappaWeighting::Quadratic, weighting == KappaWeighting::Quadratic)
                            .with_definition(kappa_weighting_definition(locale, KappaWeighting::Quadratic)),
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

    if matches!(c.method, ContingencyMethod::ExactBinomial) {
        render_exact_binomial_null_section(&mut form, spec, c, locale_preset, state, intents);
    } else {
        state.numeric_field_errors.remove("edit.cont.null_p0.input");
    }

    let pow_table = spec.source_sheet_id.as_ref().and_then(|id| doc.resolve_source_data_sheet(id)).and_then(|ds| match &ds.archetype {
        TableArchetype::PartsOfWhole(pow) => Some(pow),
        _ => None,
    });
    if let Some(pow) = pow_table
        && matches!(c.method, ContingencyMethod::PearsonChiSquare { yates_continuity: false })
    {
        render_gof_expected_section(&mut form, spec, c, pow, locale_preset, state, intents);
    } else {
        clear_gof_field_errors(&mut state.numeric_field_errors);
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
    let diag_ci_en = r6_contingency_ci_selector(rows, cols, c.compute_sensitivity_specificity, "Wilson score");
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
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Cochran\u{2013}Mantel\u{2013}Haenszel Chi-Square Test",
        "Test association across stratified 2×2 tables while controlling for a confounding stratum variable.",
    );
    if let Some(cc) = form.radio_grid(
        [
            RadioItem::new("edit.cmh.cc.true", "Apply 0.5 continuity correction (Mantel & Haenszel 1959)", true)
                .with_definition(cmh_term_definition(locale, true)),
            RadioItem::new("edit.cmh.cc.false", "Uncorrected CMH statistic (M^2)", false).with_definition(cmh_term_definition(locale, false)),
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
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Confidence Interval Transformation",
        "Scale used to compute asymmetric survival/CIF confidence intervals (log-log keeps bounds strictly within 0..1).",
    );
    if let Some(ll) = form.radio_grid(
        [
            RadioItem::new("edit.cr.ci.loglog", "Complementary log-log CI (Choudhury 2002; recommended)", true)
                .with_definition(competing_risks_ci_definition(locale, true)),
            RadioItem::new("edit.cr.ci.linear", "Linear Wald CI clipped to [0, 1]", false)
                .with_definition(competing_risks_ci_definition(locale, false)),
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
        SegmentItem::new("edit.cr.rho.0", "rho = 0 (Gray log-rank)", 0.0_f64, (cr.gray_rho - 0.0).abs() < 1e-9)
            .with_definition(competing_risks_rho_definition(locale, 0.0)),
        SegmentItem::new("edit.cr.rho.1", "rho = 1 (early-time weight)", 1.0_f64, (cr.gray_rho - 1.0).abs() < 1e-9)
            .with_definition(competing_risks_rho_definition(locale, 1.0)),
        SegmentItem::new("edit.cr.rho.neg1", "rho = -1 (late-time weight)", -1.0_f64, (cr.gray_rho + 1.0).abs() < 1e-9)
            .with_definition(competing_risks_rho_definition(locale, -1.0)),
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

fn clear_gof_field_errors(errors: &mut std::collections::BTreeMap<String, String>) {
    errors.retain(|k, _| !k.starts_with("edit.cont.gof."));
}

fn render_exact_binomial_null_section(
    form: &mut FormCtx<'_>,
    spec: &AnalysisSpec,
    c: &curvebook_doc::ContingencySpec,
    locale_preset: &LocalePreset,
    state: &mut super::StatsModalsEguiState,
    intents: &mut PendingUiIntents,
) {
    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Null Hypothesis Proportion (p\u{2080})",
        "Specify the hypothesized success probability H\u{2080}: p = p\u{2080} as a proportion strictly in (0, 1) or percentage strictly in (0, 100)%.",
    );
    let as_pct = state.contingency_null_p0_as_percent;
    if let Some(new_pct) = form.segmented_row([
        SegmentItem::new("edit.cont.null_p0.unit.prop", "Proportion (0\u{2013}1)", false, !as_pct),
        SegmentItem::new("edit.cont.null_p0.unit.pct", "Percent (0\u{2013}100%)", true, as_pct),
    ]) {
        state.contingency_null_p0_as_percent = new_pct;
        state.numeric_field_errors.remove("edit.cont.null_p0.input");
    }
    let eff_p0 = c.null_proportion.unwrap_or(0.5);
    let (display_val, bounds, label) = if state.contingency_null_p0_as_percent {
        (eff_p0 * 100.0, NumericBounds::OpenRange(0.0, 100.0), "Null percent (%)")
    } else {
        (eff_p0, NumericBounds::OpenRange(0.0, 1.0), "Null proportion (p\u{2080})")
    };
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let draft_id = Id::unique(("edit.cont.null_p0", session_tag, state.open_generation, state.contingency_null_p0_as_percent));
    let mut updated = None;
    form.ui.horizontal(|ui| {
        let mut row = FormCtx::modal(ui, form.tokens, form.meta);
        updated = row.f64_input_validated(
            ValidatedF64Spec {
                widget_id: "edit.cont.null_p0.input",
                draft_id,
                label,
                width_pt: 110.0,
                height_pt: 24.0,
                current_value: display_val,
                bounds,
            },
            locale_preset,
            &mut state.numeric_field_errors,
        );
    });
    if let Some(val) = updated {
        let p0 = if state.contingency_null_p0_as_percent { val / 100.0 } else { val };
        if p0.is_finite() && p0 > 0.0 && p0 < 1.0 {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Contingency(cg) = kind {
                    cg.null_proportion = Some(p0);
                }
            });
        }
    }
    if let Some(err) = state.numeric_field_errors.get("edit.cont.null_p0.input") {
        let resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
        form.record_visible(&resp, FrameInspectEntryInput::new("edit.cont.null_p0.input.error", "alert", err));
    } else {
        form.ui.label(
            egui::RichText::new(format!(
                "Testing H\u{2080}: p = {} ({}%)",
                format_localized_draft_f64(eff_p0, locale_preset),
                format_localized_draft_f64(eff_p0 * 100.0, locale_preset),
            ))
            .small()
            .color(form.tokens.text_muted),
        );
    }
}

fn render_gof_expected_section(
    form: &mut FormCtx<'_>,
    spec: &AnalysisSpec,
    c: &curvebook_doc::ContingencySpec,
    pow: &curvebook_doc::PartsOfWholeTable,
    locale_preset: &LocalePreset,
    state: &mut super::StatsModalsEguiState,
    intents: &mut PendingUiIntents,
) {
    let series_idx = spec.selected_data_sets.first().copied().unwrap_or(0);
    let Ok(slices) = pow.fractions_for_series(series_idx) else {
        return;
    };
    let k = slices.len();
    if k < 2 {
        return;
    }
    let observed_total: f64 = slices.iter().map(|s| s.value).filter(|v| v.is_finite() && *v >= 0.0).sum();
    let active_mode =
        c.expected_input_mode.unwrap_or(if c.expected_proportions.is_some() { ExpectedInputMode::Proportions } else { ExpectedInputMode::Equal });

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Expected Distribution (Goodness of Fit)",
        "Choose equal proportions (1/k), explicit positive proportions/percentages, or positive expected counts for each category.",
    );
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let mode_draft_key = |m: ExpectedInputMode| Id::unique(("edit.cont.gof.mode_draft", session_tag, state.open_generation, m));
    // Persist the active mode's current vector before switching so toggling modes keeps drafts until dialog close.
    if active_mode != ExpectedInputMode::Equal
        && let Some(vals) = c.expected_proportions.as_ref().filter(|v| v.len() == k)
    {
        form.ui.data_mut(|d| d.insert_temp(mode_draft_key(active_mode), vals.clone()));
    }
    if let Some(new_mode) = form.segmented_row([
        SegmentItem::new("edit.cont.gof.mode.equal", "Equal (1/k)", ExpectedInputMode::Equal, active_mode == ExpectedInputMode::Equal),
        SegmentItem::new(
            "edit.cont.gof.mode.proportions",
            "Proportions / %",
            ExpectedInputMode::Proportions,
            active_mode == ExpectedInputMode::Proportions,
        ),
        SegmentItem::new("edit.cont.gof.mode.counts", "Expected counts", ExpectedInputMode::Counts, active_mode == ExpectedInputMode::Counts),
    ]) {
        clear_gof_field_errors(&mut state.numeric_field_errors);
        let saved_for_target = form.ui.data(|d| d.get_temp::<Vec<f64>>(mode_draft_key(new_mode))).filter(|v| v.len() == k);
        let next_props = match new_mode {
            ExpectedInputMode::Equal => None,
            ExpectedInputMode::Proportions => saved_for_target
                .or_else(|| c.expected_proportions.clone().filter(|v| v.len() == k && active_mode == ExpectedInputMode::Proportions))
                .or_else(|| Some(vec![1.0 / (k as f64); k])),
            ExpectedInputMode::Counts => saved_for_target
                .or_else(|| c.expected_proportions.clone().filter(|v| v.len() == k && active_mode == ExpectedInputMode::Counts))
                .or_else(|| {
                    let per = if observed_total > 0.0 { observed_total / (k as f64) } else { 1.0 };
                    Some(vec![per; k])
                }),
        };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Contingency(cg) = kind {
                cg.expected_input_mode = Some(new_mode);
                cg.expected_proportions = next_props;
            }
        });
    }

    if active_mode == ExpectedInputMode::Equal {
        clear_gof_field_errors(&mut state.numeric_field_errors);
        form.ui.label(
            egui::RichText::new(format!(
                "Each of the {k} categories uses equal expected proportion {} (1/{k}).",
                format_localized_draft_f64(1.0 / (k as f64), locale_preset),
            ))
            .small()
            .color(form.tokens.text_muted),
        );
        return;
    }

    let mut current_vals = c.expected_proportions.clone().unwrap_or_else(|| vec![1.0 / (k as f64); k]);
    if current_vals.len() != k {
        state.numeric_field_errors.insert(
            String::from("edit.cont.gof.length"),
            format!("Expected distribution has {} entries, but the table has {k} categories.", current_vals.len()),
        );
        let err = state.numeric_field_errors.get("edit.cont.gof.length").cloned().unwrap_or_default();
        let resp = form.ui.add(egui::Label::new(egui::RichText::new(&err).small().color(form.tokens.error)).wrap().selectable(true));
        form.record_visible(&resp, FrameInspectEntryInput::new("edit.cont.gof.length.error", "alert", &err));
        let reset_btn = form.ui.button("Reset to equal");
        form.record_visible(&reset_btn, FrameInspectEntryInput::new("edit.cont.gof.reset_equal", "button", "Reset to equal"));
        if reset_btn.clicked() {
            clear_gof_field_errors(&mut state.numeric_field_errors);
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Contingency(cg) = kind {
                    cg.expected_input_mode = Some(ExpectedInputMode::Equal);
                    cg.expected_proportions = None;
                }
            });
        }
        return;
    }
    state.numeric_field_errors.remove("edit.cont.gof.length");
    let mut changed_idx: Option<(usize, f64)> = None;
    for (i, slice) in slices.iter().enumerate() {
        let cat_label = if slice.label.trim().is_empty() { format!("Category {}", i + 1) } else { slice.label.clone() };
        let wid = format!("edit.cont.gof.expected.{i}");
        let draft_id = Id::unique(("edit.cont.gof.expected", session_tag, state.open_generation, active_mode, i));
        let mut updated = None;
        form.ui.horizontal(|ui| {
            let mut row = FormCtx::modal(ui, form.tokens, form.meta);
            let field_label = format!("{cat_label} (obs {})", format_localized_draft_f64(slice.value, locale_preset));
            updated = row.f64_input_validated(
                ValidatedF64Spec {
                    widget_id: &wid,
                    draft_id,
                    label: &field_label,
                    width_pt: 96.0,
                    height_pt: 24.0,
                    current_value: current_vals[i],
                    bounds: NumericBounds::StrictlyPositive,
                },
                locale_preset,
                &mut state.numeric_field_errors,
            );
        });
        if let Some(val) = updated {
            changed_idx = Some((i, val));
        }
        if let Some(err) = state.numeric_field_errors.get(&wid) {
            let resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&resp, FrameInspectEntryInput::new(&format!("{wid}.error"), "alert", err));
        }
    }
    if let Some((i, val)) = changed_idx {
        current_vals[i] = val;
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Contingency(cg) = kind {
                cg.expected_input_mode = Some(active_mode);
                cg.expected_proportions = Some(current_vals.clone());
            }
        });
    }

    let entered_sum: f64 = current_vals.iter().sum();
    let sum_note = match active_mode {
        ExpectedInputMode::Counts => format!(
            "Sum of entered expected counts: {} (observed N = {}; entered counts retained in reporting).",
            format_localized_draft_f64(entered_sum, locale_preset),
            format_localized_draft_f64(observed_total, locale_preset),
        ),
        _ => {
            format!("Sum of entered weights: {} (normalized to 1 for the chi-square test).", format_localized_draft_f64(entered_sum, locale_preset),)
        }
    };
    let sum_resp = form.ui.label(egui::RichText::new(&sum_note).small().color(form.tokens.text_muted));
    form.record_visible(&sum_resp, FrameInspectEntryInput::new("edit.cont.gof.sum", "status", &sum_note));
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
        "Choose the binomial confidence interval method (e.g., Wilson score or Clopper-Pearson) for each proportion.",
    );
    if let Some(ci) = form.radio_grid(
        [
            RadioItem::new("edit.fraction_total.ci.none", tr(locale, "fraction_total.ci.none"), ProportionCiMethod::None),
            {
                let item = RadioItem::new("edit.fraction_total.ci.wilson", tr(locale, "fraction_total.ci.wilson"), ProportionCiMethod::Wilson);
                match proportion_ci_definition(locale, ProportionCiMethod::Wilson) {
                    Some(def) => item.with_definition(def),
                    None => item,
                }
            },
            {
                let item = RadioItem::new(
                    "edit.fraction_total.ci.clopper_pearson",
                    tr(locale, "fraction_total.ci.clopper_pearson"),
                    ProportionCiMethod::ClopperPearson,
                );
                match proportion_ci_definition(locale, ProportionCiMethod::ClopperPearson) {
                    Some(def) => item.with_definition(def),
                    None => item,
                }
            },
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::UiIntent;
    use curvebook_doc::{Cell, PartsOfWholeTable, SheetId};

    fn gof_spec(mode: Option<ExpectedInputMode>, props: Option<Vec<f64>>) -> AnalysisSpec {
        AnalysisSpec::new(
            SheetId::new("res-gof"),
            SheetId::new("pow-1"),
            AnalysisKind::Contingency(curvebook_doc::ContingencySpec {
                expected_input_mode: mode,
                expected_proportions: props,
                ..Default::default()
            }),
        )
        .expect("spec")
    }

    fn pow_table() -> PartsOfWholeTable {
        let mut pow = PartsOfWholeTable::new(1, 3).expect("pow");
        pow.slice_labels = vec![String::from("A"), String::from("B"), String::from("C")];
        pow.data_sets[0].title = String::from("Observed");
        pow.data_sets[0].cells = vec![vec![Cell::number(10.0)], vec![Cell::number(20.0)], vec![Cell::number(30.0)]].into();
        pow
    }

    #[test]
    fn gof_preserves_per_mode_drafts_and_offers_reset_on_length_mismatch() {
        let pow = pow_table();
        let preset = LocalePreset::default();
        let tokens = Tokens::default();
        let ctx = egui::Context::default();
        let mut state =
            super::super::StatsModalsEguiState { open_session_sheet_id: Some(String::from("res-gof")), open_generation: 1, ..Default::default() };
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };

        let render_once =
            |spec: &AnalysisSpec, st: &mut super::super::StatsModalsEguiState, click_wid: Option<&str>| -> (FrameInspectMeta, PendingUiIntents) {
                let mut meta = FrameInspectMeta::default();
                let mut intents = PendingUiIntents::default();
                let AnalysisKind::Contingency(ref c) = spec.kind else { panic!("expected contingency") };
                let mut out = ctx.run_ui(raw(), |ui| {
                    let mut form = FormCtx::modal(ui, &tokens, &mut meta);
                    render_gof_expected_section(&mut form, spec, c, &pow, &preset, st, &mut intents);
                });
                out.textures_delta.clear();
                if let Some(wid) = click_wid {
                    let pos = meta.find_by_widget_id(wid).expect(wid).clipped_rect.center();
                    for pressed in [true, false] {
                        let mut input = raw();
                        input.events.push(egui::Event::PointerMoved(pos));
                        input.events.push(egui::Event::PointerButton {
                            pos,
                            button: egui::PointerButton::Primary,
                            pressed,
                            modifiers: egui::Modifiers::NONE,
                        });
                        let mut m2 = FrameInspectMeta::default();
                        let mut out_c = ctx.run_ui(input, |ui| {
                            let mut form = FormCtx::modal(ui, &tokens, &mut m2);
                            render_gof_expected_section(&mut form, spec, c, &pow, &preset, st, &mut intents);
                        });
                        out_c.textures_delta.clear();
                    }
                }
                (meta, intents)
            };

        // Enter Proportions draft [0.2, 0.3, 0.5], switch to Equal, then switch back to Proportions.
        let s_prop = gof_spec(Some(ExpectedInputMode::Proportions), Some(vec![0.2, 0.3, 0.5]));
        let _ = render_once(&s_prop, &mut state, Some("edit.cont.gof.mode.equal"));
        let s_eq = gof_spec(Some(ExpectedInputMode::Equal), None);
        let (_, intents_back) = render_once(&s_eq, &mut state, Some("edit.cont.gof.mode.proportions"));
        let restored = intents_back
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
                _ => None,
            })
            .expect("SetEditParamsDraft switching back to Proportions");
        let AnalysisKind::Contingency(rc) = restored.kind else { panic!("expected contingency") };
        assert_eq!(rc.expected_proportions, Some(vec![0.2, 0.3, 0.5]));

        // Length mismatch exposes Reset to equal button which recovers to Equal/None.
        let s_bad = gof_spec(Some(ExpectedInputMode::Proportions), Some(vec![0.5, 0.5]));
        let (meta_bad, intents_reset) = render_once(&s_bad, &mut state, Some("edit.cont.gof.reset_equal"));
        assert!(meta_bad.find_by_widget_id("edit.cont.gof.length.error").is_some());
        let recovered = intents_reset
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
                _ => None,
            })
            .expect("SetEditParamsDraft on Reset to equal");
        let AnalysisKind::Contingency(rec) = recovered.kind else { panic!("expected contingency") };
        assert_eq!(rec.expected_input_mode, Some(ExpectedInputMode::Equal));
        assert_eq!(rec.expected_proportions, None);
    }
}
