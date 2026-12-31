//! Secondary result tabs: parameter contrasts, model comparison, parameter summary,
//! residuals, covariance, outliers, cleaned data, and interpolated unknowns.
//!
//! Reference: Blom, G. (1958). *Statistical Estimates and Transformed Beta-Variables*. Wiley.

use std::collections::HashMap;

use curvebook_doc::result_builder::{KvTabBuilder, TabBuilder, count_cell, num_cell, opt_num_cell, p_cell_opt_stars, text_cell};
use curvebook_doc::{
    Cell, ChecklistItem, ChecklistStatus, CiBound, ColumnDesignHint, ColumnTable, CurveContrastAdjustment, CurveContrastFamily, DataSheet,
    FloatingNote, IdentifiabilityMode, NonlinearFitSpec, OutlierHandling, RectPt, ResultCell, ResultCellDetail, ResultScalarEntry, ResultSheet,
    ResultTabKind, SourceCellId, SubcolumnMode, TableArchetype, XColumnMode, XyTable, format_significant_digits,
};
use curvebook_math::dist::norm_ppf;
use curvebook_math::{PValueFormat, format_adaptive_scalar};

use super::tabs::{
    dataset_ci_unavailable, dataset_display_names, dataset_failure_cell_text, dataset_failure_detail, is_ambiguous_param_estimate,
    nonlinear_param_ci_cell, parameter_display_label, should_mask_parameter_as_unstable,
};
use super::{bounded_suffixed_str, ci_bounds_cell, derived_scalar_ci_cell, format_percent_label};
use crate::solver::{
    ContrastCiMethod, CurveParameterContrastReport, FittedDatasetResult, InterpolatedUnknown, ModelComparisonOutcome, ModelComparisonQuestionResult,
    NonlinearFitResult, dataset_title_values, ordered_nested_roles,
};
use curvebook_fit_models::types::DatasetSeries;

pub(super) fn append_parameter_contrasts_tab(result: &mut ResultSheet, report: &CurveParameterContrastReport, p_fmt: PValueFormat) {
    if report.contrasts.is_empty() {
        return;
    }
    let alpha = result.analysis.confidence_level.alpha();
    let show_stars = result.analysis.show_significance_stars;
    let ci_pct = format_percent_label(report.confidence_level * 100.0);
    let has_fold_change = report.contrasts.iter().any(|c| c.fold_change_ratio.is_some());

    let mut headers: Vec<String> = vec![
        "Parameter".to_owned(),
        "Comparison (B - A)".to_owned(),
        "Estimate A".to_owned(),
        "Estimate B".to_owned(),
        "Diff (B - A)".to_owned(),
        "SE (joint)".to_owned(),
        format!("{ci_pct}% CI"),
    ];
    if has_fold_change {
        headers.push("Fold-change ratio (B/A)".to_owned());
        headers.push(format!("Ratio {ci_pct}% CI"));
    }
    let adjusted_col_header = match report.adjustment {
        CurveContrastAdjustment::Holm => Some("Adjusted P"),
        CurveContrastAdjustment::BenjaminiHochbergFdr => Some("FDR q value"),
        CurveContrastAdjustment::Unadjusted => None,
    };
    headers.push("Unadjusted P".to_owned());
    if let Some(adj_hdr) = adjusted_col_header {
        headers.push(adj_hdr.to_owned());
    }
    headers.push("CI Method".to_owned());

    let mut tab = TabBuilder::new("curve_parameter_contrasts", "Parameter Contrasts", ResultTabKind::MultipleComparisons).headers(headers);

    for entry in &report.contrasts {
        let comparison_label = format!("{} - {}", entry.dataset_b_label, entry.dataset_a_label);
        let row_label = format!("{}: {comparison_label}", entry.parameter_name);
        let ci_cell_val =
            if entry.ci_method == ContrastCiMethod::Omitted { text_cell("Omitted") } else { ci_bounds_cell(entry.ci_lower, entry.ci_upper) };
        let mut cells: Vec<ResultCell> = vec![
            text_cell(&entry.parameter_name),
            text_cell(&comparison_label),
            num_cell(entry.estimate_a),
            num_cell(entry.estimate_b),
            num_cell(entry.difference),
            opt_num_cell(entry.se_joint),
            ci_cell_val,
        ];
        if has_fold_change {
            cells.push(opt_num_cell(entry.fold_change_ratio));
            let ratio_ci_cell = match (entry.fold_change_ci_lower, entry.fold_change_ci_upper) {
                (Some(lo), Some(hi)) if entry.ci_method != ContrastCiMethod::Omitted => ci_bounds_cell(lo, hi),
                _ => ResultCell::Empty,
            };
            cells.push(ratio_ci_cell);
        }
        let stars_on_unadjusted = adjusted_col_header.is_none() && show_stars;
        cells.push(match entry.p_value_unadjusted {
            Some(p) => p_cell_opt_stars(p, p_fmt, alpha, stars_on_unadjusted),
            None => text_cell("Omitted"),
        });
        if adjusted_col_header.is_some() {
            cells.push(match entry.p_value_adjusted {
                Some(p) => p_cell_opt_stars(p, p_fmt, alpha, show_stars),
                None => text_cell("Omitted"),
            });
        }
        let method_text = match &entry.ci_fallback_reason {
            Some(reason) if entry.ci_method == ContrastCiMethod::Omitted => format!("Omitted ({reason})"),
            _ => entry.ci_method.label().to_owned(),
        };
        cells.push(text_cell(method_text));
        tab = tab.row(row_label, cells);
    }

    let (prof_n, wald_n, omit_n) = report.ci_method_counts();
    let family_desc = match report.family {
        CurveContrastFamily::AllPairs => format!("All pairs (m = {} per parameter)", report.family_size_per_parameter),
        CurveContrastFamily::VsControl { control_dataset_index } => {
            let ctrl_name = report
                .contrasts
                .first()
                .map(|c| c.dataset_a_label.as_str())
                .filter(|s| !s.trim().is_empty())
                .map_or_else(|| format!("dataset {}", control_dataset_index + 1), str::to_owned);
            format!("Vs control {ctrl_name} (m = {} per parameter)", report.family_size_per_parameter)
        }
    };
    let nuisance_desc = if report.has_shared_nuisance_parameters {
        "shared global nuisance parameters"
    } else {
        "unshared nuisance parameters with pooled joint residual variance"
    };
    tab = tab.footnote(format!(
        "Computed from the joint global fit ({} curves, df = {}, {nuisance_desc}). Family: {family_desc}. Multiplicity: {}.",
        report.curve_count,
        report.joint_df,
        report.error_rate_label(),
    ));
    tab = tab.footnote(format!("Executed CI methods: {prof_n} profile likelihood, {wald_n} joint-covariance Wald, {omit_n} omitted."));
    for warning in &report.warnings {
        tab = tab.footnote(warning.as_str());
    }
    result.tabs.push(tab.build());

    // Emit structured runtime scalars so methods_report can state the executed contrast method honestly (Pitfall #10).
    result.scalars.push(ResultScalarEntry {
        key: "contrast_family_size".to_owned(),
        data_set_index: None,
        value: report.family_size_per_parameter as f64,
        units: None,
    });
    result.scalars.push(ResultScalarEntry { key: "contrast_joint_df".to_owned(), data_set_index: None, value: report.joint_df as f64, units: None });
    result.scalars.push(ResultScalarEntry { key: "contrast_profile_ci_count".to_owned(), data_set_index: None, value: prof_n as f64, units: None });
    result.scalars.push(ResultScalarEntry { key: "contrast_wald_ci_count".to_owned(), data_set_index: None, value: wald_n as f64, units: None });
    result.scalars.push(ResultScalarEntry { key: "contrast_omitted_ci_count".to_owned(), data_set_index: None, value: omit_n as f64, units: None });

    if let Some(first) = report.contrasts.first() {
        if first.difference.is_finite() {
            result.scalars.push(ResultScalarEntry {
                key: "contrast_leading_diff".to_owned(),
                data_set_index: None,
                value: first.difference,
                units: None,
            });
        }
        if let Some(ratio) = first.fold_change_ratio {
            result.scalars.push(ResultScalarEntry {
                key: "contrast_leading_fold_change".to_owned(),
                data_set_index: None,
                value: ratio,
                units: None,
            });
        }
    }

    for entry in &report.contrasts {
        if let Some(ref warn) = entry.non_parallel_warning {
            let already = result.checklist.iter().any(|c| c.assumption == "Curve parallelism" && c.explanation == *warn);
            if !already {
                result.checklist.push(ChecklistItem {
                    assumption: "Curve parallelism".to_owned(),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: None,
                    explanation: warn.clone(),
                    remediation: None,
                });
            }
        }
    }
    if omit_n > 0 {
        result.checklist.push(ChecklistItem {
            assumption: "Parameter contrast identifiability".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{omit_n} omitted")),
            explanation: format!(
                "{omit_n} parameter contrast CI(s) were omitted because the joint fit or contrasted parameters were ambiguous, unstable, singular, or fitted under Robust (Cauchy) mode."
            ),
            remediation: None,
        });
    }
}

