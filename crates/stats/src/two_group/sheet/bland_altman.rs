//! `ResultSheet` builders for Bland–Altman method-comparison agreement and multiple row-wise
//! *t*-tests / nonparametric row comparisons.
//!
//! Delegates numerical estimation to `two_group::bland_altman` (Bland & Altman, 1986; 1999) and
//! `two_group::{parametric,nonparametric}` with multiplicity control (Benjamini & Hochberg, 1995;
//! Holm, 1979).

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BlandAltmanSpec, Cell, ChecklistStatus, CurveSamplePoint, DataSheet, FittedCurveOverlay, LognormalRowTestMode,
    MultipleRowTestsSpec, MultiplicityMethod, ObservationAccounting, PairwiseComparisonRecord, ResultCell, ResultSheet, ResultTabKind,
    TableArchetype, VariableRole, XColumnMode,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::sum::SummaryMoments;

use super::super::bland_altman::bland_altman;
use super::super::multiple_row::MultipleRowTestEntry;
use super::super::nonparametric::{mann_whitney_u, wilcoxon_matched_pairs};
use super::super::parametric::{
    lognormal_unpaired_t_test_core, paired_t_test_core, ratio_paired_t_test_core_with_arm_means, unpaired_t_test_core, welch_t_test_core,
};
use super::extract::is_mv_numeric_response_candidate;
use super::populate::format_multiple_row_skipped_summary;
use crate::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, checklist_item,
    enforce_summary_mode_matrix, extract_paired_values_with_report, init_result_sheet, is_ignored_non_numeric_cell, mv_cell_token, num_cell,
    opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, try_resolve_selected_indices,
};
use crate::error::StatsError;
use crate::multiplicity::{MultiplicityProcedure, adjust_p_values};

/// Execute [`BlandAltmanSpec`] on a `Column`, `MultipleVariables`, or `Xy` [`DataSheet`] and emit a
/// complete [`ResultSheet`] (`MainSummary`, pair coordinate table, `scalars`, and overlay curve).
pub fn run_bland_altman_analysis(sheet: &DataSheet, spec: &AnalysisSpec, ba: &BlandAltmanSpec) -> Result<ResultSheet, StatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::BlandAltman(*ba))?;
    let mut res = init_result_sheet(spec)?;
    let conf = spec.confidence_level;
    let ba_report = extract_bland_altman_pairs(sheet, ba)?;
    let (lbl_a, lbl_b, vals_a, vals_b) = (ba_report.label_a, ba_report.label_b, ba_report.xs, ba_report.ys);
    let out = bland_altman(&vals_a, &vals_b, ba.percent_difference, conf)?;

    let mode_text = if out.percent_difference { "Percent difference (100 * (A - B) / Mean)" } else { "Absolute difference (A - B)" };
    let pct = conf.percent();
    let has_ci = out.sd_bias > 0.0;
    let mut summary_tab =
        KvTabBuilder::new("bland-altman-summary", "Bland-Altman method comparison", ResultTabKind::MainSummary, format!("{lbl_a} vs. {lbl_b}"))
            .text("Difference mode", mode_text)
            .count("N pairs", out.n)
            .num("Bias", out.bias)
            .num("SD of bias", out.sd_bias)
            .num("SE of bias", out.se_bias)
            .opt_ci(format!("{pct}% CI of bias"), has_ci.then_some(out.bias_ci))
            .num(format!("Lower {pct}% LoA"), out.loa_lower)
            .opt_ci(format!("{pct}% CI of lower LoA"), has_ci.then_some(out.loa_lower_ci))
            .num(format!("Upper {pct}% LoA"), out.loa_upper)
            .opt_ci(format!("{pct}% CI of upper LoA"), has_ci.then_some(out.loa_upper_ci));
    if !has_ci {
        summary_tab.push_footnote(
            "Confidence intervals for bias and Limits of Agreement are omitted because paired differences have zero spread (SD of bias = 0).",
        );
    }
    res.tabs.push(summary_tab.build());

    let diff_header = if out.percent_difference { "Percent Difference (%)" } else { "Difference (A - B)" };
    let mut coord_tab = TabBuilder::new("bland-altman-coordinates", "Bland-Altman Pair Coordinates", ResultTabKind::Residuals).headers([
        String::from("Average (A + B) / 2"),
        String::from(diff_header),
        lbl_a.clone(),
        lbl_b.clone(),
    ]);
    let mut overlay_pts = Vec::with_capacity(out.n);
    for (idx, ((&(avg, diff), &a), &b)) in out.points.iter().zip(vals_a.iter()).zip(vals_b.iter()).enumerate() {
        coord_tab.push_row(format!("Pair {}", idx + 1), [num_cell(avg), num_cell(diff), num_cell(a), num_cell(b)]);
        overlay_pts.push(CurveSamplePoint {
            x: avg,
            y: diff,
            ci_lower: Some(out.loa_lower),
            ci_upper: Some(out.loa_upper),
            pred_lower: None,
            pred_upper: None,
        });
    }
    res.tabs.push(coord_tab.build());
    let overlay_ds_index = match &sheet.archetype {
        TableArchetype::Xy(xy) if ba.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1) => ba.effective_xy_y_column(),
        _ => ba.column_a,
    };
    res.fitted_curves.push(FittedCurveOverlay {
        data_set_index: overlay_ds_index,
        equation_id: String::from("BlandAltman"),
        converged: true,
        ambiguous: false,
        points: overlay_pts,
    });

    push_scalar(&mut res, "N", None, out.n as f64);
    push_scalar(&mut res, "Bias", None, out.bias);
    push_scalar(&mut res, "SDBias", None, out.sd_bias);
    push_scalar(&mut res, "SEBias", None, out.se_bias);
    push_scalar(&mut res, "LoALower", None, out.loa_lower);
    push_scalar(&mut res, "LoAUpper", None, out.loa_upper);
    res.checklist.push(checklist_item(
        "Bland-Altman sample size & normality of differences",
        if out.n >= 10 { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("n = {} pairs", out.n)),
        "Limits of Agreement assume differences follow an approximately normal distribution with constant variance across the measurement range.",
    ));
    ba_report.accounting.push_scalars(&mut res);
    res.observation_accounting =
        Some(ObservationAccounting::from_paired(ba_report.accounting, ba_report.non_numeric_cells, ba_report.excluded_cells));
    append_listwise_filtered_checklist_and_footnote(&mut res, "Bland-Altman agreement", ba_report.skipped_incomplete_rows, out.n);
    if ba_report.non_numeric_cells > 0 {
        append_ignored_text_checklist_and_footnote(
            &mut res,
            "Bland-Altman agreement",
            &[(format!("{lbl_a} / {lbl_b}"), ba_report.non_numeric_cells)],
        );
    }
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

