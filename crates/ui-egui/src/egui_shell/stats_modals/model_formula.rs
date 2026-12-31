//! GLM, Cox, Survival, Multiple-Imputation, and MV model-and-formula controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, CoxTieMethod, FormulaTerm, GlmFamily, ModelFormulaSpec, MultivariateSpec, ProjectDocument, SurvivalAnalysisSpec,
    SurvivalOtherValuePolicy, SurvivalStatusCode, SurvivalStatusCodes, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::dialogs_canvas::toggle_sorted_col;
use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r_km_trend_test};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, edit_analysis_draft};
use crate::egui_shell::stat_anova_modal::column_titles_for_draft;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};

use super::helpers::{render_dataset_checklist, render_mv_role_badge, resolve_source_data_sheet};

const MAX_FORMULA_DISPLAY_TERMS: usize = 64;

fn collect_term_combinations(
    n: usize,
    k: usize,
    start: usize,
    cur: &mut Vec<usize>,
    out: &mut Vec<Vec<usize>>,
    max_terms: usize,
    truncated: &mut bool,
) {
    if out.len() >= max_terms {
        *truncated = true;
        return;
    }
    if cur.len() == k {
        out.push(cur.clone());
        return;
    }
    let remaining_needed = k - cur.len();
    for i in start..=n.saturating_sub(remaining_needed) {
        if out.len() >= max_terms {
            *truncated = true;
            return;
        }
        cur.push(i);
        collect_term_combinations(n, k, i + 1, cur, out, max_terms, truncated);
        cur.pop();
    }
}

fn format_formula_term(term: FormulaTerm, name: &impl Fn(usize) -> String) -> String {
    match term {
        FormulaTerm::Main(c) => name(c),
        FormulaTerm::Interaction2(a, b) => format!("{}:{}", name(a), name(b)),
        FormulaTerm::Interaction3(a, b, c) => format!("{}:{}:{}", name(a), name(b), name(c)),
        FormulaTerm::Power { column, degree } => format!("{}^{degree}", name(column)),
        FormulaTerm::Sqrt(c) => format!("sqrt({})", name(c)),
        FormulaTerm::Ln(c) => format!("ln({})", name(c)),
        FormulaTerm::Log10(c) => format!("log10({})", name(c)),
    }
}

fn format_model_formula_terms(formula: &ModelFormulaSpec, name: &impl Fn(usize) -> String) -> String {
    formula.terms.iter().enumerate().map(|(i, &t)| format!("β{}·{}", i + 1, format_formula_term(t, name))).collect::<Vec<_>>().join(" + ")
}