fn prepend_leading_contrast_rows(mut kv: KvTabBuilder, contrast_report: Option<&CurveParameterContrastReport>) -> KvTabBuilder {
    let Some(report) = contrast_report else {
        return kv;
    };
    let Some(lead) = report.contrasts.first() else {
        return kv;
    };
    let ci_pct = format_percent_label(report.confidence_level * 100.0);
    let pair_lbl = format!("{} - {}", lead.dataset_b_label, lead.dataset_a_label);
    kv = kv.num(format!("Estimated {} difference ({pair_lbl})", lead.parameter_name), lead.difference);
    let ci_val = if lead.ci_method == ContrastCiMethod::Omitted {
        text_cell("Omitted (unidentifiable / not applicable)")
    } else {
        ci_bounds_cell(lead.ci_lower, lead.ci_upper)
    };
    kv = kv.cell(format!("{} difference {ci_pct}% CI ({})", lead.parameter_name, lead.ci_method.label()), ci_val);
    if let Some(ratio) = lead.fold_change_ratio {
        kv = kv.num(format!("Fold-change ratio ({} / {})", lead.dataset_b_label, lead.dataset_a_label), ratio);
        if let (Some(lo), Some(hi)) = (lead.fold_change_ci_lower, lead.fold_change_ci_upper)
            && lead.ci_method != ContrastCiMethod::Omitted
        {
            kv = kv.cell(format!("Fold-change ratio {ci_pct}% CI"), ci_bounds_cell(lo, hi));
        }
    }
    if report.contrasts.len() > 1 {
        kv = kv
            .text("Pairwise contrasts", format!("{} contrasts ({}); see Parameter Contrasts tab", report.contrasts.len(), report.error_rate_label()));
    }
    kv
}

