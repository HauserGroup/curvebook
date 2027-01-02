//! Nested, Multiple Row t-Tests, ANCOVA, MANOVA, P-Value Stack, Levene, Bland-Altman, Passing-Bablok, and ROC design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, LeveneCenter, LognormalRowTestMode, PValueStackMethod, ProjectDocument, RocCiMethod, SumOfSquaresType, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::dialogs_canvas::toggle_sorted_col;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, r4_row_t_lognormal_mode};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::stat_anova_modal::{column_titles_for_draft, xy_with_x_column_titles};
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};

use super::StatsModalsEguiState;
use super::contingency::{render_cmh_design, render_competing_risks_design, render_fraction_of_total_design};
use super::curve_ops::{render_area_under_curve_design, render_curve_calculus_design, render_spline_lowess_design};
use super::descriptive_outlier::{
    render_descriptive_design, render_frequency_distribution_design, render_outlier_design, render_row_statistics_design,
};
use super::helpers::{render_dataset_checklist, render_df_method_picker, resolve_source_data_sheet};
use super::linear_regression::{render_linear_regression_design, render_simple_logistic_design};
use super::term_glossary::{
    bland_altman_mode_definition, levene_center_definition, roc_ci_definition, roc_scope_definition, sum_of_squares_definition,
    two_group_method_definition,
};

