//! Descriptive Statistics, Outlier Detection, Frequency Distribution, and Row Statistics design controls.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, DescriptiveMetricVisibility, FrequencyBinningRule, FrequencyDistributionSpec, FrequencyOutputMode, OutlierSpec,
    QuantileEstimator, RowSummaryKind, SheetId, SubcolumnAggregation,
};
use curvebook_math::SafeClamp;
use egui::Ui;

use crate::i18n::{normalize_locale, tr};
use crate::modal_predicates::{ControlEnablement, r8_subcolumn_aggregation, source_table_shape};

use crate::egui_shell::form_ctx::{CheckItem, DropdownItem, FormCtx, RadioItem, SegmentItem, StepperRowSpec, edit_analysis_draft};

use super::StatsModalsEguiState;
use super::helpers::render_dataset_checklist;
use super::linear_regression::{
    NumericBounds, NumericInputSpec, OptionalNumericInputSpec, render_linear_numeric_input, render_numeric_field_errors,
    render_optional_numeric_input,
};
use super::outlier_method_definition;
use super::two_group_robust::{TrimPercentFieldCtx, render_trim_percent_input};

const DESC_TRIM_ERR_KEY: &str = "edit.desc.trim_percent";
const DESC_CUSTOM_PCT_ERR_KEY: &str = "edit.desc.custom_pct";
const DESC_MORE_METRICS_ERROR_KEYS: &[&str] =
    &[DESC_TRIM_ERR_KEY, DESC_CUSTOM_PCT_ERR_KEY, "edit.desc.bootstrap_resamples", "edit.desc.bootstrap_seed"];

/// Count deviations from [`DescriptiveMetricVisibility::default_for_new_analysis`] and default
/// specialist options for controls staged inside `More statistics` (`I5.6`, `R36.14`).
pub(super) fn count_descriptive_more_metrics_modifications(d: &curvebook_doc::DescriptiveSpec) -> usize {
    let vm = d.visible_metrics;
    let def = DescriptiveMetricVisibility::default_for_new_analysis();
    let mut count = 0_usize;
    for (cur, base) in [
        (vm.ci_of_sd, def.ci_of_sd),
        (vm.ci_of_median, def.ci_of_median),
        (vm.geometric_mean, def.geometric_mean),
        (vm.harmonic_mean, def.harmonic_mean),
        (vm.quadratic_mean, def.quadratic_mean),
        (vm.skewness_kurtosis, def.skewness_kurtosis),
        (vm.sum, def.sum),
        (vm.robust_spread, def.robust_spread),
        (vm.trimmed_mean, def.trimmed_mean),
    ] {
        if cur != base {
            count += 1;
        }
    }
    if d.custom_upper_percentile.is_some() {
        count += 1;
    }
    if d.quantile_estimator != QuantileEstimator::HyndmanFanType6 {
        count += 1;
    }
    if d.bootstrap_ci.is_some() {
        count += 1;
    }
    count
}

