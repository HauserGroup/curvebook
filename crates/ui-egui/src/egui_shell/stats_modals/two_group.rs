//! Two-group comparison design controls (`TwoGroupComparison`).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BayesFactorSpec, BootstrapCiMethod, BootstrapCiSpec, EquivalenceBoundsUnit, EquivalenceSpec, TableArchetype,
    TwoGroupMethod, TwoGroupSpec,
};
use egui::{Id, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{
    ControlEnablement, r1_paired_or_matched_allowed, r2_assume_gaussian_allowed, r2_two_group_lognormal_allowed, r4_two_group_bayes_factor,
    r4_two_group_graph_differences, r4_two_group_nonparametric_options, r4_two_group_welch_correction,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::StatsModalsEguiState;
use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};

const TWO_GROUP_HYP_ERR_KEY: &str = "edit.two_group.hypothetical";
const TWO_GROUP_BM_COUNT_ERR_KEY: &str = "edit.tg.bm_permutation_count";
const TWO_GROUP_BM_SEED_ERR_KEY: &str = "edit.tg.bm_permutation_seed";
const TWO_GROUP_TOST_LOWER_ERR_KEY: &str = "edit.tg.tost_lower";
const TWO_GROUP_TOST_UPPER_ERR_KEY: &str = "edit.tg.tost_upper";
const TWO_GROUP_TOST_ORDER_ERR_KEY: &str = "edit.tg.tost_order";
const TWO_GROUP_BF_SCALE_ERR_KEY: &str = "edit.tg.bf_prior_scale";
const BM_MIN_PERMS: u32 = 100;
const BM_MAX_PERMS: u32 = 100_000;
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
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::LognormalUnpairedT
            | TwoGroupMethod::LognormalWelchT
            | TwoGroupMethod::OneSampleT { .. }
            | TwoGroupMethod::OneSampleRatioT { .. }
            | TwoGroupMethod::OneSampleWilcoxon { .. }
    )
}

