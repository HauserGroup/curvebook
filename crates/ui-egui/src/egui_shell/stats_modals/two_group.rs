//! Two-group comparison design controls (`TwoGroupComparison`).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BayesFactorSpec, BootstrapCiMethod, BootstrapCiSpec, EquivalenceBoundsUnit, EquivalenceSpec, TableArchetype,
    TwoGroupMethod, TwoGroupSpec,
};
use egui::{Id, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::grid_view::{localize_decimal_str, parse_localized_number_input};
use crate::i18n::{LocalePreset, normalize_locale, tr};
use crate::modal_predicates::{
    ControlEnablement, r2_assume_gaussian_allowed, r2_two_group_lognormal_allowed, r4_two_group_bayes_factor, r4_two_group_graph_differences,
    r4_two_group_nonparametric_options, r4_two_group_welch_correction,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, NumericBounds, NumericFieldSpec, RadioItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{PendingUiIntents, UiIntent};

use super::StatsModalsEguiState;
use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};
pub(super) use super::two_group_robust::is_specialist_two_group_method;
use super::two_group_robust::{
    TWO_GROUP_TRIM_ERR_KEY, alternative_selector_labels, render_one_sample_multiplicity_controls, render_yuen_and_shift_controls,
    specialist_two_group_method_label,
};
use super::{TwoGroupOptionTerm, two_group_method_definition, two_group_option_definition};

const TWO_GROUP_HYP_ERR_KEY: &str = "edit.two_group.hypothetical";
const TWO_GROUP_BM_COUNT_ERR_KEY: &str = "edit.tg.bm_permutation_count";
const TWO_GROUP_BM_SEED_ERR_KEY: &str = "edit.tg.bm_permutation_seed";
const TWO_GROUP_TOST_LOWER_ERR_KEY: &str = "edit.tg.tost_lower";
const TWO_GROUP_TOST_UPPER_ERR_KEY: &str = "edit.tg.tost_upper";
const TWO_GROUP_TOST_ORDER_ERR_KEY: &str = "edit.tg.tost_order";
const TWO_GROUP_BF_SCALE_ERR_KEY: &str = "edit.tg.bf_prior_scale";
const BM_MIN_PERMS: u32 = curvebook_stats::two_group::BRUNNER_MUNZEL_MIN_PERMUTATIONS;
const BM_MAX_PERMS: u32 = curvebook_stats::two_group::BRUNNER_MUNZEL_MAX_PERMUTATIONS;
const BM_DEFAULT_PERMS: u32 = 10_000;

fn clear_tost_errors(state: &mut StatsModalsEguiState) {
    state.numeric_field_errors.remove(TWO_GROUP_TOST_LOWER_ERR_KEY);
    state.numeric_field_errors.remove(TWO_GROUP_TOST_UPPER_ERR_KEY);
    state.numeric_field_errors.remove(TWO_GROUP_TOST_ORDER_ERR_KEY);
}

fn edit_two_group(spec: &AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut TwoGroupSpec)) {
    edit_analysis_draft(spec, intents, |kind| {
        if let AnalysisKind::TwoGroupComparison(tg) = kind {
            mutate(tg);
        }
    });
}

const fn uses_explicit_alternative_selector(method: TwoGroupMethod) -> bool {
    matches!(
        method,
        TwoGroupMethod::BrunnerMunzel
            | TwoGroupMethod::MannWhitneyU
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::UnpairedT
            | TwoGroupMethod::WelchT
            | TwoGroupMethod::PairedT
            | TwoGroupMethod::YuenT
            | TwoGroupMethod::PairedYuenT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::OneSampleT { .. }
            | TwoGroupMethod::OneSampleRatioT { .. }
            | TwoGroupMethod::OneSampleWilcoxon { .. }
    )
}

/// Count how many specialist inference controls inside `two_group`'s `Advanced` disclosure differ
/// from their default off state (`I5.6`).
#[must_use]
pub(super) const fn count_two_group_advanced_modifications(t: &TwoGroupSpec) -> usize {
    (t.equivalence.is_some() as usize) + (t.bayes_factor.is_some() as usize) + (t.bootstrap_ci.is_some() as usize)
}

fn apply_two_group_method_selection(
    state: &mut StatsModalsEguiState,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
    method: TwoGroupMethod,
    intents: &mut PendingUiIntents,
) {
    state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
    if !curvebook_stats::two_group::two_group_method_supports_tost(method) {
        clear_tost_errors(state);
    }
    if !curvebook_stats::two_group::two_group_method_supports_jzs_bayes_factor(method) {
        state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
    }
    if !curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(method) {
        clear_bootstrap_ci_errors(state, "edit.tg");
    }
    if !matches!(method, TwoGroupMethod::YuenT | TwoGroupMethod::PairedYuenT) {
        state.numeric_field_errors.remove(TWO_GROUP_TRIM_ERR_KEY);
    }
    let default_multi_col_holm = ep.pending_create && method.is_one_sample() && spec.selected_data_sets.len() >= 2;
    let alpha = spec.confidence_level.alpha();
    edit_two_group(spec, intents, |tg| {
        let was_bm = tg.method == TwoGroupMethod::BrunnerMunzel;
        tg.method = method;
        crate::modal_predicates::sanitize_two_group_method_options(tg);
        if default_multi_col_holm && tg.multiplicity.method == curvebook_doc::MultiplicityMethod::None {
            tg.multiplicity = curvebook_doc::MultiplicitySpec::holm_default();
            tg.multiplicity.threshold = alpha;
        }
        if !uses_explicit_alternative_selector(tg.method) || (was_bm != (tg.method == TwoGroupMethod::BrunnerMunzel)) {
            tg.alternative = None;
        }
    });
}