pub(super) fn render_misc_stats_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let doc = app.document();
    match &spec.kind {
        AnalysisKind::NestedComparison(n) => {
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "Nested Model Structure",
                "Model technical subreplicates nested within biological subjects/units using mixed-effects REML to avoid pseudoreplication.",
            );
            if let Some(val) = form.radio_grid(
                [
                    RadioItem::new("edit.nested.t", "Nested t-test (2 groups)", true),
                    RadioItem::new("edit.nested.anova", "Nested One-Way REML ANOVA (k >= 2)", false),
                ],
                |&v| n.two_group_t_test == v,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::NestedComparison(ns) = kind {
                        ns.two_group_t_test = val;
                    }
                });
            }
            if n.two_group_t_test {
                super::helpers::render_difference_direction_selector(&mut form, spec, n.effective_difference_direction(), intents);
            }
            render_df_method_picker(form.ui, spec, n.df_method, &ControlEnablement::enabled(), form.tokens, form.meta, intents);
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
        AnalysisKind::MultipleRowTTests(m) => {
            render_row_t_design(ui, rcx, state, spec, m);
        }
        AnalysisKind::DescriptiveStats(d) => {
            render_descriptive_design(ui, rcx, state, spec, d);
        }
        AnalysisKind::OutlierDetection(out) => {
            render_outlier_design(ui, rcx, state, spec, out);
        }
        AnalysisKind::BlandAltman(ba) => {
            let locale = tokens.locale;
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "Bland-Altman Comparison",
                "Compare two measurement methods by plotting differences (or % differences) against their average with 95% limits of agreement.",
            );
            if let Some(pct) = form.radio_grid(
                [
                    RadioItem::new("edit.ba.diff", "Difference (A - B) vs Average", false)
                        .with_definition(bland_altman_mode_definition(locale, false)),
                    RadioItem::new("edit.ba.pct", "Percentage difference 100*(A-B)/Mean", true)
                        .with_definition(bland_altman_mode_definition(locale, true)),
                ],
                |&v| ba.percent_difference == v,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::BlandAltman(b) = kind {
                        b.percent_difference = pct;
                    }
                });
            }
        }
        AnalysisKind::PValueStack(ps) => {
            render_pvalue_stack_design(ui, rcx, spec, ps);
        }
        AnalysisKind::LeveneTest(lt) => {
            let locale = tokens.locale;
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "Deviations measured from each group's",
                "Center used to compute absolute deviations in variance-homogeneity tests (median = Brown-Forsythe, more robust than mean = Levene).",
            );
            if let Some(center) = form.radio_grid(
                [
                    RadioItem::new("edit.levene.center.median", "Median (Brown-Forsythe, robust; recommended)", LeveneCenter::Median)
                        .with_definition(levene_center_definition(locale, LeveneCenter::Median)),
                    RadioItem::new("edit.levene.center.mean", "Mean (Levene's original test)", LeveneCenter::Mean)
                        .with_definition(levene_center_definition(locale, LeveneCenter::Mean)),
                ],
                |&c| lt.center == c,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::LeveneTest(l) = kind {
                        l.center = center;
                    }
                });
            }
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
        AnalysisKind::FrequencyDistribution(fd) => {
            render_frequency_distribution_design(ui, rcx, state, spec, fd);
        }
        AnalysisKind::Manova(ms) => {
            render_manova_design(ui, doc, spec, ms, tokens, rcx.meta, rcx.intents);
        }
        AnalysisKind::CompetingRisks(cr) => {
            render_competing_risks_design(ui, doc, spec, cr, tokens, rcx.meta, rcx.intents);
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            render_cmh_design(ui, spec, cmh, tokens, rcx.meta, rcx.intents);
        }
        AnalysisKind::LinearRegression(lin) => {
            render_linear_regression_design(ui, rcx, state, spec, lin);
        }
        AnalysisKind::SimpleLogisticRegression(sl) => {
            render_simple_logistic_design(ui, rcx, state, spec, sl);
        }
        AnalysisKind::FitSplineLowess(sp) => {
            render_spline_lowess_design(ui, rcx, spec, sp);
        }
        AnalysisKind::AreaUnderCurve(auc) => {
            render_area_under_curve_design(ui, rcx, state, spec, auc);
        }
        AnalysisKind::PassingBablok(pb) => {
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "Method Comparison Columns (X Reference vs Y Candidate)",
                "Select the reference method column (X) and the new/candidate method column (Y) to compare.",
            );
            let titles = passing_bablok_column_titles(doc, spec.source_sheet_id.as_ref());
            for (idx, t) in titles.iter().enumerate() {
                form.horizontal(|row| {
                    let en = ControlEnablement::enabled();
                    if row.modal_seg_btn(&format!("edit.pb.x.{idx}"), &format!("Ref X: {t}"), pb.x_column == idx, &en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::PassingBablok(p) = kind {
                                p.x_column = idx;
                            }
                        });
                    }
                    if row.modal_seg_btn(&format!("edit.pb.y.{idx}"), &format!("Method Y: {t}"), pb.y_column == idx, &en) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::PassingBablok(p) = kind {
                                p.y_column = idx;
                            }
                        });
                    }
                });
            }
        }
        AnalysisKind::RocCurve(r) => {
            let locale = tokens.locale;
            let locale_preset = &app.locale_preset;
            let (mut form, intents) = rcx.split_form(ui);
            form.section_title_with_tooltip(
                "ROC AUC Confidence Interval Estimator",
                "Choose DeLong (nonparametric exact variance) or Wilson/Hanley-McNeil bounds for the ROC area under the curve.",
            );
            if let Some(method) = form.radio_grid(
                [
                    RadioItem::new("edit.roc.delong", "DeLong et al. (1988) structural components", RocCiMethod::DeLong)
                        .with_definition(roc_ci_definition(locale, RocCiMethod::DeLong)),
                    RadioItem::new("edit.roc.hanley", "Hanley & McNeil (1982) approximation", RocCiMethod::HanleyMcNeil)
                        .with_definition(roc_ci_definition(locale, RocCiMethod::HanleyMcNeil)),
                    RadioItem::new("edit.roc.newcombe", "Newcombe (2006) score interval", RocCiMethod::Newcombe)
                        .with_definition(roc_ci_definition(locale, RocCiMethod::Newcombe)),
                ],
                |&m| r.ci_method == m,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::RocCurve(rc) = kind {
                        rc.ci_method = method;
                    }
                });
            }
            form.section_title_with_tooltip(
                "Prespecified Abnormal Test Direction",
                "Choose whether higher or lower score values indicate the positive/abnormal group. CurveBook never auto-flips when AUC < 0.5.",
            );
            if let Some(dir) = form.radio_grid(
                [
                    RadioItem::new(
                        "edit.roc.direction.higher",
                        "Higher values indicate positive / abnormal",
                        curvebook_doc::RocAbnormalDirection::HigherIsPositive,
                    ),
                    RadioItem::new(
                        "edit.roc.direction.lower",
                        "Lower values indicate positive / abnormal",
                        curvebook_doc::RocAbnormalDirection::LowerIsPositive,
                    ),
                ],
                |&d| r.abnormal_direction == d,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::RocCurve(rc) = kind {
                        rc.abnormal_direction = dir;
                    }
                });
            }
            form.section_title_with_tooltip(
                "Evaluation Scope",
                "Apparent in-sample scores omit inferential AUC SE, CI, and P values to avoid optimism bias; external validation reports them.",
            );
            let eff_scope = r.evaluation_scope.unwrap_or(curvebook_doc::RocEvaluationScope::ExternalValidation);
            if let Some(scope) = form.radio_grid(
                [
                    RadioItem::new(
                        "edit.roc.scope.external",
                        "External / independent validation (report CI & P)",
                        curvebook_doc::RocEvaluationScope::ExternalValidation,
                    )
                    .with_definition(roc_scope_definition(locale, curvebook_doc::RocEvaluationScope::ExternalValidation)),
                    RadioItem::new(
                        "edit.roc.scope.apparent",
                        "Apparent / in-sample predictions (omit CI & P)",
                        curvebook_doc::RocEvaluationScope::ApparentInSample,
                    )
                    .with_definition(roc_scope_definition(locale, curvebook_doc::RocEvaluationScope::ApparentInSample)),
                ],
                |&s| eff_scope == s,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::RocCurve(rc) = kind {
                        rc.evaluation_scope = Some(scope);
                    }
                });
            }
            form.section_title_with_tooltip(tr(locale, "roc.prespecified_cutpoint.section"), tr(locale, "roc.prespecified_cutpoint.tooltip"));
            let session_tag = state.open_session_sheet_id.as_deref().unwrap_or("");
            let draft_id = egui::Id::unique(("roc_prespecified_cutpoint", session_tag, state.open_generation));
            if let Some(updated_cut) = form.optional_f64_input(
                crate::egui_shell::form_ctx::OptionalF64Spec {
                    widget_id: "edit.roc.prespecified_cutpoint",
                    error_key: "edit.roc.prespecified_cutpoint",
                    draft_id,
                    label: tr(locale, "roc.prespecified_cutpoint.label"),
                    hint: tr(locale, "roc.prespecified_cutpoint.hint"),
                    width_pt: 96.0,
                    current_value: r.prespecified_cutpoint,
                },
                locale_preset,
                &mut state.numeric_field_errors,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::RocCurve(rc) = kind {
                        rc.prespecified_cutpoint = updated_cut;
                    }
                });
            }
            super::linear_regression::render_numeric_field_errors(&mut form, state, &["edit.roc.prespecified_cutpoint"]);
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
        AnalysisKind::Ancova(anc) => render_ancova_design(ui, rcx, spec, anc),
        AnalysisKind::CurveCalculus(cc) => render_curve_calculus_design(ui, rcx, state, spec, cc),
        AnalysisKind::RowStatistics(rs) => {
            render_row_statistics_design(ui, rcx, spec, rs);
        }
        AnalysisKind::FractionOfTotal(fot) => render_fraction_of_total_design(ui, doc, spec, fot, tokens, rcx.meta, rcx.intents),
        _ => render_dataset_checklist(ui, doc, spec, tokens, rcx.meta, rcx.intents),
    }
}