fn alternative_selector_labels(method: TwoGroupMethod) -> (&'static str, &'static str, &'static str, &'static str, &'static str, &'static str) {
    match method {
        TwoGroupMethod::BrunnerMunzel => {
            ("edit.tg.bm_alt.two_sided", "Two-sided (p != 0.5)", "edit.tg.bm_alt.greater", "Greater (B > A)", "edit.tg.bm_alt.less", "Less (B < A)")
        }
        TwoGroupMethod::OneSampleRatioT { .. } => {
            ("edit.tg.alt.two_sided", "Two-sided (GM != hyp.)", "edit.tg.alt.greater", "Greater (GM > hyp.)", "edit.tg.alt.less", "Less (GM < hyp.)")
        }
        TwoGroupMethod::OneSampleT { .. } => (
            "edit.tg.alt.two_sided",
            "Two-sided (mean != hyp.)",
            "edit.tg.alt.greater",
            "Greater (mean > hyp.)",
            "edit.tg.alt.less",
            "Less (mean < hyp.)",
        ),
        TwoGroupMethod::OneSampleWilcoxon { .. } => (
            "edit.tg.alt.two_sided",
            "Two-sided (median != hyp.)",
            "edit.tg.alt.greater",
            "Greater (median > hyp.)",
            "edit.tg.alt.less",
            "Less (median < hyp.)",
        ),
        _ => ("edit.tg.alt.two_sided", "Two-sided (A != B)", "edit.tg.alt.greater", "Greater (A > B)", "edit.tg.alt.less", "Less (A < B)"),
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn render_two_group_design(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    ep: &EditAnalysisParametersState,
    spec: &AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let AnalysisKind::TwoGroupComparison(t) = &spec.kind else {
        state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
        state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
        clear_tost_errors(state);
        clear_bootstrap_ci_errors(state, "edit.tg");
        state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
        return;
    };
    let doc = app.document();
    let locale = normalize_locale(&app.locale);
    let assume_en = r2_assume_gaussian_allowed(doc, spec.source_sheet_id.as_ref());
    let paired_en = r1_paired_or_matched_allowed(doc, spec.source_sheet_id.as_ref());
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.check_list(
        [
            CheckItem::new("edit.assume_gaussian", "Assume Gaussian distribution", ep.assume_gaussian, "edit.assume_gaussian")
                .with_enablement(assume_en.clone()),
            CheckItem::new("edit.paired_or_matched", "Paired / Matched design", ep.paired_or_matched, "edit.paired_or_matched")
                .with_enablement(paired_en.clone()),
        ],
        |wid| intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
    );
    form.ui.add_space(4.0);
    form.section_title("Test Method");

    let welch_en = r4_two_group_welch_correction(t.method);
    let lognormal_en = r2_two_group_lognormal_allowed(doc, spec.source_sheet_id.as_ref());
    let unpaired_nonparam_en = assume_en.clone();
    let paired_nonparam_en = if !assume_en.enabled { assume_en } else { paired_en.clone() };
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
    if let Some(method) = form.radio_grid(
        [
            RadioItem::new("edit.tg.unpaired_t", "Unpaired Student t", TwoGroupMethod::UnpairedT),
            RadioItem::new("edit.tg.welch_t", "Welch's t", TwoGroupMethod::WelchT),
            RadioItem::new("edit.tg.paired_t", "Paired Student t", TwoGroupMethod::PairedT).with_enablement(paired_en.clone()),
            RadioItem::new("edit.tg.ratio_paired", "Ratio paired t", TwoGroupMethod::RatioPairedT).with_enablement(paired_en),
            RadioItem::new("edit.tg.lognormal", "Lognormal t", TwoGroupMethod::LognormalUnpairedT).with_enablement(lognormal_en.clone()),
            RadioItem::new("edit.tg.lognormal_welch", tr(locale, "two_group.method.lognormal_welch"), TwoGroupMethod::LognormalWelchT)
                .with_enablement(lognormal_en.clone()),
            RadioItem::new("edit.tg.mann_whitney", "Mann-Whitney U", TwoGroupMethod::MannWhitneyU).with_enablement(unpaired_nonparam_en.clone()),
            RadioItem::new("edit.tg.brunner_munzel", tr(locale, "two_group.method.brunner_munzel"), TwoGroupMethod::BrunnerMunzel)
                .with_enablement(unpaired_nonparam_en.clone()),
            RadioItem::new("edit.tg.wilcoxon", "Wilcoxon signed-rank", TwoGroupMethod::WilcoxonSignedRank)
                .with_enablement(paired_nonparam_en.clone()),
            RadioItem::new("edit.tg.ks", "Kolmogorov-Smirnov", TwoGroupMethod::KolmogorovSmirnov).with_enablement(unpaired_nonparam_en.clone()),
            RadioItem::new("edit.tg.sign", "Paired binomial sign", TwoGroupMethod::PairedSignTest).with_enablement(paired_nonparam_en),
            RadioItem::new("edit.tg.one_sample_t", "One-sample t", TwoGroupMethod::OneSampleT { hypothetical: cur_hyp }),
            RadioItem::new(
                "edit.tg.one_sample_ratio_t",
                tr(locale, "two_group.method.one_sample_ratio_t"),
                TwoGroupMethod::OneSampleRatioT { hypothetical: cur_ratio_hyp },
            )
            .with_enablement(lognormal_en),
            RadioItem::new("edit.tg.one_sample_wilcoxon", "One-sample Wilcoxon", TwoGroupMethod::OneSampleWilcoxon { hypothetical: cur_hyp })
                .with_enablement(unpaired_nonparam_en),
        ],
        |m| std::mem::discriminant(&t.method) == std::mem::discriminant(m),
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
        edit_two_group(spec, intents, |tg| {
            let was_bm = tg.method == TwoGroupMethod::BrunnerMunzel;
            tg.method = method;
            crate::modal_predicates::sanitize_two_group_method_options(tg);
            if !uses_explicit_alternative_selector(tg.method) || (was_bm != (tg.method == TwoGroupMethod::BrunnerMunzel)) {
                tg.alternative = None;
            }
        });
    }

    render_two_group_hypothetical_row(&mut form, app, state, spec, t.method, locale, intents);
    render_brunner_munzel_permutation_controls(&mut form, state, spec, t, locale, intents);
    form.ui.add_space(4.0);

    let is_pre_summarized = spec
        .source_sheet_id
        .as_ref()
        .and_then(|src| resolve_source_data_sheet(doc, src))
        .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
    let supports_tost = curvebook_stats::two_group::two_group_method_supports_tost(t.method);
    let supports_boot = curvebook_stats::two_group::two_group_method_supports_bootstrap_ci(t.method) && !is_pre_summarized;
    let diff_en = r4_two_group_graph_differences(t.method);
    let np_en = r4_two_group_nonparametric_options(t.method);
    let bf_en = r4_two_group_bayes_factor(t.method);
    let welch_checked = ep.welch_correction || matches!(t.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);
    enum TwoGroupOption {
        TwoTailed,
        EffectSizes,
        BayesFactor,
        TostEquivalence,
        BootstrapCi,
        DialogClick(&'static str),
    }
    let mut check_items = Vec::new();
    if uses_explicit_alternative_selector(t.method) {
        let cur_alt = t.effective_alternative();
        let (ts_id, ts_lbl, gr_id, gr_lbl, le_id, le_lbl) = alternative_selector_labels(t.method);
        let en = ControlEnablement::enabled();
        let mut picked = None;
        form.horizontal_wrapped(|row| {
            row.ui.label(egui::RichText::new("Alternative:").strong().color(row.tokens.text_strong));
            for (wid, lbl, val) in [
                (ts_id, ts_lbl, AlternativeHypothesis::TwoSided),
                (gr_id, gr_lbl, AlternativeHypothesis::Greater),
                (le_id, le_lbl, AlternativeHypothesis::Less),
            ] {
                if row.modal_radio(wid, lbl, val == cur_alt, &en) {
                    picked = Some(val);
                }
            }
        });
        if let Some(alt) = picked {
            edit_two_group(spec, intents, |tg| {
                tg.alternative = Some(alt);
                tg.two_tailed = matches!(alt, AlternativeHypothesis::TwoSided);
            });
        }
    } else if !matches!(t.method, TwoGroupMethod::KolmogorovSmirnov) {
        check_items.push(CheckItem::new("edit.tg.two_tailed", "Two-tailed P value", t.two_tailed, TwoGroupOption::TwoTailed));
    }
    check_items.extend([
        CheckItem::new("edit.compute_effect_sizes", "Effect sizes (Cohen's d)", t.compute_effect_sizes, TwoGroupOption::EffectSizes),
        CheckItem::new("edit.two_group.welch", "Welch's correction", welch_checked, TwoGroupOption::DialogClick("edit.two_group.welch"))
            .with_enablement(welch_en),
        CheckItem::new(
            "edit.two_group.bayes_factor",
            tr(locale, "two_group.bayes_factor"),
            t.bayes_factor.is_some() && bf_en.enabled,
            TwoGroupOption::BayesFactor,
        )
        .with_enablement(bf_en.clone()),
        CheckItem::new(
            "edit.two_group.graph_differences",
            "Graph differences",
            ep.graph_differences,
            TwoGroupOption::DialogClick("edit.two_group.graph_differences"),
        )
        .with_enablement(diff_en),
        CheckItem::new("edit.two_group.graph_ranks", "Graph ranks", ep.graph_ranks, TwoGroupOption::DialogClick("edit.two_group.graph_ranks"))
            .with_enablement(np_en),
    ]);
    if supports_tost {
        check_items.push(CheckItem::new(
            "edit.tg.tost_enable",
            tr(locale, "two_group.tost.enable"),
            t.equivalence.is_some(),
            TwoGroupOption::TostEquivalence,
        ));
    }
    if supports_boot {
        check_items.push(CheckItem::new(
            "edit.tg.bootstrap_ci",
            tr(locale, "bootstrap.enable"),
            t.bootstrap_ci.is_some(),
            TwoGroupOption::BootstrapCi,
        ));
    }
    form.check_list(check_items, |opt| match opt {
        TwoGroupOption::TwoTailed => edit_two_group(spec, intents, |tg| {
            tg.two_tailed = !t.two_tailed;
            tg.alternative = None;
        }),
        TwoGroupOption::EffectSizes => edit_two_group(spec, intents, |tg| tg.compute_effect_sizes = !t.compute_effect_sizes),
        TwoGroupOption::BayesFactor => {
            if t.bayes_factor.is_some() {
                state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.bayes_factor = None);
            } else {
                edit_two_group(spec, intents, |tg| tg.bayes_factor = Some(BayesFactorSpec::default()));
            }
        }
        TwoGroupOption::TostEquivalence => {
            if t.equivalence.is_some() {
                clear_tost_errors(state);
                edit_two_group(spec, intents, |tg| tg.equivalence = None);
            } else {
                edit_two_group(spec, intents, |tg| tg.equivalence = Some(EquivalenceSpec::default()));
            }
        }
        TwoGroupOption::BootstrapCi => {
            if t.bootstrap_ci.is_some() {
                clear_bootstrap_ci_errors(state, "edit.tg");
                edit_two_group(spec, intents, |tg| tg.bootstrap_ci = None);
            } else {
                edit_two_group(spec, intents, |tg| tg.bootstrap_ci = Some(BootstrapCiSpec::default()));
            }
        }
        TwoGroupOption::DialogClick(wid) => intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
    });
    render_tost_equivalence_fields(&mut form, app, state, spec, t, locale, intents);
    render_bayes_factor_controls(&mut form, app, state, spec, t, &bf_en, locale, intents);
    render_bootstrap_ci_fields(&mut form, state, spec, supports_boot.then_some(t.bootstrap_ci).flatten(), "edit.tg", locale, |updated| {
        edit_two_group(spec, intents, |tg| tg.bootstrap_ci = updated);
    });

    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src))
        && let TableArchetype::MultipleVariables(mv) = &ds.archetype
    {
        form.ui.add_space(4.0);
        form.section_title("Multiple Variables Grouping & Outcome Roles");
        let tokens = form.tokens;
        let meta = &mut *form.meta;
        egui::Grid::new("edit_tg_mv_grid").num_columns(3).spacing([8.0, 4.0]).show(form.ui, |grid_ui| {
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
    form.ui.add_space(4.0);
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
    let hyp_key = Id::unique(("edit_tg_hyp_draft", is_ratio, sid));
    let mut hyp_draft: String = form.ui.ctx().data(|d| d.get_temp(hyp_key)).unwrap_or_else(|| format!("{hypothetical}"));
    let label = if is_ratio { tr(locale, "two_group.hypothetical_ratio") } else { tr(locale, "two_group.hypothetical") };
    form.horizontal_wrapped(|row| {
        row.ui.label(label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(88.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut hyp_draft).id(hyp_key))
        });
        row.record_visible(&resp, TWO_GROUP_HYP_ERR_KEY, "textbox", label, None, Some(serde_json::json!(hyp_draft)), true, None);
        if resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(hyp_key, hyp_draft.clone()));
            let parsed_opt = parse_localized_number_input(&hyp_draft, &app.locale_preset).filter(|v| v.is_finite());
            if is_ratio {
                if let Some(parsed) = parsed_opt.filter(|&v| v > 0.0) {
                    state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
                    edit_two_group(spec, intents, |tg| tg.method = TwoGroupMethod::OneSampleRatioT { hypothetical: parsed });
                } else {
                    state
                        .numeric_field_errors
                        .insert(String::from(TWO_GROUP_HYP_ERR_KEY), tr(locale, "two_group.hypothetical_positive_err").to_owned());
                }
            } else if let Some(parsed) = parsed_opt {
                state.numeric_field_errors.remove(TWO_GROUP_HYP_ERR_KEY);
                edit_two_group(spec, intents, |tg| match &mut tg.method {
                    TwoGroupMethod::OneSampleT { hypothetical: h } | TwoGroupMethod::OneSampleWilcoxon { hypothetical: h } => *h = parsed,
                    _ => {}
                });
            } else {
                state.numeric_field_errors.insert(String::from(TWO_GROUP_HYP_ERR_KEY), format!("{label}: enter a finite number."));
            }
        } else if !resp.has_focus() && !state.numeric_field_errors.contains_key(TWO_GROUP_HYP_ERR_KEY) {
            let canonical = format!("{hypothetical}");
            if hyp_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(hyp_key, canonical));
            }
        }
        let step_val = format!("{hypothetical}");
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
        let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
        form.record_visible(&err_resp, "edit.two_group.hypothetical.error", "alert", err, None, None, true, None);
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
    let count_key = Id::unique(("edit_tg_bm_perm_count", sid));
    let seed_key = Id::unique(("edit_tg_bm_perm_seed", sid));
    let cur_count = t.permutation_count.unwrap_or(BM_DEFAULT_PERMS);
    let mut count_draft: String = form.ui.ctx().data(|d| d.get_temp(count_key)).unwrap_or_else(|| format!("{cur_count}"));
    let mut seed_draft: String =
        form.ui.ctx().data(|d| d.get_temp(seed_key)).unwrap_or_else(|| t.permutation_seed.map_or_else(String::new, |s| format!("{s}")));
    let count_label = tr(locale, "two_group.bm.permutation_count");
    let seed_label = tr(locale, "two_group.bm.permutation_seed");

    form.horizontal_wrapped(|row| {
        row.ui.label(count_label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(76.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut count_draft).id(count_key))
        });
        row.record_visible(&resp, TWO_GROUP_BM_COUNT_ERR_KEY, "textbox", count_label, None, Some(serde_json::json!(count_draft)), true, None);
        if resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(count_key, count_draft.clone()));
            let trimmed = count_draft.trim();
            if let Ok(parsed) = trimmed.parse::<u32>()
                && (BM_MIN_PERMS..=BM_MAX_PERMS).contains(&parsed)
            {
                state.numeric_field_errors.remove(TWO_GROUP_BM_COUNT_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.permutation_count = Some(parsed));
            } else {
                state
                    .numeric_field_errors
                    .insert(String::from(TWO_GROUP_BM_COUNT_ERR_KEY), tr(locale, "two_group.bm.permutation_count_err").to_owned());
            }
        } else if !resp.has_focus() && !state.numeric_field_errors.contains_key(TWO_GROUP_BM_COUNT_ERR_KEY) {
            let canonical = format!("{cur_count}");
            if count_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(count_key, canonical));
            }
        }

        row.ui.add_space(8.0);
        row.ui.label(seed_label);
        let s_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(88.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut seed_draft).id(seed_key))
        });
        row.record_visible(&s_resp, TWO_GROUP_BM_SEED_ERR_KEY, "textbox", seed_label, None, Some(serde_json::json!(seed_draft)), true, None);
        if s_resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(seed_key, seed_draft.clone()));
            let trimmed = seed_draft.trim();
            if trimmed.is_empty() {
                state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.permutation_seed = None);
            } else if let Ok(parsed) = trimmed.parse::<u64>() {
                state.numeric_field_errors.remove(TWO_GROUP_BM_SEED_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.permutation_seed = Some(parsed));
            } else {
                state
                    .numeric_field_errors
                    .insert(String::from(TWO_GROUP_BM_SEED_ERR_KEY), tr(locale, "two_group.bm.permutation_seed_err").to_owned());
            }
        } else if !s_resp.has_focus() && !state.numeric_field_errors.contains_key(TWO_GROUP_BM_SEED_ERR_KEY) {
            let canonical = t.permutation_seed.map_or_else(String::new, |s| format!("{s}"));
            if seed_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(seed_key, canonical));
            }
        }
    });

    for (err_key, wid) in
        [(TWO_GROUP_BM_COUNT_ERR_KEY, "edit.tg.bm_permutation_count.error"), (TWO_GROUP_BM_SEED_ERR_KEY, "edit.tg.bm_permutation_seed.error")]
    {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, wid, "alert", err, None, None, true, None);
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
    let lo_key = Id::unique(("edit_tg_tost_lower", spec.id.as_str(), sid));
    let hi_key = Id::unique(("edit_tg_tost_upper", spec.id.as_str(), sid));
    if !curvebook_stats::two_group::two_group_method_supports_tost(t.method) {
        clear_tost_errors(state);
        form.ui.ctx().data_mut(|d| {
            d.remove::<String>(lo_key);
            d.remove::<String>(hi_key);
        });
        return;
    }
    let Some(eq) = t.equivalence else {
        clear_tost_errors(state);
        form.ui.ctx().data_mut(|d| {
            d.remove::<String>(lo_key);
            d.remove::<String>(hi_key);
        });
        return;
    };
    form.ui.add_space(2.0);

    let mut lo_draft: String = form.ui.ctx().data(|d| d.get_temp(lo_key)).unwrap_or_else(|| format!("{}", eq.lower));
    let mut hi_draft: String = form.ui.ctx().data(|d| d.get_temp(hi_key)).unwrap_or_else(|| format!("{}", eq.upper));
    let lo_label = tr(locale, "two_group.tost.lower");
    let hi_label = tr(locale, "two_group.tost.upper");
    let raw_label = tr(locale, "two_group.tost.unit_raw");
    let std_label = tr(locale, "two_group.tost.unit_standardized");

    let mut bounds_changed = false;
    form.horizontal_wrapped(|row| {
        row.ui.label(lo_label);
        let lo_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(72.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut lo_draft).id(lo_key))
        });
        row.record_visible(&lo_resp, TWO_GROUP_TOST_LOWER_ERR_KEY, "textbox", lo_label, None, Some(serde_json::json!(lo_draft)), true, None);
        if lo_resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(lo_key, lo_draft.clone()));
            bounds_changed = true;
        } else if !lo_resp.has_focus()
            && !state.numeric_field_errors.contains_key(TWO_GROUP_TOST_LOWER_ERR_KEY)
            && !state.numeric_field_errors.contains_key(TWO_GROUP_TOST_ORDER_ERR_KEY)
        {
            let canonical = format!("{}", eq.lower);
            if lo_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(lo_key, canonical));
            }
        }

        row.ui.add_space(6.0);
        row.ui.label(hi_label);
        let hi_resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(72.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut hi_draft).id(hi_key))
        });
        row.record_visible(&hi_resp, TWO_GROUP_TOST_UPPER_ERR_KEY, "textbox", hi_label, None, Some(serde_json::json!(hi_draft)), true, None);
        if hi_resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(hi_key, hi_draft.clone()));
            bounds_changed = true;
        } else if !hi_resp.has_focus()
            && !state.numeric_field_errors.contains_key(TWO_GROUP_TOST_UPPER_ERR_KEY)
            && !state.numeric_field_errors.contains_key(TWO_GROUP_TOST_ORDER_ERR_KEY)
        {
            let canonical = format!("{}", eq.upper);
            if hi_draft != canonical {
                row.ui.ctx().data_mut(|d| d.insert_temp(hi_key, canonical));
            }
        }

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
            }
        } else {
            state.numeric_field_errors.remove(TWO_GROUP_TOST_ORDER_ERR_KEY);
        }
    }

    for (err_key, wid) in [
        (TWO_GROUP_TOST_LOWER_ERR_KEY, "edit.tg.tost_lower.error"),
        (TWO_GROUP_TOST_UPPER_ERR_KEY, "edit.tg.tost_upper.error"),
        (TWO_GROUP_TOST_ORDER_ERR_KEY, "edit.tg.tost_order.error"),
    ] {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, wid, "alert", err, None, None, true, None);
        }
    }
}