fn render_two_group_design_and_methods_card(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    locale: &str,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let m = tokens.metrics;
    let assume_en = r2_assume_gaussian_allowed(doc, spec.source_sheet_id.as_ref());
    let paired_en = state.predicate_cache.paired_or_matched_allowed(app.mutation_seq(), doc, spec.source_sheet_id.as_ref(), &spec.selected_data_sets);
    let lognormal_en = r2_two_group_lognormal_allowed(doc, spec.source_sheet_id.as_ref());
    let unpaired_nonparam_en = assume_en.clone();
    let paired_nonparam_en = if !assume_en.enabled { assume_en.clone() } else { paired_en.clone() };
    let cur_hyp = match t.method {
        TwoGroupMethod::OneSampleT { hypothetical }
        | TwoGroupMethod::OneSampleWilcoxon { hypothetical }
        | TwoGroupMethod::OneSampleRatioT { hypothetical } => hypothetical,
        _ => 0.0,
    };
    let cur_ratio_hyp = match t.method {
        TwoGroupMethod::OneSampleRatioT { hypothetical } => hypothetical,
        TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleWilcoxon { hypothetical }
            if hypothetical.is_finite() && hypothetical > 0.0 =>
        {
            hypothetical
        }
        _ => 1.0,
    };

    let mut form = FormCtx::modal(ui, tokens, meta);
    form.check_list(
        [
            CheckItem::new("edit.assume_gaussian", "Assume Gaussian distribution", ep.assume_gaussian, "edit.assume_gaussian")
                .with_enablement(assume_en),
            CheckItem::new("edit.paired_or_matched", "Paired / Matched design", ep.paired_or_matched, "edit.paired_or_matched")
                .with_enablement(paired_en.clone()),
        ],
        |wid| intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
    );
    form.ui.add_space(m.space_xs);
    form.section_title_with_tooltip(
        "Test Method",
        "Recommended Welch's t-test and common parametric or rank-based two-group comparisons; specialist lognormal, ratio, and distribution tests live under More methods.",
    );

    if let Some(method) = form.radio_grid(
        [
            RadioItem::new("edit.tg.welch_t", "Welch's t", TwoGroupMethod::WelchT)
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::WelchT)),
            RadioItem::new("edit.tg.unpaired_t", tr(locale, "two_group.method.unpaired_student_equal_var"), TwoGroupMethod::UnpairedT)
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::UnpairedT)),
            RadioItem::new("edit.tg.paired_t", "Paired Student t", TwoGroupMethod::PairedT)
                .with_enablement(paired_en.clone())
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::PairedT)),
            RadioItem::new("edit.tg.mann_whitney", "Mann\u{2013}Whitney U", TwoGroupMethod::MannWhitneyU)
                .with_enablement(unpaired_nonparam_en.clone())
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::MannWhitneyU)),
            RadioItem::new("edit.tg.wilcoxon", "Wilcoxon signed-rank", TwoGroupMethod::WilcoxonSignedRank)
                .with_enablement(paired_nonparam_en.clone())
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::WilcoxonSignedRank)),
            RadioItem::new("edit.tg.one_sample_t", "One-sample t", TwoGroupMethod::OneSampleT { hypothetical: cur_hyp })
                .with_definition(two_group_method_definition(locale, TwoGroupMethod::OneSampleT { hypothetical: cur_hyp })),
        ],
        |cand| std::mem::discriminant(&t.method) == std::mem::discriminant(cand),
    ) {
        apply_two_group_method_selection(state, ep, spec, method, intents);
    }

    let active_specialist = specialist_two_group_method_label(locale, t.method);
    if form.modal_method_disclosure_with_tooltip(
        "edit.tg.more_methods_toggle",
        tr(locale, "stat_params.post_hoc.more_methods"),
        state.two_group_more_methods_open,
        active_specialist,
        "Show lognormal/ratio t-tests and specialist nonparametric rank or distribution comparisons.",
    ) {
        state.two_group_more_methods_open = !state.two_group_more_methods_open;
    }
    if state.two_group_more_methods_open {
        let card_tokens = form.tokens;
        let card_meta = &mut *form.meta;
        crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
            let mut sub = FormCtx::modal(ui, card_tokens, card_meta);
            sub.disclosure_subgroup_title(
                "Lognormal & Ratio Tests",
                Some("Analyze strictly positive fold-change or geometric-mean data on the logarithmic scale."),
                true,
            );
            if let Some(method) = sub.radio_grid(
                [
                    RadioItem::new("edit.tg.lognormal_welch", tr(locale, "two_group.method.lognormal_welch"), TwoGroupMethod::LognormalWelchT)
                        .with_enablement(lognormal_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::LognormalWelchT)),
                    RadioItem::new("edit.tg.lognormal", "Lognormal t", TwoGroupMethod::LognormalUnpairedT)
                        .with_enablement(lognormal_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::LognormalUnpairedT)),
                    RadioItem::new("edit.tg.ratio_paired", "Ratio paired t", TwoGroupMethod::RatioPairedT)
                        .with_enablement(paired_en)
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::RatioPairedT)),
                    RadioItem::new(
                        "edit.tg.one_sample_ratio_t",
                        tr(locale, "two_group.method.one_sample_ratio_t"),
                        TwoGroupMethod::OneSampleRatioT { hypothetical: cur_ratio_hyp },
                    )
                    .with_enablement(lognormal_en)
                    .with_definition(two_group_method_definition(locale, TwoGroupMethod::OneSampleRatioT { hypothetical: cur_ratio_hyp })),
                ],
                |cand| std::mem::discriminant(&t.method) == std::mem::discriminant(cand),
            ) {
                apply_two_group_method_selection(state, ep, spec, method, intents);
            }

            sub.disclosure_subgroup_title(
                "Robust, Nonparametric & Distribution Tests",
                Some("Trimmed-mean, rank, stochastic-dominance, sign, and quantile-shift comparisons for specialized designs."),
                false,
            );
            if let Some(method) = sub.radio_grid(
                [
                    RadioItem::new("edit.tg.yuen_t", "Yuen's trimmed t", TwoGroupMethod::YuenT)
                        .with_enablement(unpaired_nonparam_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::YuenT)),
                    RadioItem::new("edit.tg.paired_yuen_t", "Paired Yuen trimmed t", TwoGroupMethod::PairedYuenT)
                        .with_enablement(paired_nonparam_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::PairedYuenT)),
                    RadioItem::new("edit.tg.shift_function", "Doksum shift function (deciles)", TwoGroupMethod::ShiftFunction)
                        .with_enablement(unpaired_nonparam_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::ShiftFunction)),
                    RadioItem::new("edit.tg.brunner_munzel", tr(locale, "two_group.method.brunner_munzel"), TwoGroupMethod::BrunnerMunzel)
                        .with_enablement(unpaired_nonparam_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::BrunnerMunzel)),
                    RadioItem::new("edit.tg.one_sample_wilcoxon", "One-sample Wilcoxon", TwoGroupMethod::OneSampleWilcoxon { hypothetical: cur_hyp })
                        .with_enablement(unpaired_nonparam_en.clone())
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::OneSampleWilcoxon { hypothetical: cur_hyp })),
                    RadioItem::new("edit.tg.ks", "Kolmogorov\u{2013}Smirnov", TwoGroupMethod::KolmogorovSmirnov)
                        .with_enablement(unpaired_nonparam_en)
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::KolmogorovSmirnov)),
                    RadioItem::new("edit.tg.sign", "Paired binomial sign", TwoGroupMethod::PairedSignTest)
                        .with_enablement(paired_nonparam_en)
                        .with_definition(two_group_method_definition(locale, TwoGroupMethod::PairedSignTest)),
                ],
                |cand| std::mem::discriminant(&t.method) == std::mem::discriminant(cand),
            ) {
                apply_two_group_method_selection(state, ep, spec, method, intents);
            }
        });
    }

    render_two_group_hypothetical_row(&mut form, app, state, spec, t.method, locale, intents);
    let one_sample_cols = if t.method.is_one_sample() && t.mv_response_column.is_none() { spec.selected_data_sets.len() } else { 0 };
    render_one_sample_multiplicity_controls(&mut form, state, spec, t, one_sample_cols, locale, intents);
    render_yuen_and_shift_controls(&mut form, app, state, spec, t, locale, intents);
    render_brunner_munzel_permutation_controls(&mut form, state, spec, t, locale, intents);
    if form.modal_info_disclosure_with_tooltip(
        "edit.tg.why_welch_toggle",
        tr(locale, "welch_default.why_title"),
        state.two_group_why_welch_open,
        "Explains why Welch's t-test is the default unpaired comparison instead of assuming equal variances.",
    ) {
        state.two_group_why_welch_open = !state.two_group_why_welch_open;
    }
    if state.two_group_why_welch_open {
        let m = form.tokens.metrics;
        form.ui.add_space(m.space_xs);
        form.ui.add(
            egui::Label::new(egui::RichText::new(tr(locale, "welch_default.why_body")).size(m.font_ui_small_pt).color(form.tokens.text_muted)).wrap(),
        );
        form.ui.add_space(m.space_xxs);
        form.ui.add(
            egui::Label::new(
                egui::RichText::new(tr(locale, "welch_default.fold_change_hint")).size(m.font_ui_small_pt).color(form.tokens.text_muted),
            )
            .wrap(),
        );
    }
}