fn render_ancova_design(ui: &mut Ui, rcx: &mut crate::egui_shell::ShellRenderCtx<'_>, spec: &AnalysisSpec, anc: &curvebook_doc::AncovaSpec) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        tr(locale, "ancova.section.model"),
        "Specify whether to test equal slopes (group × covariate interaction) or fit a common-slope ANCOVA model.",
    );
    if let Some(ss) = form.radio_grid(
        [
            RadioItem::new("edit.ancova.ss.type3", tr(locale, "ancova.ss.type3"), SumOfSquaresType::TypeIII)
                .with_definition(sum_of_squares_definition(locale, SumOfSquaresType::TypeIII)),
            RadioItem::new("edit.ancova.ss.type1", tr(locale, "ancova.ss.type1"), SumOfSquaresType::TypeI)
                .with_definition(sum_of_squares_definition(locale, SumOfSquaresType::TypeI)),
        ],
        |&s| anc.ss_type == s,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Ancova(a) = kind {
                a.ss_type = ss;
            }
        });
    }
    form.ui.add_space(4.0);
    form.check_list(
        [
            CheckItem::new("edit.ancova.homogeneity_of_slopes", tr(locale, "ancova.homogeneity_of_slopes"), anc.test_homogeneity_of_slopes, true),
            CheckItem::new("edit.ancova.effect_sizes", tr(locale, "ancova.effect_sizes"), anc.compute_effect_sizes, false),
        ],
        |is_slopes| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::Ancova(a) = kind {
                    if is_slopes {
                        a.test_homogeneity_of_slopes = !anc.test_homogeneity_of_slopes;
                    } else {
                        a.compute_effect_sizes = !anc.compute_effect_sizes;
                    }
                }
            });
        },
    );
    if let Some(ds) = spec.source_sheet_id.as_ref().and_then(|src| resolve_source_data_sheet(doc, src)) {
        match &ds.archetype {
            TableArchetype::Xy(_) => {
                form.ui.add_space(4.0);
                form.ui.label(egui::RichText::new(tr(locale, "ancova.xy_mapping_hint")).small().color(form.tokens.text_muted));
                render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
            }
            TableArchetype::MultipleVariables(_) => {
                form.ui.add_space(4.0);
                form.ui.label(egui::RichText::new(tr(locale, "ancova.mv_mapping_hint")).small().color(form.tokens.text_muted));
            }
            _ => {}
        }
    }
}

