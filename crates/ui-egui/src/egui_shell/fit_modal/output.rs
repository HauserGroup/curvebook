//! `[Output]` tab and confidence-interval hover help for the `Nonlinear Curve Fitting` modal.

use curvebook_doc::{FitFlagRules, FitMethod, IdentifiabilityMode, NonlinearFitSpec, PValueFormat};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r9_pvalue_precision_spinner};

use super::super::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec};
use super::super::{FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};
use super::helpers::{edit_fit_draft, resolve_parameter_names, sync_summary_parameter_for_fit};
use super::{FitModalEguiState, FitTabCtx};

/// Confidence-interval and curve-band choices on the Output tab of the Nonlinear Curve Fitting modal (`R10.49`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum FitCiChoice {
    ProfileLikelihood,
    SymmetricWald,
    Confidence90,
    Confidence95,
    Confidence99,
    ConfidenceBands,
    PredictionBands,
}

impl FitCiChoice {
    /// Every confidence-interval and band choice on the Output tab.
    pub const ALL: [Self; 7] = [
        Self::ProfileLikelihood,
        Self::SymmetricWald,
        Self::Confidence90,
        Self::Confidence95,
        Self::Confidence99,
        Self::ConfidenceBands,
        Self::PredictionBands,
    ];

    /// Widget ID rendered for this choice in [`super::render_fit_modal`].
    #[must_use]
    pub const fn widget_id(self) -> &'static str {
        match self {
            Self::ProfileLikelihood => "fit.ci.profile",
            Self::SymmetricWald => "fit.ci.wald",
            Self::Confidence90 => "fit.conf.90",
            Self::Confidence95 => "fit.conf.95",
            Self::Confidence99 => "fit.conf.99",
            Self::ConfidenceBands => "fit.out.conf_bands",
            Self::PredictionBands => "fit.out.pred_bands",
        }
    }
}

/// Concise, localized one-line hover help explaining each confidence-interval and curve-band choice (`R10.49`).
#[must_use]
pub fn fit_ci_hover_help(locale: &str, choice: FitCiChoice) -> &'static str {
    match choice {
        FitCiChoice::ProfileLikelihood => tr(locale, "fit.ci.help.profile"),
        FitCiChoice::SymmetricWald => tr(locale, "fit.ci.help.wald"),
        FitCiChoice::Confidence90 => tr(locale, "fit.conf.help.90"),
        FitCiChoice::Confidence95 => tr(locale, "fit.conf.help.95"),
        FitCiChoice::Confidence99 => tr(locale, "fit.conf.help.99"),
        FitCiChoice::ConfidenceBands => tr(locale, "fit.out.help.conf_bands"),
        FitCiChoice::PredictionBands => tr(locale, "fit.out.help.pred_bands"),
    }
}

#[derive(Clone, Copy)]
enum OutputToggle {
    ConfBands,
    PredBands,
    Interp,
    Normality,
    ResidualsTab,
}

#[derive(Clone, Copy)]
enum FlagToggle {
    ShowSe,
    FlagsEnable,
    CreateSummaryGraph,
    CovTab,
}

/// Count how many controls inside `fit_modal`'s `Output › Advanced` disclosure differ from defaults.
#[must_use]
pub(super) fn count_output_advanced_modifications(spec: &curvebook_doc::AnalysisSpec, nl: &NonlinearFitSpec) -> usize {
    let mut count = 0;
    if nl.flag_r_squared_below.is_some() {
        count += 1;
    }
    if nl.effective_identifiability_mode().is_some() {
        count += 1;
    }
    if nl.show_standard_errors.is_some() {
        count += 1;
    }
    if nl.fit_flag_rules.as_ref().is_some_and(FitFlagRules::has_any_rule) {
        count += 1;
    }
    if nl.create_summary_graph {
        count += 1;
    }
    if nl.emit_covariance_tab {
        count += 1;
    }
    if nl.output_significant_digits.is_some() {
        count += 1;
    }
    if !matches!(spec.p_value_format, PValueFormat::FourDecimal) {
        count += 1;
    }
    if spec.show_significance_stars {
        count += 1;
    }
    count
}