pub(super) fn render_two_group_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
) {
    let AnalysisKind::TwoGroupComparison(t) = &spec.kind else {
        state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        clear_tost_errors(state);
        clear_bootstrap_ci_errors(state, "edit.tg");
        state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_TRIM_ERR_KEY);
        return;
    };
    let locale = normalize_locale(&rcx.app.locale);

    render_two_group_design_and_methods_card(ui, rcx, state, ep, spec, t, locale);

    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let m = tokens.metrics;

    let is_pre_summarized = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(doc, src))
        .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
    let supports_tost = curvebook_stats::two_group::two_group_method_supports_tost(t.method);
    let supports_boot = curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(t.method) && !is_pre_summarized;
    let welch_en = r4_two_group_welch_correction(t.method);
    let diff_en = r4_two_group_graph_differences(t.method);
    let np_en = r4_two_group_nonparametric_options(t.method);
    let bf_en = r4_two_group_bayes_factor(t.method);
    let welch_checked = ep.welch_correction || matches!(t.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);

    enum CoreOption {
        TwoTailed,
        EffectSizes,
        DialogClick(&'static str),
    }

    crate::egui_shell::ui_kit::settings_row_divider(ui, tokens);
    {
        let mut form = FormCtx::modal(ui, tokens, meta);
        let mut core_items = Vec::new();
        if uses_explicit_alternative_selector(t.method) {
            let cur_alt = t.effective_alternative();
            let (ts_id, ts_lbl, gr_id, gr_lbl, le_id, le_lbl) = alternative_selector_labels(t.method);
            if let Some(alt) = form.radio_grid(
                [
                    RadioItem::new(ts_id, ts_lbl, AlternativeHypothesis::TwoSided)
                        .with_tooltip("Two-sided alternative hypothesis (recommended default)."),
                    RadioItem::new(gr_id, gr_lbl, AlternativeHypothesis::Greater)
                        .with_tooltip("Pre-specified directional one-sided alternative (greater)."),
                    RadioItem::new(le_id, le_lbl, AlternativeHypothesis::Less)
                        .with_tooltip("Pre-specified directional one-sided alternative (less)."),
                ],
                |&val| val == cur_alt,
            ) {
                edit_two_group(spec, intents, |tg| {
                    tg.alternative = Some(alt);
                    tg.two_tailed = matches!(alt, AlternativeHypothesis::TwoSided);
                });
            }
        } else if !matches!(t.method, TwoGroupMethod::KolmogorovSmirnov | TwoGroupMethod::ShiftFunction) {
            core_items.push(CheckItem::new("edit.tg.two_tailed", "Two-tailed P value", t.two_tailed, CoreOption::TwoTailed));
        }

        core_items.extend([
            CheckItem::new("edit.compute_effect_sizes", "Effect sizes (Cohen's d)", t.compute_effect_sizes, CoreOption::EffectSizes),
            CheckItem::new("edit.two_group.welch", "Welch's correction", welch_checked, CoreOption::DialogClick("edit.two_group.welch"))
                .with_enablement(welch_en),
            CheckItem::new(
                "edit.two_group.graph_differences",
                "Graph differences",
                ep.graph_differences,
                CoreOption::DialogClick("edit.two_group.graph_differences"),
            )
            .with_enablement(diff_en),
            CheckItem::new("edit.two_group.graph_ranks", "Graph ranks", ep.graph_ranks, CoreOption::DialogClick("edit.two_group.graph_ranks"))
                .with_enablement(np_en),
        ]);
        form.check_list(core_items, |opt| match opt {
            CoreOption::TwoTailed => edit_two_group(spec, intents, |tg| {
                tg.two_tailed = !t.two_tailed;
                tg.alternative = None;
            }),
            CoreOption::EffectSizes => edit_two_group(spec, intents, |tg| tg.compute_effect_sizes = !t.compute_effect_sizes),
            CoreOption::DialogClick(wid) => intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
        });
    }

    let has_adv_error = [
        TWO_GROUP_TOST_LOWER_ERR_KEY,
        TWO_GROUP_TOST_UPPER_ERR_KEY,
        TWO_GROUP_TOST_ORDER_ERR_KEY,
        TWO_GROUP_BF_SCALE_ERR_KEY,
        "edit.tg.bootstrap_resamples",
        "edit.tg.bootstrap_seed",
    ]
    .iter()
    .any(|k| state.numeric_field_errors.contains_key(*k));
    let adv_modified = count_two_group_advanced_modifications(t);
    {
        let mut form = FormCtx::modal(ui, tokens, meta);
        if form.modal_disclosure_with_tooltip(
            "edit.tg.advanced_options_toggle",
            tr(locale, "inspector.advanced"),
            state.two_group_advanced_open,
            adv_modified,
            "Configure TOST equivalence testing, JZS Bayes factors, and bootstrap confidence intervals.",
        ) {
            if !has_adv_error {
                state.two_group_advanced_open = !state.two_group_advanced_open;
            } else {
                state.two_group_advanced_open = true;
            }
        }
    }
    if state.two_group_advanced_open {
        ui.add_space(m.space_xs);
        crate::egui_shell::ui_kit::settings_card(ui, tokens, None, |ui| {
            let mut form = FormCtx::modal(ui, tokens, meta);
            let tost_en = if supports_tost {
                ControlEnablement::enabled()
            } else {
                ControlEnablement::disabled(
                    "TOST equivalence testing applies to parametric two-group and one-sample t-tests (switch to a t-test method to enable).",
                )
            };
            form.disclosure_subgroup_title(
                "Equivalence Testing (TOST)",
                Some("Test whether the observed difference lies strictly inside pre-specified lower and upper equivalence bounds."),
                true,
            );
            if form.modal_checkbox_with_definition(
                "edit.tg.tost_enable",
                tr(locale, "two_group.tost.enable"),
                supports_tost && t.equivalence.is_some(),
                &tost_en,
                two_group_option_definition(locale, TwoGroupOptionTerm::Tost),
            ) {
                if let Some(prev) = t.equivalence.clone() {
                    state.toggle_memory.tg_equivalence = Some(prev);
                    clear_tost_errors(state);
                    edit_two_group(spec, intents, |tg| tg.equivalence = None);
                } else {
                    let restored = state.toggle_memory.tg_equivalence.clone().unwrap_or_else(EquivalenceSpec::unset);
                    edit_two_group(spec, intents, |tg| tg.equivalence = Some(restored));
                }
            }
            render_tost_equivalence_fields(&mut form, app, state, spec, t, locale, intents);

            form.disclosure_subgroup_title(
                "Bayesian Evidence (JZS Bayes Factor)",
                Some("Quantify evidence for the alternative vs. null hypothesis using the default JZS Cauchy prior."),
                false,
            );
            if form.modal_checkbox_with_definition(
                "edit.two_group.bayes_factor",
                tr(locale, "two_group.bayes_factor"),
                t.bayes_factor.is_some() && bf_en.enabled,
                &bf_en,
                two_group_option_definition(locale, TwoGroupOptionTerm::BayesFactor),
            ) {
                if let Some(prev) = t.bayes_factor {
                    state.toggle_memory.tg_bayes_factor = Some(prev);
                    state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
                    edit_two_group(spec, intents, |tg| tg.bayes_factor = None);
                } else {
                    let restored = state.toggle_memory.tg_bayes_factor.unwrap_or_default();
                    edit_two_group(spec, intents, |tg| tg.bayes_factor = Some(restored));
                }
            }
            render_bayes_factor_controls(&mut form, app, state, spec, t, &bf_en, intents);

            let boot_en = if supports_boot {
                ControlEnablement::enabled()
            } else if is_pre_summarized {
                ControlEnablement::disabled("Bootstrap resampling requires individual raw observations rather than pre-summarized Mean/SD/N columns.")
            } else {
                ControlEnablement::disabled(
                    "Bootstrap confidence intervals apply to parametric and rank-location comparisons (not Kolmogorov\u{2013}Smirnov or sign tests).",
                )
            };
            form.disclosure_subgroup_title(
                "Resampling (Bootstrap CI)",
                Some("Estimate nonparametric BCa or percentile confidence intervals by deterministic bootstrap resampling."),
                false,
            );
            if form.modal_checkbox_with_definition(
                "edit.tg.bootstrap_ci",
                tr(locale, "bootstrap.enable"),
                supports_boot && t.bootstrap_ci.is_some(),
                &boot_en,
                two_group_option_definition(locale, TwoGroupOptionTerm::BootstrapCi),
            ) {
                if let Some(prev) = t.bootstrap_ci {
                    state.toggle_memory.tg_bootstrap_ci = Some(prev);
                    clear_bootstrap_ci_errors(state, "edit.tg");
                    edit_two_group(spec, intents, |tg| tg.bootstrap_ci = None);
                } else {
                    let restored = state.toggle_memory.tg_bootstrap_ci.unwrap_or_default();
                    edit_two_group(spec, intents, |tg| tg.bootstrap_ci = Some(restored));
                }
            }
            render_bootstrap_ci_fields(&mut form, state, spec, supports_boot.then_some(t.bootstrap_ci).flatten(), "edit.tg", locale, |updated| {
                edit_two_group(spec, intents, |tg| tg.bootstrap_ci = updated);
            });
        });
    } else {
        let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
        if !supports_tost || t.equivalence.is_none() {
            clear_tost_errors(state);
            ui.ctx().data_mut(|d| {
                d.remove::<String>(Id::unique(("edit_tg_tost_lower", spec.id.as_str(), sid, state.open_generation)));
                d.remove::<String>(Id::unique(("edit_tg_tost_upper", spec.id.as_str(), sid, state.open_generation)));
            });
        }
        if !bf_en.enabled || t.bayes_factor.is_none() {
            state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
            ui.ctx().data_mut(|d| d.remove::<String>(Id::unique(("edit_tg_bf_prior_scale", spec.id.as_str(), sid, state.open_generation))));
        }
        if !supports_boot || t.bootstrap_ci.is_none() {
            clear_bootstrap_ci_state(ui.ctx(), state, spec, "edit.tg");
        }
    }

    let mut form = FormCtx::modal(ui, tokens, meta);
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::MultipleVariables(mv) = &ds.archetype
    {
        form.ui.add_space(m.space_xs);
        form.section_title_with_tooltip(
            "Multiple Variables Grouping & Outcome Roles",
            "Assign the categorical grouping column and numeric outcome column from your Multiple Variables table.",
        );
        let tokens = form.tokens;
        let meta = &mut *form.meta;
        egui::Grid::new("edit_tg_mv_grid").num_columns(3).spacing([8.0, 2.0]).show(form.ui, |grid_ui| {
            let mut grid_form = FormCtx::modal(grid_ui, tokens, meta);
            for (idx, var) in mv.variables.iter().enumerate() {
                grid_form.horizontal(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    let en = ControlEnablement::enabled();
                    if row.modal_seg_btn(&format!("edit.two_group.group.{idx}"), "Grp", t.mv_group_column == Some(idx), &en) {
                        edit_two_group(spec, intents, |tg| {
                            let prev_grp = tg.mv_group_column;
                            tg.mv_group_column = Some(idx);
                            if tg.mv_response_column == Some(idx) {
                                tg.mv_response_column = prev_grp.filter(|&c| c != idx);
                            }
                        });
                    }
                    if row.modal_seg_btn(&format!("edit.two_group.resp.{idx}"), "Y", t.mv_response_column == Some(idx), &en) {
                        edit_two_group(spec, intents, |tg| {
                            let prev_resp = tg.mv_response_column;
                            tg.mv_response_column = Some(idx);
                            if tg.mv_group_column == Some(idx) {
                                tg.mv_group_column = prev_resp.filter(|&c| c != idx);
                            }
                        });
                    }
                });
                if idx % 3 == 2 {
                    grid_form.ui.end_row();
                }
            }
        });
    }
    form.ui.add_space(m.space_xs);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