fn render_manova_design(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    ms: &curvebook_doc::ManovaSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip("Grouping Variable Column", "Select the categorical column that defines the groups compared in MANOVA.");
    let group_items = std::iter::once(SegmentItem::new("edit.manova.group.auto", "Auto", None, ms.group_column.is_none())).chain(
        titles
            .iter()
            .enumerate()
            .map(|(idx, t)| SegmentItem::new(format!("edit.manova.group.{idx}"), t.as_str(), Some(idx), ms.group_column == Some(idx))),
    );
    if let Some(col_opt) = form.segmented_row(group_items) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Manova(m) = kind {
                m.group_column = col_opt;
                if let Some(idx) = col_opt {
                    m.response_columns.retain(|&c| c != idx);
                }
            }
        });
    }
    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "Numeric Response Columns (blank = all continuous)",
        "Choose which continuous dependent variables are tested jointly in MANOVA; leave blank to include all continuous columns.",
    );
    let resp_items = titles
        .iter()
        .enumerate()
        .filter(|(idx, _)| ms.group_column != Some(*idx))
        .map(|(idx, t)| SegmentItem::new(format!("edit.manova.resp.{idx}"), t.as_str(), idx, ms.response_columns.contains(&idx)));
    if let Some(idx) = form.toggle_row(resp_items) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Manova(m) = kind {
                toggle_sorted_col(&mut m.response_columns, idx);
            }
        });
    }
}