pub(super) fn build_live_symbolic_formula(spec: &AnalysisSpec, doc: &ProjectDocument) -> Option<String> {
    let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
    let name = |col: usize| titles.get(col).cloned().unwrap_or_else(|| format!("X{}", col + 1));
    match &spec.kind {
        AnalysisKind::FactorialAnova(f) if !f.multifactor_columns.is_empty() => {
            let y = f.response_column.map_or_else(|| String::from("Y"), name);
            let terms: Vec<String> = f.multifactor_columns.iter().map(|&c| name(c)).collect();
            let order_cap = f.max_interaction_order.clamp_or_lo(1, terms.len());
            let mut subsets: Vec<Vec<usize>> = Vec::new();
            let mut truncated = false;
            for ord in 1..=order_cap {
                collect_term_combinations(terms.len(), ord, 0, &mut Vec::new(), &mut subsets, MAX_FORMULA_DISPLAY_TERMS, &mut truncated);
                if truncated {
                    break;
                }
            }
            if truncated {
                let factor_list = terms.join(" + ");
                Some(format!("{y} ~ ({factor_list})^{order_cap}  [{} factors, up to {order_cap}-way]", terms.len()))
            } else {
                let rhs = subsets
                    .iter()
                    .map(|sub| sub.iter().map(|&idx| terms[idx].as_str()).collect::<Vec<_>>().join(":"))
                    .collect::<Vec<_>>()
                    .join(" + ");
                Some(format!("{y} ~ {rhs}"))
            }
        }
        AnalysisKind::Ancova(anc) => {
            let y = name(anc.response_column);
            let grp = name(anc.group_column);
            let covs = if anc.covariate_columns.is_empty() {
                String::from("X")
            } else {
                anc.covariate_columns.iter().map(|&c| name(c)).collect::<Vec<_>>().join(" + ")
            };
            if anc.test_homogeneity_of_slopes {
                Some(format!("{y} ~ {grp} + {covs}  [+ {grp}:covariate slope check]"))
            } else {
                Some(format!("{y} ~ {grp} + {covs}"))
            }
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            let y = name(glm.response_column);
            let lhs = match glm.family {
                GlmFamily::Linear => y,
                GlmFamily::Logistic => format!("logit(P({y}=1))"),
                GlmFamily::Poisson | GlmFamily::NegativeBinomial => format!("log(E[{y}])"),
            };
            if let Some(formula) = glm.formula.as_ref().filter(|f| !f.terms.is_empty()) {
                let rhs = format_model_formula_terms(formula, &name);
                if formula.include_intercept { Some(format!("{lhs} ~ β₀ + {rhs}")) } else { Some(format!("{lhs} ~ {rhs}  [no intercept]")) }
            } else {
                let preds = if glm.predictor_columns.is_empty() {
                    String::from("1")
                } else {
                    glm.predictor_columns.iter().enumerate().map(|(i, &c)| format!("β{}·{}", i + 1, name(c))).collect::<Vec<_>>().join(" + ")
                };
                Some(format!("{lhs} ~ β₀ + {preds}"))
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { predictor_columns, formula, .. }) => {
            let preds = if let Some(f) = formula.as_ref().filter(|f| !f.terms.is_empty()) {
                format_model_formula_terms(f, &name)
            } else if predictor_columns.is_empty() {
                String::from("0")
            } else {
                predictor_columns.iter().enumerate().map(|(i, &c)| format!("β{}·{}", i + 1, name(c))).collect::<Vec<_>>().join(" + ")
            };
            Some(format!("h(t | X) = h₀(t) · exp({preds})"))
        }
        _ => None,
    }
}

pub(super) fn render_stat_mv_data_tab(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src)) else {
        return;
    };
    let TableArchetype::MultipleVariables(mv) = &ds.archetype else {
        render_dataset_checklist(ui, doc, spec, tokens, meta, intents);
        return;
    };

    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Multivariate Variable Role Binding",
        "Assign columns from your Multiple Variables table to response, predictor, grouping, or survival roles.",
    );
    let n_vars = mv.variables.len();
    match &spec.kind {
        AnalysisKind::Ancova(anc) => {
            form.section_title_with_tooltip(
                tr(form.tokens.locale, "ancova.section.variables"),
                "Assign the numeric response, grouping factor, and continuous covariate(s) for ANCOVA.",
            );
            enum AncovaRole {
                Resp,
                Group,
                Cov,
            }
            for (idx, var) in mv.variables.iter().enumerate() {
                form.horizontal_wrapped(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    let cov_en = if anc.response_column == idx || anc.group_column == idx {
                        ControlEnablement::disabled("Response or grouping variable cannot also be a covariate.")
                    } else {
                        ControlEnablement::enabled()
                    };
                    if let Some(role) = row.toggle_row([
                        SegmentItem::new(format!("edit.ancova.resp.{idx}"), "Response (Y)", AncovaRole::Resp, anc.response_column == idx),
                        SegmentItem::new(format!("edit.ancova.group.{idx}"), "Group", AncovaRole::Group, anc.group_column == idx),
                        SegmentItem::new(format!("edit.ancova.cov.{idx}"), "Covariate", AncovaRole::Cov, anc.covariate_columns.contains(&idx))
                            .with_enablement(cov_en),
                    ]) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::Ancova(a) = kind {
                                match role {
                                    AncovaRole::Resp => {
                                        let prev = a.response_column;
                                        a.response_column = idx;
                                        if a.group_column == idx {
                                            a.group_column = if prev != idx { prev } else { (0..n_vars).find(|&c| c != idx).unwrap_or(idx) };
                                        }
                                        let cur_grp = a.group_column;
                                        a.covariate_columns.retain(|&c| c != idx && c != cur_grp);
                                    }
                                    AncovaRole::Group => {
                                        let prev = a.group_column;
                                        a.group_column = idx;
                                        if a.response_column == idx {
                                            a.response_column = if prev != idx { prev } else { (0..n_vars).find(|&c| c != idx).unwrap_or(idx) };
                                        }
                                        let cur_resp = a.response_column;
                                        a.covariate_columns.retain(|&c| c != idx && c != cur_resp);
                                    }
                                    AncovaRole::Cov => {
                                        let _ = toggle_sorted_col(&mut a.covariate_columns, idx);
                                    }
                                }
                                if a.group_column != anc.group_column {
                                    // The control and pairs were levels of the previous group column.
                                    super::reset_level_numbers(&mut a.multiplicity);
                                }
                            }
                        });
                    }
                });
            }
        }
        AnalysisKind::GeneralizedLinearModel(glm) => {
            form.section_title_with_tooltip("Response (Y) Variable", "Select the single dependent outcome column predicted by the regression model.");
            for (idx, var) in mv.variables.iter().enumerate() {
                form.horizontal(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    if row.modal_radio(&format!("edit.glm.resp.{idx}"), &var.title, glm.response_column == idx, &ControlEnablement::enabled()) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                                g.response_column = idx;
                                g.predictor_columns.retain(|&c| c != idx);
                                g.formula = None;
                            }
                        });
                    }
                });
            }
            form.ui.add_space(6.0);
            form.section_title_with_tooltip(
                "Predictor Covariates (X)",
                "Select one or more independent explanatory columns included on the right-hand side of the model.",
            );
            if glm.formula.as_ref().is_some_and(|f| !f.terms.is_empty()) {
                form.ui.label(
                    egui::RichText::new("Custom formula active; changing predictors below resets the formula to additive main effects.")
                        .small()
                        .color(form.tokens.text_muted),
                );
            }
            for (idx, var) in mv.variables.iter().enumerate() {
                let en = if glm.response_column == idx {
                    ControlEnablement::disabled("Outcome variable cannot also be a predictor.")
                } else {
                    ControlEnablement::enabled()
                };
                if form.modal_checkbox(&format!("edit.glm.pred.{idx}"), &var.title, glm.predictor_columns.contains(&idx), &en) {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::GeneralizedLinearModel(g) = kind {
                            toggle_sorted_col(&mut g.predictor_columns, idx);
                            g.formula = None;
                        }
                    });
                }
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { time_column, status_column, predictor_columns, formula, .. }) => {
            form.section_title_with_tooltip(
                "Time-to-Event & Status Indicator",
                "Assign the elapsed time column and binary event indicator (1 = event, 0 = censored) for survival modeling.",
            );
            if formula.as_ref().is_some_and(|f| !f.terms.is_empty()) {
                form.ui.label(
                    egui::RichText::new("Custom formula active; changing covariates below resets the formula to additive main effects.")
                        .small()
                        .color(form.tokens.text_muted),
                );
            }
            enum CoxRole {
                Time,
                Status,
                Pred,
            }
            for (idx, var) in mv.variables.iter().enumerate() {
                form.horizontal_wrapped(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    let pred_en = if *time_column == idx || *status_column == idx {
                        ControlEnablement::disabled("Time/status column cannot be a covariate.")
                    } else {
                        ControlEnablement::enabled()
                    };
                    if let Some(role) = row.toggle_row([
                        SegmentItem::new(format!("edit.cox.time.{idx}"), "Time", CoxRole::Time, *time_column == idx),
                        SegmentItem::new(format!("edit.cox.status.{idx}"), "Event (0/1)", CoxRole::Status, *status_column == idx),
                        SegmentItem::new(format!("edit.cox.pred.{idx}"), "Covariate", CoxRole::Pred, predictor_columns.contains(&idx))
                            .with_enablement(pred_en),
                    ]) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards {
                                time_column: tc,
                                status_column: sc,
                                predictor_columns: pc,
                                formula: fm,
                                ..
                            }) = kind
                            {
                                *fm = None;
                                match role {
                                    CoxRole::Time => {
                                        let prev_tc = *tc;
                                        *tc = idx;
                                        if *sc == idx {
                                            *sc = if prev_tc != idx { prev_tc } else { (0..n_vars).find(|&c| c != idx).unwrap_or(idx) };
                                        }
                                        let cur_sc = *sc;
                                        pc.retain(|&c| c != idx && c != cur_sc);
                                    }
                                    CoxRole::Status => {
                                        let prev_sc = *sc;
                                        *sc = idx;
                                        if *tc == idx {
                                            *tc = if prev_sc != idx { prev_sc } else { (0..n_vars).find(|&c| c != idx).unwrap_or(idx) };
                                        }
                                        let cur_tc = *tc;
                                        pc.retain(|&c| c != idx && c != cur_tc);
                                    }
                                    CoxRole::Pred => {
                                        let _ = toggle_sorted_col(pc, idx);
                                    }
                                }
                            }
                        });
                    }
                });
            }
        }
        AnalysisKind::FactorialAnova(f) => {
            form.section_title_with_tooltip(
                "Outcome (Y) & Categorical Factors",
                "Assign the dependent outcome column and categorical grouping factor(s) for the factorial model.",
            );
            let locked = f
                .control_factor
                .or_else(|| curvebook_stats::anova::resolve_reference_factor(&ds.archetype, &spec.selected_data_sets, f))
                .filter(|_| f.names_levels());
            let pinned =
                curvebook_doc::FactorialAnovaSpec { control_factor: locked.or(f.control_factor), preselected_pairs: Vec::new(), ..f.clone() };
            for (idx, var) in mv.variables.iter().enumerate() {
                let is_locked = locked.and_then(|factor| f.multifactor_columns.get(factor)) == Some(&idx);
                let change_en = if is_locked {
                    ControlEnablement::disabled(tr(form.tokens.locale, "stat_params.fac.reference_blocks_change"))
                } else {
                    ControlEnablement::enabled()
                };
                form.horizontal_wrapped(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    let fac_en = if f.response_column == Some(idx) {
                        ControlEnablement::disabled("Outcome column cannot also be a factor.")
                    } else {
                        change_en.clone()
                    };
                    if let Some(is_resp) = row.toggle_row([
                        SegmentItem::new(format!("edit.fac.resp.{idx}"), "Response (Y)", true, f.response_column == Some(idx))
                            .with_enablement(change_en),
                        SegmentItem::new(format!("edit.fac.col.{idx}"), "Factor", false, f.multifactor_columns.contains(&idx))
                            .with_enablement(fac_en),
                    ]) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::FactorialAnova(fa) = kind {
                                if is_resp {
                                    fa.response_column = Some(idx);
                                    super::factorial_mv::set_factor_columns(
                                        fa,
                                        &pinned,
                                        f.multifactor_columns.iter().copied().filter(|&c| c != idx).collect(),
                                    );
                                } else {
                                    let mut factors = f.multifactor_columns.clone();
                                    toggle_sorted_col(&mut factors, idx);
                                    super::factorial_mv::set_factor_columns(fa, &pinned, factors);
                                }
                                if fa.three_way && fa.multifactor_columns.len() != 3 {
                                    fa.set_three_way(false, false);
                                }
                            }
                        });
                    }
                });
            }
        }
        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_time_column, mv_status_column, mv_group_column, mv_group_columns, .. }) => {
            form.section_title_with_tooltip(
                "Kaplan-Meier MV Column Roles",
                "Assign time, event status (1 = event, 0 = censored), and optional grouping cohort columns.",
            );
            enum KmRole {
                Time,
                Status,
                Group,
            }
            for (idx, var) in mv.variables.iter().enumerate() {
                let is_group = *mv_group_column == Some(idx) || mv_group_columns.contains(&idx);
                form.horizontal_wrapped(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    if let Some(role) = row.toggle_row([
                        SegmentItem::new(format!("edit.km.time.{idx}"), "Time", KmRole::Time, *mv_time_column == Some(idx)),
                        SegmentItem::new(format!("edit.km.status.{idx}"), "Status", KmRole::Status, *mv_status_column == Some(idx)),
                        SegmentItem::new(format!("edit.km.group.{idx}"), "Cohort", KmRole::Group, is_group),
                    ]) {
                        let mut next = spec.clone();
                        if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                            multiplicity,
                            mv_time_column: tc,
                            mv_status_column: sc,
                            mv_group_column: gc,
                            mv_group_columns: gcs,
                            ..
                        }) = &mut next.kind
                        {
                            let prev_group = (*gc, gcs.clone());
                            match role {
                                KmRole::Time => {
                                    *tc = Some(idx);
                                    if *sc == Some(idx) {
                                        *sc = None;
                                    }
                                    if *gc == Some(idx) {
                                        *gc = None;
                                    }
                                    gcs.retain(|&c| c != idx);
                                }
                                KmRole::Status => {
                                    *sc = Some(idx);
                                    if *tc == Some(idx) {
                                        *tc = None;
                                    }
                                    if *gc == Some(idx) {
                                        *gc = None;
                                    }
                                    gcs.retain(|&c| c != idx);
                                }
                                KmRole::Group => {
                                    if !gcs.is_empty() {
                                        let added = toggle_sorted_col(gcs, idx);
                                        *gc = None;
                                        if added {
                                            if *tc == Some(idx) {
                                                *tc = None;
                                            }
                                            if *sc == Some(idx) {
                                                *sc = None;
                                            }
                                        }
                                    } else {
                                        *gc = if *gc == Some(idx) { None } else { Some(idx) };
                                        if *gc == Some(idx) {
                                            if *tc == Some(idx) {
                                                *tc = None;
                                            }
                                            if *sc == Some(idx) {
                                                *sc = None;
                                            }
                                        }
                                    }
                                }
                            }
                            if *gc != prev_group.0 || *gcs != prev_group.1 {
                                // The control and pairs were levels of the previous cohort column(s).
                                super::reset_level_numbers(multiplicity);
                                next.level_numbering.clear();
                            }
                        }
                        intents.push(crate::egui_shell::UiIntent::SetEditParamsDraft { spec: Box::new(next) });
                    }
                });
            }
        }
        AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation { response_column, predictor_columns, .. }) => {
            form.section_title_with_tooltip(
                "Pooled Regression Variables (Optional)",
                "Optionally fit a single pooled regression across specified predictor and outcome columns.",
            );
            for (idx, var) in mv.variables.iter().enumerate() {
                form.horizontal_wrapped(|row| {
                    render_mv_role_badge(row.ui, row.tokens, var.role, var.role_inferred);
                    row.ui.label(&var.title);
                    if let Some(is_outcome) = row.toggle_row([
                        SegmentItem::new(format!("edit.mi.resp.{idx}"), "Outcome", true, *response_column == Some(idx)),
                        SegmentItem::new(format!("edit.mi.pred.{idx}"), "Predictor", false, predictor_columns.contains(&idx)),
                    ]) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::Multivariate(MultivariateSpec::MultipleImputation {
                                response_column: rc,
                                predictor_columns: pc,
                                ..
                            }) = kind
                            {
                                if is_outcome {
                                    *rc = if *rc == Some(idx) { None } else { Some(idx) };
                                    if *rc == Some(idx) {
                                        pc.retain(|&c| c != idx);
                                    }
                                } else {
                                    let was_present = pc.contains(&idx);
                                    toggle_sorted_col(pc, idx);
                                    if !was_present && *rc == Some(idx) {
                                        *rc = None;
                                    }
                                }
                            }
                        });
                    }
                });
            }
        }
        _ => render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents),
    }
}