fn render_two_group_hypothetical_row(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    method: TwoGroupMethod,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let (hypothetical, is_ratio) = match method {
        TwoGroupMethod::OneSampleT { hypothetical } | TwoGroupMethod::OneSampleWilcoxon { hypothetical } => (hypothetical, false),
        TwoGroupMethod::OneSampleRatioT { hypothetical } => (hypothetical, true),
        _ => {
            state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
            return;
        }
    };
    form.ui.add_space(4.0);
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    let hyp_key = Id::unique(("edit_tg_hyp_draft", is_ratio, spec.id.as_str(), sid, state.open_generation));
    let label = if is_ratio { tr(locale, "two_group.hypothetical_ratio") } else { tr(locale, "two_group.hypothetical") };
    let bounds = if is_ratio { NumericBounds::StrictlyPositive } else { NumericBounds::AnyFinite };
    let invalid_message = if is_ratio {
        std::borrow::Cow::Borrowed(tr(locale, "two_group.hypothetical_positive_err"))
    } else {
        std::borrow::Cow::Owned(format!("{label}: enter a finite number."))
    };
    form.horizontal_wrapped(|row| {
        if let Some(parsed) = row.f64_input(
            NumericFieldSpec {
                widget_id: TWO_GROUP_HYP_ERR_KEY,
                error_key: TWO_GROUP_HYP_ERR_KEY,
                draft_id: hyp_key,
                label,
                width_pt: 88.0,
                bounds,
                invalid_message,
            },
            hypothetical,
            &app.locale_preset,
            &mut state.numeric_field_errors,
        ) {
            if is_ratio {
                edit_two_group(spec, intents, |tg| tg.method = TwoGroupMethod::OneSampleRatioT { hypothetical: parsed });
            } else {
                edit_two_group(spec, intents, |tg| match &mut tg.method {
                    TwoGroupMethod::OneSampleT { hypothetical: h } | TwoGroupMethod::OneSampleWilcoxon { hypothetical: h } => *h = parsed,
                    _ => {}
                });
            }
        }
        let step_val = crate::i18n::format_localized_draft_f64(hypothetical, &app.locale_preset);
        let step = row.stepper_row(StepperRowSpec::new("edit.two_group.hypothetical.step", "Step", &step_val));
        if step != 0 {
            row.ui.ctx().data_mut(|d| d.remove::<String>(hyp_key));
            state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
            intents.push(UiIntent::StatParams(crate::egui_shell::StatParamsIntent::StepTwoGroupHypothetical { delta: f64::from(step) }));
        }
    });
    if is_ratio && (!hypothetical.is_finite() || hypothetical <= 0.0) && !state.numeric_field_errors.contains_key(TWO_GROUP_HYP_ERR_KEY) {
        state.numeric_field_errors.insert(String::from(TWO_GROUP_HYP_ERR_KEY), tr(locale, "two_group.hypothetical_positive_err").to_owned());
    }
    if let Some(err) = state.numeric_field_errors.get(TWO_GROUP_HYP_ERR_KEY) {
        form.inline_field_error("edit.two_group.hypothetical.error", err);
    }
}