/// Return `(threshold_label, min_adjusted_row_label, volcano_explanation)` matching the
/// executed multiplicity mode for [`run_multiple_row_t_tests_analysis`].
const fn multiple_row_multiplicity_labels(method: MultiplicityMethod, is_fdr: bool) -> (&'static str, Option<&'static str>, &'static str) {
    if method.is_unadjusted() {
        ("Significance level (alpha)", None, "Per-row test statistics and unadjusted P values are available for Volcano plotting.")
    } else if matches!(method, MultiplicityMethod::TwoStageBkyFdr) {
        (
            "Desired FDR (Q)",
            Some("Minimum BKY decision value"),
            "Per-row test statistics and two-stage BKY decision values are available for Volcano plotting.",
        )
    } else if is_fdr {
        ("Desired FDR (Q)", Some("Minimum FDR q value"), "Per-row test statistics and FDR q values are available for Volcano plotting.")
    } else {
        (
            "Significance level (alpha)",
            Some("Minimum adjusted P"),
            "Per-row test statistics and multiplicity-adjusted P values are available for Volcano plotting.",
        )
    }
}

/// Execute [`MultipleRowTestsSpec`] row-by-row across two groups and emit a complete [`ResultSheet`]
/// (`MainSummary`, `MultipleComparisons`, `scalars`, and `PairwiseComparisonRecord`s for Volcano plots).
pub fn run_multiple_row_t_tests_analysis(sheet: &DataSheet, spec: &AnalysisSpec, mr: &MultipleRowTestsSpec) -> Result<ResultSheet, StatsError> {
    if mr.nonparametric && !mr.lognormal_mode.is_none() {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "nonparametric row-wise rank tests (Mann-Whitney / Wilcoxon) cannot be combined with lognormal or ratio-paired parametric tests",
        });
    }
    enforce_summary_mode_matrix(sheet, &AnalysisKind::MultipleRowTTests(mr.clone()))?;
    if mr.multiplicity.selected_pairs.is_some() {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "multiple-row t-tests compare rows across two groups and do not support selected_pairs",
        });
    }
    let mut res = init_result_sheet(spec)?;
    let conf = spec.confidence_level;
    let p_fmt = spec.p_value_format;
    let threshold = mr.multiplicity.threshold;
    if !threshold.is_finite() || threshold <= 0.0 || threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "multiplicity_threshold", value: threshold });
    }
    let proc_eff = MultiplicityProcedure::from(mr.multiplicity.method);
    crate::multiplicity::validate_raw_p_procedure(proc_eff)?;

    let effective_paired = mr.is_paired();
    let is_lognormal_mode = mr.lognormal_mode != LognormalRowTestMode::None;
    let inputs = extract_multiple_row_inputs(sheet, spec, effective_paired)?;
    let (mut lbl_a, mut lbl_b, row_labels, mut group_a_rows, mut group_b_rows) =
        (inputs.label_a, inputs.label_b, inputs.row_labels, inputs.rows_a, inputs.rows_b);
    if mr.effective_difference_direction().is_reversed() {
        std::mem::swap(&mut lbl_a, &mut lbl_b);
        std::mem::swap(&mut group_a_rows, &mut group_b_rows);
    }
    let mut raw_p = Vec::new();
    let mut staged = Vec::new();
    let mut skipped_domain_rows: Vec<String> = Vec::new();
    let mut skipped_zero_var_rows: Vec<String> = Vec::new();
    let mut skipped_insufficient_rows: Vec<String> = Vec::new();

    for (idx, (ra, rb)) in group_a_rows.iter().zip(group_b_rows.iter()).enumerate() {
        let row_lbl = row_labels.get(idx).filter(|s| !s.is_empty()).cloned().unwrap_or_else(|| format!("Row {}", idx + 1));
        let row_out = run_single_row_comparison(ra, rb, mr, conf);
        match row_out {
            Ok(outcome) if outcome.p_val.is_finite() => {
                raw_p.push(outcome.p_val);
                staged.push((idx, row_lbl, outcome));
            }
            Ok(_) => skipped_insufficient_rows.push(row_lbl),
            Err(StatsError::InvalidParameter { .. }) => skipped_domain_rows.push(row_lbl),
            Err(StatsError::ZeroVariance { .. }) => skipped_zero_var_rows.push(row_lbl),
            Err(_) => skipped_insufficient_rows.push(row_lbl),
        }
    }

    if staged.is_empty() {
        return Err(StatsError::EmptyInput);
    }

    let skipped_rows = skipped_domain_rows.len() + skipped_zero_var_rows.len() + skipped_insufficient_rows.len();
    let skipped_detail = format_multiple_row_skipped_summary(&skipped_domain_rows, &skipped_zero_var_rows, &skipped_insufficient_rows);

    let (adj_p, is_fdr) = adjust_p_values(&raw_p, proc_eff, threshold);
    let mut entries = Vec::with_capacity(staged.len());
    let mut ratio_extras = Vec::with_capacity(staged.len());
    for ((row_index, label, outcome), adj) in staged.into_iter().zip(adj_p) {
        entries.push(MultipleRowTestEntry {
            row_index,
            label,
            mean_a: outcome.loc_a,
            mean_b: outcome.loc_b,
            difference: outcome.diff,
            statistic: outcome.stat,
            df: outcome.df,
            raw_p: outcome.p_val,
            adjusted_p_or_q: adj,
            significant: adj.is_finite() && adj <= threshold,
        });
        ratio_extras.push((outcome.ratio, outcome.ratio_ci, outcome.se_diff, outcome.diff_ci));
    }

    let discoveries = entries.iter().filter(|e| e.significant).count();
    let min_raw_p = entries.iter().map(|e| e.raw_p).fold(f64::INFINITY, f64::min);
    let min_adj_p = entries.iter().map(|e| e.adjusted_p_or_q).fold(f64::INFINITY, f64::min);
    let variant_label = if is_lognormal_mode {
        match (effective_paired, mr.assume_equal_sd) {
            (true, _) => "Ratio paired t test",
            (false, true) => "Lognormal unpaired Student t test",
            (false, false) => "Lognormal Welch unpaired t test",
        }
    } else {
        match (mr.paired, mr.nonparametric, mr.assume_equal_sd) {
            (true, true, _) => "Wilcoxon matched-pairs signed-rank",
            (true, false, _) => "Paired Student t test",
            (false, true, _) => "Mann-Whitney U test",
            (false, false, true) => "Unpaired Student t test",
            (false, false, false) => "Welch unpaired t test",
        }
    };

    let (threshold_label, min_adj_label, hyp_base) = multiple_row_multiplicity_labels(mr.multiplicity.method, is_fdr);
    let min_raw_alpha = if min_adj_label.is_none() { threshold } else { conf.alpha() };
    let pair_desc = format!("{lbl_a} vs. {lbl_b}");
    let mut summary_tab = KvTabBuilder::new("multiple-row-summary", "Multiple Row t-Tests Summary", ResultTabKind::MainSummary, pair_desc.clone())
        .count("Rows planned", group_a_rows.len())
        .count("Rows estimable", entries.len())
        .count("Rows tested", entries.len())
        .count("Rows skipped", skipped_rows)
        .count("Rows skipped (nonpositive lognormal value)", skipped_domain_rows.len())
        .count("Rows skipped (zero variance)", skipped_zero_var_rows.len())
        .count("Rows skipped (insufficient observations)", skipped_insufficient_rows.len())
        .count("Significant discoveries", discoveries)
        .text("Test family", variant_label)
        .text("Multiplicity method", format!("{:?}", mr.multiplicity.method))
        .num(threshold_label, threshold)
        .p("Minimum raw P", min_raw_p, p_fmt, min_raw_alpha);
    if let Some(lbl) = min_adj_label {
        summary_tab = summary_tab.p(lbl, min_adj_p, p_fmt, threshold);
    }
    if let Some(ref detail) = skipped_detail {
        summary_tab.push_text("Excluded rows", detail.clone());
        summary_tab.push_footnote(format!("Excluded from multiplicity family (only the {} tested rows enter adjustment): {detail}", entries.len()));
    }
    res.tabs.push(summary_tab.build());

    let adj_p_hdr = crate::multiplicity::adjusted_p_column_header(Some(mr.multiplicity.method), is_fdr);
    let pct = conf.percent();
    let mut cmp_tab = if is_lognormal_mode {
        TabBuilder::new("multiple-row-comparisons", "Multiple Row-Wise Comparisons", ResultTabKind::MultipleComparisons).headers([
            format!("Geo. Mean ({lbl_a})"),
            format!("Geo. Mean ({lbl_b})"),
            String::from("Geo. Mean Ratio (A / B)"),
            format!("{pct}% Marginal CI of Ratio"),
            String::from("Log Difference (ln A - ln B)"),
            String::from("log2 Fold Change"),
            String::from("Statistic"),
            String::from("df"),
            String::from("Raw P"),
            String::from(adj_p_hdr),
            String::from("Significant"),
            String::from("SE of log difference"),
            format!("{pct}% CI lower (marginal)"),
            format!("{pct}% CI upper (marginal)"),
        ])
    } else if mr.nonparametric {
        let contrast_hdr = if mr.paired { "Hodges-Lehmann pseudomedian (A - B)" } else { "Hodges-Lehmann shift (A - B)" };
        TabBuilder::new("multiple-row-comparisons", "Multiple Row-Wise Comparisons", ResultTabKind::MultipleComparisons).headers([
            format!("Median ({lbl_a})"),
            format!("Median ({lbl_b})"),
            String::from(contrast_hdr),
            String::from("Statistic"),
            String::from("df"),
            String::from("Raw P"),
            String::from(adj_p_hdr),
            String::from("Significant"),
        ])
    } else {
        TabBuilder::new("multiple-row-comparisons", "Multiple Row-Wise Comparisons", ResultTabKind::MultipleComparisons).headers([
            format!("Mean ({lbl_a})"),
            format!("Mean ({lbl_b})"),
            String::from("Difference (A - B)"),
            String::from("Statistic"),
            String::from("df"),
            String::from("Raw P"),
            String::from(adj_p_hdr),
            String::from("Significant"),
            String::from("SE of difference"),
            format!("{pct}% CI lower (marginal)"),
            format!("{pct}% CI upper (marginal)"),
        ])
    };
    for (e, &(ratio_opt, ratio_ci_opt, se_opt, diff_ci_opt)) in entries.iter().zip(ratio_extras.iter()) {
        let log2_fc = e.difference / std::f64::consts::LN_2;
        if is_lognormal_mode {
            cmp_tab.push_row(
                e.label.clone(),
                [
                    num_cell(e.mean_a),
                    num_cell(e.mean_b),
                    opt_num_cell(ratio_opt),
                    opt_ci_cell(ratio_ci_opt),
                    num_cell(e.difference),
                    num_cell(log2_fc),
                    num_cell(e.statistic),
                    num_cell(e.df),
                    p_cell_at_alpha(e.raw_p, p_fmt, min_raw_alpha),
                    p_cell_at_alpha(e.adjusted_p_or_q, p_fmt, threshold),
                    ResultCell::Boolean(e.significant),
                    opt_num_cell(se_opt),
                    opt_num_cell(ratio_ci_opt.map(|(lo, _)| lo)),
                    opt_num_cell(ratio_ci_opt.map(|(_, hi)| hi)),
                ],
            );
        } else if mr.nonparametric {
            cmp_tab.push_row(
                e.label.clone(),
                [
                    num_cell(e.mean_a),
                    num_cell(e.mean_b),
                    num_cell(e.difference),
                    num_cell(e.statistic),
                    num_cell(e.df),
                    p_cell_at_alpha(e.raw_p, p_fmt, min_raw_alpha),
                    p_cell_at_alpha(e.adjusted_p_or_q, p_fmt, threshold),
                    ResultCell::Boolean(e.significant),
                ],
            );
        } else {
            cmp_tab.push_row(
                e.label.clone(),
                [
                    num_cell(e.mean_a),
                    num_cell(e.mean_b),
                    num_cell(e.difference),
                    num_cell(e.statistic),
                    num_cell(e.df),
                    p_cell_at_alpha(e.raw_p, p_fmt, min_raw_alpha),
                    p_cell_at_alpha(e.adjusted_p_or_q, p_fmt, threshold),
                    ResultCell::Boolean(e.significant),
                    opt_num_cell(se_opt),
                    opt_num_cell(diff_ci_opt.map(|(lo, _)| lo)),
                    opt_num_cell(diff_ci_opt.map(|(_, hi)| hi)),
                ],
            );
        }
        res.pairwise_comparisons.push(PairwiseComparisonRecord {
            group_a: e.row_index,
            group_b: 1,
            label_a: e.label.clone(),
            label_b: pair_desc.clone(),
            estimate_diff: Some(if is_lognormal_mode { log2_fc } else { e.difference }),
            raw_p_or_q: e.adjusted_p_or_q,
            is_fdr_q: is_fdr,
            significant: e.significant,
        });
    }
    if is_lognormal_mode {
        cmp_tab.push_footnote(
            "Lognormal / ratio-paired row comparisons evaluate Student or Welch t tests on ln(Y) for strictly positive values and back-transform log-differences and confidence intervals into geometric mean ratios (A / B).",
        );
    } else if mr.paired && mr.nonparametric {
        cmp_tab.push_footnote(
            "Paired nonparametric rows use Wilcoxon matched-pairs signed-rank with Pratt (1959) zero-difference handling; df is omitted (not applicable) for rank tests.",
        );
    } else if mr.nonparametric {
        cmp_tab.push_footnote("Unpaired nonparametric rows use the Mann-Whitney U test; df is omitted (not applicable) for rank tests.");
    }
    if let Some(ref detail) = skipped_detail {
        cmp_tab.push_footnote(format!("Multiplicity family includes the {} tested rows only. Excluded rows: {detail}", entries.len()));
    }
    let mut sp8_6_spec = mr.multiplicity.clone();
    sp8_6_spec.control_column = None;
    let has_row_ci = !mr.nonparametric;
    let sp8_6_note = crate::multiplicity::format_sp8_6_family_footnote_with_overrides(
        &sp8_6_spec,
        entries.len(),
        conf,
        Some(threshold),
        None,
        has_row_ci,
        Some(if has_row_ci { curvebook_doc::IntervalCoverage::Marginal } else { curvebook_doc::IntervalCoverage::Omitted }),
    )
    .replacen("Family: all pairwise comparisons", "Family: row-wise comparisons", 1);
    cmp_tab.push_footnote(sp8_6_note);
    let dep_note = crate::multiplicity::positive_dependence_note(mr.multiplicity.method.into());
    if let Some(note) = dep_note {
        cmp_tab.push_footnote(note);
    }
    res.tabs.push(cmp_tab.build());

    push_scalar(&mut res, "RowsTested", None, entries.len() as f64);
    push_scalar(&mut res, "Discoveries", None, discoveries as f64);
    push_scalar(&mut res, "Threshold", None, threshold);
    push_scalar(&mut res, "MinRawP", None, min_raw_p);
    push_scalar(&mut res, "MinAdjustedP", None, min_adj_p);
    let mut hyp_explanation = String::from(hyp_base);
    if let Some(note) = dep_note {
        hyp_explanation.push(' ');
        hyp_explanation.push_str(note);
    }
    if let Some(ref detail) = skipped_detail {
        hyp_explanation.push(' ');
        hyp_explanation.push_str("Excluded rows were omitted from hypothesis testing and the multiplicity family: ");
        hyp_explanation.push_str(detail);
    }
    res.checklist.push(checklist_item(
        "Multiple row hypothesis testing",
        if skipped_detail.is_some() { ChecklistStatus::Warn } else { ChecklistStatus::Info },
        Some(if skipped_rows > 0 {
            format!("{discoveries} / {} rows significant ({skipped_rows} skipped) at threshold {threshold}", entries.len())
        } else {
            format!("{discoveries} / {} rows significant at threshold {threshold}", entries.len())
        }),
        hyp_explanation,
    ));
    if effective_paired {
        append_listwise_filtered_checklist_and_footnote(&mut res, "Multiple row paired t-tests", inputs.skipped_incomplete_pairs, inputs.kept_pairs);
    }
    append_ignored_text_checklist_and_footnote(&mut res, "Multiple row t-tests", &inputs.ignored_non_numeric);
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

