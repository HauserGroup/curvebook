//! Two-group comparison design controls (`TwoGroupComparison`).

use curvebook_doc::{AnalysisKind, AnalysisSpec, TableArchetype, TwoGroupMethod, TwoGroupSpec};
use egui::{Id, TextEdit, Ui, Vec2};

use crate::UiApp;
use crate::dialogs_canvas::EditAnalysisParametersState;
use crate::grid_view::parse_localized_number_input;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{
    ControlEnablement, r1_paired_or_matched_allowed, r2_assume_gaussian_allowed, r2_two_group_lognormal_allowed, r4_two_group_graph_differences,
    r4_two_group_nonparametric_options, r4_two_group_welch_correction,
};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens, UiIntent};

use super::StatsModalsEguiState;
use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};

const TWO_GROUP_HYP_ERR_KEY: &str = "edit.two_group.hypothetical";
const TWO_GROUP_BM_COUNT_ERR_KEY: &str = "edit.tg.bm_permutation_count";
const TWO_GROUP_BM_SEED_ERR_KEY: &str = "edit.tg.bm_permutation_seed";
const BM_MIN_PERMS: u32 = 100;
const BM_MAX_PERMS: u32 = 100_000;
const BM_DEFAULT_PERMS: u32 = 10_000;

fn edit_two_group(spec: &AnalysisSpec, intents: &mut PendingUiIntents, mutate: impl FnOnce(&mut TwoGroupSpec)) {
    edit_analysis_draft(spec, intents, |kind| {
        if let AnalysisKind::TwoGroupComparison(tg) = kind {
            mutate(tg);
        }
    });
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
        edit_two_group(spec, intents, |tg| tg.method = method);
    }

    render_two_group_hypothetical_row(&mut form, app, state, spec, t.method, locale, intents);
    render_brunner_munzel_permutation_controls(&mut form, state, spec, t, locale, intents);
    form.ui.add_space(4.0);

    let diff_en = r4_two_group_graph_differences(t.method);
    let np_en = r4_two_group_nonparametric_options(t.method);
    let welch_checked = ep.welch_correction || matches!(t.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT);
    enum TwoGroupOption {
        TwoTailed,
        EffectSizes,
        DialogClick(&'static str),
    }
    form.check_list(
        [
            CheckItem::new("edit.tg.two_tailed", "Two-tailed P value", t.two_tailed, TwoGroupOption::TwoTailed),
            CheckItem::new("edit.compute_effect_sizes", "Effect sizes (Cohen's d)", t.compute_effect_sizes, TwoGroupOption::EffectSizes),
            CheckItem::new("edit.two_group.welch", "Welch's correction", welch_checked, TwoGroupOption::DialogClick("edit.two_group.welch"))
                .with_enablement(welch_en),
            CheckItem::new(
                "edit.two_group.graph_differences",
                "Graph differences",
                ep.graph_differences,
                TwoGroupOption::DialogClick("edit.two_group.graph_differences"),
            )
            .with_enablement(diff_en),
            CheckItem::new("edit.two_group.graph_ranks", "Graph ranks", ep.graph_ranks, TwoGroupOption::DialogClick("edit.two_group.graph_ranks"))
                .with_enablement(np_en.clone()),
            CheckItem::new(
                "edit.two_group.hodges_lehmann",
                "Hodges-Lehmann CI",
                ep.hodges_lehmann_ci,
                TwoGroupOption::DialogClick("edit.two_group.hodges_lehmann"),
            )
            .with_enablement(np_en),
        ],
        |opt| match opt {
            TwoGroupOption::TwoTailed => edit_two_group(spec, intents, |tg| tg.two_tailed = !t.two_tailed),
            TwoGroupOption::EffectSizes => edit_two_group(spec, intents, |tg| tg.compute_effect_sizes = !t.compute_effect_sizes),
            TwoGroupOption::DialogClick(wid) => intents.push(UiIntent::DialogWidgetClick { widget_id: String::from(wid) }),
        },
    );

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
        let resp = row.ui.add_sized(Vec2::new(88.0, 22.0), TextEdit::singleline(&mut hyp_draft).id(hyp_key));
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
        let resp = row.ui.add_sized(Vec2::new(76.0, 22.0), TextEdit::singleline(&mut count_draft).id(count_key));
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
        let s_resp = row.ui.add_sized(Vec2::new(88.0, 22.0), TextEdit::singleline(&mut seed_draft).id(seed_key));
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

    for (err_key, wid) in [
        (TWO_GROUP_BM_COUNT_ERR_KEY, "edit.tg.bm_permutation_count.error"),
        (TWO_GROUP_BM_SEED_ERR_KEY, "edit.tg.bm_permutation_seed.error"),
    ] {
        if let Some(err) = state.numeric_field_errors.get(err_key) {
            let err_resp = form.ui.add(egui::Label::new(egui::RichText::new(err).small().color(form.tokens.error)).wrap().selectable(true));
            form.record_visible(&err_resp, wid, "alert", err, None, None, true, None);
        }
    }
}