pub(super) fn append_comparison_tab(
    result: &mut ResultSheet,
    comp: &ModelComparisonQuestionResult,
    contrast_report: Option<&CurveParameterContrastReport>,
    p_fmt: PValueFormat,
) {
    let model_a_label = comp.model_a_label.as_str();
    let primary = &comp.model_a_fit;
    let model_b_label = comp.model_b_label.as_str();
    let alt = &comp.model_b_fit;
    let outcome = &comp.outcome;
    let alpha = result.analysis.confidence_level.alpha();
    let show_stars = result.analysis.show_significance_stars;
    let swapped_note = || {
        format!(
            "Primary fit ({model_a_label}) has fewer residual degrees of freedom ({}) than {model_b_label} ({}); the simpler model serves as the null hypothesis and the primary model serves as the alternative.",
            primary.df, alt.df
        )
    };
    let preferred_label = |null_label: &str, complex_label: &str, prefer_complex: bool| {
        if prefer_complex { format!("{complex_label} (More complex model)") } else { format!("{null_label} (Simpler model)") }
    };
    match outcome {
        ModelComparisonOutcome::ExtraSumOfSquaresF(f) => {
            let (_null_fit, _complex_fit, swapped) = ordered_nested_roles(primary, alt);
            let (null_lbl, complex_lbl) = if swapped { (model_b_label, model_a_label) } else { (model_a_label, model_b_label) };
            let mut kv = KvTabBuilder::new(
                "model_comparison_f",
                "Comparison of Models (Extra sum-of-squares F test)",
                ResultTabKind::ModelComparison,
                "Value",
            );
            kv = prepend_leading_contrast_rows(kv, contrast_report).text("Null hypothesis model", null_lbl).text("Alternative model", complex_lbl);
            if f.f_stat.is_finite() {
                kv = kv.text("F (DFn, DFd)", format!("{:.4} ({}, {})", f.f_stat, f.df_num, f.df_den));
            } else {
                kv = kv.cell("F (DFn, DFd)", ResultCell::Empty);
                kv.push_footnote(format!(
                    "F statistic is undefined (zero residual variance in the more complex model; DF = {}, {}).",
                    f.df_num, f.df_den
                ));
            }
            kv = kv
                .cell("P value", p_cell_opt_stars(f.p_value, p_fmt, alpha, show_stars))
                .text("Preferred model", preferred_label(null_lbl, complex_lbl, f.preferred_complex_model));
            if swapped {
                kv.push_footnote(swapped_note());
            }
            result.tabs.push(kv.build());
        }
        ModelComparisonOutcome::Aicc(a) => {
            let mut tab = TabBuilder::new("model_comparison_aicc", "Comparison of Models (AICc)", ResultTabKind::ModelComparison)
                .headers([model_a_label, model_b_label]);
            if let Some(report) = contrast_report
                && let Some(lead) = report.contrasts.first()
            {
                let ci_val =
                    if lead.ci_method == ContrastCiMethod::Omitted { text_cell("Omitted") } else { ci_bounds_cell(lead.ci_lower, lead.ci_upper) };
                tab = tab.row(
                    format!("Estimated {} difference ({} - {})", lead.parameter_name, lead.dataset_b_label, lead.dataset_a_label),
                    [num_cell(lead.difference), ci_val],
                );
            }
            result.tabs.push(
                tab.row("AICc", [num_cell(a.aicc_a), num_cell(a.aicc_b)])
                    .row("Akaike weight", [num_cell(a.weight_a), num_cell(a.weight_b)])
                    .row("Difference in AICc", [num_cell(a.delta_aicc), ResultCell::Empty])
                    .row("Evidence ratio", [num_cell(a.evidence_ratio), ResultCell::Empty])
                    .build(),
            );
        }
        ModelComparisonOutcome::LikelihoodRatioTest(lrt) => {
            let (_null_fit, _complex_fit, swapped) = ordered_nested_roles(primary, alt);
            let (null_lbl, complex_lbl) = if swapped { (model_b_label, model_a_label) } else { (model_a_label, model_b_label) };
            let mut kv =
                KvTabBuilder::new("model_comparison_lrt", "Comparison of Models (Likelihood Ratio Test)", ResultTabKind::ModelComparison, "Value");
            kv = prepend_leading_contrast_rows(kv, contrast_report)
                .text("Null hypothesis model", null_lbl)
                .text("Alternative model", complex_lbl)
                .num("LR statistic D = 2*(ln L_alt - ln L_null)", lrt.lr_statistic)
                .count("DF (diff)", lrt.df_diff)
                .cell("P value", p_cell_opt_stars(lrt.p_value, p_fmt, alpha, show_stars))
                .text("Preferred model", preferred_label(null_lbl, complex_lbl, lrt.preferred_complex_model));
            if swapped {
                kv.push_footnote(swapped_note());
            }
            result.tabs.push(kv.build());
        }
        ModelComparisonOutcome::PreferredWellDefinedFit { preferred_label, rejected_label, rejection_reasons, .. } => {
            let reasons_text = rejection_reasons.join("; ");
            result.tabs.push(
                KvTabBuilder::new(
                    "model_comparison_well_defined",
                    "Comparison of Models (Well-defined fit pre-check)",
                    ResultTabKind::ModelComparison,
                    "Value",
                )
                .text("Candidate A", model_a_label)
                .text("Candidate B", model_b_label)
                .text("Preferred model", format!("{preferred_label} (Well-defined fit)"))
                .text("Rejected model", rejected_label.as_str())
                .text("Rejection reasons", reasons_text.as_str())
                .footnote("Selected the well-defined fit directly without computing Extra-SS F, LRT, or AICc because the competing candidate was Ambiguous, Unstable, or Flagged.")
                .build(),
            );
        }
        ModelComparisonOutcome::NotApplicableInRobustMode { requested_test, reason } => {
            let id = if requested_test.contains("AICc") {
                "model_comparison_aicc"
            } else if requested_test.contains("Likelihood Ratio") {
                "model_comparison_lrt"
            } else {
                "model_comparison_f"
            };
            result.tabs.push(
                KvTabBuilder::new(id, format!("Comparison of Models ({requested_test})"), ResultTabKind::ModelComparison, "Value")
                    .text("Null hypothesis model", model_a_label)
                    .text("Alternative model", model_b_label)
                    .text("Test statistic", "Not applicable")
                    .text("P value", "Not applicable")
                    .text("Preferred model", "Not applicable")
                    .text("Inference availability", "Not applicable in robust mode")
                    .footnote(reason.as_str())
                    .build(),
            );
        }
        ModelComparisonOutcome::NotNested { requested_test, reason, .. } => {
            let id = if requested_test.contains("Likelihood Ratio") { "model_comparison_lrt" } else { "model_comparison_f" };
            result.checklist.push(ChecklistItem {
                assumption: "Model comparison nesting".to_owned(),
                status: ChecklistStatus::Violated,
                diagnostic_metric: None,
                explanation: reason.clone(),
                remediation: None,
            });
            result.tabs.push(
                KvTabBuilder::new(id, format!("Comparison of Models ({requested_test})"), ResultTabKind::ModelComparison, "Value")
                    .text("Candidate A", model_a_label)
                    .text("Candidate B", model_b_label)
                    .text("Test statistic", "Not applicable")
                    .text("P value", "Not applicable")
                    .text("Preferred model", "Not applicable")
                    .text("Nesting requirement", "Models are not nested (use AICc instead)")
                    .footnote(reason.as_str())
                    .build(),
            );
        }
        ModelComparisonOutcome::NotApplicableInPredictedYIrls { requested_test, reason } => {
            let id = if requested_test.contains("AICc") {
                "model_comparison_aicc"
            } else if requested_test.contains("Likelihood Ratio") {
                "model_comparison_lrt"
            } else {
                "model_comparison_f"
            };
            result.checklist.push(ChecklistItem {
                assumption: "Model comparison".to_owned(),
                status: ChecklistStatus::Violated,
                diagnostic_metric: Some("NotApplicableInPredictedYIrls".to_owned()),
                explanation: reason.clone(),
                remediation: None,
            });
            result.tabs.push(
                KvTabBuilder::new(id, format!("Comparison of Models ({requested_test})"), ResultTabKind::ModelComparison, "Value")
                    .text("Candidate A", model_a_label)
                    .text("Candidate B", model_b_label)
                    .text("Test statistic", "Not applicable")
                    .text("P value", "Not applicable")
                    .text("Preferred model", "Not applicable")
                    .text("Likelihood criteria availability", "Withheld in Predicted-Y IRLS (WithheldInPredictedYIrls)")
                    .footnote(reason.as_str())
                    .build(),
            );
        }
    }
}

struct ParamSummaryRow {
    label: String,
    title_x: Option<f64>,
    est: f64,
    prefix: Option<String>,
    se: f64,
    ci_cell: ResultCell,
    is_unstable: bool,
    not_converged_label: Option<&'static str>,
    failure_detail: Option<String>,
}

