//! Shared Options and Diagnostics tabs for the statistical parameter modal.

use curvebook_doc::AnalysisKind;
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::UiApp;
use crate::egui_shell::form_ctx::{CheckItem, FormCtx, RadioItem, StepperRowSpec, edit_analysis_draft};
use crate::egui_shell::{DiagToggleFlag, FrameInspectMeta, PendingUiIntents, StatParamsIntent, Tokens, UiIntent};
use crate::i18n::tr;
use crate::modal_predicates::{ControlEnablement, r4_two_group_diagnostics};

use super::super::helpers::render_pvalue_format_controls;

pub(super) fn render_stat_options_tab(
    ui: &mut Ui,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Confidence Level & Alpha",
        "Set the significance threshold (alpha) and corresponding confidence interval coverage (1 - alpha).",
    );
    let conf_pct = spec.confidence_level.percent();
    if let Some(pct) = form.radio_grid(
        [
            RadioItem::new("edit.conf.90", "90% CI", 90.0_f64),
            RadioItem::new("edit.conf.95", "95% CI", 95.0),
            RadioItem::new("edit.conf.99", "99% CI", 99.0),
        ],
        |&p| (conf_pct - p).abs() < 0.05,
    ) && let Ok(level) = curvebook_doc::ConfidenceLevel::from_percent(pct)
    {
        intents.push(UiIntent::SetEditParamsConfidence { level });
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        "P-Value Display Precision",
        "Control how p-values are rounded and formatted in result tables (e.g., 4 decimals, APA, NEJM).",
    );
    render_pvalue_format_controls(&mut form, spec.p_value_format, spec.show_significance_stars, intents);

    if let AnalysisKind::DescriptiveStats(d) = &spec.kind {
        let locale = form.tokens.locale;
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            tr(locale, "desc.output_precision"),
            "Choose the number of significant digits or decimal places shown in numeric result tables.",
        );
        let sig_display = d.significant_digits.map_or_else(|| String::from("Auto"), |n| n.to_string());
        form.horizontal_wrapped(|row| {
            let sig_step = row.stepper_row(StepperRowSpec::new("edit.desc.sig_figs", tr(locale, "desc.sig_figs"), &sig_display));
            if sig_step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        let cur = i16::from(ds.significant_digits.unwrap_or(4));
                        let updated = (cur + i16::from(sig_step)).clamp_or_lo(1, 15) as u8;
                        ds.significant_digits = Some(updated);
                    }
                });
            }
            if d.significant_digits.is_some() && row.modal_seg_btn("edit.desc.sig_figs.auto", "Auto", false, &ControlEnablement::enabled()) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::DescriptiveStats(ds) = kind {
                        ds.significant_digits = None;
                    }
                });
            }
        });
        if form.modal_checkbox("edit.desc.save_as_default", tr(locale, "desc.save_as_default"), d.save_as_default, &ControlEnablement::enabled()) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::DescriptiveStats(ds) = kind {
                    ds.save_as_default = !d.save_as_default;
                }
            });
        }
    }
}

pub(super) fn render_stat_diagnostics_tab(
    ui: &mut Ui,
    app: &UiApp,
    spec: &curvebook_doc::AnalysisSpec,
    tokens: &Tokens,
    meta: &mut FrameInspectMeta,
    intents: &mut PendingUiIntents,
) {
    let mut form = FormCtx::modal(ui, tokens, meta);
    form.section_title_with_tooltip(
        "Diagnostic Plots & Residual Checks",
        "Enable residual, Q-Q, and assumption checks to inspect model fit and detect influential points.",
    );
    match &spec.kind {
        AnalysisKind::TwoGroupComparison(t) => {
            let diag_en = r4_two_group_diagnostics(t.method);
            form.ui.label(
                egui::RichText::new("Client preview toggles: ResultSheet diagnostics tabs are generated automatically by the engine.")
                    .small()
                    .color(form.tokens.text_muted),
            );
            form.ui.add_space(4.0);
            form.check_list(
                [
                    CheckItem::new(
                        "edit.diag.qq",
                        "Quantile-Quantile (QQ) residual plot",
                        app.canvas_dialogs.edit_params.diag_qq_plot,
                        DiagToggleFlag::QqPlot,
                    )
                    .with_enablement(diag_en.clone()),
                    CheckItem::new(
                        "edit.diag.shapiro",
                        "Shapiro-Wilk normality check",
                        app.canvas_dialogs.edit_params.diag_assumption_checklist,
                        DiagToggleFlag::Checklist,
                    )
                    .with_enablement(diag_en),
                ],
                |flag| intents.push(UiIntent::StatParams(StatParamsIntent::ToggleDiag { flag })),
            );
        }
        AnalysisKind::LinearRegression(lin) => {
            let conf_band_lbl = format!("Plot {:.0}% confidence bands", spec.confidence_level.percent());
            form.check_list(
                [
                    CheckItem::new("edit.lin.conf_bands", conf_band_lbl, lin.confidence_bands, true),
                    CheckItem::new("edit.lin.pred_bands", "Plot prediction bands", lin.prediction_bands, false),
                ],
                |is_conf| {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::LinearRegression(l) = kind {
                            if is_conf {
                                l.confidence_bands = !lin.confidence_bands;
                            } else {
                                l.prediction_bands = !lin.prediction_bands;
                            }
                        }
                    });
                },
            );
        }
        _ => {
            form.ui.label(
                egui::RichText::new("Residual QQ plots, assumption checklist, and diagnostic exports are enabled automatically.")
                    .small()
                    .color(form.tokens.text_muted),
            );
        }
    }
}