pub(super) fn render_survival_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut super::StatsModalsEguiState,
    spec: &AnalysisSpec,
    surv: &SurvivalAnalysisSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let mut form = FormCtx::modal(ui, tokens, meta);
    match surv {
        SurvivalAnalysisSpec::CoxProportionalHazards { tie_method, event_code, censored_code, status_codes, treat_other_as, .. } => {
            form.section_title_with_tooltip(
                "Tied Failure Likelihood Handling",
                "Approximation used in Cox partial likelihood when multiple subjects experience events at the exact same time (Efron is more accurate than Breslow).",
            );
            if let Some(tm) = form.radio_grid(
                [
                    RadioItem::new("edit.cox.efron", "Efron approximation (recommended default)", CoxTieMethod::Efron),
                    RadioItem::new("edit.cox.breslow", "Breslow partial likelihood", CoxTieMethod::Breslow),
                    RadioItem::new("edit.cox.exact", "Exact discrete conditional likelihood", CoxTieMethod::Exact),
                ],
                |&m| *tie_method == m,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { tie_method: tm_mut, .. }) = kind {
                        *tm_mut = tm;
                    }
                });
            }
            form.ui.add_space(6.0);
            render_survival_status_coding(
                &mut form,
                state,
                &SurvivalStatusCoding {
                    locale_preset: &app.locale_preset,
                    spec,
                    event_code: *event_code,
                    censored_code: *censored_code,
                    status_codes: status_codes.as_ref(),
                    treat_other_as: *treat_other_as,
                },
                intents,
            );
        }
        SurvivalAnalysisSpec::KaplanMeier {
            log_rank_mantel_cox,
            gehan_breslow_wilcoxon,
            trend_test,
            asymmetrical_greenwood_ci,
            mv_group_column,
            mv_group_columns,
            event_code,
            censored_code,
            status_codes,
            treat_other_as,
            ratio_median_ci,
            compute_rmst,
            rmst_horizon,
            reference_group,
            ..
        } => {
            let locale = form.tokens.locale;
            form.section_title_with_tooltip(
                "Survival Curve Comparison Tests",
                "Choose log-rank (equal time weighting), Gehan-Breslow-Wilcoxon (early events weighted more), or trend tests.",
            );
            let grp_count = state.predicate_cache.survival_group_count(
                app.mutation_seq(),
                doc,
                spec.source_sheet_id.as_ref(),
                &spec.selected_data_sets,
                *mv_group_column,
                mv_group_columns,
            );
            let trend_en = r_km_trend_test(grp_count);
            form.check_list(
                [
                    CheckItem::new("edit.km.mantel_cox", "Log-rank (Mantel-Cox) test", *log_rank_mantel_cox, 0u8),
                    CheckItem::new("edit.km.gehan", "Gehan-Breslow-Wilcoxon test", *gehan_breslow_wilcoxon, 1),
                    CheckItem::new("edit.km.trend", "Log-rank test for trend (>= 3 cohorts)", *trend_test, 2).with_enablement(trend_en),
                    CheckItem::new("edit.km.asym_ci", "Asymmetrical ln(-ln S(t)) Greenwood CI bounds", *asymmetrical_greenwood_ci, 3),
                    CheckItem::new("edit.km.ratio_median_ci", tr(locale, "stat_params.km.ratio_median_ci"), *ratio_median_ci, 4),
                    CheckItem::new("edit.km.rmst", tr(locale, "stat_params.km.compute_rmst"), *compute_rmst, 5),
                ],
                |idx| {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                            log_rank_mantel_cox: mc,
                            gehan_breslow_wilcoxon: gb,
                            trend_test: tt,
                            asymmetrical_greenwood_ci: ac,
                            ratio_median_ci: rmc,
                            compute_rmst: rm,
                            rmst_horizon: rh,
                            ..
                        }) = kind
                        {
                            match idx {
                                0 => *mc = !*mc,
                                1 => *gb = !*gb,
                                2 => *tt = !*tt,
                                3 => *ac = !*ac,
                                4 => *rmc = !*rmc,
                                _ => {
                                    *rm = !*rm;
                                    if !*rm {
                                        *rh = None;
                                    }
                                }
                            }
                        }
                    });
                },
            );
            if *compute_rmst {
                form.ui.add_space(4.0);
                let saved_had_default_rmst = doc.result_sheet(&spec.id).is_some_and(|existing| {
                    matches!(
                        &existing.analysis.kind,
                        AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { compute_rmst: true, rmst_horizon: None, .. })
                    )
                });
                let hint_key = if saved_had_default_rmst { "stat_params.km.rmst_horizon_hint" } else { "stat_params.km.rmst_horizon_required_hint" };
                let mut updated_tau: Option<Option<f64>> = None;
                form.ui.horizontal(|ui| {
                    let mut row_form = FormCtx::modal(ui, form.tokens, form.meta);
                    updated_tau = super::linear_regression::render_optional_numeric_input(
                        &mut row_form,
                        state,
                        &app.locale_preset,
                        super::linear_regression::OptionalNumericInputSpec {
                            salt: ("km_rmst_tau", spec.id.as_str()),
                            widget_id: "edit.km.rmst_horizon",
                            label: tr(locale, "stat_params.km.rmst_horizon"),
                            hint: tr(locale, hint_key),
                            current: *rmst_horizon,
                        },
                    );
                });
                super::linear_regression::render_numeric_field_errors(&mut form, state, &["edit.km.rmst_horizon"]);
                if let Some(new_tau) = updated_tau {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { rmst_horizon: rh, .. }) = kind {
                            *rh = new_tau;
                        }
                    });
                }
            } else {
                state.numeric_field_errors.remove("edit.km.rmst_horizon");
            }
            form.ui.add_space(6.0);
            render_survival_status_coding(
                &mut form,
                state,
                &SurvivalStatusCoding {
                    locale_preset: &app.locale_preset,
                    spec,
                    event_code: *event_code,
                    censored_code: *censored_code,
                    status_codes: status_codes.as_ref(),
                    treat_other_as: *treat_other_as,
                },
                intents,
            );
            form.ui.add_space(6.0);
            render_km_reference_cohort_picker(&mut form, doc, spec, reference_group.as_ref(), intents);
            form.ui.add_space(6.0);
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
    }
}