fn bootstrap_ci_draft_keys(spec: &AnalysisSpec, prefix: &str) -> (Id, Id) {
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    (Id::unique((prefix, "bootstrap_resamples", spec.id.as_str(), sid)), Id::unique((prefix, "bootstrap_seed", spec.id.as_str(), sid)))
}

pub(super) fn clear_bootstrap_ci_errors(state: &mut StatsModalsEguiState, prefix: &str) {
    state.numeric_field_errors.remove(&format!("{prefix}.bootstrap_resamples"));
    state.numeric_field_errors.remove(&format!("{prefix}.bootstrap_seed"));
}

pub(super) fn clear_bootstrap_ci_state(ctx: &egui::Context, state: &mut StatsModalsEguiState, spec: &AnalysisSpec, prefix: &str) {
    clear_bootstrap_ci_errors(state, prefix);
    let (resamples_key, seed_key) = bootstrap_ci_draft_keys(spec, prefix);
    ctx.data_mut(|d| {
        d.remove::<String>(resamples_key);
        d.remove::<String>(seed_key);
    });
}

/// Shared Bootstrap CI controls (enable checkbox, BCa/Percentile method selector, resample count
/// `B`, and deterministic RNG seed) used by Descriptive Statistics parameter dialogs.
#[allow(clippy::too_many_arguments)]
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
        if current.is_some() {
            on_change(None);
        } else {
            on_change(Some(BootstrapCiSpec::default()));
        }
    });
    render_bootstrap_ci_fields(form, state, spec, current, prefix, locale, on_change);
}

