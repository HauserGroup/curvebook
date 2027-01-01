//! Parameter contrasts and relative potency ratio result tab, scalars, and assumption checklist
//! assembly (R26.16; Finney 1978; Fieller 1954; USP `<1034>`).

use curvebook_doc::result_builder::{KvTabBuilder, TabBuilder, num_cell, opt_num_cell, p_cell_opt_stars, text_cell};
use curvebook_doc::{
    ChecklistItem, ChecklistStatus, CiBound, CurveContrastAdjustment, CurveContrastFamily, PotencyRatioDirection, ResultCell, ResultScalarEntry,
    ResultSheet, ResultTabKind,
};
use curvebook_math::{PValueFormat, format_adaptive_scalar};

use super::{ci_bounds_cell, format_percent_label};
use crate::solver::{ContrastCiMethod, CurveParameterContrastReport, ParameterContrastEntry};

const PARALLELISM_REMEDIATION: &str = "Share HillSlope/Top/Bottom in the joint fit if a common-slope bioassay model is biologically justified, or report response-level-specific EDp comparisons.";

fn active_ratio_value_and_ci(entry: &ParameterContrastEntry, direction: PotencyRatioDirection) -> (Option<f64>, Option<CiBound>, Option<CiBound>) {
    match direction {
        PotencyRatioDirection::RelativePotencyAOverB => (entry.relative_potency, entry.relative_potency_ci_lower, entry.relative_potency_ci_upper),
        PotencyRatioDirection::FoldChangeBOverA => (entry.fold_change_ratio, entry.fold_change_ci_lower, entry.fold_change_ci_upper),
    }
}

fn build_contrast_headers(report: &CurveParameterContrastReport, ci_pct: &str, has_potency_ratio: bool) -> (Vec<String>, Option<&'static str>) {
    let mut headers: Vec<String> = vec![
        "Parameter".to_owned(),
        "Comparison (B - A)".to_owned(),
        "Estimate A".to_owned(),
        "Estimate B".to_owned(),
        "Diff (B - A)".to_owned(),
        "SE (joint)".to_owned(),
        format!("{ci_pct}% CI"),
    ];
    if has_potency_ratio {
        match report.potency_ratio_direction {
            PotencyRatioDirection::RelativePotencyAOverB => {
                headers.push("Relative potency (EC50_A / EC50_B)".to_owned());
                headers.push(format!("Relative potency {ci_pct}% CI"));
            }
            PotencyRatioDirection::FoldChangeBOverA => {
                headers.push("Fold-change (EC50_B / EC50_A)".to_owned());
                headers.push(format!("Fold-change {ci_pct}% CI"));
            }
        }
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
    (headers, adjusted_col_header)
}

struct ContrastRowFormatCtx<'a> {
    report: &'a CurveParameterContrastReport,
    has_potency_ratio: bool,
    has_adjusted_col: bool,
    p_fmt: PValueFormat,
    alpha: f64,
    show_stars: bool,
}

fn build_contrast_row_cells(
    entry: &ParameterContrastEntry,
    ctx: &ContrastRowFormatCtx<'_>,
    fieller_open_count: &mut usize,
    extra_ratio_notes: &mut Vec<String>,
) -> (String, Vec<ResultCell>) {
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
    if ctx.has_potency_ratio {
        append_potency_ratio_cells(entry, ctx.report, &mut cells, fieller_open_count, extra_ratio_notes);
    }
    let stars_on_unadjusted = !ctx.has_adjusted_col && ctx.show_stars;
    cells.push(match entry.p_value_unadjusted {
        Some(p) => p_cell_opt_stars(p, ctx.p_fmt, ctx.alpha, stars_on_unadjusted),
        None => text_cell("Omitted"),
    });
    if ctx.has_adjusted_col {
        cells.push(match entry.p_value_adjusted {
            Some(p) => p_cell_opt_stars(p, ctx.p_fmt, ctx.alpha, ctx.show_stars),
            None => text_cell("Omitted"),
        });
    }
    let method_text = match (&entry.ci_fallback_reason, entry.ratio_ci_method) {
        (Some(reason), _) if entry.ci_method == ContrastCiMethod::Omitted => format!("Omitted ({reason})"),
        (_, Some(rm)) if rm != entry.ci_method => format!("{} / Ratio: {}", entry.ci_method.label(), rm.label()),
        _ => entry.ci_method.label().to_owned(),
    };
    cells.push(text_cell(method_text));
    (row_label, cells)
}