fn render_km_reference_cohort_picker(
    form: &mut FormCtx<'_>,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    current: Option<&curvebook_doc::StableGroupRef>,
    intents: &mut PendingUiIntents,
) {
    use curvebook_doc::StableGroupRef;
    let Some(src) = spec.source_sheet_id.as_ref().and_then(|id| resolve_source_data_sheet(doc, id)) else {
        return;
    };
    let choices: Vec<(StableGroupRef, String)> = match &src.archetype {
        TableArchetype::Survival(t) => t.cohorts.iter().enumerate().map(|(i, c)| (StableGroupRef::Column { index: i }, c.title.clone())).collect(),
        TableArchetype::MultipleVariables(mv) => {
            let group_col = match &spec.kind {
                AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, .. }) => *mv_group_column,
                _ => None,
            };
            group_col
                .and_then(|gc| mv.variables.get(gc))
                .map(|v| v.ordered_levels().into_iter().map(|l| (StableGroupRef::Level { label: l.level.clone() }, l.level)).collect())
                .unwrap_or_default()
        }
        _ => Vec::new(),
    };
    if choices.len() < 2 {
        return;
    }
    form.section_title_with_tooltip(
        "Reference Cohort (HR Denominator)",
        "Selects the reference cohort for Hazard Ratio direction (HR = hazard(other) / hazard(reference)) across two-cohort, vs-control, and pairwise comparisons involving this cohort.",
    );
    let cur_label = match current {
        None => String::from("Default (second cohort)"),
        Some(target) => choices.iter().find(|(cand, _)| cand == target).map_or_else(
            || match target {
                StableGroupRef::Column { index } => format!("Missing cohort #{}", index + 1),
                StableGroupRef::Level { label } => format!("Missing cohort \"{label}\""),
            },
            |(_, lbl)| lbl.clone(),
        ),
    };
    let mut chosen: Option<Option<StableGroupRef>> = None;
    let resp =
        crate::egui_shell::widgets::dropdown("edit.km.reference_group", &cur_label).width(220.0).emphasized_border(true).show_ui(form.ui, |ui| {
            let is_default = current.is_none();
            if ui
                .add(crate::egui_shell::ui_kit::egui_button(ui, "Default (second cohort)", crate::egui_shell::ui_kit::ButtonRole::Toggle, is_default))
                .clicked()
                && !is_default
            {
                chosen = Some(None);
                ui.close();
            }
            for (ref_val, lbl) in &choices {
                let selected = current == Some(ref_val);
                if ui.add(crate::egui_shell::ui_kit::egui_button(ui, lbl, crate::egui_shell::ui_kit::ButtonRole::Toggle, selected)).clicked()
                    && !selected
                {
                    chosen = Some(Some(ref_val.clone()));
                    ui.close();
                }
            }
        });
    form.record_response(
        &resp.response,
        crate::egui_shell::FrameInspectEntryInput::new("edit.km.reference_group", "combobox", "Reference Cohort")
            .value(Some(serde_json::json!(cur_label))),
    );
    if let Some(next_ref) = chosen {
        let mapped_ctrl_col = next_ref.as_ref().and_then(|target| {
            choices.iter().position(|(cand, _)| cand == target).map(|pos| match target {
                StableGroupRef::Column { index } => *index,
                StableGroupRef::Level { .. } => pos,
            })
        });
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { reference_group, multiplicity, .. }) = kind {
                *reference_group = next_ref;
                if let Some(ci) = mapped_ctrl_col {
                    if let curvebook_doc::MultiplicityMethod::Dunnett { ref mut control_column } = multiplicity.method {
                        *control_column = ci;
                        multiplicity.control_column = None;
                    } else if multiplicity.effective_control_column().is_some() {
                        multiplicity.control_column = Some(ci);
                    }
                }
            }
        });
    }
}