fn render_pvalue_stack_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    spec: &AnalysisSpec,
    ps: &curvebook_doc::PValueStackSpec,
) {
    let doc = rcx.app.document();
    let locale_preset = &rcx.app.locale_preset;
    let (mut form, intents) = rcx.split_form(ui);
    form.section_title_with_tooltip(
        "Multiplicity / FDR Correction Procedure",
        "Control family-wise error rate (Holm-Sidak, Bonferroni) or false discovery rate (Benjamini-Hochberg, Two-stage BKY) across tests.",
    );
    let method_lbl = ps.method.label();
    let method_resp = crate::egui_shell::widgets::dropdown("edit.pvalue_stack.method", method_lbl)
        .emphasized_border(true)
        .show_ui(form.ui, |ui| {
            for m in PValueStackMethod::ALL {
                if ui
                    .add(crate::egui_shell::ui_kit::egui_button(ui, m.label(), crate::egui_shell::ui_kit::ButtonRole::Toggle, ps.method == m))
                    .clicked()
                {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::PValueStack(p) = kind {
                            p.method = m;
                        }
                    });
                }
            }
        })
        .response;
    form.record_visible(
        &method_resp,
        crate::egui_shell::FrameInspectEntryInput::new("edit.pvalue_stack.method", "combobox", method_lbl).value(Some(serde_json::json!(method_lbl))),
    );
    let thresh_lbl = if ps.method.is_fdr() { "Desired FDR Q" } else { "FWER Alpha" };
    let thresh_val = crate::grid_view::localize_decimal_str(format!("{:.3}", ps.threshold), locale_preset);
    let step = form.stepper_row(StepperRowSpec::new("edit.pvalue_stack.threshold", thresh_lbl, &thresh_val));
    if step != 0 {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::PValueStack(p) = kind {
                p.threshold = (p.threshold + if step > 0 { 0.01 } else { -0.01 }).clamp_or_lo(0.001, 0.50);
            }
        });
    }
    let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
    let col_lbl = ps
        .column
        .and_then(|c| titles.get(c))
        .map_or_else(|| ps.column.map_or_else(|| String::from("All"), |c| format!("Col {}", c + 1)), Clone::clone);
    if form.modal_seg_btn("edit.pvalue_stack.column", &format!("Source Column: {col_lbl}"), false, &ControlEnablement::enabled()) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::PValueStack(p) = kind {
                p.column = if titles.is_empty() {
                    None
                } else {
                    match p.column {
                        None => Some(0),
                        Some(c) if c + 1 < titles.len() => Some(c + 1),
                        Some(_) => None,
                    }
                };
            }
        });
    }
}