pub(super) fn render_fit_output_tab(
    ui: &mut Ui,
    tab_ctx: &FitTabCtx<'_>,
    locale: &str,
    state: &mut FitModalEguiState,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let spec = tab_ctx.spec;
    let nl = tab_ctx.nl;
    let m = tokens.metrics;
    let is_robust_cauchy = nl.method == FitMethod::RobustCauchy;
    let robust_ci_en = if is_robust_cauchy {
        ControlEnablement::disabled(
            "Robust (Cauchy) regression does not compute parametric confidence intervals; switch to Least Squares or ROUT on the Weight tab.",
        )
    } else {
        ControlEnablement::enabled()
    };
    let robust_bands_en = if is_robust_cauchy {
        ControlEnablement::disabled(
            "Robust (Cauchy) regression does not compute parametric confidence or prediction bands; switch to Least Squares or ROUT on the Weight tab.",
        )
    } else {
        ControlEnablement::enabled()
    };
    super::super::ui_kit::settings_card(ui, tokens, Some("Confidence Intervals & Curve Bands"), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        if let Some(use_profile) = form.radio_grid(
            [
                RadioItem::new("fit.ci.profile", "Profile-likelihood asymmetrical CIs (recommended)", true)
                    .with_enablement(robust_ci_en.clone())
                    .with_tooltip(fit_ci_hover_help(locale, FitCiChoice::ProfileLikelihood)),
                RadioItem::new("fit.ci.wald", "Symmetric Wald-t intervals", false)
                    .with_enablement(robust_ci_en)
                    .with_tooltip(fit_ci_hover_help(locale, FitCiChoice::SymmetricWald)),
            ],
            |&v| nl.profile_likelihood_ci == v,
        ) {
            edit_fit_draft(spec, intents, |fit| fit.profile_likelihood_ci = use_profile);
        }

        let conf_out = super::super::ui_kit::render_confidence_level_control(
            &mut form,
            &super::super::ui_kit::ConfidenceLevelControlSpec {
                prefix: "fit.conf",
                session_seq: state.last_open_session_seq,
                current: spec.confidence_level,
                decimal_separator: tab_ctx.locale_preset.decimal_separator,
                preset_labels: ["90% CI", "95% CI", "99% CI"],
                preset_tooltips: [
                    Some(fit_ci_hover_help(locale, FitCiChoice::Confidence90)),
                    Some(fit_ci_hover_help(locale, FitCiChoice::Confidence95)),
                    Some(fit_ci_hover_help(locale, FitCiChoice::Confidence99)),
                ],
            },
        );
        state.confidence_error = conf_out.error;
        if let Some(level) = conf_out.chosen {
            intents.push(UiIntent::SetEditParamsConfidence { level });
        }
    });

    ui.add_space(m.space_md);
    let ci_pct = spec.confidence_level.percent();
    let ci_pct_label = curvebook_ui_kit::format_confidence_percent(ci_pct, tab_ctx.locale_preset.decimal_separator);
    let conf_bands_label = format!("Plot {ci_pct_label}% confidence bands");
    let pred_bands_label = format!("Plot {ci_pct_label}% prediction bands");
    super::super::ui_kit::settings_card(ui, tokens, Some("Diagnostics, Interpolation & Output Tabs"), |ui| {
        let mut form = FormCtx::modal(ui, tokens, meta);
        form.check_list(
            [
                CheckItem::new("fit.out.conf_bands", &conf_bands_label, nl.confidence_bands, OutputToggle::ConfBands)
                    .with_enablement(robust_bands_en.clone())
                    .with_tooltip(fit_ci_hover_help(locale, FitCiChoice::ConfidenceBands)),
                CheckItem::new("fit.out.pred_bands", &pred_bands_label, nl.prediction_bands, OutputToggle::PredBands)
                    .with_enablement(robust_bands_en)
                    .with_tooltip(fit_ci_hover_help(locale, FitCiChoice::PredictionBands)),
                CheckItem::new("fit.out.interp", "Interpolate unknowns from standard curve", nl.interpolate_unknowns, OutputToggle::Interp),
                CheckItem::new("fit.out.normality", "Test normality of residuals", nl.normality_of_residuals, OutputToggle::Normality)
                    .with_tooltip("Run normality tests on fit residuals (the runs test is always reported)."),
                CheckItem::new("fit.out.residuals_tab", "Emit Residuals diagnostics tab", nl.emit_residuals_tab, OutputToggle::ResidualsTab),
            ],
            |toggle| {
                edit_fit_draft(spec, intents, |fit| match toggle {
                    OutputToggle::ConfBands => fit.confidence_bands = !nl.confidence_bands,
                    OutputToggle::PredBands => fit.prediction_bands = !nl.prediction_bands,
                    OutputToggle::Interp => fit.interpolate_unknowns = !nl.interpolate_unknowns,
                    OutputToggle::Normality => fit.normality_of_residuals = !nl.normality_of_residuals,
                    OutputToggle::ResidualsTab => fit.emit_residuals_tab = !nl.emit_residuals_tab,
                });
            },
        );
    });

    ui.add_space(m.space_md);
    let adv_modified = count_output_advanced_modifications(spec, nl);
    {
        let mut form = FormCtx::modal(ui, tokens, meta);
        if form.modal_disclosure_with_tooltip(
            "fit.output.advanced_toggle",
            tr(locale, "inspector.advanced"),
            state.output_advanced_open,
            adv_modified,
            "Configure R² flagging threshold, parameter identifiability checks, and p-value display formatting.",
        ) {
            state.output_advanced_open = !state.output_advanced_open;
        }
    }
    if state.output_advanced_open {
        ui.add_space(m.space_xs);
        super::super::ui_kit::settings_card(ui, tokens, None, |ui| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            render_fit_identifiability_and_flags_controls(&mut form, spec, nl, locale, state, intents);

            form.disclosure_subgroup_title(
                "P-Value Display Formatting",
                Some("Control how comparison p-values are rounded and formatted in fit result tables."),
                false,
            );
            if let Some(slug) = form.segmented_row([
                SegmentItem::new("fit.out.pval.four_decimal", "0.0001", "four_decimal", matches!(spec.p_value_format, PValueFormat::FourDecimal)),
                SegmentItem::new("fit.out.pval.apa", "APA", "apa", matches!(spec.p_value_format, PValueFormat::Apa)),
                SegmentItem::new("fit.out.pval.nejm", "NEJM", "nejm", matches!(spec.p_value_format, PValueFormat::Nejm)),
                SegmentItem::new("fit.out.pval.custom", "Custom", "custom", matches!(spec.p_value_format, PValueFormat::Custom { .. })),
            ]) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetPValueFormat { slug: slug.to_owned() }));
            }
            let digits = match spec.p_value_format {
                PValueFormat::FourDecimal => 4,
                PValueFormat::Apa | PValueFormat::Nejm => 3,
                PValueFormat::Custom { decimals, .. } => decimals,
            };
            let r9_en = r9_pvalue_precision_spinner(&spec.p_value_format);
            let step = form.stepper_row(
                StepperRowSpec::new("fit.out.pvalue.digits", "Custom P-Value Decimal Digits", &digits.to_string()).with_enablement(r9_en),
            );
            if step < 0 {
                intents.push(UiIntent::StatParams(StatParamsIntent::StepPValueDigits { delta: -1 }));
            } else if step > 0 {
                intents.push(UiIntent::StatParams(StatParamsIntent::StepPValueDigits { delta: 1 }));
            }
            form.ui.add_space(m.space_xs);
            if form.modal_checkbox(
                "fit.out.pval.show_stars",
                "Show significance stars (* / ns)",
                spec.show_significance_stars,
                &crate::ControlEnablement::enabled(),
            ) {
                intents.push(UiIntent::StatParams(StatParamsIntent::SetShowSignificanceStars { show: !spec.show_significance_stars }));
            }
        });
    }
}