struct SurvivalStatusCoding<'a> {
    locale_preset: &'a crate::i18n::LocalePreset,
    spec: &'a AnalysisSpec,
    event_code: Option<f64>,
    censored_code: Option<f64>,
    status_codes: Option<&'a SurvivalStatusCodes>,
    treat_other_as: SurvivalOtherValuePolicy,
}

struct SurvivalCodeInputSpec<'a> {
    salt: (&'a str, &'a str),
    widget_id: &'a str,
    label: &'a str,
    hint: &'a str,
    legacy: Option<f64>,
    typed: Option<&'a SurvivalStatusCode>,
}

fn render_survival_status_code_input(
    form: &mut FormCtx<'_>,
    state: &mut super::StatsModalsEguiState,
    locale_preset: &crate::i18n::LocalePreset,
    input: SurvivalCodeInputSpec<'_>,
) -> Option<(Option<f64>, Option<SurvivalStatusCode>)> {
    let canonical = match input.typed {
        Some(SurvivalStatusCode::Text(s)) => s.trim().to_owned(),
        Some(SurvivalStatusCode::Number(v)) => crate::i18n::format_localized_draft_f64(*v, locale_preset),
        None => input.legacy.map_or_else(String::new, |v| crate::i18n::format_localized_draft_f64(v, locale_preset)),
    };
    let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
    let draft_id = egui::Id::unique((input.salt.0, session_tag, state.open_generation, input.salt.1));
    crate::egui_shell::keep_alive_temp::<String>(form.ui.ctx(), draft_id);
    let mut draft: String = form.ui.ctx().data(|d| d.get_temp(draft_id)).unwrap_or_else(|| canonical.clone());
    let min_h = form.tokens.metrics.min_hit_target_pt;
    let lbl_id = (!input.label.is_empty()).then(|| form.ui.label(input.label).id);
    let resp = crate::egui_shell::ui_kit::input_border_scope(form.ui, form.tokens, |ui| {
        ui.add_sized(egui::vec2(88.0, min_h), crate::egui_shell::ui_kit::singleline_text_edit(&mut draft).id(draft_id).hint_text(input.hint))
    });
    crate::egui_shell::form_ctx::attach_text_input_a11y(form.ui, &resp, lbl_id, input.label);
    form.record_visible(
        &resp,
        crate::egui_shell::FrameInspectEntryInput::new(input.widget_id, "textbox", input.label).value(Some(serde_json::json!(draft))),
    );
    let mut updated = None;
    if resp.changed() {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, draft.clone()));
        let trimmed = draft.trim();
        state.numeric_field_errors.remove(input.widget_id);
        if trimmed.is_empty() {
            updated = Some((None, None));
        } else if let Ok(parsed) = super::linear_regression::NumericBounds::AnyFinite.validate_draft(trimmed, locale_preset, input.label) {
            updated = Some((Some(parsed), None));
        } else {
            updated = Some((None, Some(SurvivalStatusCode::Text(trimmed.to_owned()))));
        }
    } else if !resp.has_focus() && !state.numeric_field_errors.contains_key(input.widget_id) && draft != canonical {
        form.ui.ctx().data_mut(|d| d.insert_temp(draft_id, canonical));
    }
    updated
}

