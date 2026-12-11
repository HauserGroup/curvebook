//! Nested, Multiple Row t-Tests, ANCOVA, MANOVA, P-Value Stack, Levene, Bland-Altman, Passing-Bablok, and ROC design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, LeveneCenter, LognormalRowTestMode, PValueStackMethod, ProjectDocument, RocCiMethod, SumOfSquaresType, TableArchetype,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::UiApp;
use crate::dialogs_canvas::toggle_sorted_col;
use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, r4_row_t_lognormal_mode};

use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::stat_anova_modal::column_titles_for_draft;
use crate::egui_shell::{FrameInspectMeta, PendingUiIntents, Tokens};

use super::StatsModalsEguiState;
use super::contingency::{render_cmh_design, render_competing_risks_design, render_fraction_of_total_design};
use super::curve_ops::{render_area_under_curve_design, render_curve_calculus_design, render_spline_lowess_design};
use super::descriptive_outlier::{
    render_descriptive_design, render_frequency_distribution_design, render_outlier_design, render_row_statistics_design,
};
use super::helpers::{render_dataset_checklist, render_df_method_picker, resolve_source_data_sheet};
use super::linear_regression::{render_linear_regression_design, render_simple_logistic_design};

pub(super) fn render_misc_stats_design(
    ui: &mut Ui,
    app: &UiApp,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    match &spec.kind {
        AnalysisKind::NestedComparison(n) => {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title("Nested Model Structure");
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
            render_df_method_picker(form.ui, spec, n.df_method, &ControlEnablement::enabled(), form.tokens, form.meta, intents);
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
        AnalysisKind::MultipleRowTTests(m) => {
            render_row_t_design(ui, app, spec, m, tokens, meta, intents);
        }
        AnalysisKind::DescriptiveStats(d) => {
            render_descriptive_design(ui, app, state, doc, spec, d, tokens, meta, intents);
        }
        AnalysisKind::OutlierDetection(out) => {
            render_outlier_design(ui, doc, spec, out, tokens, meta, intents);
        }
        AnalysisKind::BlandAltman(ba) => {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title("Bland-Altman Comparison");
            if let Some(pct) = form.radio_grid(
                [
                    RadioItem::new("edit.ba.diff", "Difference (A - B) vs Average", false),
                    RadioItem::new("edit.ba.pct", "Percentage difference 100*(A-B)/Mean", true),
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
            render_pvalue_stack_design(ui, doc, spec, ps, tokens, meta, intents);
        }
        AnalysisKind::LeveneTest(lt) => {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title("Deviations measured from each group's");
            if let Some(center) = form.radio_grid(
                [
                    RadioItem::new("edit.levene.center.median", "Median (Brown-Forsythe, robust; recommended)", LeveneCenter::Median),
                    RadioItem::new("edit.levene.center.mean", "Mean (Levene's original test)", LeveneCenter::Mean),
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
            render_frequency_distribution_design(ui, app, state, spec, fd, tokens, meta, intents);
        }
        AnalysisKind::Manova(ms) => {
            render_manova_design(ui, doc, spec, ms, tokens, meta, intents);
        }
        AnalysisKind::CompetingRisks(cr) => {
            render_competing_risks_design(ui, doc, spec, cr, tokens, meta, intents);
        }
        AnalysisKind::CochranMantelHaenszel(cmh) => {
            render_cmh_design(ui, spec, cmh, tokens, meta, intents);
        }
        AnalysisKind::LinearRegression(lin) => {
            render_linear_regression_design(ui, app, state, spec, lin, tokens, meta, intents);
        }
        AnalysisKind::SimpleLogisticRegression(sl) => {
            render_simple_logistic_design(ui, app, state, spec, sl, tokens, meta, intents);
        }
        AnalysisKind::FitSplineLowess(sp) => {
            render_spline_lowess_design(ui, doc, spec, sp, tokens, meta, intents);
        }
        AnalysisKind::AreaUnderCurve(auc) => {
            render_area_under_curve_design(ui, app, state, spec, auc, tokens, meta, intents);
        }
        AnalysisKind::PassingBablok(pb) => {
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title("Method Comparison Columns (X Reference vs Y Candidate)");
            let titles = column_titles_for_draft(doc, spec.source_sheet_id.as_ref());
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
            let mut form = FormCtx::modal(ui, tokens, meta);
            form.section_title("ROC AUC Confidence Interval Estimator");
            if let Some(method) = form.radio_grid(
                [
                    RadioItem::new("edit.roc.delong", "DeLong et al. (1988) structural components", RocCiMethod::DeLong),
                    RadioItem::new("edit.roc.hanley", "Hanley & McNeil (1982) approximation", RocCiMethod::HanleyMcNeil),
                    RadioItem::new("edit.roc.newcombe", "Newcombe (2006) score interval", RocCiMethod::Newcombe),
                ],
                |&m| r.ci_method == m,
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::RocCurve(rc) = kind {
                        rc.ci_method = method;
                    }
                });
            }
            render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
        }
        AnalysisKind::Ancova(anc) => render_ancova_design(ui, app, spec, anc, tokens, meta, intents),
        AnalysisKind::CurveCalculus(cc) => render_curve_calculus_design(ui, app, state, spec, cc, tokens, meta, intents),
        AnalysisKind::RowStatistics(rs) => render_row_statistics_design(ui, doc, spec, rs, tokens, meta, intents),
        AnalysisKind::FractionOfTotal(fot) => render_fraction_of_total_design(ui, doc, spec, fot, tokens, meta, intents),
        _ => render_dataset_checklist(ui, doc, spec, tokens, meta, intents),
    }
}

#[allow(clippy::too_many_arguments)]
fn render_ancova_design(
    ui: &mut Ui,
    app: &UiApp,
    spec: &AnalysisSpec,
    anc: &curvebook_doc::AncovaSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let doc = app.document();
    let locale = tokens.locale;
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title(tr(locale, "ancova.section.model"));
    if let Some(ss) = form.radio_grid(
        [
            RadioItem::new("edit.ancova.ss.type3", tr(locale, "ancova.ss.type3"), SumOfSquaresType::TypeIII),
            RadioItem::new("edit.ancova.ss.type1", tr(locale, "ancova.ss.type1"), SumOfSquaresType::TypeI),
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
    form.section_title("Grouping Variable Column");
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
    form.section_title("Numeric Response Columns (blank = all continuous)");
    let resp_items = titles
        .iter()
        .enumerate()
        .filter(|(idx, _)| ms.group_column != Some(*idx))
        .map(|(idx, t)| SegmentItem::new(format!("edit.manova.resp.{idx}"), t.as_str(), idx, ms.response_columns.contains(&idx)));
    if let Some(idx) = form.segmented_row(resp_items) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::Manova(m) = kind {
                toggle_sorted_col(&mut m.response_columns, idx);
            }
        });
    }
}

fn render_pvalue_stack_design(
    ui: &mut Ui,
    doc: &ProjectDocument,
    spec: &AnalysisSpec,
    ps: &curvebook_doc::PValueStackSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title("Multiplicity / FDR Correction Procedure");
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
    form.record_visible(&method_resp, "edit.pvalue_stack.method", "combobox", method_lbl, None, Some(serde_json::json!(method_lbl)), true, None);
    let thresh_lbl = if ps.method.is_fdr() { "Desired FDR Q" } else { "FWER Alpha" };
    let thresh_val = format!("{:.3}", ps.threshold);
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

#[allow(clippy::too_many_arguments)]
fn render_row_t_design(
    ui: &mut Ui,
    app: &UiApp,
    spec: &AnalysisSpec,
    m: &curvebook_doc::MultipleRowTestsSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let locale = normalize_locale(&app.locale);
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title("Row-Wise Comparison Test");
    form.check_list(
        [
            CheckItem::new("edit.row_t.paired", "Paired comparisons per row", m.paired, 0u8),
            CheckItem::new("edit.row_t.nonparam", "Nonparametric rank test (Mann-Whitney / Wilcoxon)", m.nonparametric, 1),
        ],
        |idx| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::MultipleRowTTests(mr) = kind {
                    if idx == 0 {
                        mr.paired = !m.paired;
                        if !mr.paired && mr.lognormal_mode == LognormalRowTestMode::RatioPaired {
                            mr.lognormal_mode = LognormalRowTestMode::Lognormal;
                        }
                    } else {
                        mr.nonparametric = !m.nonparametric;
                        if mr.nonparametric {
                            mr.lognormal_mode = LognormalRowTestMode::None;
                        }
                    }
                }
            });
        },
    );
    if !m.nonparametric
        && !m.paired
        && form.modal_checkbox("edit.row_t.equal_sd", "Assume equal SD (pooled Student t)", m.assume_equal_sd, &ControlEnablement::enabled())
    {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::MultipleRowTTests(mr) = kind {
                mr.assume_equal_sd = !m.assume_equal_sd;
            }
        });
    }
    form.ui.add_space(6.0);
    form.section_title(tr(locale, "row_t.lognormal_section"));
    let ln_en = r4_row_t_lognormal_mode(m.nonparametric);
    if let Some(mode) = form.radio_grid(
        [
            RadioItem::new("edit.row_t.lognormal.none", tr(locale, "row_t.lognormal.none"), LognormalRowTestMode::None)
                .with_enablement(ln_en.clone()),
            RadioItem::new("edit.row_t.lognormal.lognormal", tr(locale, "row_t.lognormal.lognormal"), LognormalRowTestMode::Lognormal)
                .with_enablement(ln_en.clone()),
            RadioItem::new("edit.row_t.lognormal.ratio_paired", tr(locale, "row_t.lognormal.ratio_paired"), LognormalRowTestMode::RatioPaired)
                .with_enablement(ln_en),
        ],
        |&val| m.lognormal_mode == val,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::MultipleRowTTests(mr) = kind {
                mr.lognormal_mode = mode;
                if mode == LognormalRowTestMode::RatioPaired {
                    mr.paired = true;
                    mr.nonparametric = false;
                }
            }
        });
    }
}