fn append_potency_ratio_cells(
    entry: &ParameterContrastEntry,
    report: &CurveParameterContrastReport,
    cells: &mut Vec<ResultCell>,
    fieller_open_count: &mut usize,
    extra_ratio_notes: &mut Vec<String>,
) {
    let (ratio_val, ratio_lo, ratio_hi) = active_ratio_value_and_ci(entry, report.potency_ratio_direction);
    let is_potency = entry.potency_scale.is_some() || ratio_val.is_some();
    if !is_potency {
        cells.push(ResultCell::Empty);
        cells.push(ResultCell::Empty);
        return;
    }
    let ratio_cell = match ratio_val {
        Some(v) => num_cell(v),
        None if entry.ratio_ci_method == Some(ContrastCiMethod::Omitted) => text_cell("Omitted"),
        None => ResultCell::Empty,
    };
    cells.push(ratio_cell);
    let ratio_ci_cell = if entry.ratio_ci_method == Some(ContrastCiMethod::Omitted) {
        text_cell("Omitted")
    } else if let (Some(lo), Some(hi)) = (ratio_lo, ratio_hi) {
        if entry.ratio_ci_method == Some(ContrastCiMethod::Fieller) && (matches!(lo, CiBound::Open) || matches!(hi, CiBound::Open)) {
            *fieller_open_count += 1;
        }
        ci_bounds_cell(lo, hi)
    } else {
        ResultCell::Empty
    };
    cells.push(ratio_ci_cell);
    if let Some(note) = &entry.ratio_ci_note
        && entry.ratio_ci_method == Some(ContrastCiMethod::Omitted)
        && !report.warnings.iter().any(|w| w == note)
        && !extra_ratio_notes.iter().any(|w| w == note)
    {
        extra_ratio_notes.push(note.clone());
    }
}

fn append_contrast_footnotes(
    mut tab: TabBuilder,
    report: &CurveParameterContrastReport,
    has_potency_ratio: bool,
    extra_ratio_notes: &[String],
) -> TabBuilder {
    let (prof_n, wald_n, omit_n) = report.ci_method_counts();
    let (ratio_prof_n, ratio_wald_n, ratio_fieller_n, ratio_omit_n) = report.ratio_ci_method_counts();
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
    if has_potency_ratio {
        let dir_note = match report.potency_ratio_direction {
            PotencyRatioDirection::RelativePotencyAOverB => {
                "Potency ratio direction: Relative potency (EC50_A / EC50_B). Values > 1 indicate B is more potent than A."
            }
            PotencyRatioDirection::FoldChangeBOverA => {
                "Potency ratio direction: Fold-change (EC50_B / EC50_A). Values > 1 indicate B has a higher EC50 (less potent) than A."
            }
        };
        tab = tab.footnote(dir_note);
    }
    if ratio_fieller_n > 0 {
        tab = tab.footnote(format!(
            "Executed CI methods: {prof_n} profile likelihood, {wald_n} joint-covariance Wald, {omit_n} omitted; potency ratio CIs: {ratio_prof_n} profile likelihood, {ratio_fieller_n} Fieller exact ratio, {ratio_wald_n} Wald, {ratio_omit_n} omitted."
        ));
    } else {
        tab = tab.footnote(format!("Executed CI methods: {prof_n} profile likelihood, {wald_n} joint-covariance Wald, {omit_n} omitted."));
    }
    if let Some(pt) = &report.parallelism_f_test {
        let verdict = if pt.parallel_at_alpha { "no significant departure from parallelism" } else { "significant departure from parallelism" };
        tab = tab.footnote(format!(
            "Joint parallelism F-test (common {}): F({}, {}) = {:.4}, P = {} ({verdict}).",
            pt.slope_parameter,
            pt.df_num,
            pt.df_den,
            pt.f_stat,
            format_adaptive_scalar(pt.p_value, 4),
        ));
    }
    for warning in &report.warnings {
        tab = tab.footnote(warning.as_str());
    }
    for note in extra_ratio_notes {
        tab = tab.footnote(note.as_str());
    }
    tab
}

fn push_finite_scalar(scalars: &mut Vec<ResultScalarEntry>, key: &str, value: f64) {
    if value.is_finite() {
        scalars.push(ResultScalarEntry { key: key.to_owned(), data_set_index: None, value, units: None });
    }
}