fn collect_parameter_summary_rows(
    fit: &NonlinearFitResult,
    title_xs: &HashMap<usize, f64>,
    target_param: &str,
    nl_spec: &NonlinearFitSpec,
) -> Vec<ParamSummaryRow> {
    let ds_names = dataset_display_names(fit);
    let ident_mode = nl_spec.effective_identifiability_mode();
    let unstable_as_text = !matches!(ident_mode, Some(IdentifiabilityMode::IdentifyAmbiguousFits | IdentifiabilityMode::ReportAll));
    let mut rows_data: Vec<ParamSummaryRow> = Vec::new();
    let find_param_entry = |ds_index: usize, allow_shared: bool| {
        let matches_ds = |p: &crate::solver::FittedParameterSummary| p.dataset_index == Some(ds_index) || (allow_shared && p.dataset_index.is_none());
        if let Some(exact) = fit.parameters.iter().find(|p| p.name == target_param && matches_ds(p)) {
            return Some(exact);
        }
        let mut ci_match = None;
        for p in fit.parameters.iter().filter(|p| p.name.eq_ignore_ascii_case(target_param) && matches_ds(p)) {
            if ci_match.is_some() {
                return None;
            }
            ci_match = Some(p);
        }
        ci_match
    };
    let find_derived_entry = |ds_pos: usize| {
        let list = fit.derived_scalars.get(ds_pos)?;
        if let Some(exact) = list.iter().find(|d| d.name == target_param) {
            return Some(exact);
        }
        let mut ci_match = None;
        for d in list.iter().filter(|d| d.name.eq_ignore_ascii_case(target_param)) {
            if ci_match.is_some() {
                return None;
            }
            ci_match = Some(d);
        }
        ci_match
    };
    for (idx, ds_res) in fit.datasets.iter().enumerate() {
        let label = ds_names.get(&ds_res.data_set_index).cloned().unwrap_or_else(|| ds_res.label.clone());
        let title_x = title_xs.get(&ds_res.data_set_index).copied();
        if !ds_res.is_converged_or_ambiguous() {
            let raw_est = find_param_entry(ds_res.data_set_index, false).map_or(f64::NAN, |p| p.estimate);
            rows_data.push(ParamSummaryRow {
                label,
                title_x,
                est: raw_est,
                prefix: None,
                se: f64::NAN,
                ci_cell: ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable),
                is_unstable: false,
                not_converged_label: Some(dataset_failure_cell_text(ds_res)),
                failure_detail: Some(dataset_failure_detail(ds_res, raw_est.is_finite().then_some(raw_est), nl_spec.output_significant_digits)),
            });
            continue;
        }
        if let Some(p) = find_param_entry(ds_res.data_set_index, true) {
            let is_unstable = unstable_as_text && should_mask_parameter_as_unstable(p, fit, ident_mode);
            let prefix = (!is_unstable && is_ambiguous_param_estimate(p, fit, ident_mode)).then(|| "~".to_owned());
            let ci_cell = if p.estimate.is_finite() {
                nonlinear_param_ci_cell(fit, nl_spec, p)
            } else {
                ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable)
            };
            rows_data.push(ParamSummaryRow {
                label,
                title_x,
                est: p.estimate,
                prefix,
                se: p.se,
                ci_cell,
                is_unstable,
                not_converged_label: None,
                failure_detail: None,
            });
        } else if let Some(d) = find_derived_entry(idx) {
            let is_robust = fit.is_robust_cauchy() || nl_spec.method == curvebook_doc::FitMethod::RobustCauchy;
            let ci_unavail = is_robust || dataset_ci_unavailable(fit, Some(ds_res.data_set_index));
            let se = if ci_unavail { f64::NAN } else { d.se.filter(|v| v.is_finite()).unwrap_or(f64::NAN) };
            let ci_cell = derived_scalar_ci_cell(d, ci_unavail);
            rows_data.push(ParamSummaryRow {
                label,
                title_x,
                est: d.value,
                prefix: None,
                se,
                ci_cell,
                is_unstable: false,
                not_converged_label: None,
                failure_detail: None,
            });
        } else if let Some(pos) = crate::solver::find_param_index(&ds_res.param_names, target_param)
            && let Some(&val) = ds_res.params.get(pos)
        {
            rows_data.push(ParamSummaryRow {
                label,
                title_x,
                est: val,
                prefix: None,
                se: f64::NAN,
                ci_cell: ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable),
                is_unstable: false,
                not_converged_label: None,
                failure_detail: None,
            });
        }
    }
    rows_data
}

/// Emit an analyzable parameter summary `ResultTab` and companion `analyzable_data` (`XyTable`
/// when all dataset column titles hold numbers on one unit scale, `ColumnTable` otherwise; §2.5.3).
pub(super) fn append_parameter_summary_tab_and_data(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    datasets: &[DatasetSeries],
    target_param: &str,
    show_se: bool,
    nl_spec: &NonlinearFitSpec,
) {
    let fitted: Vec<&DatasetSeries> =
        fit.datasets.iter().filter_map(|res| datasets.iter().find(|d| d.data_set_index == res.data_set_index)).collect();
    let (title_xs, x_unit, unit_note) = match dataset_title_values(&fitted) {
        Ok(Some((values, unit))) => (fitted.iter().map(|d| d.data_set_index).zip(values).collect(), unit, None),
        Ok(None) => (HashMap::new(), None, None),
        Err(err) => (HashMap::new(), None, Some(format!("The column titles give no common X scale, so the columns are shown by name: {err}"))),
    };
    let rows_data = collect_parameter_summary_rows(fit, &title_xs, target_param, nl_spec);
    if rows_data.is_empty() {
        return;
    }

    let has_numeric_x = rows_data.iter().all(|row| row.title_x.is_some_and(f64::is_finite));
    let ci_header = format!("{}% Confidence Interval", super::format_percent_label(result.analysis.confidence_level.percent()));
    let mut headers = Vec::with_capacity(4);
    if has_numeric_x {
        headers.push(x_unit.as_ref().map_or_else(|| "X (Column Title)".to_owned(), |unit| format!("X (Column Title, {unit})")));
    }
    headers.push(target_param.to_owned());
    if show_se {
        headers.push("Std. Error".to_owned());
    }
    headers.push(ci_header);
    let mut tab = TabBuilder::new("nonlinear_parameter_summary", format!("Parameter Summary ({target_param})"), ResultTabKind::DescriptiveSummary)
        .headers(headers)
        .footnotes(unit_note);

    for (r_idx, row) in rows_data.iter().enumerate() {
        let (val_cell, se_cell, ci_cell) = if let Some(nc_lbl) = row.not_converged_label {
            let val_col = usize::from(has_numeric_x);
            if let Some(detail) = &row.failure_detail {
                result.cell_details.push(ResultCellDetail {
                    tab_id: String::from("nonlinear_parameter_summary"),
                    row: r_idx,
                    col: val_col,
                    raw_value: row.est.is_finite().then_some(row.est),
                    detail: detail.clone(),
                });
            }
            (text_cell(nc_lbl), ResultCell::Empty, row.ci_cell.clone())
        } else if row.is_unstable {
            let u = text_cell("Unstable");
            let val_col = usize::from(has_numeric_x);
            let raw_str = if row.est.is_finite() { format_significant_digits(row.est, 6) } else { String::from("non-finite") };
            result.cell_details.push(ResultCellDetail {
                tab_id: String::from("nonlinear_parameter_summary"),
                row: r_idx,
                col: val_col,
                raw_value: row.est.is_finite().then_some(row.est),
                detail: format!("Unstable estimate for {} ({}); raw solver iterate = {raw_str}", target_param, row.label),
            });
            (u.clone(), u.clone(), u)
        } else {
            let est_cell =
                if row.est.is_finite() { ResultCell::Number { value: row.est, prefix: row.prefix.clone(), units: None } } else { ResultCell::Empty };
            (est_cell, num_cell(row.se), row.ci_cell.clone())
        };
        match (has_numeric_x, show_se) {
            (true, true) => {
                tab.push_row(row.label.as_str(), [opt_num_cell(row.title_x), val_cell, se_cell, ci_cell]);
            }
            (true, false) => {
                tab.push_row(row.label.as_str(), [opt_num_cell(row.title_x), val_cell, ci_cell]);
            }
            (false, true) => {
                tab.push_row(row.label.as_str(), [val_cell, se_cell, ci_cell]);
            }
            (false, false) => {
                tab.push_row(row.label.as_str(), [val_cell, ci_cell]);
            }
        }
    }
    result.tabs.push(tab.build());

    // Build companion `analyzable_data` for downstream secondary regression or bar/XY graphing.
    let sheet_id = bounded_suffixed_str(result.id.as_str(), "_param_summary", curvebook_doc::error::MAX_SHEET_ID_BYTES);
    let sheet_title = bounded_suffixed_str(&format!("Parameter Summary ({target_param})"), "", curvebook_doc::MAX_TITLE_BYTES);
    if has_numeric_x {
        if let Ok(mut xy) = XyTable::new(SubcolumnMode::Single, 1, rows_data.len()) {
            xy.x_title = x_unit.as_ref().map_or_else(|| "Column Title X".to_owned(), |unit| format!("Column Title X ({unit})"));
            if let Some(ds) = xy.data_sets.first_mut() {
                ds.title = target_param.to_owned();
            }
            for (r, row) in rows_data.iter().enumerate() {
                if let Some(rt) = xy.row_titles.get_mut(r) {
                    *rt = row.label.clone();
                }
                if let Some(x) = row.title_x.filter(|v| v.is_finite()) {
                    let _ = xy.set_x_cell(r, Cell::number(x));
                }
                if !row.is_unstable
                    && row.not_converged_label.is_none()
                    && row.est.is_finite()
                    && let Some(cell) = xy.data_sets.first_mut().and_then(|d| d.cells.get_mut(r)).and_then(|row_cells| row_cells.first_mut())
                {
                    *cell = Cell::number(row.est);
                }
            }
            if let Ok(ds_sheet) = DataSheet::new(sheet_id, sheet_title, TableArchetype::Xy(xy)) {
                result.analyzable_data = Some(ds_sheet);
            }
        }
    } else if let Ok(mut col) = ColumnTable::new(ColumnDesignHint::default(), rows_data.len(), 1) {
        for (c, row) in rows_data.iter().enumerate() {
            if let Some(ds) = col.data_sets.get_mut(c) {
                ds.title = row.label.clone();
                if !row.is_unstable
                    && row.not_converged_label.is_none()
                    && row.est.is_finite()
                    && let Some(cell) = ds.cells.first_mut().and_then(|row_cells| row_cells.first_mut())
                {
                    *cell = Cell::number(row.est);
                }
            }
        }
        if let Ok(ds_sheet) = DataSheet::new(sheet_id, sheet_title, TableArchetype::Column(col)) {
            result.analyzable_data = Some(ds_sheet);
        }
    }
}