#[derive(Debug, Clone)]

struct BlandAltmanExtractedPairs {
    label_a: String,
    label_b: String,
    xs: Vec<f64>,
    ys: Vec<f64>,
    skipped_incomplete_rows: usize,
    non_numeric_cells: usize,
    excluded_cells: usize,
    /// Pairs analyzed and omitted rows by reason.
    accounting: curvebook_doc::PairedObservationAccounting,
}

fn extract_bland_altman_pairs(sheet: &DataSheet, ba: &BlandAltmanSpec) -> Result<BlandAltmanExtractedPairs, StatsError> {
    match &sheet.archetype {
        TableArchetype::Column(col) => {
            if let Some(y_col) = ba.xy_y_column {
                return Err(StatsError::InvalidParameter { name: "xy_y_column", value: y_col as f64 });
            }
            if col.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            if ba.column_a == ba.column_b {
                return Err(StatsError::InvalidParameter { name: "column_b", value: ba.column_b as f64 });
            }
            let report = extract_paired_values_with_report(sheet, ba.column_a, ba.column_b)?;
            let la = col.data_sets[ba.column_a].title.clone();
            let lb = col.data_sets[ba.column_b].title.clone();
            Ok(BlandAltmanExtractedPairs {
                label_a: la,
                label_b: lb,
                xs: report.xs,
                ys: report.ys,
                skipped_incomplete_rows: report.skipped_incomplete_rows,
                non_numeric_cells: report.non_numeric_cells,
                excluded_cells: report.excluded_cells,
                accounting: report.accounting,
            })
        }
        TableArchetype::MultipleVariables(mv) => {
            if let Some(y_col) = ba.xy_y_column {
                return Err(StatsError::InvalidParameter { name: "xy_y_column", value: y_col as f64 });
            }
            if ba.column_a == ba.column_b {
                return Err(StatsError::InvalidParameter { name: "column_b", value: ba.column_b as f64 });
            }
            let report = extract_paired_values_with_report(sheet, ba.column_a, ba.column_b)?;
            let la = mv.variables[ba.column_a].title.clone();
            let lb = mv.variables[ba.column_b].title.clone();
            Ok(BlandAltmanExtractedPairs {
                label_a: la,
                label_b: lb,
                xs: report.xs,
                ys: report.ys,
                skipped_incomplete_rows: report.skipped_incomplete_rows,
                non_numeric_cells: report.non_numeric_cells,
                excluded_cells: report.excluded_cells,
                accounting: report.accounting,
            })
        }
        TableArchetype::Xy(xy) => {
            if xy.y_subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            if xy.data_sets.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            if ba.column_a == ba.column_b {
                return Err(StatsError::InvalidParameter { name: "column_b", value: ba.column_b as f64 });
            }
            let compare_x_vs_y = ba.xy_compare_x_vs_y.unwrap_or(xy.data_sets.len() == 1);
            if compare_x_vs_y {
                // X vs Y[xy_y_column.unwrap_or(0)] mode: require canonical (0, 1) pair indices while
                // allowing `xy_y_column` to target any Y data set in the XY table.
                if ba.column_a != 0 {
                    return Err(StatsError::MissingColumn { index: ba.column_a });
                }
                if ba.column_b != 1 {
                    return Err(StatsError::MissingColumn { index: ba.column_b });
                }
                let y_col = ba.effective_xy_y_column();
                let ds = xy.data_sets.get(y_col).ok_or(StatsError::MissingColumn { index: y_col })?;
                let y_col_name = || {
                    let title = ds.title.trim();
                    if title.is_empty() { format!("Column {}", y_col + 1) } else { title.to_owned() }
                };
                let x_col_name = || {
                    let title = xy.x_title.trim();
                    if title.is_empty() { String::from("X") } else { title.to_owned() }
                };
                let is_gen = matches!(xy.x_mode, XColumnMode::GeneratedSequence { .. });
                let active_end = (0..xy.row_count()).rfind(|&r| {
                    let x_cell = xy.materialized_x_cell_at(r);
                    let x_active = if is_gen { x_cell.excluded } else { !x_cell.is_empty() || x_cell.excluded };
                    x_active || ds.cells.get(r).is_some_and(|subs| subs.iter().any(|c| !c.is_empty() || c.excluded))
                });
                let Some(end_row) = active_end else {
                    return Err(if xy.row_count() == 0 {
                        StatsError::EmptyInput
                    } else {
                        StatsError::ReferenceLevelWithoutData { level: y_col_name() }
                    });
                };
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                let mut x_has_active_num = false;
                let mut y_has_active_num = false;
                let mut non_numeric_cells = 0_usize;
                let mut excluded_cells = 0_usize;
                let mut skipped_incomplete_rows = 0_usize;
                let mut accounting = curvebook_doc::PairedObservationAccounting::default();
                for r in 0..=end_row {
                    let x_cell = xy.materialized_x_cell_at(r);
                    if !is_gen && x_cell.excluded {
                        excluded_cells += 1;
                    }
                    if !is_gen && is_ignored_non_numeric_cell(&x_cell) {
                        non_numeric_cells += 1;
                    }
                    let x_opt = xy.x_summary_at(r)?;
                    if x_opt.is_some() {
                        x_has_active_num = true;
                    }
                    let x_has_entry = is_gen || !x_cell.is_empty() || x_cell.excluded;
                    for cy in ds.cells.get(r).map(Vec::as_slice).unwrap_or(&[]) {
                        if cy.excluded {
                            excluded_cells += 1;
                        }
                        if is_ignored_non_numeric_cell(cy) {
                            non_numeric_cells += 1;
                        }
                        let y_opt = cy.active_number();
                        if y_opt.is_some() {
                            y_has_active_num = true;
                        }
                        if let (Some(x), Some(y)) = (x_opt, y_opt) {
                            xs.push(x);
                            ys.push(y);
                        } else if x_has_entry || !cy.is_empty() || cy.excluded {
                            skipped_incomplete_rows += 1;
                            crate::common::record_omitted_pair(&mut accounting, (!is_gen).then_some(&x_cell), Some(cy));
                        }
                    }
                }
                if xs.is_empty() {
                    if !y_has_active_num {
                        return Err(StatsError::ReferenceLevelWithoutData { level: y_col_name() });
                    }
                    if !x_has_active_num {
                        return Err(StatsError::ReferenceLevelWithoutData { level: x_col_name() });
                    }
                    return Err(StatsError::EmptyInput);
                }
                Ok(BlandAltmanExtractedPairs {
                    label_a: xy.x_title.clone(),
                    label_b: ds.title.clone(),
                    accounting: curvebook_doc::PairedObservationAccounting { pairs_analyzed: xs.len(), ..accounting },
                    xs,
                    ys,
                    skipped_incomplete_rows,
                    non_numeric_cells,
                    excluded_cells,
                })
            } else {
                if let Some(y_col) = ba.xy_y_column {
                    return Err(StatsError::InvalidParameter { name: "xy_y_column", value: y_col as f64 });
                }
                let dsa = xy.data_sets.get(ba.column_a).ok_or(StatsError::MissingColumn { index: ba.column_a })?;
                let dsb = xy.data_sets.get(ba.column_b).ok_or(StatsError::MissingColumn { index: ba.column_b })?;
                if dsa.subcolumn_count() != dsb.subcolumn_count() {
                    return Err(StatsError::DimensionMismatch { expected: dsa.subcolumn_count(), actual: dsb.subcolumn_count() });
                }
                let mut xs = Vec::new();
                let mut ys = Vec::new();
                let mut non_numeric_cells = 0_usize;
                let mut excluded_cells = 0_usize;
                let mut skipped_incomplete_rows = 0_usize;
                let mut accounting = curvebook_doc::PairedObservationAccounting::default();
                for r in 0..xy.row_count() {
                    let sa = dsa.cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
                    let sb = dsb.cells.get(r).map(Vec::as_slice).unwrap_or(&[]);
                    if sa.len() != sb.len() {
                        return Err(StatsError::DimensionMismatch { expected: sa.len(), actual: sb.len() });
                    }
                    for (ca, cb) in sa.iter().zip(sb.iter()) {
                        if ca.excluded {
                            excluded_cells += 1;
                        }
                        if cb.excluded {
                            excluded_cells += 1;
                        }
                        if is_ignored_non_numeric_cell(ca) {
                            non_numeric_cells += 1;
                        }
                        if is_ignored_non_numeric_cell(cb) {
                            non_numeric_cells += 1;
                        }
                        let has_entry = (!ca.is_empty() || ca.excluded) || (!cb.is_empty() || cb.excluded);
                        if let (Some(a), Some(b)) = (ca.active_number(), cb.active_number()) {
                            xs.push(a);
                            ys.push(b);
                        } else if has_entry {
                            skipped_incomplete_rows += 1;
                            crate::common::record_omitted_pair(&mut accounting, Some(ca), Some(cb));
                        }
                    }
                }
                if xs.is_empty() {
                    return Err(StatsError::EmptyInput);
                }
                Ok(BlandAltmanExtractedPairs {
                    label_a: dsa.title.clone(),
                    label_b: dsb.title.clone(),
                    accounting: curvebook_doc::PairedObservationAccounting { pairs_analyzed: xs.len(), ..accounting },
                    xs,
                    ys,
                    skipped_incomplete_rows,
                    non_numeric_cells,
                    excluded_cells,
                })
            }
        }
        other => Err(StatsError::IncompatibleTable { analysis: "Bland-Altman", actual: other.kind() }),
    }
}