fn render_fit_identifiability_and_flags_controls(
    form: &mut FormCtx<'_>,
    spec: &curvebook_doc::AnalysisSpec,
    nl: &NonlinearFitSpec,
    locale: &str,
    state: &mut FitModalEguiState,
    intents: &mut PendingUiIntents,
) {
    form.disclosure_subgroup_title(
        tr(locale, "fit.ident.heading"),
        Some("Detect poorly constrained or redundant parameters whose confidence intervals are unreliably wide (ambiguous fits)."),
        true,
    );
    form.modal_textbox_row(
        intents,
        crate::egui_shell::form_ctx::ModalTextboxSpec {
            widget_id: "fit.diagnostics.r2.input",
            label: "Flag R² Below Threshold (0..1)",
            hint: "e.g. 0.90",
            width: 96.0,
        },
        &mut state.r2_threshold_draft,
    );
    form.ui.add_space(form.tokens.metrics.space_xs);
    let eff_ident = nl.effective_identifiability_mode();
    if let Some(mode) = form.segmented_row([
        SegmentItem::new("fit.ident.off", tr(locale, "fit.ident.off"), None, eff_ident.is_none()),
        SegmentItem::new(
            "fit.ident.unstable",
            tr(locale, "fit.ident.unstable"),
            Some(IdentifiabilityMode::IdentifyUnstableParameters),
            eff_ident == Some(IdentifiabilityMode::IdentifyUnstableParameters),
        ),
        SegmentItem::new(
            "fit.ident.ambiguous",
            tr(locale, "fit.ident.ambiguous"),
            Some(IdentifiabilityMode::IdentifyAmbiguousFits),
            eff_ident == Some(IdentifiabilityMode::IdentifyAmbiguousFits),
        ),
        SegmentItem::new(
            "fit.ident.report_all",
            tr(locale, "fit.ident.report_all"),
            Some(IdentifiabilityMode::ReportAll),
            eff_ident == Some(IdentifiabilityMode::ReportAll),
        ),
    ]) {
        edit_fit_draft(spec, intents, |fit| {
            fit.identifiability_mode = mode;
            fit.identify_unstable_parameters = mode == Some(IdentifiabilityMode::IdentifyUnstableParameters);
        });
    }

    form.disclosure_subgroup_title(
        "Diagnostics Tables & Output Precision",
        Some("Emit covariance matrices, standard errors, automated quality flags, summary parameter graphs, and significant-digit overrides."),
        false,
    );
    let flags_enabled = nl.fit_flag_rules.as_ref().is_some_and(FitFlagRules::has_any_rule);
    form.check_list(
        [
            CheckItem::new("fit.out.cov_tab", "Emit Parameter Covariance Matrix tab", nl.emit_covariance_tab, FlagToggle::CovTab),
            CheckItem::new("fit.out.show_se", tr(locale, "fit.out.show_se"), nl.should_show_standard_errors(), FlagToggle::ShowSe),
            CheckItem::new("fit.flags.enable", tr(locale, "fit.flags.enable"), flags_enabled, FlagToggle::FlagsEnable),
            CheckItem::new(
                "fit.out.create_summary_graph",
                tr(locale, "fit.out.create_summary_graph"),
                nl.create_summary_graph,
                FlagToggle::CreateSummaryGraph,
            ),
        ],
        |toggle| {
            edit_fit_draft(spec, intents, |fit| match toggle {
                FlagToggle::CovTab => fit.emit_covariance_tab = !nl.emit_covariance_tab,
                FlagToggle::ShowSe => fit.show_standard_errors = Some(!nl.should_show_standard_errors()),
                FlagToggle::FlagsEnable => {
                    if flags_enabled {
                        state.remembered_fit_flag_rules = nl.fit_flag_rules.clone();
                        fit.fit_flag_rules = None;
                    } else {
                        fit.fit_flag_rules = Some(state.remembered_fit_flag_rules.clone().unwrap_or_else(|| FitFlagRules {
                            min_r_squared: fit.flag_r_squared_below.or(Some(0.8)),
                            min_observations: Some(4),
                            max_dependency: Some(0.999),
                            min_normality_p: Some(0.05),
                            min_runs_or_lof_p: Some(0.05),
                            max_rout_outliers: Some(3),
                            exclude_flagged_from_summary: false,
                        }));
                    }
                }
                FlagToggle::CreateSummaryGraph => {
                    fit.create_summary_graph = !nl.create_summary_graph;
                    sync_summary_parameter_for_fit(fit, &state.dsl_compile_cache);
                }
            });
        },
    );
    if nl.create_summary_graph {
        let summary_params = resolve_parameter_names(nl, &state.dsl_compile_cache);
        if !summary_params.is_empty() {
            let active_summary_param = nl
                .summary_parameter
                .as_deref()
                .filter(|p| summary_params.iter().any(|cand| cand == p))
                .or_else(|| summary_params.first().map(String::as_str));
            form.ui.add_space(form.tokens.metrics.space_xs);
            form.ui.label(egui::RichText::new("Summary Parameter:").size(form.tokens.metrics.font_ui_body_pt).color(form.tokens.text_muted));
            if let Some(chosen_param) = form.segmented_row(summary_params.iter().map(|param| {
                SegmentItem::new(
                    format!("fit.out.summary_param.{param}"),
                    param.as_str(),
                    param.clone(),
                    active_summary_param == Some(param.as_str()),
                )
            })) {
                edit_fit_draft(spec, intents, |fit| fit.summary_parameter = Some(chosen_param));
            }
        }
    }
    form.ui.add_space(form.tokens.metrics.space_xs);
    let sig_display = nl.output_significant_digits.map_or_else(|| String::from("Auto"), |d| d.to_string());
    let sig_step = form.stepper_row(StepperRowSpec::new("fit.out.sig_figs", tr(locale, "fit.out.sig_figs"), &sig_display));
    if sig_step != 0 {
        edit_fit_draft(spec, intents, |fit| {
            let cur = fit.output_significant_digits.unwrap_or(4) as i16;
            let updated = (cur + sig_step as i16).clamp_or_lo(1, 15) as u8;
            fit.output_significant_digits = Some(updated);
        });
    }
}