fn append_contrast_scalars_and_checklist(result: &mut ResultSheet, report: &CurveParameterContrastReport, fieller_open_count: usize) {
    let (prof_n, wald_n, omit_n) = report.ci_method_counts();
    let (ratio_prof_n, ratio_wald_n, ratio_fieller_n, ratio_omit_n) = report.ratio_ci_method_counts();
    let potency_count = ratio_prof_n + ratio_wald_n + ratio_fieller_n + ratio_omit_n;

    push_finite_scalar(&mut result.scalars, "contrast_family_size", report.family_size_per_parameter as f64);
    push_finite_scalar(&mut result.scalars, "contrast_joint_df", report.joint_df as f64);
    push_finite_scalar(&mut result.scalars, "contrast_profile_ci_count", prof_n as f64);
    push_finite_scalar(&mut result.scalars, "contrast_wald_ci_count", wald_n as f64);
    push_finite_scalar(&mut result.scalars, "contrast_omitted_ci_count", omit_n as f64);

    if let Some(first) = report.contrasts.first() {
        push_finite_scalar(&mut result.scalars, "contrast_leading_diff", first.difference);
    }
    if let Some(lead_potency) = report.contrasts.iter().find(|c| c.relative_potency.is_some() || c.fold_change_ratio.is_some()) {
        if let Some(rp) = lead_potency.relative_potency {
            push_finite_scalar(&mut result.scalars, "contrast_leading_relative_potency", rp);
        }
        if let Some(fc) = lead_potency.fold_change_ratio {
            push_finite_scalar(&mut result.scalars, "contrast_leading_fold_change", fc);
        }
    }
    if potency_count > 0 {
        push_finite_scalar(&mut result.scalars, "contrast_potency_ratio_count", potency_count as f64);
        push_finite_scalar(&mut result.scalars, "contrast_ratio_profile_ci_count", ratio_prof_n as f64);
        push_finite_scalar(&mut result.scalars, "contrast_ratio_wald_ci_count", ratio_wald_n as f64);
        push_finite_scalar(&mut result.scalars, "contrast_ratio_omitted_ci_count", ratio_omit_n as f64);
    }
    if ratio_fieller_n > 0 {
        push_finite_scalar(&mut result.scalars, "contrast_fieller_ci_count", ratio_fieller_n as f64);
    }
    if fieller_open_count > 0 {
        push_finite_scalar(&mut result.scalars, "contrast_fieller_open_count", fieller_open_count as f64);
    }
    if report.slope_shared_by_constraint {
        push_finite_scalar(&mut result.scalars, "contrast_slope_shared", 1.0);
    }
    if let Some(pt) = &report.parallelism_f_test {
        push_finite_scalar(&mut result.scalars, "contrast_parallelism_f_stat", pt.f_stat);
        push_finite_scalar(&mut result.scalars, "contrast_parallelism_f_df_num", pt.df_num as f64);
        push_finite_scalar(&mut result.scalars, "contrast_parallelism_f_df_den", pt.df_den as f64);
        push_finite_scalar(&mut result.scalars, "contrast_parallelism_f_p", pt.p_value);
    }

    append_contrast_checklist(result, report, omit_n);
}