#[allow(clippy::too_many_arguments)]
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
    let (resamples_key, seed_key) = bootstrap_ci_draft_keys(spec, prefix);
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

    let mut resamples_draft: String = form.ui.ctx().data(|d| d.get_temp(resamples_key)).unwrap_or_else(|| format!("{}", boot.resamples));
    let mut seed_draft: String = form.ui.ctx().data(|d| d.get_temp(seed_key)).unwrap_or_else(|| format!("{}", boot.seed));
    let resamples_label = tr(locale, "bootstrap.resamples");
    let seed_label = tr(locale, "bootstrap.seed");

    form.horizontal_wrapped(|row| {
        row.ui.label(resamples_label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(76.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut resamples_draft).id(resamples_key))
        });
        row.record_visible(&resp, &resamples_err_key, "textbox", resamples_label, None, Some(serde_json::json!(resamples_draft)), true, None);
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
            ui.add_sized(Vec2::new(88.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut seed_draft).id(seed_key))
        });
        row.record_visible(&s_resp, &seed_err_key, "textbox", seed_label, None, Some(serde_json::json!(seed_draft)), true, None);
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
            form.record_visible(&err_resp, &wid, "alert", err, None, None, true, None);
        }
    }
}

/// Formats a JZS Cauchy prior scale `r` for the editable text box without truncating small
/// positive values (e.g., `1e-5`) to `"0.0000"` or silently rounding user-entered decimals.
pub(crate) fn format_prior_scale_r(r: f64) -> String {
    if !r.is_finite() {
        return format!("{r}");
    }
    if (r - std::f64::consts::FRAC_1_SQRT_2).abs() <= 1e-12 {
        return String::from("0.7071");
    }
    if (r - std::f64::consts::SQRT_2).abs() <= 1e-12 {
        return String::from("1.4142");
    }
    if r > 0.0 && !(1e-4..1e6).contains(&r) { format!("{r:e}") } else { format!("{r}") }
}