fn render_brunner_munzel_permutation_controls(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    if t.method != TwoGroupMethod::BrunnerMunzel {
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        return;
    }
    form.ui.add_space(4.0);
    let perm_label = tr(locale, "two_group.bm.permutation_p");
    form.check_list([CheckItem::new("edit.tg.bm_permutation_p", perm_label, t.permutation_p, ())], |()| {
        edit_two_group(spec, intents, |tg| tg.permutation_p = !t.permutation_p);
    });
    if !t.permutation_p {
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        return;
    }
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    let count_key = Id::unique(("edit_tg_bm_perm_count", spec.id.as_str(), sid, state.open_generation));
    let seed_key = Id::unique(("edit_tg_bm_perm_seed", spec.id.as_str(), sid, state.open_generation));
    let cur_count = t.permutation_count.unwrap_or(BM_DEFAULT_PERMS);
    let count_label = tr(locale, "two_group.bm.permutation_count");
    let seed_label = tr(locale, "two_group.bm.permutation_seed");

    form.horizontal_wrapped(|row| {
        if let Some(parsed) = row.u32_input(
            crate::egui_shell::form_ctx::U32InputSpec {
                widget_id: TWO_GROUP_BM_COUNT_ERR_KEY,
                error_key: TWO_GROUP_BM_COUNT_ERR_KEY,
                draft_id: count_key,
                label: count_label,
                width_pt: 76.0,
                current_value: cur_count,
                min: BM_MIN_PERMS,
                max: BM_MAX_PERMS,
                invalid_message: tr(locale, "two_group.bm.permutation_count_err"),
            },
            &mut state.numeric_field_errors,
        ) {
            edit_two_group(spec, intents, |tg| tg.permutation_count = Some(parsed));
        }

        row.ui.add_space(8.0);
        if let Some(new_seed) = row.optional_u64_input(
            crate::egui_shell::form_ctx::OptionalU64Spec {
                widget_id: TWO_GROUP_BM_SEED_ERR_KEY,
                error_key: TWO_GROUP_BM_SEED_ERR_KEY,
                draft_id: seed_key,
                label: seed_label,
                width_pt: 88.0,
                current_value: t.permutation_seed,
                invalid_message: tr(locale, "two_group.bm.permutation_seed_err"),
            },
            &mut state.numeric_field_errors,
        ) {
            edit_two_group(spec, intents, |tg| tg.permutation_seed = new_seed);
        }
    });

    for (err_key, wid) in
        [(TWO_GROUP_BM_COUNT_ERR_KEY, "edit.tg.bm_permutation_count.error"), (TWO_GROUP_BM_SEED_ERR_KEY, "edit.tg.bm_permutation_seed.error")]
    {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new(wid, "alert", err));
        }
    }
}