/// Residual tab including normal Q-Q theoretical quantiles at Blom (1958) plotting positions
/// `(i - 3/8) / (n + 1/4)`.
pub(super) fn append_nonlinear_residuals_tab(result: &mut ResultSheet, fit: &NonlinearFitResult) {
    let partial = fit.has_partial_independent_convergence();
    let active_datasets: Vec<&FittedDatasetResult> = fit.datasets.iter().filter(|ds| !partial || ds.is_converged_or_ambiguous()).collect();
    let total_pts: usize = active_datasets.iter().map(|d| d.y_hat.len()).sum();
    if total_pts == 0 {
        return;
    }

    let use_weighted = !fit.is_robust_cauchy();
    let mut finite_order: Vec<(usize, f64)> = Vec::with_capacity(total_pts);
    let mut scan_idx = 0_usize;
    for ds in &active_datasets {
        for i in 0..ds.y_hat.len() {
            let val = if use_weighted {
                ds.weighted_residuals.get(i).copied().or_else(|| ds.residuals.get(i).copied()).unwrap_or(f64::NAN)
            } else {
                ds.residuals.get(i).copied().unwrap_or(f64::NAN)
            };
            if val.is_finite() {
                finite_order.push((scan_idx, val));
            }
            scan_idx += 1;
        }
    }
    finite_order.sort_by(|a, b| a.1.total_cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
    let mut qq_quantiles = vec![f64::NAN; total_pts];
    let n_finite = finite_order.len();
    if n_finite > 0 {
        let denom = (n_finite as f64) + 0.25;
        for (rank, &(orig_idx, _)) in finite_order.iter().enumerate() {
            let prob = ((rank as f64) + 0.625) / denom;
            if let Some(slot) = qq_quantiles.get_mut(orig_idx) {
                *slot = norm_ppf(prob).unwrap_or(f64::NAN);
            }
        }
    }

    let ds_names = dataset_display_names(fit);
    let multi_ds = fit.datasets.len() > 1;
    const HEADERS: [&str; 9] =
        ["Predicted Y", "Residual", "Weighted Residual", "Studentized Residual", "Q-Q Normal Quantile", "Data Set", "X", "Observed Y", "Weight"];
    let mut tab = TabBuilder::new("nonlinear_residuals", "Residuals", ResultTabKind::Residuals).headers(HEADERS);
    let mut flat_idx = 0_usize;
    let mut any_nonunit_weight = false;
    for ds in &active_datasets {
        let ds_label = ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1));
        for (i, &yh) in ds.y_hat.iter().enumerate() {
            let lbl = if multi_ds { format!("{ds_label} #{}", i + 1) } else { format!("Pt {}", i + 1) };
            let (res, w_res) = (ds.residuals.get(i).copied().unwrap_or(f64::NAN), ds.weighted_residuals.get(i).copied().unwrap_or(f64::NAN));
            let stud_cell = if fit.is_robust_cauchy() {
                text_cell("Not applicable")
            } else {
                num_cell(ds.studentized_residuals.get(i).copied().unwrap_or(f64::NAN))
            };
            let (x_val, weight) = (ds.x_values.get(i).copied().unwrap_or(f64::NAN), ds.weights.get(i).copied().unwrap_or(f64::NAN));
            let obs_y = ds.observed_y.get(i).copied().unwrap_or_else(|| if yh.is_finite() && res.is_finite() { yh + res } else { f64::NAN });
            any_nonunit_weight |= weight.is_finite() && (weight - 1.0).abs() > 1e-12;
            tab.push_row(
                lbl,
                [
                    num_cell(yh),
                    num_cell(res),
                    num_cell(w_res),
                    stud_cell,
                    num_cell(qq_quantiles.get(flat_idx).copied().unwrap_or(f64::NAN)),
                    text_cell(ds_label.clone()),
                    num_cell(x_val),
                    num_cell(obs_y),
                    num_cell(weight),
                ],
            );
            flat_idx += 1;
        }
    }
    if any_nonunit_weight {
        tab.push_footnote("Weighted Residual = sqrt(Weight) * (Observed Y - Predicted Y).");
    }
    if partial {
        let omitted: Vec<String> = fit
            .datasets
            .iter()
            .filter(|ds| !ds.is_converged_or_ambiguous())
            .map(|ds| ds_names.get(&ds.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", ds.data_set_index + 1)))
            .collect();
        if !omitted.is_empty() {
            tab.push_footnote(format!("Unconverged dataset(s) omitted from residuals and Q-Q quantiles: {}.", omitted.join(", ")));
        }
    }
    result.tabs.push(tab.build());
}

pub(super) fn append_nonlinear_covariance_tab(result: &mut ResultSheet, fit: &NonlinearFitResult) {
    if fit.covariance.covariance_matrix.is_empty() {
        return;
    }
    let ds_names = dataset_display_names(fit);
    let partial = fit.has_partial_independent_convergence();
    let (keep_indices, labels): (Vec<usize>, Vec<String>) = fit
        .parameters
        .iter()
        .enumerate()
        .filter(|(_, p)| {
            !partial
                || p.dataset_index
                    .and_then(|idx| fit.datasets.iter().find(|d| d.data_set_index == idx))
                    .is_none_or(FittedDatasetResult::is_converged_or_ambiguous)
        })
        .map(|(idx, p)| (idx, parameter_display_label(fit, &ds_names, &p.name, p.dataset_index)))
        .unzip();
    if keep_indices.is_empty() {
        return;
    }
    let mut tab = TabBuilder::new("nonlinear_covariance", "Covariance Matrix", ResultTabKind::CovarianceMatrix)
        .headers(labels.iter().map(String::as_str))
        .footnote(format!("Numerical rank: {}/{}", fit.covariance.numerical_rank, keep_indices.len()));
    for (label, &row_idx) in labels.into_iter().zip(&keep_indices) {
        if let Some(row) = fit.covariance.covariance_matrix.get(row_idx) {
            tab.push_row(label, keep_indices.iter().map(|&col_idx| num_cell(row.get(col_idx).copied().unwrap_or(f64::NAN))));
        }
    }
    result.tabs.push(tab.build());
}

pub(super) fn append_nonlinear_outliers_tab(result: &mut ResultSheet, fit: &NonlinearFitResult, nl_spec: &NonlinearFitSpec) {
    let Some(rout) = &fit.rout else {
        return;
    };
    let eliminated = nl_spec.effective_outlier_handling() == OutlierHandling::Eliminate;
    let action_label = if eliminated { "Eliminated" } else { "Identified (retained)" };
    let ds_names = dataset_display_names(fit);
    let q_label = format_percent_label(rout.q_threshold_percent);
    let mut tab = TabBuilder::new("nonlinear_outliers", "Outliers", ResultTabKind::Diagnostics)
        .headers(["Dataset", "Row", "X", "Y", "Weighted Residual", "Status"])
        .footnote(format!("ROUT outlier detection (Q = {q_label}%, RSDR = {}, df = {}).", format_adaptive_scalar(rout.rsdr, 6), rout.df));

    let mut per_ds_counts: HashMap<usize, usize> = HashMap::new();
    let mut count = 0_usize;
    for pt in rout.audit.iter().filter(|p| p.is_outlier) {
        count += 1;
        *per_ds_counts.entry(pt.data_set_index).or_insert(0) += 1;
        let ds_label = ds_names.get(&pt.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", pt.data_set_index.saturating_add(1)));
        tab.push_row(
            format!("Outlier {count}"),
            [text_cell(ds_label), count_cell(pt.row + 1), num_cell(pt.x0), num_cell(pt.y), num_cell(pt.residual), text_cell(action_label)],
        );
    }
    if count == 0 {
        tab.push_row(
            "Summary",
            [
                text_cell("All datasets"),
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                ResultCell::Empty,
                text_cell("No outliers detected"),
            ],
        );
    }
    for ds in &fit.datasets {
        let ds_count = per_ds_counts.get(&ds.data_set_index).copied().unwrap_or(0);
        result.scalars.push(ResultScalarEntry {
            key: "ROUT outliers".to_owned(),
            data_set_index: Some(ds.data_set_index),
            value: ds_count as f64,
            units: None,
        });
    }
    result.scalars.push(ResultScalarEntry {
        key: "ROUT outliers".to_owned(),
        data_set_index: None,
        value: rout.outlier_indices.len() as f64,
        units: None,
    });
    result.tabs.push(tab.build());
}

pub(super) fn append_cleaned_data_tab_and_analyzable_sheet(result: &mut ResultSheet, sheet: &DataSheet, outlier_cells: &[SourceCellId]) {
    let mut cleaned = sheet.clone();
    cleaned.id = result.id.clone();
    cleaned.title = format!("{} (Cleaned data)", sheet.title);
    for cid in outlier_cells {
        match &mut cleaned.archetype {
            TableArchetype::Xy(xy) => {
                if let Some(cell) = xy.data_sets.get_mut(cid.col).and_then(|ds| ds.cells.get_mut(cid.row)).and_then(|row| row.get_mut(cid.subcol)) {
                    cell.excluded = true;
                }
            }
            TableArchetype::Grouped(g) => {
                if let Some(cell) = g.data_sets.get_mut(cid.col).and_then(|ds| ds.cells.get_mut(cid.row)).and_then(|row| row.get_mut(cid.subcol)) {
                    cell.excluded = true;
                }
            }
            TableArchetype::MultipleVariables(mv) => {
                if let Some(cell) = mv.variables.get_mut(cid.col).and_then(|v| v.cells.get_mut(cid.row)) {
                    cell.excluded = true;
                }
            }
            _ => {}
        }
    }

    let mut headers: Vec<String> = Vec::new();
    let mut rows: Vec<(String, Vec<ResultCell>)> = Vec::new();
    match &cleaned.archetype {
        TableArchetype::Xy(xy) => {
            headers.push(if xy.x_title.trim().is_empty() { "X".to_owned() } else { xy.x_title.clone() });
            let subcols = xy.y_subcolumn_mode.subcolumn_count().max(1);
            for ds in &xy.data_sets {
                if subcols == 1 {
                    headers.push(ds.title.clone());
                } else {
                    for s in 0..subcols {
                        headers.push(format!("{} [{}]", ds.title, s + 1));
                    }
                }
            }
            let n_rows = xy.row_count();
            for r in 0..n_rows {
                let mut row_cells = Vec::with_capacity(headers.len());
                let x_cell = xy.x_summary_at(r).ok().flatten().map_or(ResultCell::Empty, num_cell);
                row_cells.push(x_cell);
                for ds in &xy.data_sets {
                    for s in 0..subcols {
                        let c = ds.cells.get(r).and_then(|rc| rc.get(s)).and_then(curvebook_doc::Cell::active_number);
                        row_cells.push(c.map_or(ResultCell::Empty, num_cell));
                    }
                }
                rows.push((format!("Row {}", r + 1), row_cells));
            }
        }
        TableArchetype::Grouped(g) => {
            let subcols = g.subcolumn_mode.subcolumn_count().max(1);
            for ds in &g.data_sets {
                if subcols == 1 {
                    headers.push(ds.title.clone());
                } else {
                    for s in 0..subcols {
                        headers.push(format!("{} [{}]", ds.title, s + 1));
                    }
                }
            }
            let n_rows = g.row_count();
            for r in 0..n_rows {
                let mut row_cells = Vec::with_capacity(headers.len());
                for ds in &g.data_sets {
                    for s in 0..subcols {
                        let c = ds.cells.get(r).and_then(|rc| rc.get(s)).and_then(curvebook_doc::Cell::active_number);
                        row_cells.push(c.map_or(ResultCell::Empty, num_cell));
                    }
                }
                let lbl = g.row_titles.get(r).filter(|t| !t.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1));
                rows.push((lbl, row_cells));
            }
        }
        TableArchetype::MultipleVariables(mv) => {
            for var in &mv.variables {
                headers.push(var.title.clone());
            }
            let n_rows = mv.row_count();
            for r in 0..n_rows {
                let mut row_cells = Vec::with_capacity(headers.len());
                for var in &mv.variables {
                    let cell = var.cells.get(r);
                    let rc = match cell {
                        Some(c) if !c.excluded => match &c.value {
                            curvebook_doc::CellValue::Number(v) if v.is_finite() => num_cell(*v),
                            curvebook_doc::CellValue::Text(s) if !s.trim().is_empty() => text_cell(s.clone()),
                            _ => ResultCell::Empty,
                        },
                        _ => ResultCell::Empty,
                    };
                    row_cells.push(rc);
                }
                rows.push((format!("Row {}", r + 1), row_cells));
            }
        }
        _ => {}
    }

    let mut tab = TabBuilder::new("cleaned_data", "Cleaned Data", ResultTabKind::MainSummary)
        .headers(headers.iter().map(String::as_str))
        .footnote(format!("{} ROUT outlier cell(s) excluded from cleaned data table.", outlier_cells.len()));
    for (lbl, row_cells) in rows {
        tab.push_row(lbl, row_cells);
    }
    result.tabs.push(tab.build());
    if result.analyzable_data.is_none() {
        result.analyzable_data = Some(cleaned);
    }
}

pub(super) fn append_nonlinear_interpolated_tab(result: &mut ResultSheet, fit: &NonlinearFitResult, source_row_titles: &[String]) {
    let inverse = || fit.interpolated_x.iter().map(|item| (item, "X from Y"));
    let specs = [
        (
            "nonlinear_interpolated",
            "Interpolated Unknowns",
            inverse()
                .filter(|(item, _)| item.replicate_subcolumn.is_none() && item.replicate_mean_count.is_none())
                .chain(fit.interpolated_y.iter().map(|item| (item, "Y from X")))
                .collect::<Vec<_>>(),
        ),
        ("nonlinear_interpolated_mean_x", "Interpolated Mean X", inverse().filter(|(item, _)| item.replicate_mean_count.is_some()).collect()),
        ("nonlinear_interpolated_replicates", "Interpolated Replicates", inverse().filter(|(item, _)| item.replicate_subcolumn.is_some()).collect()),
    ];
    for (id, title, rows) in specs {
        append_interpolated_tab(result, fit, id, title, source_row_titles, rows.into_iter());
    }

    // Expose dual `Interpolated Mean X` and `Interpolated Replicates` rows as `analyzable_data`
    // using `SubcolumnMode::UpperLowerLimits` on X (`[estimate, ci_lower, ci_upper]`) so downstream
    // `Transform` (`10^X` / `e^X` antilog) converts estimates and CI endpoints cleanly (§2.5.5).
    if result.analyzable_data.is_none() {
        let is_ds_converged = |ds_idx: usize| -> bool {
            fit.datasets
                .iter()
                .find(|d| d.data_set_index == ds_idx)
                .map_or(fit.status.is_converged_or_ambiguous(), FittedDatasetResult::is_converged_or_ambiguous)
        };
        let dual_rows: Vec<&InterpolatedUnknown> = fit
            .interpolated_x
            .iter()
            .filter(|item| item.replicate_mean_count.is_some() && is_ds_converged(item.data_set_index))
            .chain(fit.interpolated_x.iter().filter(|item| item.replicate_subcolumn.is_some() && is_ds_converged(item.data_set_index)))
            .collect();
        if !dual_rows.is_empty()
            && let Ok(mut xy) = XyTable::new_with_x_mode(
                XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::UpperLowerLimits },
                SubcolumnMode::Single,
                1,
                dual_rows.len(),
            )
        {
            xy.x_title = "Interpolated X".to_owned();
            if let Some(ds) = xy.data_sets.first_mut() {
                ds.title = "Input Y".to_owned();
            }
            let ds_names = dataset_display_names(fit);
            let (_, dup_titles) = super::interp_labels::title_stats(source_row_titles, dual_rows.iter().map(|i| i.row));
            for (r, item) in dual_rows.iter().enumerate() {
                let lbl = ds_names.get(&item.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", item.data_set_index + 1));
                let fallback = if let Some(subcol) = item.replicate_subcolumn {
                    format!("row {}, replicate {}", item.row + 1, subcol + 1)
                } else if let Some(count) = item.replicate_mean_count {
                    format!("row {}, mean of {count}", item.row + 1)
                } else {
                    format!("row {}", item.row + 1)
                };
                if let Some(rt) = xy.row_titles.get_mut(r) {
                    *rt = super::interp_labels::row_label(
                        &lbl,
                        item.row,
                        item.replicate_subcolumn,
                        item.replicate_mean_count.map(std::num::NonZeroUsize::get),
                        &fallback,
                        source_row_titles,
                        &dup_titles,
                    );
                }
                if let Some(x_row) = xy.x_cells.get_mut(r) {
                    if item.output_estimate.is_finite()
                        && let Some(c0) = x_row.first_mut()
                    {
                        *c0 = Cell::number(item.output_estimate);
                    }
                    let suppress_ci = fit.is_robust_cauchy() || !item.inference_availability.is_available();
                    if !suppress_ci {
                        if let CiBound::Finite(lo) = item.ci_lower
                            && lo.is_finite()
                            && let Some(c1) = x_row.get_mut(1)
                        {
                            *c1 = Cell::number(lo);
                        }
                        if let CiBound::Finite(hi) = item.ci_upper
                            && hi.is_finite()
                            && let Some(c2) = x_row.get_mut(2)
                        {
                            *c2 = Cell::number(hi);
                        }
                    }
                }
                if item.input_value.is_finite()
                    && let Some(cell) = xy.data_sets.first_mut().and_then(|d| d.cells.get_mut(r)).and_then(|row| row.first_mut())
                {
                    *cell = Cell::number(item.input_value);
                }
            }
            let sheet_id = bounded_suffixed_str(result.id.as_str(), "_interpolated", curvebook_doc::error::MAX_SHEET_ID_BYTES);
            if let Ok(mut ds_sheet) = DataSheet::new(sheet_id, "Interpolated Unknowns", TableArchetype::Xy(xy)) {
                ds_sheet.floating_notes.push(FloatingNote::new(
                    "interp-interval-note",
                    RectPt::new(12.0, 12.0, 280.0, 72.0),
                    "X upper/lower limits carry the mean-response inverse confidence interval (curve uncertainty only). See the 'Calibration / Prediction Interval' column on the Interpolated Mean X / Replicates tabs for intervals that include unknown-observation scatter.",
                ));
                result.analyzable_data = Some(ds_sheet);
            }
        }
    }
}

pub(super) fn append_interpolated_tab<'a>(
    result: &mut ResultSheet,
    fit: &NonlinearFitResult,
    id: &str,
    title: &str,
    source_row_titles: &[String],
    rows: impl Iterator<Item = (&'a InterpolatedUnknown, &'static str)>,
) {
    let items: Vec<(&'a InterpolatedUnknown, &'static str)> = rows.collect();
    if items.is_empty() {
        return;
    }
    let (has_titles, dup_titles) = super::interp_labels::title_stats(source_row_titles, items.iter().map(|(i, _)| i.row));
    let mut headers = Vec::with_capacity(7);
    if has_titles {
        headers.push("Sample / Row Title");
    }
    headers.extend(["Input", "Interpolated", "Mean-Response CI", "Calibration / Prediction Interval", "Direction", "Dataset"]);
    let mut tab = TabBuilder::new(id, title, ResultTabKind::InterpolatedUnknowns).headers(headers);
    let mut has_robust_ci_suppression = false;

    let ds_names = dataset_display_names(fit);
    for (item, direction) in items {
        let lbl = ds_names.get(&item.data_set_index).cloned().unwrap_or_else(|| format!("DS{}", item.data_set_index + 1));
        let source = if let Some(subcol) = item.replicate_subcolumn {
            format!("row {}, replicate {}", item.row + 1, subcol + 1)
        } else if let Some(count) = item.replicate_mean_count {
            format!("row {}, mean of {count}", item.row + 1)
        } else {
            format!("{direction}={}", format_adaptive_scalar(item.input_value, 6))
        };
        let ds_entry = fit.datasets.iter().find(|d| d.data_set_index == item.data_set_index);
        let ds_converged = ds_entry.map_or(fit.status.is_converged_or_ambiguous(), FittedDatasetResult::is_converged_or_ambiguous);
        let ds_df = ds_entry.map_or(fit.df, |d| d.df);
        let suppress_ci = fit.is_robust_cauchy() || !item.inference_availability.is_available();
        has_robust_ci_suppression |= suppress_ci;
        let uncomputed_ci = !ds_converged || !item.output_estimate.is_finite() || ds_df == 0;
        let (ci_rendered, pred_rendered) = if suppress_ci {
            (text_cell("Not applicable"), text_cell("Not applicable"))
        } else if uncomputed_ci {
            (ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable), ci_bounds_cell(CiBound::Unavailable, CiBound::Unavailable))
        } else {
            (ci_bounds_cell(item.ci_lower, item.ci_upper), ci_bounds_cell(item.pred_lower, item.pred_upper))
        };
        let interp_cell =
            if !ds_converged { text_cell(ds_entry.map_or("Not converged", dataset_failure_cell_text)) } else { num_cell(item.output_estimate) };
        let mut cells = Vec::with_capacity(7);
        if has_titles {
            cells.push(text_cell(super::interp_labels::title_cell_text(item.row, source_row_titles, &dup_titles)));
        }
        cells.extend([num_cell(item.input_value), interp_cell, ci_rendered, pred_rendered, text_cell(direction), text_cell(lbl.as_str())]);
        let rlabel = super::interp_labels::row_label(
            &lbl,
            item.row,
            item.replicate_subcolumn,
            item.replicate_mean_count.map(std::num::NonZeroUsize::get),
            &source,
            source_row_titles,
            &dup_titles,
        );
        tab.push_row(rlabel, cells);
        if let Some(note) = &item.note {
            let note_src = if item.replicate_subcolumn.is_some() || item.replicate_mean_count.is_some() {
                source
            } else {
                format!("row {}, {direction}", item.row + 1)
            };
            tab.push_footnote(format!("{lbl} ({note_src}): {note}"));
        }
    }
    if has_robust_ci_suppression {
        tab.push_footnote(
            "Confidence intervals for interpolated unknowns are not applicable under Robust (Cauchy) regression (NotApplicableInRobustMode).",
        );
    }
    result.tabs.push(tab.build());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::ParameterContrastEntry;
    use curvebook_doc::{AnalysisKind, AnalysisSpec};

    #[test]
    fn parameter_contrasts_tab_headers_match_executed_adjustment_mode() {
        let entry = ParameterContrastEntry {
            parameter_name: "LogEC50".to_owned(),
            dataset_a_index: 0,
            dataset_a_label: "Ctrl".to_owned(),
            dataset_b_index: 1,
            dataset_b_label: "Drug".to_owned(),
            estimate_a: -6.5,
            estimate_b: -5.8,
            difference: 0.7,
            se_joint: Some(0.1),
            p_value_unadjusted: Some(0.001),
            p_value_adjusted: Some(0.003),
            ci_lower: CiBound::Finite(0.5),
            ci_upper: CiBound::Finite(0.9),
            ci_method: ContrastCiMethod::JointCovarianceWald,
            ci_fallback_reason: None,
            fold_change_ratio: None,
            fold_change_ci_lower: None,
            fold_change_ci_upper: None,
            non_parallel_warning: None,
        };

        for (adjustment, expected_adj_hdr) in [
            (CurveContrastAdjustment::Holm, Some("Adjusted P")),
            (CurveContrastAdjustment::BenjaminiHochbergFdr, Some("FDR q value")),
            (CurveContrastAdjustment::Unadjusted, None),
        ] {
            let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
            let spec = AnalysisSpec::new("res-c", "ds-c", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
            let mut sheet = ResultSheet::new(spec).unwrap();
            let report = CurveParameterContrastReport {
                family: CurveContrastFamily::AllPairs,
                adjustment,
                requested_profile_ci: false,
                confidence_level: 0.95,
                joint_df: 16,
                curve_count: 2,
                family_size_per_parameter: 1,
                total_contrasts: 1,
                has_shared_nuisance_parameters: true,
                contrasted_parameters: vec!["LogEC50".to_owned()],
                contrasts: vec![entry.clone()],
                warnings: Vec::new(),
            };
            append_parameter_contrasts_tab(&mut sheet, &report, PValueFormat::default());
            let tab = sheet.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").unwrap();
            assert_eq!(tab.column_headers.len(), tab.rows[0].len(), "{adjustment:?}: header/row width mismatch");
            assert!(tab.column_headers.iter().any(|h| h == "Unadjusted P"));
            match expected_adj_hdr {
                Some(hdr) => assert!(tab.column_headers.iter().any(|h| h == hdr), "{adjustment:?}: {:?}", tab.column_headers),
                None => assert!(
                    tab.column_headers.iter().all(|h| h != "Adjusted P" && !h.contains("FDR")),
                    "Unadjusted must omit adjusted/FDR column: {:?}",
                    tab.column_headers
                ),
            }
        }
    }
}