#[allow(clippy::too_many_arguments)]
fn render_bayes_factor_controls(
    form: &mut FormCtx<'_>,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    t: &TwoGroupSpec,
    bf_en: &ControlEnablement,
    locale: &str,
    intents: &mut PendingUiIntents,
) {
    let sid = spec.source_sheet_id.as_ref().map_or("", curvebook_doc::SheetId::as_str);
    let r_key = Id::unique(("edit_tg_bf_prior_scale", spec.id.as_str(), sid));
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
    let canonical = format_prior_scale_r(bf.prior_scale_r);
    let mut r_draft: String = form.ui.ctx().data(|d| d.get_temp(r_key)).unwrap_or_else(|| canonical.clone());
    let label = tr(locale, "two_group.bf.prior_scale");

    form.ui.add_space(2.0);
    form.horizontal_wrapped(|row| {
        row.ui.label(label);
        let resp = crate::egui_shell::ui_kit::input_border_scope(row.ui, row.tokens, |ui| {
            ui.add_sized(Vec2::new(76.0, 22.0), crate::egui_shell::ui_kit::singleline_text_edit(&mut r_draft).id(r_key))
        });
        row.record_visible(&resp, TWO_GROUP_BF_SCALE_ERR_KEY, "textbox", label, None, Some(serde_json::json!(r_draft)), true, None);
        if resp.changed() {
            row.ui.ctx().data_mut(|d| d.insert_temp(r_key, r_draft.clone()));
            let parsed_opt = parse_localized_number_input(&r_draft, &app.locale_preset).filter(|v| v.is_finite() && *v > 0.0);
            if let Some(parsed) = parsed_opt {
                state.numeric_field_errors.remove(TWO_GROUP_BF_SCALE_ERR_KEY);
                edit_two_group(spec, intents, |tg| tg.bayes_factor = Some(BayesFactorSpec { prior_scale_r: parsed }));
            } else {
                state.numeric_field_errors.insert(String::from(TWO_GROUP_BF_SCALE_ERR_KEY), tr(locale, "two_group.bf.prior_scale_err").to_owned());
            }
        } else if !resp.has_focus() && !state.numeric_field_errors.contains_key(TWO_GROUP_BF_SCALE_ERR_KEY) && r_draft != canonical {
            row.ui.ctx().data_mut(|d| d.insert_temp(r_key, canonical.clone()));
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
                row.ui.ctx().data_mut(|d| d.insert_temp(r_key, format_prior_scale_r(pval)));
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
        form.record_visible(&err_resp, "edit.tg.bf_prior_scale.error", "alert", err, None, None, true, None);
    }
}

#[cfg(test)]
mod tests {
    use super::format_prior_scale_r;

    #[test]
    fn format_prior_scale_r_preserves_small_and_precise_values() {
        assert_eq!(format_prior_scale_r(0.00001), "1e-5");
        assert_eq!(format_prior_scale_r(0.12345), "0.12345");
        assert_eq!(format_prior_scale_r(std::f64::consts::FRAC_1_SQRT_2), "0.7071");
        assert_eq!(format_prior_scale_r(1.0), "1");
        assert_eq!(format_prior_scale_r(std::f64::consts::SQRT_2), "1.4142");
    }
}