fn append_contrast_checklist(result: &mut ResultSheet, report: &CurveParameterContrastReport, omit_n: usize) {
    let mut non_parallel_count = 0_usize;
    let mut asymptote_mismatch_count = 0_usize;
    for entry in &report.contrasts {
        if let Some(ref warn) = entry.non_parallel_warning {
            non_parallel_count += 1;
            let explanation = format!("{warn} Remediation: {PARALLELISM_REMEDIATION}");
            if !result.checklist.iter().any(|c| c.assumption == "Curve parallelism" && c.explanation == explanation) {
                result.checklist.push(ChecklistItem {
                    assumption: "Curve parallelism".to_owned(),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: None,
                    explanation,
                    remediation: None,
                });
            }
        }
        if let Some(ref warn) = entry.asymptote_mismatch_warning {
            asymptote_mismatch_count += 1;
            let explanation = format!("{warn} Remediation: {PARALLELISM_REMEDIATION}");
            if !result.checklist.iter().any(|c| c.assumption == "Curve asymptote compatibility" && c.explanation == explanation) {
                result.checklist.push(ChecklistItem {
                    assumption: "Curve asymptote compatibility".to_owned(),
                    status: ChecklistStatus::Warn,
                    diagnostic_metric: None,
                    explanation,
                    remediation: None,
                });
            }
        }
    }
    if let Some(pt) = &report.parallelism_f_test
        && !pt.parallel_at_alpha
    {
        let metric = format!("F({}, {}) = {:.3}, P = {}", pt.df_num, pt.df_den, pt.f_stat, format_adaptive_scalar(pt.p_value, 4));
        let explanation = format!(
            "Joint extra-sum-of-squares F-test rejected a common {} across curves ({metric}); relative potency is not constant across response levels. Remediation: {PARALLELISM_REMEDIATION}",
            pt.slope_parameter
        );
        result.checklist.push(ChecklistItem {
            assumption: "Curve parallelism (joint F-test)".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(metric),
            explanation,
            remediation: None,
        });
    }
    if non_parallel_count > 0 {
        push_finite_scalar(&mut result.scalars, "contrast_non_parallel_count", non_parallel_count as f64);
    }
    if asymptote_mismatch_count > 0 {
        push_finite_scalar(&mut result.scalars, "contrast_asymptote_mismatch_count", asymptote_mismatch_count as f64);
    }
    if omit_n > 0 {
        result.checklist.push(ChecklistItem {
            assumption: "Parameter contrast identifiability".to_owned(),
            status: ChecklistStatus::Warn,
            diagnostic_metric: Some(format!("{omit_n} omitted")),
            explanation: format!(
                "{omit_n} parameter contrast CI(s) were omitted because the joint fit or contrasted parameters were ambiguous, unstable, singular, exact-fit, underdetermined, or fitted under Robust (Cauchy) mode."
            ),
            remediation: None,
        });
    }
}

pub(super) fn append_parameter_contrasts_tab(result: &mut ResultSheet, report: &CurveParameterContrastReport, p_fmt: PValueFormat) {
    if report.contrasts.is_empty() {
        return;
    }
    let ci_pct = format_percent_label(report.confidence_level * 100.0);
    let has_potency_ratio =
        report.contrasts.iter().any(|c| c.potency_scale.is_some() || c.relative_potency.is_some() || c.fold_change_ratio.is_some());
    let (headers, adjusted_col_header) = build_contrast_headers(report, &ci_pct, has_potency_ratio);

    let mut tab = TabBuilder::new("curve_parameter_contrasts", "Parameter Contrasts", ResultTabKind::MultipleComparisons).headers(headers);
    let row_ctx = ContrastRowFormatCtx {
        report,
        has_potency_ratio,
        has_adjusted_col: adjusted_col_header.is_some(),
        p_fmt,
        alpha: result.analysis.confidence_level.alpha(),
        show_stars: result.analysis.show_significance_stars,
    };
    let mut extra_ratio_notes: Vec<String> = Vec::new();
    let mut fieller_open_count = 0_usize;

    for entry in &report.contrasts {
        let (row_label, cells) = build_contrast_row_cells(entry, &row_ctx, &mut fieller_open_count, &mut extra_ratio_notes);
        tab = tab.row(row_label, cells);
    }

    tab = append_contrast_footnotes(tab, report, has_potency_ratio, &extra_ratio_notes);
    result.tabs.push(tab.build());
    append_contrast_scalars_and_checklist(result, report, fieller_open_count);
}