pub(super) fn render_descriptive_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    d: &curvebook_doc::DescriptiveSpec,
) {
    let app = rcx.app;
    let doc = app.document();
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let locale = normalize_locale(&app.locale);
    let (_, _, max_sub) = source_table_shape(doc, spec.source_sheet_id.as_ref());
    let sub_en = r8_subcolumn_aggregation(max_sub);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        "Replicate Aggregation & Distribution Tests",
        "Control how subcolumn replicates are pooled and which normality/lognormality tests are run.",
    );
    if let Some(agg) = form.radio_grid(
        [
            RadioItem::new("edit.desc.row_means", tr(locale, "desc.agg.row_means"), SubcolumnAggregation::RowMeans).with_enablement(sub_en.clone()),
            RadioItem::new("edit.desc.per_subcol", "Separate summary per subcolumn", SubcolumnAggregation::PerSubcolumn)
                .with_enablement(sub_en.clone()),
            RadioItem::new("edit.desc.pooled", "Pool all replicate cells", SubcolumnAggregation::PooledGrandSample).with_enablement(sub_en),
        ],
        |&a| d.aggregation == a,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::DescriptiveStats(ds) = kind {
                ds.aggregation = agg;
            }
        });
    }

    let norm_en = if d.normality_only {
        ControlEnablement::disabled("Included automatically in Normality & Lognormality-only mode.")
    } else {
        ControlEnablement::enabled()
    };
    let qq_en = if d.normality_only {
        ControlEnablement::disabled("Normal & Lognormal Q-Q tabs are emitted automatically in Normality & Lognormality-only mode.")
    } else {
        ControlEnablement::enabled()
    };

    enum DescToggle {
        NormalityOnly,
        NormalityBattery,
        EmitQq,
    }
    form.check_list(
        [
            CheckItem::new("edit.desc.normality_only", tr(locale, "desc.normality_only"), d.normality_only, DescToggle::NormalityOnly),
            CheckItem::new(
                "edit.desc.normality",
                "Run Shapiro-Wilk, D'Agostino-Pearson, AD & KS normality tests",
                d.run_normality_battery || d.normality_only,
                DescToggle::NormalityBattery,
            )
            .with_enablement(norm_en),
            CheckItem::new("edit.desc.emit_qq_tabs", tr(locale, "desc.emit_qq_tabs"), d.emit_qq_tabs || d.normality_only, DescToggle::EmitQq)
                .with_enablement(qq_en),
        ],
        |opt| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::DescriptiveStats(ds) = kind {
                    match opt {
                        DescToggle::NormalityOnly => {
                            ds.normality_only = !d.normality_only;
                            if ds.normality_only {
                                state.desc_prev_normality_flags = Some((d.run_normality_battery, d.emit_qq_tabs));
                                ds.run_normality_battery = true;
                                ds.emit_qq_tabs = true;
                                ds.custom_upper_percentile = None;
                                ds.hypothetical_value = None;
                                ds.bootstrap_ci = None;
                                ds.significant_digits = None;
                            } else if let Some((prev_norm, prev_qq)) = state.desc_prev_normality_flags.take() {
                                ds.run_normality_battery = prev_norm;
                                ds.emit_qq_tabs = prev_qq;
                            }
                        }
                        DescToggle::NormalityBattery => ds.run_normality_battery = !d.run_normality_battery,
                        DescToggle::EmitQq => ds.emit_qq_tabs = !d.emit_qq_tabs,
                    }
                }
            });
        },
    );

    if d.normality_only {
        form.ui.add_space(form.tokens.metrics.space_xs);
        form.ui.label(egui::RichText::new(tr(locale, "desc.normality_only_hint")).small().color(form.tokens.text_muted));
    }
    if !d.normality_only {
        form.ui.add_space(6.0);
        form.section_title_with_tooltip(
            tr(locale, "desc.displayed_stats"),
            "Select which core summary statistics appear in the results table; specialist intervals, additional means, robust metrics, and resampling options live under More statistics.",
        );
        let vm = d.visible_metrics;
        type MetricFn = fn(&mut DescriptiveMetricVisibility);
        let core_metric_toggles: [CheckItem<'_, MetricFn>; 5] = [
            CheckItem::new("edit.desc.metric.min_max_range", tr(locale, "desc.metric.min_max_range"), vm.min_max_range, |v| {
                v.min_max_range = !v.min_max_range
            }),
            CheckItem::new("edit.desc.metric.quartiles", tr(locale, "desc.metric.quartiles"), vm.quartiles, |v| v.quartiles = !v.quartiles),
            CheckItem::new("edit.desc.metric.mean_sd_sem", tr(locale, "desc.metric.mean_sd_sem"), vm.mean_sd_sem, |v| v.mean_sd_sem = !v.mean_sd_sem),
            CheckItem::new("edit.desc.metric.ci_of_mean", tr(locale, "desc.metric.ci_of_mean"), vm.ci_of_mean, |v| v.ci_of_mean = !v.ci_of_mean),
            CheckItem::new("edit.desc.metric.cv_percent", tr(locale, "desc.metric.cv_percent"), vm.cv_percent, |v| v.cv_percent = !v.cv_percent),
        ];
        form.check_list(core_metric_toggles, |toggle_fn| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::DescriptiveStats(ds) = kind {
                    toggle_fn(&mut ds.visible_metrics);
                }
            });
        });

        // Hidden-error rule: never leave an active validation error inside a collapsed disclosure.
        let has_hidden_more_error = DESC_MORE_METRICS_ERROR_KEYS.iter().any(|k| state.numeric_field_errors.contains_key(*k));
        if has_hidden_more_error {
            state.desc_more_metrics_open = true;
        }
        let more_modified = count_descriptive_more_metrics_modifications(d);
        if form.modal_disclosure_with_tooltip(
            "edit.desc.more_metrics_toggle",
            tr(locale, "desc.more_statistics"),
            state.desc_more_metrics_open,
            more_modified,
            tr(locale, "desc.more_statistics_tooltip"),
        ) {
            if !has_hidden_more_error {
                state.desc_more_metrics_open = !state.desc_more_metrics_open;
            } else {
                state.desc_more_metrics_open = true;
            }
        }

        if state.desc_more_metrics_open {
            let is_pre_summarized = spec
                .source_sheet_id
                .as_ref()
                .and_then(|src| super::helpers::resolve_source_data_sheet(doc, src))
                .is_some_and(|ds| ds.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized));
            let robust_spread_en = if is_pre_summarized {
                ControlEnablement::disabled(tr(locale, "stats.robust_spread.pre_summarized_disabled"))
            } else {
                ControlEnablement::enabled()
            };
            let trimmed_mean_en = if is_pre_summarized {
                ControlEnablement::disabled(tr(locale, "stats.trimmed.pre_summarized_disabled"))
            } else {
                ControlEnablement::enabled()
            };
            let hd_quantile_en = if is_pre_summarized {
                ControlEnablement::disabled(tr(locale, "stats.hd_quantile.pre_summarized_disabled"))
            } else {
                ControlEnablement::enabled()
            };
            let card_tokens = form.tokens;
            let card_meta = &mut *form.meta;
            crate::egui_shell::ui_kit::settings_card(form.ui, card_tokens, None, |ui| {
                let mut sub = FormCtx::modal(ui, card_tokens, card_meta);

                sub.disclosure_subgroup_title(
                    "Additional Means, Intervals & Shape",
                    Some("Specialist confidence intervals, non-arithmetic means, distribution shape moments, and column totals."),
                    true,
                );
                let more_metric_toggles: [CheckItem<'_, MetricFn>; 7] = [
                    CheckItem::new("edit.desc.metric.ci_of_sd", tr(locale, "desc.metric.ci_of_sd"), vm.ci_of_sd, |v| v.ci_of_sd = !v.ci_of_sd),
                    CheckItem::new("edit.desc.metric.ci_of_median", tr(locale, "desc.metric.ci_of_median"), vm.ci_of_median, |v| {
                        v.ci_of_median = !v.ci_of_median
                    }),
                    CheckItem::new("edit.desc.metric.geometric_mean", tr(locale, "desc.metric.geometric_mean"), vm.geometric_mean, |v| {
                        v.geometric_mean = !v.geometric_mean
                    }),
                    CheckItem::new("edit.desc.metric.harmonic_mean", tr(locale, "desc.metric.harmonic_mean"), vm.harmonic_mean, |v| {
                        v.harmonic_mean = !v.harmonic_mean
                    }),
                    CheckItem::new("edit.desc.metric.quadratic_mean", tr(locale, "desc.metric.quadratic_mean"), vm.quadratic_mean, |v| {
                        v.quadratic_mean = !v.quadratic_mean
                    }),
                    CheckItem::new("edit.desc.metric.skewness_kurtosis", tr(locale, "desc.metric.skewness_kurtosis"), vm.skewness_kurtosis, |v| {
                        v.skewness_kurtosis = !v.skewness_kurtosis
                    }),
                    CheckItem::new("edit.desc.metric.sum", tr(locale, "desc.metric.sum"), vm.sum, |v| v.sum = !v.sum),
                ];
                sub.check_list(more_metric_toggles, |toggle_fn| {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::DescriptiveStats(ds) = kind {
                            toggle_fn(&mut ds.visible_metrics);
                        }
                    });
                });

                sub.disclosure_subgroup_title(
                    "Robust Spread & Trimmed Means",
                    Some("Outlier-resistant dispersion measures and symmetric trimmed-mean summaries."),
                    false,
                );
                sub.check_list(
                    [
                        CheckItem::new(
                            "edit.desc.metric.robust_spread",
                            tr(locale, "stats.robust_spread.checkbox"),
                            vm.robust_spread && !is_pre_summarized,
                            true,
                        )
                        .with_enablement(robust_spread_en)
                        .with_tooltip(tr(locale, "stats.robust_spread.tooltip")),
                        CheckItem::new(
                            "edit.desc.metric.trimmed_mean",
                            tr(locale, "stats.trimmed.checkbox"),
                            vm.trimmed_mean && !is_pre_summarized,
                            false,
                        )
                        .with_enablement(trimmed_mean_en)
                        .with_tooltip(tr(locale, "stats.trimmed.checkbox_tooltip")),
                    ],
                    |is_robust_spread| {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::DescriptiveStats(ds) = kind {
                                if is_robust_spread {
                                    ds.visible_metrics.robust_spread = !vm.robust_spread;
                                } else {
                                    ds.visible_metrics.trimmed_mean = !vm.trimmed_mean;
                                }
                            }
                        });
                    },
                );
                if vm.trimmed_mean && !is_pre_summarized {
                    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
                    if let Some(next_prop) = render_trim_percent_input(
                        &mut sub,
                        TrimPercentFieldCtx {
                            widget_id: DESC_TRIM_ERR_KEY,
                            draft_salt: "edit_desc_trim_pct",
                            spec_id: spec.id.as_str(),
                            source_id: sid,
                            open_generation: state.open_generation,
                            trim_proportion: d.trim_proportion,
                            locale,
                            locale_preset: &app.locale_preset,
                        },
                        &mut state.numeric_field_errors,
                    ) {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::DescriptiveStats(ds) = kind {
                                ds.trim_proportion = next_prop;
                            }
                        });
                    }
                } else {
                    state.numeric_field_errors.remove(DESC_TRIM_ERR_KEY);
                }

                sub.disclosure_subgroup_title(
                    "Custom Percentiles & Quantile Estimator",
                    Some("Request symmetric tail percentiles and choose between Hyndman\u{2013}Fan Type 6 and Harrell\u{2013}Davis quantile estimation."),
                    false,
                );
                let custom_pct_enabled = d.custom_upper_percentile.is_some();
                sub.check_list(
                    [CheckItem::new("edit.desc.custom_pct_toggle", "Compute custom symmetric percentiles (100 - P, P)", custom_pct_enabled, ())],
                    |()| {
                        if let Some(pct) = d.custom_upper_percentile {
                            state.toggle_memory.desc_custom_pct = Some(pct);
                        }
                        let restored = state.toggle_memory.desc_custom_pct.unwrap_or(90.0);
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::DescriptiveStats(ds) = kind {
                                ds.custom_upper_percentile = if custom_pct_enabled { None } else { Some(restored) };
                            }
                        });
                    },
                );
                if let Some(p_hi) = d.custom_upper_percentile {
                    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
                    sub.horizontal_wrapped(|row| {
                        if let Some(new_p) = render_linear_numeric_input(
                            row,
                            state,
                            &app.locale_preset,
                            NumericInputSpec {
                                salt: ("edit_desc_custom_pct", sid),
                                widget_id: DESC_CUSTOM_PCT_ERR_KEY,
                                label: "Upper percentile P (50 < P < 100)",
                                current: p_hi,
                                bounds: NumericBounds::OpenRange(50.0, 100.0),
                            },
                        ) {
                            edit_analysis_draft(spec, intents, |kind| {
                                if let AnalysisKind::DescriptiveStats(ds) = kind {
                                    ds.custom_upper_percentile = Some(new_p);
                                }
                            });
                        }
                        let p_lo = ((100.0 - p_hi) * 1e6).round() / 1e6;
                        let q_tag = match d.quantile_estimator {
                            QuantileEstimator::HyndmanFanType6 => "Type 6",
                            QuantileEstimator::HarrellDavis => "Harrell\u{2013}Davis",
                        };
                        row.ui.label(egui::RichText::new(format!("({p_lo}% & {p_hi}%, {q_tag})")).small().color(row.tokens.text_muted));
                    });
                    render_numeric_field_errors(&mut sub, state, &[DESC_CUSTOM_PCT_ERR_KEY]);
                } else {
                    state.numeric_field_errors.remove(DESC_CUSTOM_PCT_ERR_KEY);
                }

                sub.ui.add_space(sub.tokens.metrics.space_xs);
                sub.section_title_with_tooltip(tr(locale, "stats.hd_quantile.section"), tr(locale, "stats.hd_quantile.section_tooltip"));
                if let Some(qe) = sub.radio_grid(
                    [
                        RadioItem::new("edit.desc.quantile.type6", tr(locale, "stats.hd_quantile.type6"), QuantileEstimator::HyndmanFanType6),
                        RadioItem::new(
                            "edit.desc.quantile.harrell_davis",
                            tr(locale, "stats.hd_quantile.harrell_davis"),
                            QuantileEstimator::HarrellDavis,
                        )
                        .with_enablement(hd_quantile_en),
                    ],
                    |&cand| d.quantile_estimator == cand,
                ) {
                    edit_analysis_draft(spec, intents, |kind| {
                        if let AnalysisKind::DescriptiveStats(ds) = kind {
                            ds.quantile_estimator = qe;
                        }
                    });
                }

                sub.disclosure_subgroup_title(
                    "Resampling (Bootstrap CI)",
                    Some("Estimate nonparametric BCa or percentile confidence intervals for the median by deterministic bootstrap resampling."),
                    false,
                );
                if !is_pre_summarized {
                    super::two_group::render_bootstrap_ci_controls(&mut sub, state, spec, d.bootstrap_ci, "edit.desc", locale, |updated| {
                        edit_analysis_draft(spec, intents, |kind| {
                            if let AnalysisKind::DescriptiveStats(ds) = kind {
                                ds.bootstrap_ci = updated;
                            }
                        });
                    });
                } else {
                    let boot_en = ControlEnablement::disabled(
                        "Bootstrap resampling requires individual raw observations rather than pre-summarized Mean/SD/N columns.",
                    );
                    let _ = sub.modal_checkbox("edit.desc.bootstrap_ci", tr(locale, "bootstrap.enable"), false, &boot_en);
                    super::two_group::clear_bootstrap_ci_state(sub.ui.ctx(), state, spec, "edit.desc");
                }
            });
        }
    } else {
        state.numeric_field_errors.remove(DESC_CUSTOM_PCT_ERR_KEY);
        state.numeric_field_errors.remove(DESC_TRIM_ERR_KEY);
        super::two_group::clear_bootstrap_ci_state(form.ui.ctx(), state, spec, "edit.desc");
    }
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_outlier_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    out: &OutlierSpec,
) {
    let doc = rcx.app.document();
    let locale_preset = &rcx.app.locale_preset;
    let tokens = rcx.tokens;
    let ep = &rcx.app.canvas_dialogs.edit_params;
    let saved_rout_q = state.toggle_memory.outlier_rout_q.unwrap_or(ep.saved_outlier_rout_q);
    let (saved_grubbs_alpha, saved_grubbs_iterative) =
        state.toggle_memory.outlier_grubbs.unwrap_or((ep.saved_outlier_grubbs_alpha, ep.saved_outlier_grubbs_iterative));
    let (mut form, intents) = rcx.split_form(ui);
    form.section_title_with_tooltip(
        "Outlier Algorithm",
        "Choose ROUT (false discovery rate Q for multiple outliers) or Grubbs (alpha for a single extreme value).",
    );
    let locale = tokens.locale;
    let is_rout = matches!(out, OutlierSpec::Rout { .. });
    if let Some(pick_rout) = form.radio_grid(
        [
            RadioItem::new("edit.outlier.rout", "ROUT (Robust regression + FDR Q)", true).with_definition(outlier_method_definition(locale, true)),
            RadioItem::new("edit.outlier.grubbs", "Grubbs' ESD test (Alpha)", false).with_definition(outlier_method_definition(locale, false)),
        ],
        |&v| is_rout == v,
    ) && pick_rout != is_rout
    {
        match *out {
            OutlierSpec::Rout { fdr_q_percent } => state.toggle_memory.outlier_rout_q = Some(fdr_q_percent),
            OutlierSpec::Grubbs { alpha, iterative } => state.toggle_memory.outlier_grubbs = Some((alpha, iterative)),
        }
        edit_analysis_draft(spec, intents, |kind| {
            *kind = AnalysisKind::OutlierDetection(if pick_rout {
                OutlierSpec::Rout { fdr_q_percent: saved_rout_q }
            } else {
                OutlierSpec::Grubbs { alpha: saved_grubbs_alpha, iterative: saved_grubbs_iterative }
            });
        });
    }
    match out {
        OutlierSpec::Rout { fdr_q_percent } => {
            let q_val = crate::grid_view::localize_decimal_str(format!("{fdr_q_percent:.2}%"), locale_preset);
            let step = form.stepper_row(StepperRowSpec::new("edit.outlier.q", "Max Desired FDR Q (%)", &q_val));
            if step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::OutlierDetection(OutlierSpec::Rout { fdr_q_percent: q }) = kind {
                        *q = (*q + if step > 0 { 0.5 } else { -0.5 }).clamp_or_lo(0.1, 10.0);
                    }
                });
            }
        }
        OutlierSpec::Grubbs { alpha, iterative } => {
            let a_val = crate::grid_view::localize_decimal_str(format!("{alpha:.3}"), locale_preset);
            let step = form.stepper_row(StepperRowSpec::new("edit.outlier.alpha", "Significance Alpha", &a_val));
            if step != 0 {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { alpha: a, .. }) = kind {
                        *a = (*a + if step > 0 { 0.01 } else { -0.01 }).clamp_or_lo(0.001, 0.25);
                    }
                });
            }
            if form.modal_checkbox_with_tooltip(
                "edit.outlier.iterative",
                "Iterative outlier detection (data unchanged)",
                *iterative,
                &ControlEnablement::enabled(),
                "Iteratively flags additional outliers in the result sheet without modifying source data.",
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::OutlierDetection(OutlierSpec::Grubbs { iterative: it, .. }) = kind {
                        *it = !*it;
                    }
                });
            }
        }
    }
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_frequency_distribution_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    state: &mut StatsModalsEguiState,
    spec: &AnalysisSpec,
    fd: &FrequencyDistributionSpec,
) {
    let app = rcx.app;
    let tokens = rcx.tokens;
    let meta = &mut *rcx.meta;
    let intents = &mut *rcx.intents;
    let doc = app.document();
    let locale = tokens.locale;
    let sid = spec.source_sheet_id.as_ref().map_or("", SheetId::as_str);
    let mut form = FormCtx::modal(ui, tokens, meta);

    form.section_title_with_tooltip(
        tr(locale, "freq.section.binning"),
        "Configure histogram bin width, bin centers, and automatic vs. custom range bounds.",
    );
    if let Some(rule) = form.radio_grid(
        [
            RadioItem::new("edit.freq.binning.fd", tr(locale, "freq.binning.fd"), FrequencyBinningRule::AutoFreedmanDiaconis),
            RadioItem::new("edit.freq.binning.scott", tr(locale, "freq.binning.scott"), FrequencyBinningRule::AutoScott),
            RadioItem::new("edit.freq.binning.sturges", tr(locale, "freq.binning.sturges"), FrequencyBinningRule::AutoSturges),
            RadioItem::new("edit.freq.binning.explicit", tr(locale, "freq.binning.explicit"), FrequencyBinningRule::ExplicitWidth { width: 1.0 }),
        ],
        |r| std::mem::discriminant(&fd.binning_rule) == std::mem::discriminant(r),
    ) && std::mem::discriminant(&fd.binning_rule) != std::mem::discriminant(&rule)
    {
        if let FrequencyBinningRule::ExplicitWidth { width } = fd.binning_rule {
            state.toggle_memory.freq_explicit_width = Some(width);
        }
        let next_rule = match rule {
            FrequencyBinningRule::ExplicitWidth { .. } => {
                FrequencyBinningRule::ExplicitWidth { width: state.toggle_memory.freq_explicit_width.unwrap_or(1.0) }
            }
            other => other,
        };
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FrequencyDistribution(f) = kind {
                f.binning_rule = next_rule;
            }
        });
    }
    if let FrequencyBinningRule::ExplicitWidth { width } = fd.binning_rule {
        form.horizontal_wrapped(|row| {
            if let Some(new_w) = render_linear_numeric_input(
                row,
                state,
                &app.locale_preset,
                NumericInputSpec {
                    salt: ("edit_freq_bin_width", sid),
                    widget_id: "edit.freq.bin_width",
                    label: tr(locale, "freq.bin_width"),
                    current: width,
                    bounds: NumericBounds::StrictlyPositive,
                },
            ) {
                edit_analysis_draft(spec, intents, |kind| {
                    if let AnalysisKind::FrequencyDistribution(f) = kind {
                        f.binning_rule = FrequencyBinningRule::ExplicitWidth { width: new_w };
                    }
                });
            }
        });
        render_numeric_field_errors(&mut form, state, &["edit.freq.bin_width"]);
    } else {
        state.numeric_field_errors.remove("edit.freq.bin_width");
    }
    form.horizontal_wrapped(|row| {
        if let Some(new_first) = render_optional_numeric_input(
            row,
            state,
            &app.locale_preset,
            OptionalNumericInputSpec {
                salt: ("edit_freq_first_center", sid),
                widget_id: "edit.freq.first_bin_center",
                label: tr(locale, "freq.first_bin_center"),
                hint: "auto",
                current: fd.first_bin_center,
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FrequencyDistribution(f) = kind {
                    f.first_bin_center = new_first;
                }
            });
        }
        if let Some(new_last) = render_optional_numeric_input(
            row,
            state,
            &app.locale_preset,
            OptionalNumericInputSpec {
                salt: ("edit_freq_last_center", sid),
                widget_id: "edit.freq.last_bin_center",
                label: tr(locale, "freq.last_bin_center"),
                hint: "auto",
                current: fd.last_bin_center,
            },
        ) {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FrequencyDistribution(f) = kind {
                    f.last_bin_center = new_last;
                }
            });
        }
    });
    render_numeric_field_errors(&mut form, state, &["edit.freq.first_bin_center", "edit.freq.last_bin_center"]);

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        tr(locale, "freq.section.output"),
        "Report raw counts, relative frequencies (fractions/percentages), or cumulative distributions.",
    );
    if let Some(mode) = form.segmented_row([
        SegmentItem::new(
            "edit.freq.output.counts",
            tr(locale, "freq.output.counts"),
            FrequencyOutputMode::Counts,
            fd.output_mode == FrequencyOutputMode::Counts,
        ),
        SegmentItem::new(
            "edit.freq.output.rel_freq",
            tr(locale, "freq.output.rel_freq"),
            FrequencyOutputMode::RelativeFrequency,
            fd.output_mode == FrequencyOutputMode::RelativeFrequency,
        ),
        SegmentItem::new(
            "edit.freq.output.pct",
            tr(locale, "freq.output.pct"),
            FrequencyOutputMode::Percentages,
            fd.output_mode == FrequencyOutputMode::Percentages,
        ),
        SegmentItem::new(
            "edit.freq.output.density",
            tr(locale, "freq.output.density"),
            FrequencyOutputMode::Density,
            fd.output_mode == FrequencyOutputMode::Density,
        ),
        SegmentItem::new(
            "edit.freq.output.cum_counts",
            tr(locale, "freq.output.cum_counts"),
            FrequencyOutputMode::CumulativeCounts,
            fd.output_mode == FrequencyOutputMode::CumulativeCounts,
        ),
        SegmentItem::new(
            "edit.freq.output.cum_freq",
            tr(locale, "freq.output.cum_freq"),
            FrequencyOutputMode::CumulativeFrequency,
            fd.output_mode == FrequencyOutputMode::CumulativeFrequency,
        ),
        SegmentItem::new(
            "edit.freq.output.cum_pct",
            tr(locale, "freq.output.cum_pct"),
            FrequencyOutputMode::CumulativePercentages,
            fd.output_mode == FrequencyOutputMode::CumulativePercentages,
        ),
    ]) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FrequencyDistribution(f) = kind {
                f.output_mode = mode;
            }
        });
    }

    form.ui.add_space(6.0);
    form.section_title_with_tooltip(
        tr(locale, "freq.section.options"),
        "Control boundary inclusion rules and handling of values outside the specified bin range.",
    );
    form.check_list(
        [
            CheckItem::new("edit.freq.overlay_gaussian", tr(locale, "freq.overlay_gaussian"), fd.overlay_gaussian, true),
            CheckItem::new("edit.freq.create_histogram_graph", tr(locale, "freq.create_histogram_graph"), fd.create_histogram_graph, false),
        ],
        |is_gauss| {
            edit_analysis_draft(spec, intents, |kind| {
                if let AnalysisKind::FrequencyDistribution(f) = kind {
                    if is_gauss {
                        f.overlay_gaussian = !fd.overlay_gaussian;
                    } else {
                        f.create_histogram_graph = !fd.create_histogram_graph;
                    }
                }
            });
        },
    );

    let (_, _, subcols) = source_table_shape(doc, spec.source_sheet_id.as_ref());
    let agg_en = r8_subcolumn_aggregation(subcols);
    form.ui.add_space(4.0);
    form.section_title_with_tooltip(
        tr(locale, "freq.section.aggregation"),
        "Choose whether to pool subcolumn replicates or bin each replicate series separately.",
    );
    if let Some(agg) = form.radio_grid(
        [
            RadioItem::new("edit.freq.agg.pooled", "Pool all replicate subcolumns into one sample", SubcolumnAggregation::PooledGrandSample)
                .with_enablement(agg_en.clone()),
            RadioItem::new("edit.freq.agg.row_means", "Average replicate subcolumns per row first", SubcolumnAggregation::RowMeans)
                .with_enablement(agg_en.clone()),
            RadioItem::new("edit.freq.agg.per_sub", "Bin each replicate subcolumn separately", SubcolumnAggregation::PerSubcolumn)
                .with_enablement(agg_en),
        ],
        |&a| fd.aggregation == a,
    ) {
        edit_analysis_draft(spec, intents, |kind| {
            if let AnalysisKind::FrequencyDistribution(f) = kind {
                f.aggregation = agg;
            }
        });
    }

    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}