struct MultipleRowInputs {
    label_a: String,
    label_b: String,
    row_labels: Vec<String>,
    rows_a: Vec<Vec<f64>>,
    rows_b: Vec<Vec<f64>>,
    skipped_incomplete_pairs: usize,
    kept_pairs: usize,
    ignored_non_numeric: Vec<(String, usize)>,
}

fn extract_dataset_pair_multiple_row_inputs<F>(
    data_sets: &[curvebook_doc::DataSetColumn],
    spec: &AnalysisSpec,
    paired: bool,
    n_rows: usize,
    row_label: F,
) -> Result<MultipleRowInputs, StatsError>
where
    F: Fn(usize) -> String,
{
    let indices = try_resolve_selected_indices(&spec.selected_data_sets, data_sets.len())?;
    if paired && indices.len() != 2 {
        return Err(StatsError::InvalidParameter { name: "paired_selected_columns", value: indices.len() as f64 });
    }
    if !spec.selected_data_sets.is_empty() && indices.len() != 2 {
        return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: indices.len() as f64 });
    }
    if indices.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "multiple row t-tests groups", required: 2, actual: indices.len() });
    }
    let (ia, ib) = (indices[0], indices[1]);
    let dsa = &data_sets[ia];
    let dsb = &data_sets[ib];
    if paired && dsa.subcolumn_count() != dsb.subcolumn_count() {
        return Err(StatsError::DimensionMismatch { expected: dsa.subcolumn_count(), actual: dsb.subcolumn_count() });
    }
    let mut labels = Vec::with_capacity(n_rows);
    let mut rows_a = Vec::with_capacity(n_rows);
    let mut rows_b = Vec::with_capacity(n_rows);
    let mut non_numeric_a = 0_usize;
    let mut non_numeric_b = 0_usize;
    let mut skipped_incomplete_pairs = 0_usize;
    let mut kept_pairs = 0_usize;
    for r in 0..n_rows {
        let (ra, rb) = (dsa.cells.get(r), dsb.cells.get(r));
        if paired
            && let (Some(sa), Some(sb)) = (ra, rb)
            && sa.len() != sb.len()
        {
            return Err(StatsError::DimensionMismatch { expected: sa.len(), actual: sb.len() });
        }
        if let Some(sa) = ra {
            non_numeric_a += sa.iter().filter(|c| is_ignored_non_numeric_cell(c)).count();
        }
        if let Some(sb) = rb {
            non_numeric_b += sb.iter().filter(|c| is_ignored_non_numeric_cell(c)).count();
        }
        let (va, vb, skipped) = extract_paired_or_unpaired_subcolumns(ra, rb, paired);
        if paired {
            kept_pairs += va.len();
            skipped_incomplete_pairs += skipped;
        }
        labels.push(row_label(r));
        rows_a.push(va);
        rows_b.push(vb);
    }
    let mut ignored_non_numeric = Vec::new();
    if non_numeric_a > 0 {
        ignored_non_numeric.push((dsa.title.clone(), non_numeric_a));
    }
    if non_numeric_b > 0 {
        ignored_non_numeric.push((dsb.title.clone(), non_numeric_b));
    }
    Ok(MultipleRowInputs {
        label_a: dsa.title.clone(),
        label_b: dsb.title.clone(),
        row_labels: labels,
        rows_a,
        rows_b,
        skipped_incomplete_pairs,
        kept_pairs,
        ignored_non_numeric,
    })
}