fn render_survival_status_coding(
    form: &mut FormCtx<'_>,
    state: &mut super::StatsModalsEguiState,
    coding: &SurvivalStatusCoding<'_>,
    intents: &mut PendingUiIntents,
) {
    let SurvivalStatusCoding { locale_preset, spec, event_code, censored_code, status_codes, treat_other_as } = *coding;
    let locale = form.tokens.locale;
    form.section_title_with_tooltip(tr(locale, "stat_params.surv.status_coding_title"), tr(locale, "stat_params.surv.status_coding_tooltip"));
    let mut next_event: Option<(Option<f64>, Option<SurvivalStatusCode>)> = None;
    let mut next_censored: Option<(Option<f64>, Option<SurvivalStatusCode>)> = None;
    form.horizontal_wrapped(|row| {
        next_event = render_survival_status_code_input(
            row,
            state,
            locale_preset,
            SurvivalCodeInputSpec {
                salt: ("surv_event_code", spec.id.as_str()),
                widget_id: "edit.surv.event_code",
                label: tr(locale, "stat_params.surv.event_code"),
                hint: "1",
                legacy: event_code,
                typed: status_codes.and_then(|sc| sc.event.as_ref()),
            },
        );
        next_censored = render_survival_status_code_input(
            row,
            state,
            locale_preset,
            SurvivalCodeInputSpec {
                salt: ("surv_censored_code", spec.id.as_str()),
                widget_id: "edit.surv.censored_code",
                label: tr(locale, "stat_params.surv.censored_code"),
                hint: "0",
                legacy: censored_code,
                typed: status_codes.and_then(|sc| sc.censored.as_ref()),
            },
        );
    });
    let eff_ev = match &next_event {
        Some((leg, typ)) => typ.clone().unwrap_or_else(|| SurvivalStatusCode::Number(leg.unwrap_or(1.0))),
        None => status_codes.map_or_else(|| SurvivalStatusCode::Number(event_code.unwrap_or(1.0)), |sc| sc.resolve_event(event_code)),
    };
    let eff_cen = match &next_censored {
        Some((leg, typ)) => typ.clone().unwrap_or_else(|| SurvivalStatusCode::Number(leg.unwrap_or(0.0))),
        None => status_codes.map_or_else(|| SurvivalStatusCode::Number(censored_code.unwrap_or(0.0)), |sc| sc.resolve_censored(censored_code)),
    };
    if eff_ev.conflicts_with(&eff_cen) {
        state.numeric_field_errors.insert(String::from("edit.surv.code_conflict"), String::from(tr(locale, "stat_params.surv.codes_must_differ")));
    } else {
        state.numeric_field_errors.remove("edit.surv.code_conflict");
    }
    super::linear_regression::render_numeric_field_errors(
        form,
        state,
        &["edit.surv.event_code", "edit.surv.censored_code", "edit.surv.code_conflict"],
    );
    if let Some((leg, typ)) = next_event {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { event_code: dst, status_codes: sc_dst, .. })
            | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { event_code: dst, status_codes: sc_dst, .. }) => {
                *dst = leg;
                let mut next = sc_dst.clone().unwrap_or_default();
                next.event = typ;
                *sc_dst = (!next.is_empty()).then_some(next);
            }
            _ => {}
        });
    }
    if let Some((leg, typ)) = next_censored {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { censored_code: dst, status_codes: sc_dst, .. })
            | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { censored_code: dst, status_codes: sc_dst, .. }) => {
                *dst = leg;
                let mut next = sc_dst.clone().unwrap_or_default();
                next.censored = typ;
                *sc_dst = (!next.is_empty()).then_some(next);
            }
            _ => {}
        });
    }

    form.ui.add_space(4.0);
    form.ui.label(egui::RichText::new(tr(locale, "stat_params.surv.other_policy")).color(form.tokens.text_primary));
    if let Some(policy) = form.segmented_row([
        SegmentItem::new(
            "edit.surv.other.exclude",
            tr(locale, "stat_params.surv.other.exclude"),
            SurvivalOtherValuePolicy::Exclude,
            treat_other_as == SurvivalOtherValuePolicy::Exclude,
        ),
        SegmentItem::new(
            "edit.surv.other.censor",
            tr(locale, "stat_params.surv.other.censor"),
            SurvivalOtherValuePolicy::Censor,
            treat_other_as == SurvivalOtherValuePolicy::Censor,
        ),
        SegmentItem::new(
            "edit.surv.other.event",
            tr(locale, "stat_params.surv.other.event"),
            SurvivalOtherValuePolicy::Event,
            treat_other_as == SurvivalOtherValuePolicy::Event,
        ),
    ]) {
        edit_analysis_draft(spec, intents, |kind| match kind {
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { treat_other_as: dst, .. })
            | AnalysisKind::Survival(SurvivalAnalysisSpec::CoxProportionalHazards { treat_other_as: dst, .. }) => *dst = policy,
            _ => {}
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::egui_shell::UiIntent;
    use curvebook_doc::{
        AnalysisSpec, DataSheet, MultipleVariablesTable, MultiplicityMethod, MultiplicitySpec, ProjectDocument, TableArchetype, VariableRole,
    };

    #[test]
    fn mv_km_cohort_column_change_resets_multiplicity_level_numbers() {
        let mut doc = ProjectDocument::new("KmCohort").expect("doc");
        let mut mv = MultipleVariablesTable::new(4, 3).expect("mv");
        mv.variables[0].title = String::from("Time");
        mv.variables[1].title = String::from("Status");
        mv.variables[2].title = String::from("ArmA");
        mv.variables[2].role = VariableRole::Categorical;
        mv.variables[3].title = String::from("ArmB");
        mv.variables[3].role = VariableRole::Categorical;
        doc.add_data_sheet(DataSheet::new("mv-1", "MV", TableArchetype::MultipleVariables(mv)).expect("ds")).expect("add");

        let mut spec = AnalysisSpec::new(
            "res-km",
            "mv-1",
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 1 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: Some(1),
                    selected_pairs: Some(vec![(0, 1)]),
                },
                mv_time_column: Some(0),
                mv_status_column: Some(1),
                mv_group_column: Some(2),
                event_code: None,
                censored_code: None,
                treat_other_as: Default::default(),
                status_codes: None,
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: None,
            }),
        )
        .expect("km spec");
        spec.level_numbering = vec![curvebook_doc::LevelNumbering::single(2, vec![String::from("Ctrl"), String::from("Drug")])];

        let ctx = egui::Context::default();
        let tokens = Tokens::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(raw(), |ui| {
            render_stat_mv_data_tab(ui, &doc, &spec, &tokens, &mut meta, &mut PendingUiIntents::default());
        });
        out.textures_delta.clear();

        let click_widget = |wid: &str| {
            let pos = meta.find_by_widget_id(wid).expect(wid).clipped_rect.center();
            let mut click_intents = PendingUiIntents::default();
            for pressed in [true, false] {
                let mut input = raw();
                input.events.push(egui::Event::PointerMoved(pos));
                input.events.push(egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                });
                let mut out_c = ctx.run_ui(input, |ui| {
                    render_stat_mv_data_tab(ui, &doc, &spec, &tokens, &mut FrameInspectMeta::default(), &mut click_intents);
                });
                out_c.textures_delta.clear();
            }
            click_intents
                .intents()
                .iter()
                .find_map(|i| match i {
                    UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
                    _ => None,
                })
                .expect("SetEditParamsDraft on cohort click")
        };

        let updated = click_widget("edit.km.group.3");
        let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { multiplicity, mv_group_column, .. }) = &updated.kind else {
            panic!("expected KM");
        };
        assert_eq!(*mv_group_column, Some(3));
        assert_eq!(multiplicity.effective_control_column(), Some(0), "changing KM cohort column must reset control_column back to level 0");
        assert_eq!(multiplicity.selected_pairs, None, "changing KM cohort column must clear selected_pairs");
        assert!(updated.level_numbering.is_empty(), "changing KM cohort column must clear stale level_numbering");

        let cleared = click_widget("edit.km.group.2");
        let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { mv_group_column, .. }) = &cleared.kind else {
            panic!("expected KM");
        };
        assert_eq!(*mv_group_column, None);
        assert!(cleared.level_numbering.is_empty(), "removing KM cohort column must clear stale level_numbering");
    }

    #[test]
    fn km_reference_group_syncs_with_dunnett_control_column() {
        let mut doc = ProjectDocument::new("KmRefSync").expect("doc");
        let mut surv = curvebook_doc::SurvivalTable::new(3, 3).expect("surv");
        surv.cohorts[0].title = String::from("ArmA");
        surv.cohorts[1].title = String::from("ArmB");
        surv.cohorts[2].title = String::from("ArmC");
        doc.add_data_sheet(DataSheet::new("surv-1", "Surv", TableArchetype::Survival(surv)).expect("ds")).expect("add");
        let spec = AnalysisSpec::new(
            "res-km-sync",
            "surv-1",
            AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier {
                log_rank_mantel_cox: true,
                gehan_breslow_wilcoxon: false,
                trend_test: false,
                asymmetrical_greenwood_ci: true,
                multiplicity: MultiplicitySpec {
                    method: MultiplicityMethod::Dunnett { control_column: 2 },
                    threshold: 0.05,
                    report_confidence_intervals: true,
                    control_column: Some(2),
                    selected_pairs: None,
                },
                mv_time_column: None,
                mv_status_column: None,
                mv_group_column: None,
                event_code: None,
                censored_code: None,
                status_codes: None,
                treat_other_as: Default::default(),
                ratio_median_ci: false,
                mv_status_columns: Vec::new(),
                mv_group_columns: Vec::new(),
                compute_rmst: false,
                rmst_horizon: None,
                reference_group: Some(curvebook_doc::StableGroupRef::Column { index: 2 }),
            }),
        )
        .expect("spec");

        let ctx = egui::Context::default();
        ctx.enable_accesskit();
        let tokens = Tokens::default();
        let raw =
            || egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut meta = FrameInspectMeta::default();
        let mut out = ctx.run_ui(raw(), |ui| {
            let mut form = FormCtx::modal(ui, &tokens, &mut meta);
            render_km_reference_cohort_picker(
                &mut form,
                &doc,
                &spec,
                Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
                &mut PendingUiIntents::default(),
            );
        });
        out.textures_delta.clear();
        let dd_pos = meta.find_by_widget_id("edit.km.reference_group").expect("reference dropdown").clipped_rect.center();
        for pressed in [true, false] {
            let mut input = raw();
            input.events.push(egui::Event::PointerMoved(dd_pos));
            input.events.push(egui::Event::PointerButton {
                pos: dd_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut out_o = ctx.run_ui(input, |ui| {
                let mut m = FrameInspectMeta::default();
                let mut form = FormCtx::modal(ui, &tokens, &mut m);
                render_km_reference_cohort_picker(
                    &mut form,
                    &doc,
                    &spec,
                    Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
                    &mut PendingUiIntents::default(),
                );
            });
            out_o.textures_delta.clear();
        }
        let mut out_p = ctx.run_ui(raw(), |ui| {
            let mut m = FrameInspectMeta::default();
            let mut form = FormCtx::modal(ui, &tokens, &mut m);
            render_km_reference_cohort_picker(
                &mut form,
                &doc,
                &spec,
                Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
                &mut PendingUiIntents::default(),
            );
        });
        out_p.textures_delta.clear();
        let arm_a_bounds = out_p
            .platform_output
            .accesskit_update
            .as_ref()
            .and_then(|u| u.nodes.iter().find_map(|(_, n)| (n.label() == Some("ArmA")).then(|| n.bounds()).flatten()))
            .expect("ArmA popup option bounds");
        let arm_a_pos = egui::pos2(((arm_a_bounds.x0 + arm_a_bounds.x1) * 0.5) as f32, ((arm_a_bounds.y0 + arm_a_bounds.y1) * 0.5) as f32);
        let mut click_intents = PendingUiIntents::default();
        for pressed in [true, false] {
            let mut input = raw();
            input.events.push(egui::Event::PointerMoved(arm_a_pos));
            input.events.push(egui::Event::PointerButton {
                pos: arm_a_pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            });
            let mut out_c = ctx.run_ui(input, |ui| {
                let mut m = FrameInspectMeta::default();
                let mut form = FormCtx::modal(ui, &tokens, &mut m);
                render_km_reference_cohort_picker(
                    &mut form,
                    &doc,
                    &spec,
                    Some(&curvebook_doc::StableGroupRef::Column { index: 2 }),
                    &mut click_intents,
                );
            });
            out_c.textures_delta.clear();
        }
        let updated = click_intents
            .intents()
            .iter()
            .find_map(|i| match i {
                UiIntent::SetEditParamsDraft { spec } => Some(spec.as_ref().clone()),
                _ => None,
            })
            .expect("SetEditParamsDraft when selecting ArmA reference cohort");
        let AnalysisKind::Survival(SurvivalAnalysisSpec::KaplanMeier { reference_group, multiplicity, .. }) = updated.kind else {
            panic!("expected KM");
        };
        assert_eq!(reference_group, Some(curvebook_doc::StableGroupRef::Column { index: 0 }));
        assert_eq!(multiplicity.method, MultiplicityMethod::Dunnett { control_column: 0 });
        assert_eq!(multiplicity.control_column, None);
    }
}