pub(super) fn render_row_statistics_design(
    ui: &mut Ui,
    rcx: &mut crate::egui_shell::ShellRenderCtx<'_>,
    spec: &AnalysisSpec,
    rs: &curvebook_doc::RowStatisticsSpec,
) {
    let doc = rcx.app.document();
    let locale_preset = &rcx.app.locale_preset;
    let locale = rcx.tokens.locale;
    let (mut form, intents) = rcx.split_form(ui);
    let summary_heading = tr(locale, "row_stats.section.summary");
    form.section_title_with_tooltip(summary_heading, "Choose the center and dispersion metric computed across replicates for each row.");
    let summary_items = [
        DropdownItem::new("edit.row_stats.summary.mean_sd", tr(locale, "row_stats.summary.mean_sd"), RowSummaryKind::MeanSd),
        DropdownItem::new("edit.row_stats.summary.mean_sem", tr(locale, "row_stats.summary.mean_sem"), RowSummaryKind::MeanSem),
        DropdownItem::new("edit.row_stats.summary.mean_cv", tr(locale, "row_stats.summary.mean_cv"), RowSummaryKind::MeanCv),
        DropdownItem::new("edit.row_stats.summary.mean_ci", tr(locale, "row_stats.summary.mean_ci"), RowSummaryKind::MeanCi),
        DropdownItem::new("edit.row_stats.summary.mean_min_max", tr(locale, "row_stats.summary.mean_min_max"), RowSummaryKind::MeanMinMax),
        DropdownItem::new("edit.row_stats.summary.total", tr(locale, "row_stats.summary.total"), RowSummaryKind::Total),
        DropdownItem::new(
            "edit.row_stats.summary.median_quartiles",
            tr(locale, "row_stats.summary.median_quartiles"),
            RowSummaryKind::MedianQuartiles,
        ),
        DropdownItem::new("edit.row_stats.summary.median_min_max", tr(locale, "row_stats.summary.median_min_max"), RowSummaryKind::MedianMinMax),
        DropdownItem::new(
            "edit.row_stats.summary.median_percentiles",
            tr(locale, "row_stats.summary.median_percentiles"),
            RowSummaryKind::MedianPercentiles,
        ),
        DropdownItem::new("edit.row_stats.summary.geomean_sd", tr(locale, "row_stats.summary.geomean_sd"), RowSummaryKind::GeometricMeanSd),
        DropdownItem::new("edit.row_stats.summary.geomean_ci", tr(locale, "row_stats.summary.geomean_ci"), RowSummaryKind::GeometricMeanCi),
    ];
    let cur_summary_lbl = summary_items.iter().find(|it| it.value == rs.summary).map_or("", |it| it.label.as_ref());
    if let Some(kind) = form.modal_dropdown("edit.row_stats.summary", summary_heading, cur_summary_lbl, 300.0, &summary_items, Some(rs.summary)) {
        edit_analysis_draft(spec, intents, |ak| {
            if let AnalysisKind::RowStatistics(r) = ak {
                r.summary = kind;
                if kind == RowSummaryKind::MedianPercentiles {
                    if r.upper_percentile.is_none() {
                        r.upper_percentile = Some(90.0);
                    }
                } else {
                    r.upper_percentile = None;
                }
            }
        });
    }
    if rs.summary == RowSummaryKind::MedianPercentiles {
        form.ui.add_space(4.0);
        let raw_p = rs.upper_percentile.unwrap_or(90.0);
        let cur = if raw_p.is_finite() && raw_p > 50.0 && raw_p < 100.0 { raw_p } else { 90.0 };
        let lo = (100.0 - cur).max(0.0);
        let fmt_pct = |v: f64| {
            let rounded = (v * 10_000.0).round() / 10_000.0;
            if (rounded - rounded.round()).abs() < 1e-6 {
                format!("{:.0}", rounded.round())
            } else {
                let s = format!("{rounded:.4}");
                crate::grid_view::localize_decimal_str(s.trim_end_matches('0').trim_end_matches('.').to_owned(), locale_preset)
            }
        };
        let val_text = format!("{}% ({}%–{}%)", fmt_pct(cur), fmt_pct(lo), fmt_pct(cur));
        let step = form.stepper_row(StepperRowSpec::new("edit.row_stats.upper_percentile", tr(locale, "row_stats.upper_percentile"), &val_text));
        if step != 0 {
            edit_analysis_draft(spec, intents, |ak| {
                if let AnalysisKind::RowStatistics(r) = ak {
                    let stepped = ((cur + f64::from(step)) * 10_000.0).round() / 10_000.0;
                    let next_p = stepped.clamp_or_lo(50.1, 99.9);
                    r.upper_percentile = Some(next_p);
                }
            });
        }
    }
    form.ui.add_space(4.0);
    render_dataset_checklist(form.ui, doc, spec, form.tokens, form.meta, intents);
}