fn extract_split_column_multiple_row_inputs<'a, L, C, T>(
    indices: &[usize],
    paired: bool,
    n_rows: usize,
    row_label: L,
    cell_at: C,
    col_title: T,
) -> MultipleRowInputs
where
    L: Fn(usize) -> String,
    C: Fn(usize, usize) -> Option<&'a Cell>,
    T: Fn(usize) -> String,
{
    let mid = indices.len() / 2;
    let (left, right) = (&indices[..mid], &indices[mid..]);
    let mut labels = Vec::with_capacity(n_rows);
    let mut rows_a = Vec::with_capacity(n_rows);
    let mut rows_b = Vec::with_capacity(n_rows);
    let mut non_numeric_counts = vec![0_usize; indices.len()];
    let mut skipped_incomplete_pairs = 0_usize;
    let mut kept_pairs = 0_usize;
    for r in 0..n_rows {
        let (va, vb) = if paired {
            let mut pa = Vec::new();
            let mut pb = Vec::new();
            for (pos, (&la, &rb_idx)) in left.iter().zip(right.iter()).enumerate() {
                let ca = cell_at(la, r);
                let cb = cell_at(rb_idx, r);
                if ca.is_some_and(is_ignored_non_numeric_cell) {
                    non_numeric_counts[pos] += 1;
                }
                if cb.is_some_and(is_ignored_non_numeric_cell) {
                    non_numeric_counts[mid + pos] += 1;
                }
                if let (Some(a), Some(b)) = (ca.and_then(Cell::active_number), cb.and_then(Cell::active_number)) {
                    pa.push(a);
                    pb.push(b);
                    kept_pairs += 1;
                } else if ca.is_some_and(|c| !c.is_empty() || c.excluded) || cb.is_some_and(|c| !c.is_empty() || c.excluded) {
                    skipped_incomplete_pairs += 1;
                }
            }
            (pa, pb)
        } else {
            let mut va = Vec::new();
            let mut vb = Vec::new();
            for (pos, &col_idx) in indices.iter().enumerate() {
                let cell = cell_at(col_idx, r);
                if cell.is_some_and(is_ignored_non_numeric_cell) {
                    non_numeric_counts[pos] += 1;
                }
                if let Some(v) = cell.and_then(Cell::active_number) {
                    if pos < mid {
                        va.push(v);
                    } else {
                        vb.push(v);
                    }
                }
            }
            (va, vb)
        };
        labels.push(row_label(r));
        rows_a.push(va);
        rows_b.push(vb);
    }
    let ignored_non_numeric =
        indices.iter().zip(non_numeric_counts).filter(|(_, count)| *count > 0).map(|(&col_idx, count)| (col_title(col_idx), count)).collect();
    MultipleRowInputs {
        label_a: String::from("Group A"),
        label_b: String::from("Group B"),
        row_labels: labels,
        rows_a,
        rows_b,
        skipped_incomplete_pairs,
        kept_pairs,
        ignored_non_numeric,
    }
}