fn render_tost_equivalence_fields(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    let lo_key = Id::unique(("edit_tg_tost_lower", spec.id.as_str(), sid, state.open_generation));
    let hi_key = Id::unique(("edit_tg_tost_upper", spec.id.as_str(), sid, state.open_generation));
    if !curvebook_stats::two_group::two_group_method_supports_tost(t.method) {
        clear_tost_errors(state);
        form.ui.ctx().data_mut(|d| {
            d.remove::<String>(lo_key);
            d.remove::<String>(hi_key);
        });
        return;
    }
    let Some(ref eq) = t.equivalence else {
        clear_tost_errors(state);
        form.ui.ctx().data_mut(|d| {
            d.remove::<String>(lo_key);
            d.remove::<String>(hi_key);
        });
        return;
    };
    form.ui.add_space(2.0);

    let lo_label = tr(locale, "two_group.tost.lower");
    let hi_label = tr(locale, "two_group.tost.upper");
    let raw_label = tr(locale, "two_group.tost.unit_raw");
    let std_label = tr(locale, "two_group.tost.unit_standardized");
    let lo_has_err = state.numeric_field_errors.contains_key(TWO_GROUP_TOST_LOWER_ERR_KEY)
        || state.numeric_field_errors.contains_key(TWO_GROUP_TOST_ORDER_ERR_KEY);
    let hi_has_err = state.numeric_field_errors.contains_key(TWO_GROUP_TOST_UPPER_ERR_KEY)
        || state.numeric_field_errors.contains_key(TWO_GROUP_TOST_ORDER_ERR_KEY);

    let mut lo_draft = String::new();
    let mut hi_draft = String::new();
    let mut bounds_changed = false;
    form.horizontal_wrapped(|row| {
        let (ld, l_changed) = row.f64_draft_textbox(
            crate::egui_shell::form_ctx::DraftF64Spec {
                widget_id: TWO_GROUP_TOST_LOWER_ERR_KEY,
                draft_id: lo_key,
                label: lo_label,
                width_pt: 72.0,
                current_value: eq.lower,
            },
            &app.locale_preset,
            lo_has_err,
        );
        lo_draft = ld;
        bounds_changed |= l_changed;

        row.ui.add_space(6.0);
        let (hd, h_changed) = row.f64_draft_textbox(
            crate::egui_shell::form_ctx::DraftF64Spec {
                widget_id: TWO_GROUP_TOST_UPPER_ERR_KEY,
                draft_id: hi_key,
                label: hi_label,
                width_pt: 72.0,
                current_value: eq.upper,
            },
            &app.locale_preset,
            hi_has_err,
        );
        hi_draft = hd;
        bounds_changed |= h_changed;

        row.ui.add_space(6.0);
        let en = ControlEnablement::enabled();
        if row.modal_seg_btn("edit.tg.tost_unit.raw", raw_label, eq.unit == EquivalenceBoundsUnit::Raw, &en) {
            edit_two_group(spec, intents, |tg| {
                if let Some(ref mut e) = tg.equivalence {
                    e.unit = EquivalenceBoundsUnit::Raw;
                }
            });
        }
        if row.modal_seg_btn("edit.tg.tost_unit.standardized", std_label, eq.unit == EquivalenceBoundsUnit::Standardized, &en) {
            edit_two_group(spec, intents, |tg| {
                if let Some(ref mut e) = tg.equivalence {
                    e.unit = EquivalenceBoundsUnit::Standardized;
                }
            });
        }
    });

    if bounds_changed {
        let parsed_lo = parse_localized_number_input(&lo_draft, &app.locale_preset).filter(|v| v.is_finite());
        let parsed_hi = parse_localized_number_input(&hi_draft, &app.locale_preset).filter(|v| v.is_finite());
        let num_err = tr(locale, "two_group.tost.number_err");
        if parsed_lo.is_none() {
            state.numeric_field_errors.insert(String::from(TWO_GROUP_TOST_LOWER_ERR_KEY), num_err.to_owned());
        } else {
            state.numeric_field_errors.remove(TWO_GROUP_TOST_LOWER_ERR_KEY);
        }
        if parsed_hi.is_none() {
            state.numeric_field_errors.insert(String::from(TWO_GROUP_TOST_UPPER_ERR_KEY), num_err.to_owned());
        } else {
            state.numeric_field_errors.remove(TWO_GROUP_TOST_UPPER_ERR_KEY);
        }
        if let (Some(lo), Some(hi)) = (parsed_lo, parsed_hi) {
            if lo < hi {
                state.numeric_field_errors.remove(TWO_GROUP_TOST_ORDER_ERR_KEY);
                edit_two_group(spec, intents, |tg| {
                    if let Some(ref mut e) = tg.equivalence {
                        e.lower = lo;
                        e.upper = hi;
                    }
                });
            } else {
                state.numeric_field_errors.insert(String::from(TWO_GROUP_TOST_ORDER_ERR_KEY), tr(locale, "two_group.tost.order_err").to_owned());
                edit_two_group(spec, intents, |tg| {
                    if let Some(ref mut e) = tg.equivalence {
                        e.lower = lo;
                        e.upper = hi;
                    }
                });
            }
        } else {
            state.numeric_field_errors.remove(TWO_GROUP_TOST_ORDER_ERR_KEY);
            edit_two_group(spec, intents, |tg| {
                if let Some(ref mut e) = tg.equivalence {
                    e.lower = parsed_lo.unwrap_or(f64::NAN);
                    e.upper = parsed_hi.unwrap_or(f64::NAN);
                }
            });
        }
    }

    form.ui.add_space(4.0);
    let reason_label = tr(locale, "two_group.tost.reason");
    let reason_hint = tr(locale, "two_group.tost.reason_hint");
    let mut reason_draft = eq.reason.clone().unwrap_or_default();
    let mut reason_changed = false;
    form.horizontal(|row| {
        row.ui.label(reason_label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add(
                crate::egui_shell::ui_kit::singleline_text_edit(&mut reason_draft)
                    .id(Id::unique(("edit_tg_tost_reason", spec.id.as_str(), sid, state.open_generation)))
                    .hint_text(reason_hint)
                    .desired_width(240.0),
            )
        });
        row.record_visible(
            &resp,
            crate::egui_shell::FrameInspectEntryInput::new("edit.tg.tost_reason", "textbox", reason_label)
                .value(Some(serde_json::json!(reason_draft))),
        );
        reason_changed = resp.changed();
    });
    if reason_changed {
        // Preserve in-progress spaces while typing (`CB-1905`); commit trims leading/trailing whitespace.
        let next_reason = (!reason_draft.trim().is_empty()).then_some(reason_draft);
        edit_two_group(spec, intents, |tg| {
            if let Some(ref mut e) = tg.equivalence {
                e.reason = next_reason;
            }
        });
    }

    for (err_key, wid) in [
        (TWO_GROUP_TOST_LOWER_ERR_KEY, "edit.tg.tost_lower.error"),
        (TWO_GROUP_TOST_UPPER_ERR_KEY, "edit.tg.tost_upper.error"),
        (TWO_GROUP_TOST_ORDER_ERR_KEY, "edit.tg.tost_order.error"),
    ] {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new(wid, "alert", err));
        }
    }
}