pub(super) fn prepend_leading_contrast_rows(mut kv: KvTabBuilder, contrast_report: Option<&CurveParameterContrastReport>) -> KvTabBuilder {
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
    let (ratio_val, ratio_lo, ratio_hi) = active_ratio_value_and_ci(lead, report.potency_ratio_direction);
    if let Some(ratio) = ratio_val {
        let (ratio_label, ci_label) = match report.potency_ratio_direction {
            PotencyRatioDirection::RelativePotencyAOverB => {
                (format!("Relative potency ({} / {})", lead.dataset_a_label, lead.dataset_b_label), format!("Relative potency {ci_pct}% CI"))
            }
            PotencyRatioDirection::FoldChangeBOverA => {
                (format!("Fold-change ({} / {})", lead.dataset_b_label, lead.dataset_a_label), format!("Fold-change {ci_pct}% CI"))
            }
        };
        kv = kv.num(ratio_label, ratio);
        if let (Some(lo), Some(hi)) = (ratio_lo, ratio_hi)
            && lead.ratio_ci_method != Some(ContrastCiMethod::Omitted)
        {
            kv = kv.cell(ci_label, ci_bounds_cell(lo, hi));
        }
    }
    if report.contrasts.len() > 1 {
        kv = kv
            .text("Pairwise contrasts", format!("{} contrasts ({}); see Parameter Contrasts tab", report.contrasts.len(), report.error_rate_label()));
    }
    kv
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::solver::{ParallelismTestSummary, PotencyScaleKind};
    use curvebook_doc::{AnalysisKind, AnalysisSpec, NonlinearFitSpec};

    fn sample_entry() -> ParameterContrastEntry {
        ParameterContrastEntry {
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
            potency_scale: Some(PotencyScaleKind::Log10Concentration),
            relative_potency: Some(10.0_f64.powf(-0.7)),
            relative_potency_ci_lower: Some(CiBound::Finite(10.0_f64.powf(-0.9))),
            relative_potency_ci_upper: Some(CiBound::Finite(10.0_f64.powf(-0.5))),
            fold_change_ratio: Some(10.0_f64.powf(0.7)),
            fold_change_ci_lower: Some(CiBound::Finite(10.0_f64.powf(0.5))),
            fold_change_ci_upper: Some(CiBound::Finite(10.0_f64.powf(0.9))),
            ratio_ci_method: Some(ContrastCiMethod::JointCovarianceWald),
            ratio_ci_note: None,
            fieller_g: None,
            non_parallel_warning: None,
            asymptote_mismatch_warning: None,
        }
    }

    #[test]
    fn parameter_contrasts_tab_headers_match_executed_adjustment_and_direction() {
        let entry = sample_entry();

        for (adjustment, expected_adj_hdr) in [
            (CurveContrastAdjustment::Holm, Some("Adjusted P")),
            (CurveContrastAdjustment::BenjaminiHochbergFdr, Some("FDR q value")),
            (CurveContrastAdjustment::Unadjusted, None),
        ] {
            for direction in PotencyRatioDirection::ALL {
                let nl = NonlinearFitSpec::new("log_agonist_vs_response_4pl");
                let spec = AnalysisSpec::new("res-c", "ds-c", AnalysisKind::NonlinearRegression(Box::new(nl))).unwrap();
                let mut sheet = ResultSheet::new(spec).unwrap();
                let report = CurveParameterContrastReport {
                    family: CurveContrastFamily::AllPairs,
                    adjustment,
                    requested_profile_ci: false,
                    potency_ratio_direction: direction,
                    include_parallelism_test: true,
                    confidence_level: 0.95,
                    joint_df: 16,
                    curve_count: 2,
                    family_size_per_parameter: 1,
                    total_contrasts: 1,
                    has_shared_nuisance_parameters: true,
                    slope_shared_by_constraint: false,
                    parallelism_f_test: Some(ParallelismTestSummary {
                        slope_parameter: "HillSlope".to_owned(),
                        f_stat: 1.25,
                        df_num: 1,
                        df_den: 16,
                        p_value: 0.28,
                        parallel_at_alpha: true,
                    }),
                    contrasted_parameters: vec!["LogEC50".to_owned()],
                    contrasts: vec![entry.clone()],
                    warnings: Vec::new(),
                };
                append_parameter_contrasts_tab(&mut sheet, &report, PValueFormat::default());
                let tab = sheet.tabs.iter().find(|t| t.id == "curve_parameter_contrasts").unwrap();
                assert_eq!(tab.column_headers.len(), tab.rows[0].len(), "{adjustment:?}/{direction:?}: width mismatch");
                assert!(tab.column_headers.iter().any(|h| h == "Unadjusted P"));
                match direction {
                    PotencyRatioDirection::RelativePotencyAOverB => {
                        assert!(tab.column_headers.iter().any(|h| h == "Relative potency (EC50_A / EC50_B)"));
                        assert!(tab.footnotes.iter().any(|f| f.contains("Values > 1 indicate B is more potent than A")));
                    }
                    PotencyRatioDirection::FoldChangeBOverA => {
                        assert!(tab.column_headers.iter().any(|h| h == "Fold-change (EC50_B / EC50_A)"));
                    }
                }
                match expected_adj_hdr {
                    Some(hdr) => assert!(tab.column_headers.iter().any(|h| h == hdr)),
                    None => assert!(tab.column_headers.iter().all(|h| h != "Adjusted P" && !h.contains("FDR"))),
                }
                // Both leading scalars must ALWAYS be emitted regardless of direction toggle.
                assert!(sheet.scalars.iter().any(|s| s.key == "contrast_leading_relative_potency"));
                assert!(sheet.scalars.iter().any(|s| s.key == "contrast_leading_fold_change"));
                assert!(sheet.scalars.iter().any(|s| s.key == "contrast_parallelism_f_p"));
            }
        }
    }
}