fn extract_multiple_row_inputs(sheet: &DataSheet, spec: &AnalysisSpec, paired: bool) -> Result<MultipleRowInputs, StatsError> {
    match &sheet.archetype {
        TableArchetype::Grouped(grp) => {
            if grp.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            extract_dataset_pair_multiple_row_inputs(&grp.data_sets, spec, paired, grp.row_count(), |r| {
                grp.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1))
            })
        }
        TableArchetype::Xy(xy) => {
            if xy.y_subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            extract_dataset_pair_multiple_row_inputs(&xy.data_sets, spec, paired, xy.row_count(), |r| {
                xy.x_value_at(r).map_or_else(|| format!("Row {}", r + 1), |x| format!("{x}"))
            })
        }
        TableArchetype::Column(col) => {
            if col.subcolumn_mode.is_pre_summarized() {
                return Err(StatsError::RequiresRawReplicates);
            }
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, col.data_sets.len())?;
            if paired && !indices.len().is_multiple_of(2) {
                return Err(StatsError::InvalidParameter { name: "paired_selected_columns", value: indices.len() as f64 });
            }
            if indices.len() < 4 {
                return Err(StatsError::InsufficientSampleSize {
                    context: "multiple row t-tests replicate columns per group",
                    required: 4,
                    actual: indices.len(),
                });
            }
            Ok(extract_split_column_multiple_row_inputs(
                &indices,
                paired,
                col.row_count(),
                |r| col.row_titles.get(r).filter(|s| !s.trim().is_empty()).cloned().unwrap_or_else(|| format!("Row {}", r + 1)),
                |c, r| col.data_sets[c].cell(r, 0),
                |c| col.data_sets[c].title.clone(),
            ))
        }
        TableArchetype::MultipleVariables(mv) => {
            let indices: Vec<usize> = try_resolve_selected_indices(&spec.selected_data_sets, mv.variables.len())?
                .into_iter()
                .filter(|&i| mv.variables.get(i).is_some_and(is_mv_numeric_response_candidate))
                .collect();
            if paired && !indices.len().is_multiple_of(2) {
                return Err(StatsError::InvalidParameter { name: "paired_selected_columns", value: indices.len() as f64 });
            }
            if indices.len() < 4 {
                return Err(StatsError::InsufficientSampleSize {
                    context: "multiple row t-tests numeric replicate columns",
                    required: 4,
                    actual: indices.len(),
                });
            }
            let label_col = mv
                .variables
                .iter()
                .position(|v| v.role == VariableRole::Label)
                .or_else(|| mv.variables.iter().position(|v| v.role == VariableRole::Categorical));
            Ok(extract_split_column_multiple_row_inputs(
                &indices,
                paired,
                mv.row_count(),
                |r| label_col.and_then(|lc| mv.variables[lc].cells.get(r)).and_then(mv_cell_token).unwrap_or_else(|| format!("Row {}", r + 1)),
                |c, r| mv.variables[c].cells.get(r),
                |c| mv.variables[c].title.clone(),
            ))
        }
        other => Err(StatsError::IncompatibleTable { analysis: "Multiple row t-tests", actual: other.kind() }),
    }
}