fn bootstrap_ci_draft_keys(spec: &AnalysisSpec, open_generation: u64, prefix: &str) -> (Id, Id) {
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    (
        Id::unique((prefix, "bootstrap_resamples", spec.id.as_str(), sid, open_generation)),
        Id::unique((prefix, "bootstrap_seed", spec.id.as_str(), sid, open_generation)),
    )
}

pub(super) fn clear_bootstrap_ci_errors(state: &mut StatsModalsEguiState, prefix: &str) {
    state.numeric_field_errors.remove(&format!("{prefix}.bootstrap_resamples"));
    state.numeric_field_errors.remove(&format!("{prefix}.bootstrap_seed"));
}

pub(super) fn clear_bootstrap_ci_state(ctx: &egui::Context, state: &mut StatsModalsEguiState, spec: &AnalysisSpec, prefix: &str) {
    clear_bootstrap_ci_errors(state, prefix);
    let (resamples_key, seed_key) = bootstrap_ci_draft_keys(spec, state.open_generation, prefix);
    ctx.data_mut(|d| {
        d.remove::<String>(resamples_key);
        d.remove::<String>(seed_key);
    });
}

/// Shared Bootstrap CI controls (enable checkbox, BCa/Percentile method selector, resample count
/// `B`, and deterministic RNG seed) used by Descriptive Statistics parameter dialogs.
pub(super) fn render_bootstrap_ci_controls(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    current: Option<BootstrapCiSpec>,
    prefix: &str,
    locale: &str,
    mut on_change: impl FnMut(Option<BootstrapCiSpec>),
) {
    let toggle_id = format!("{prefix}.bootstrap_ci");
    let enable_label = tr(locale, "bootstrap.enable");
    form.ui.add_space(4.0);
    form.check_list([CheckItem::new(&toggle_id, enable_label, current.is_some(), ())], |()| {
        if let Some(prev) = current {
            state.toggle_memory.desc_bootstrap_ci = Some(prev);
            on_change(None);
        } else {
            on_change(Some(state.toggle_memory.desc_bootstrap_ci.unwrap_or_default()));
        }
    });
    render_bootstrap_ci_fields(form, state, spec, current, prefix, locale, on_change);
}

fn render_bootstrap_ci_fields(
    form: &mut FormCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    current: Option<BootstrapCiSpec>,
    prefix: &str,
    locale: &str,
    mut on_change: impl FnMut(Option<BootstrapCiSpec>),
) {
    let resamples_err_key = format!("{prefix}.bootstrap_resamples");
    let seed_err_key = format!("{prefix}.bootstrap_seed");
    let (resamples_key, seed_key) = bootstrap_ci_draft_keys(spec, state.open_generation, prefix);
    let Some(boot) = current else {
        clear_bootstrap_ci_state(form.ui.ctx(), state, spec, prefix);
        return;
    };
    form.ui.add_space(2.0);

    let bca_id = format!("{prefix}.bootstrap_bca");
    let perc_id = format!("{prefix}.bootstrap_percentile");
    if let Some(method) = form.radio_grid(
        [
            RadioItem::new(&bca_id, tr(locale, "bootstrap.method.bca"), BootstrapCiMethod::Bca),
            RadioItem::new(&perc_id, tr(locale, "bootstrap.method.percentile"), BootstrapCiMethod::Percentile),
        ],
        |&m| boot.method == m,
    ) {
        on_change(Some(BootstrapCiSpec { method, ..boot }));
    }

    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), resamples_key);
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), seed_key);
    let mut resamples_draft: String = form.ui.ctx().data(|d| d.get_temp(resamples_key)).unwrap_or_else(|| format!("{}", boot.resamples));
    let mut seed_draft: String = form.ui.ctx().data(|d| d.get_temp(seed_key)).unwrap_or_else(|| format!("{}", boot.seed));
    let resamples_label = tr(locale, "bootstrap.resamples");
    let seed_label = tr(locale, "bootstrap.seed");

    form.horizontal_wrapped(|row| {
        row.ui.label(resamples_label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(76.0, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut resamples_draft).id(resamples_key),
            )
        });
        row.record_input(&resp, &resamples_err_key, resamples_label, &resamples_draft, true);
        if resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(resamples_key, resamples_draft.clone()));
            let trimmed = resamples_draft.trim();
            if let Ok(parsed) = trimmed.parse::<u32>()
                && (BootstrapCiSpec::MIN_RESAMPLES..=BootstrapCiSpec::MAX_RESAMPLES).contains(&parsed)
            {
                state.numeric_field_errors.remove(&resamples_err_key);
                on_change(Some(BootstrapCiSpec { resamples: parsed, ..boot }));
            } else {
                state.numeric_field_errors.insert(resamples_err_key.clone(), tr(locale, "bootstrap.resamples_err").to_owned());
            }
        } else if !resp.has_focus() && !state.numeric_field_errors.contains_key(&resamples_err_key) {
            let canonical = format!("{}", boot.resamples);
            if resamples_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(resamples_key, canonical));
            }
        }

        row.ui.add_space(8.0);
        row.ui.label(seed_label);
        let s_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(
                Vec2::new(88.0, row.tokens.metrics.min_hit_target_pt),
                crate::egui_shell::ui_kit::singleline_text_edit(&mut seed_draft).id(seed_key),
            )
        });
        row.record_input(&s_resp, &seed_err_key, seed_label, &seed_draft, true);
        if s_resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(seed_key, seed_draft.clone()));
            let trimmed = seed_draft.trim();
            if let Ok(parsed) = trimmed.parse::<u64>()
                && parsed <= BootstrapCiSpec::MAX_SEED
            {
                state.numeric_field_errors.remove(&seed_err_key);
                on_change(Some(BootstrapCiSpec { seed: parsed, ..boot }));
            } else {
                state
                    .numeric_field_errors
                    .insert(seed_err_key.clone(), format!("{} (0..={})", tr(locale, "bootstrap.seed_err"), BootstrapCiSpec::MAX_SEED));
            }
        } else if !s_resp.has_focus() && !state.numeric_field_errors.contains_key(&seed_err_key) {
            let canonical = format!("{}", boot.seed);
            if seed_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(seed_key, canonical));
            }
        }
    });

    for (err_key, wid) in
        [(&resamples_err_key, format!("{prefix}.bootstrap_resamples.error")), (&seed_err_key, format!("{prefix}.bootstrap_seed.error"))]
    {
        if let Some(err) = state.numeric_field_errors.get(err_key.as_str()) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new(&wid, "alert", err));
        }
    }
}