fn render_row_t_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    m: &curvebook_doc::MultipleRowTestsSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let locale = normalize_locale(&app.locale);
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Row-Wise Comparison Test",
        "Run an independent two-group test on every row (e.g., per gene, time point, or analyte) with multiplicity adjustment.",
    );
    form.check_list(
        [
            CheckItem::new("edit.row_t.paired", "Paired comparisons per row", m.is_paired(), 0u8),
            CheckItem::new("edit.row_t.nonparam", "Nonparametric rank test (Mann-Whitney / Wilcoxon)", m.nonparametric, 1),
        ],
        |idx| {
            let mem = &mut state.toggle_memory;
            if idx == 0 {
                let next_paired = !m.is_paired();
                mem.row_t_paired_before_ratio = None;
                let restored_ln = if !next_paired {
                    mem.row_t_unpaired_lognormal =
                        (m.lognormal_mode == LognormalRowTestMode::RatioPaired).then_some(LognormalRowTestMode::RatioPaired);
                    None
                } else if !m.nonparametric {
                    mem.row_t_unpaired_lognormal.take()
                } else {
                    mem.row_t_unpaired_lognormal = None;
                    None
                };
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::MultipleRowTTests(mr) = kind {
                        mr.paired = next_paired;
                        if !mr.paired && mr.lognormal_mode == LognormalRowTestMode::RatioPaired {
                            mr.lognormal_mode = LognormalRowTestMode::Lognormal;
                        } else if let Some(ln) = restored_ln {
                            mr.lognormal_mode = ln;
                        }
                    }
                });
            } else {
                let next_nonparam = !m.nonparametric;
                if next_nonparam {
                    mem.row_t_nonparam_lognormal = Some(m.lognormal_mode);
                }
                let restored_ln = if !next_nonparam { mem.row_t_nonparam_lognormal.take() } else { None };
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::MultipleRowTTests(mr) = kind {
                        mr.nonparametric = next_nonparam;
                        if mr.nonparametric {
                            mr.lognormal_mode = LognormalRowTestMode::None;
                        } else if let Some(ln) = restored_ln {
                            mr.lognormal_mode = ln;
                            if ln == LognormalRowTestMode::RatioPaired {
                                mr.paired = true;
                            }
                        }
                    }
                });
            }
        },
    );
    if !m.nonparametric && !m.is_paired() {
        if form.modal_checkbox("edit.row_t.equal_sd", "Assume equal SD (pooled Student t)", m.assume_equal_sd, &ControlEnablement::enabled()) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::MultipleRowTTests(mr) = kind {
                    mr.assume_equal_sd = !m.assume_equal_sd;
                }
            });
        }
        if form.modal_info_disclosure_with_tooltip(
            "edit.row_t.why_welch_toggle",
            tr(locale, "welch_default.why_title"),
            state.two_group_why_welch_open,
            "Explains why Welch's t-test is the default unpaired comparison instead of assuming equal variances.",
        ) {
            state.two_group_why_welch_open = !state.two_group_why_welch_open;
        }
        if state.two_group_why_welch_open {
            let mt = form.tokens.metrics;
            form.ui.add_space(mt.space_xs);
            form.ui.add(
                egui::Label::new(egui::RichText::new(tr(locale, "welch_default.why_body")).size(mt.font_ui_small_pt).color(form.tokens.text_muted))
                    .wrap(),
            );
            form.ui.add_space(mt.space_xxs);
            form.ui.add(
                egui::Label::new(
                    egui::RichText::new(tr(locale, "welch_default.fold_change_hint")).size(mt.font_ui_small_pt).color(form.tokens.text_muted),
                )
                .wrap(),
            );
        }
    }
    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        tr(locale, "row_t.lognormal_section"),
        "Log-transform positive values before testing so group comparisons reflect geometric-mean fold ratios.",
    );
    let ln_en = r4_row_t_lognormal_mode(m.nonparametric);
    if let Some(mode) = form.radio_grid(
        [
            RadioItem::new("edit.row_t.lognormal.none", tr(locale, "row_t.lognormal.none"), LognormalRowTestMode::None)
                .with_enablement(ln_en.clone()),
            RadioItem::new("edit.row_t.lognormal.lognormal", tr(locale, "row_t.lognormal.lognormal"), LognormalRowTestMode::Lognormal)
                .with_enablement(ln_en.clone())
                .with_definition(two_group_method_definition(locale, curvebook_doc::TwoGroupMethod::LognormalWelchT)),
            RadioItem::new("edit.row_t.lognormal.ratio_paired", tr(locale, "row_t.lognormal.ratio_paired"), LognormalRowTestMode::RatioPaired)
                .with_enablement(ln_en)
                .with_definition(two_group_method_definition(locale, curvebook_doc::TwoGroupMethod::RatioPairedT)),
        ],
        |&val| m.lognormal_mode == val,
    ) && mode != m.lognormal_mode
    {
        state.toggle_memory.row_t_unpaired_lognormal = None;
        state.toggle_memory.row_t_nonparam_lognormal = None;
        let prev_mode = m.lognormal_mode;
        let restored_paired = if mode == LognormalRowTestMode::RatioPaired {
            state.toggle_memory.row_t_paired_before_ratio = Some(m.paired);
            None
        } else if prev_mode == LognormalRowTestMode::RatioPaired {
            state.toggle_memory.row_t_paired_before_ratio.take()
        } else {
            None
        };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::MultipleRowTTests(mr) = kind {
                mr.lognormal_mode = mode;
                if mode == LognormalRowTestMode::RatioPaired {
                    mr.paired = true;
                    mr.nonparametric = false;
                } else if let Some(was_paired) = restored_paired {
                    mr.paired = was_paired;
                }
            }
        });
    }
    super::helpers::render_difference_direction_selector(&mut form, spec, m.effective_difference_direction(), intents);
}

fn passing_bablok_column_titles(doc: &ProjectDocument, source_id: Option<&curvebook_doc::SheetId>) -> Vec<String> {
    xy_with_x_column_titles(doc, source_id)
}