fn extract_paired_or_unpaired_subcolumns(row_a: Option<&Vec<Cell>>, row_b: Option<&Vec<Cell>>, paired: bool) -> (Vec<f64>, Vec<f64>, usize) {
    match (row_a, row_b) {
        (Some(sa), Some(sb)) if paired => {
            let mut va = Vec::new();
            let mut vb = Vec::new();
            let mut skipped = 0_usize;
            for (ca, cb) in sa.iter().zip(sb.iter()) {
                if let (Some(a), Some(b)) = (ca.active_number(), cb.active_number()) {
                    va.push(a);
                    vb.push(b);
                } else if (!ca.is_empty() || ca.excluded) || (!cb.is_empty() || cb.excluded) {
                    skipped += 1;
                }
            }
            (va, vb, skipped)
        }
        (Some(sa), Some(sb)) => (sa.iter().filter_map(Cell::active_number).collect(), sb.iter().filter_map(Cell::active_number).collect(), 0),
        _ => (Vec::new(), Vec::new(), 0),
    }
}

struct SingleRowOutcome {
    loc_a: f64,
    loc_b: f64,
    diff: f64,
    ratio: Option<f64>,
    ratio_ci: Option<(f64, f64)>,
    se_diff: Option<f64>,
    diff_ci: Option<(f64, f64)>,
    stat: f64,
    df: f64,
    p_val: f64,
}

fn marginal_t_ci(est: f64, se: f64, df: f64, conf: ConfidenceLevel) -> Option<(f64, f64)> {
    if !est.is_finite() || !se.is_finite() || se <= 0.0 || !df.is_finite() || df <= 0.0 {
        return None;
    }
    let t_crit = curvebook_math::dist::student_t_two_sided_isf(conf.alpha(), df).ok()?;
    let hw = t_crit * se;
    let (lo, hi) = (est - hw, est + hw);
    (lo.is_finite() && hi.is_finite()).then_some((lo, hi))
}