/// Formats a JZS Cauchy prior scale `r` for the editable text box without truncating small
/// positive values (e.g., `1e-5`) to `"0.0000"` or silently rounding user-entered decimals,
/// honoring `locale_preset.decimal_separator` (`CB-394`).
pub(crate) fn format_prior_scale_r(r: f64, locale_preset: &LocalePreset) -> String {
    if !r.is_finite() {
        return format!("{r}");
    }
    let raw = if (r - std::f64::consts::FRAC_1_SQRT_2).abs() <= 1e-12 {
        String::from("0.7071")
    } else if (r - std::f64::consts::SQRT_2).abs() <= 1e-12 {
        String::from("1.4142")
    } else if r > 0.0 && !(1e-4..1e6).contains(&r) {
        format!("{r:e}")
    } else {
        format!("{r}")
    };
    localize_decimal_str(raw, locale_preset)
}

fn render_bayes_factor_controls(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    bf_en: &ControlEnablement,
    intents: &mut PendingUiIntents,
) {
    let locale = form.tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    let r_key = Id::unique(("edit_tg_bf_prior_scale", spec.id.as_str(), sid, state.open_generation));
    let Some(bf) = t.bayes_factor else {
        state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
        form.ui.ctx().data_mut(|d| d.remove::<String>(r_key));
        return;
    };
    if !bf_en.enabled {
        state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
        form.ui.ctx().data_mut(|d| d.remove::<String>(r_key));
        return;
    }
    let label = tr(locale, "two_group.bf.prior_scale");

    form.ui.add_space(2.0);
    form.horizontal_wrapped(|row| {
        if let Some(parsed) = row.f64_input_with_formatter(
            NumericFieldSpec {
                widget_id: TWO_GROUP_BF_SCALE_ERR_KEY,
                error_key: TWO_GROUP_BF_SCALE_ERR_KEY,
                draft_id: r_key,
                label,
                width_pt: 76.0,
                bounds: NumericBounds::StrictlyPositive,
                invalid_message: tr(locale, "two_group.bf.prior_scale_err").into(),
            },
            bf.prior_scale_r,
            &app.locale_preset,
            &mut state.numeric_field_errors,
            format_prior_scale_r,
        ) {
            edit_two_group(spec, intents, |tg| tg.bayes_factor = Some(BayesFactorSpec { prior_scale_r: parsed }));
        }

        row.ui.add_space(6.0);
        let presets = [
            ("edit.tg.bf_preset_medium", tr(locale, "two_group.bf.preset_medium"), std::f64::consts::FRAC_1_SQRT_2),
            ("edit.tg.bf_preset_wide", tr(locale, "two_group.bf.preset_wide"), 1.0),
            ("edit.tg.bf_preset_ultrawide", tr(locale, "two_group.bf.preset_ultrawide"), std::f64::consts::SQRT_2),
        ];
        for (wid, plabel, pval) in presets {
            let active = (bf.prior_scale_r - pval).abs() <= 1e-4;
            if row.modal_seg_btn(wid, plabel, active, bf_en) {
                row.ui.ctx().data_mut(|d| d.insert_temp(r_key, format_prior_scale_r(pval, &app.locale_preset)));
                state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.bayes_factor = Some(BayesFactorSpec { prior_scale_r: pval }));
            }
        }
    });

    if (!bf.prior_scale_r.is_finite() || bf.prior_scale_r <= 0.0) && !state.numeric_field_errors.contains_key(TWO_GROUP_BF_SCALE_ERR_KEY) {
        state.numeric_field_errors.insert(String::from(TWO_GROUP_BF_SCALE_ERR_KEY), tr(locale, "two_group.bf.prior_scale_err").to_owned());
    }
    if let Some(err) = state.numeric_field_errors.get(TWO_GROUP_BF_SCALE_ERR_KEY) {
        let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
        form.record_visible(&err_resp, crate::egui_shell::FrameInspectEntryInput::new("edit.tg.bf_prior_scale.error", "alert", err));
    }
}

#[cfg(test)]
mod tests {
    use super::format_prior_scale_r;

    #[test]
    fn format_prior_scale_r_preserves_small_and_precise_values() {
        let us = crate::i18n::LocalePreset::for_locale("en");
        let de = crate::i18n::LocalePreset::for_locale("de");
        assert_eq!(format_prior_scale_r(0.00001, &us), "1e-5");
        assert_eq!(format_prior_scale_r(0.12345, &us), "0.12345");
        assert_eq!(format_prior_scale_r(std::f64::consts::FRAC_1_SQRT_2, &us), "0.7071");
        assert_eq!(format_prior_scale_r(1.0, &us), "1");
        assert_eq!(format_prior_scale_r(std::f64::consts::SQRT_2, &us), "1.4142");
        // CB-394: comma-decimal locales format prior_scale_r with `,` and round-trip without 1000x corruption
        assert_eq!(format_prior_scale_r(std::f64::consts::FRAC_1_SQRT_2, &de), "0,7071");
        assert_eq!(format_prior_scale_r(1.125, &de), "1,125");
        assert_eq!(format_prior_scale_r(std::f64::consts::SQRT_2, &de), "1,4142");
        assert!((crate::grid_view::parse_localized_number_input(&format_prior_scale_r(1.125, &de), &de).unwrap() - 1.125).abs() < 1e-12);
    }

    #[test]
    fn bootstrap_ci_draft_keys_isolate_spec_id_and_open_generation() {
        let src = curvebook_doc::SheetId::try_new("data-1").unwrap();
        let spec_a = curvebook_doc::AnalysisSpec::new(
            "res-a",
            src.clone(),
            curvebook_doc::AnalysisKind::TwoGroupComparison(curvebook_doc::TwoGroupSpec::default()),
        )
        .unwrap();
        let spec_b =
            curvebook_doc::AnalysisSpec::new("res-b", src, curvebook_doc::AnalysisKind::TwoGroupComparison(curvebook_doc::TwoGroupSpec::default()))
                .unwrap();
        let k_a0 = super::bootstrap_ci_draft_keys(&spec_a, 0, "edit.tg");
        let k_a1 = super::bootstrap_ci_draft_keys(&spec_a, 1, "edit.tg");
        let k_b0 = super::bootstrap_ci_draft_keys(&spec_b, 0, "edit.tg");
        assert_ne!(k_a0.0, k_a1.0);
        assert_ne!(k_a0.1, k_a1.1);
        assert_ne!(k_a0.0, k_b0.0);
        assert_ne!(k_a0.1, k_b0.1);
    }
}