fn run_single_row_comparison(ra: &[f64], rb: &[f64], mr: &MultipleRowTestsSpec, conf: ConfidenceLevel) -> Result<SingleRowOutcome, StatsError> {
    if mr.lognormal_mode != LognormalRowTestMode::None {
        let effective_paired = mr.is_paired();
        if effective_paired {
            let (out, ratio_ci, gm_a, gm_b) = ratio_paired_t_test_core_with_arm_means(ra, rb, AlternativeHypothesis::TwoSided, conf)?;
            return Ok(SingleRowOutcome {
                loc_a: gm_a,
                loc_b: gm_b,
                diff: out.mean_of_differences,
                ratio: Some(out.mean_of_differences.exp()),
                ratio_ci: Some(ratio_ci),
                se_diff: Some(out.sem_of_differences),
                diff_ci: None,
                stat: out.t_statistic,
                df: out.df,
                p_val: out.p_value,
            });
        }
        let (out, ratio_ci) = lognormal_unpaired_t_test_core(ra, rb, AlternativeHypothesis::TwoSided, conf, mr.assume_equal_sd)?;
        return Ok(SingleRowOutcome {
            loc_a: out.mean_a.exp(),
            loc_b: out.mean_b.exp(),
            diff: out.difference,
            ratio: Some(out.difference.exp()),
            ratio_ci: Some(ratio_ci),
            se_diff: Some(out.se),
            diff_ci: None,
            stat: out.t_statistic,
            df: out.df,
            p_val: out.p_value,
        });
    }
    if mr.paired && mr.nonparametric {
        let out = wilcoxon_matched_pairs(ra, rb, true, conf, true)?;
        let ma = super::super::sample_median_unsorted(ra);
        let mb = super::super::sample_median_unsorted(rb);
        return Ok(SingleRowOutcome {
            loc_a: ma,
            loc_b: mb,
            diff: out.hodges_lehmann_pseudomedian,
            ratio: None,
            ratio_ci: None,
            se_diff: None,
            diff_ci: None,
            stat: out.w_stat,
            df: f64::INFINITY,
            p_val: out.p_value,
        });
    }
    if mr.paired {
        let out = paired_t_test_core(ra, rb, AlternativeHypothesis::TwoSided)?;
        let ma = SummaryMoments::from_slice(ra)?.mean;
        let mb = SummaryMoments::from_slice(rb)?.mean;
        let diff_ci = marginal_t_ci(out.mean_of_differences, out.sem_of_differences, out.df, conf);
        return Ok(SingleRowOutcome {
            loc_a: ma,
            loc_b: mb,
            diff: out.mean_of_differences,
            ratio: None,
            ratio_ci: None,
            se_diff: Some(out.sem_of_differences),
            diff_ci,
            stat: out.t_statistic,
            df: out.df,
            p_val: out.p_value,
        });
    }
    if mr.nonparametric {
        let out = mann_whitney_u(ra, rb, true, conf)?;
        let ma = super::super::sample_median_unsorted(ra);
        let mb = super::super::sample_median_unsorted(rb);
        return Ok(SingleRowOutcome {
            loc_a: ma,
            loc_b: mb,
            diff: out.hodges_lehmann_diff,
            ratio: None,
            ratio_ci: None,
            se_diff: None,
            diff_ci: None,
            stat: out.u_min,
            df: f64::INFINITY,
            p_val: out.p_value,
        });
    }
    let out = if mr.assume_equal_sd {
        unpaired_t_test_core(ra, rb, AlternativeHypothesis::TwoSided)?
    } else {
        welch_t_test_core(ra, rb, AlternativeHypothesis::TwoSided)?
    };
    let diff_ci = marginal_t_ci(out.difference, out.se, out.df, conf);
    Ok(SingleRowOutcome {
        loc_a: out.mean_a,
        loc_b: out.mean_b,
        diff: out.difference,
        ratio: None,
        ratio_ci: None,
        se_diff: Some(out.se),
        diff_ci,
        stat: out.t_statistic,
        df: out.df,
        p_val: out.p_value,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use curvebook_doc::{GroupedTable, MultiplicitySpec, SubcolumnMode};

    #[test]
    fn multiple_row_summary_labels_match_executed_multiplicity_mode() {
        let mut grp = GroupedTable::new(SubcolumnMode::RawReplicates(3), 2, 2).unwrap();
        grp.row_titles = vec![String::from("Gene1"), String::from("Gene2")];
        grp.data_sets[0].title = String::from("Ctrl");
        grp.data_sets[1].title = String::from("Drug");
        for (r, vals) in [(0, ([10.0, 10.5, 11.0], [15.0, 15.5, 16.0])), (1, ([20.0, 20.5, 21.0], [21.0, 21.5, 22.0]))] {
            for s in 0..3 {
                grp.data_sets[0].cells[r][s] = Cell::number(vals.0[s]);
                grp.data_sets[1].cells[r][s] = Cell::number(vals.1[s]);
            }
        }
        let sheet = DataSheet::new("mr-1", "MR", TableArchetype::Grouped(grp)).unwrap();

        for (method, expected_row, expected_threshold, ban_adjusted) in [
            (MultiplicityMethod::None, None, "Significance level (alpha)", true),
            (MultiplicityMethod::FisherLsd, None, "Significance level (alpha)", true),
            (MultiplicityMethod::HolmBonferroni, Some("Minimum adjusted P"), "Significance level (alpha)", false),
            (MultiplicityMethod::BenjaminiHochbergFdr, Some("Minimum FDR q value"), "Desired FDR (Q)", false),
            (MultiplicityMethod::TwoStageBkyFdr, Some("Minimum BKY decision value"), "Desired FDR (Q)", false),
        ] {
            let mr = MultipleRowTestsSpec {
                multiplicity: MultiplicitySpec { method, threshold: 0.05, ..MultiplicitySpec::default() },
                ..MultipleRowTestsSpec::default()
            };
            let spec = AnalysisSpec::new("res-mr", "mr-1", AnalysisKind::MultipleRowTTests(mr.clone())).unwrap();
            let res = run_multiple_row_t_tests_analysis(&sheet, &spec, &mr).unwrap();
            let sum = res.tabs.iter().find(|t| t.id == "multiple-row-summary").unwrap();
            assert!(sum.row_labels.iter().any(|l| l == expected_threshold), "{method:?}: {:?}", sum.row_labels);
            if let Some(lbl) = expected_row {
                assert!(sum.row_labels.iter().any(|l| l == lbl), "{method:?} missing {lbl}: {:?}", sum.row_labels);
            }
            if ban_adjusted {
                assert!(
                    sum.row_labels.iter().all(|l| !l.to_ascii_lowercase().contains("adjusted") && !l.to_ascii_lowercase().contains("fdr")),
                    "{method:?} summary leaked adjusted/FDR row label: {:?}",
                    sum.row_labels
                );
                let hyp = res.checklist.iter().find(|c| c.assumption == "Multiple row hypothesis testing").unwrap();
                assert!(hyp.explanation.contains("unadjusted P values"), "{method:?}: {}", hyp.explanation);
            }
        }

        // F36: SP8.6 footnote uses executed threshold (not 99% confidence alpha = 0.01) and clears ignored control_column.
        let mr_99 = MultipleRowTestsSpec {
            multiplicity: MultiplicitySpec {
                method: MultiplicityMethod::HolmBonferroni,
                threshold: 0.05,
                control_column: Some(0),
                ..MultiplicitySpec::default()
            },
            ..MultipleRowTestsSpec::default()
        };
        let mut spec_99 = AnalysisSpec::new("res-mr-99", "mr-1", AnalysisKind::MultipleRowTTests(mr_99.clone())).unwrap();
        spec_99.confidence_level = ConfidenceLevel::PERCENT_99;
        let res_99 = run_multiple_row_t_tests_analysis(&sheet, &spec_99, &mr_99).unwrap();
        let cmp = res_99.tabs.iter().find(|t| t.id == "multiple-row-comparisons").unwrap();
        assert!(cmp.footnotes.iter().any(|f| f.contains("alpha = 0.0500")), "{:?}", cmp.footnotes);
        assert!(cmp.footnotes.iter().all(|f| !f.contains("treatment vs. control") && !f.contains("alpha = 0.0100")), "{:?}", cmp.footnotes);
    }
}
