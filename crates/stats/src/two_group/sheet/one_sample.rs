//! Multi-column one-sample comparison execution and multiplicity-adjusted `ResultSheet` builders (`#3.1b`).
//!
//! References:
//! - Student (1908). The probable error of a mean. *Biometrika* 6(1):1–25. `doi:10.1093/biomet/6.1.1`.
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin* 1(6):80–83.
//!   `doi:10.2307/3001968`.
//! - Holm, S. (1979). A simple sequentially rejective multiple test procedure.
//!   *Scandinavian Journal of Statistics* 6(2):65–70.
//! - Benjamini, Y., & Hochberg, Y. (1995). Controlling the false discovery rate: a practical and
//!   powerful approach to multiple testing. *Journal of the Royal Statistical Society: Series B* 57(1):289–300.
//!   `doi:10.1111/j.2517-6161.1995.tb02031.x`.

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{ChecklistStatus, MultiplicitySpec, ResultCell, ResultSheet, ResultTabKind, RuntimePValueMethod, TwoGroupSpec};
use curvebook_math::ConfidenceLevel;
use curvebook_stats_core::exact_min_p::{exact_min_p_family_after_multiplicity, exact_min_p_signed_rank, is_exact_alpha_unreachable};
use curvebook_stats_core::multiplicity::{MultiplicityProcedure, adjusted_p_column_header, try_adjust_p_values};

use super::super::parametric::{one_sample_t_test_from_summary_with_alternative, tost_from_one_sample_result};
use super::{SheetFormatCtx, append_jzs_bayes_factor_or_warn, append_tost_or_warn};
use crate::column::{
    OneSampleTResult, OneSampleWilcoxonResult, one_sample_t_test_with_alternative, one_sample_wilcoxon_with_alternative, shapiro_wilk,
};
use crate::common::{
    ExtractedColumn, TabBuilder, append_ignored_text_checklist_and_footnote, append_small_sample_note, checklist_item, ci_cell, count_cell, num_cell,
    opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar, unpaired_observation_accounting,
};
use crate::error::StatsError;
use crate::lognormal::{OneSampleRatioTResult, one_sample_ratio_t_test_with_alternative};

fn validate_one_sample_multiplicity(mult: &MultiplicitySpec) -> Result<MultiplicityProcedure, StatsError> {
    if !mult.threshold.is_finite() || mult.threshold <= 0.0 || mult.threshold >= 1.0 {
        return Err(StatsError::InvalidParameter { name: "multiplicity.threshold", value: mult.threshold });
    }
    if mult.control_column.is_some() || mult.selected_pairs.is_some() {
        return Err(StatsError::IncompatibleAnalysisSpec {
            expected: "raw p-value multiplicity procedure without control_column or selected_pairs for multi-column one-sample tests",
        });
    }
    let proc_eff = MultiplicityProcedure::from(mult.method);
    curvebook_stats_core::multiplicity::validate_raw_p_procedure(proc_eff)?;
    Ok(proc_eff)
}

fn one_sample_method_display_name(method: curvebook_doc::MultiplicityMethod) -> &'static str {
    use curvebook_doc::MultiplicityMethod;
    match method {
        MultiplicityMethod::HolmBonferroni => "Holm\u{2013}Bonferroni",
        MultiplicityMethod::HolmSidak => "Holm\u{2013}\u{0160}\u{00ed}d\u{00e1}k",
        MultiplicityMethod::Sidak => "\u{0160}\u{00ed}d\u{00e1}k",
        MultiplicityMethod::BenjaminiHochbergFdr => "Benjamini\u{2013}Hochberg (FDR)",
        MultiplicityMethod::BenjaminiYekutieliFdr => "Benjamini\u{2013}Yekutieli (FDR)",
        MultiplicityMethod::TwoStageBkyFdr => "Two-stage Benjamini\u{2013}Krieger\u{2013}Yekutieli (FDR)",
        other => other.display_name(),
    }
}

fn format_one_sample_family_footnote(mult: &MultiplicitySpec, m: usize, conf: ConfidenceLevel) -> String {
    let method = mult.method;
    let method_name = one_sample_method_display_name(method);
    let alpha = conf.alpha();
    let mut parts = Vec::with_capacity(4);
    parts.push(format!("Family: multi-column one-sample tests (m = {m}); all {m} columns reported."));
    if method.is_fdr() {
        parts.push(format!("Correction: {method_name} (controls {}, Q = {:.4}; FDR q values reported).", method.error_rate_label(), mult.threshold));
    } else if method.is_unadjusted() {
        parts.push(format!("Correction: {method_name} (error rate: {}; P values unadjusted).", method.error_rate_label()));
    } else {
        parts.push(format!("Correction: {method_name} (controls {} at alpha = {:.4}; P values adjusted).", method.error_rate_label(), alpha));
    }
    parts.push(format!(
        "Confidence intervals are marginal (single-column {}% coverage, unadjusted for multiplicity because adjusting P values alone does not adjust intervals).",
        conf.percent()
    ));
    if method.is_unadjusted() {
        let expected_fp = (m as f64) * alpha;
        parts.push(format!("Expected false positives under the universal null: m * alpha = {m} * {alpha:.4} = {expected_fp:.2}."));
    }
    parts.join(" ")
}

fn format_p_cell(p: f64, fmt: SheetFormatCtx, sig_alpha: f64, show_stars: bool) -> ResultCell {
    let mut cell = p_cell_at_alpha(p, fmt.p_fmt, sig_alpha);
    if !show_stars && let ResultCell::PValue { stars, .. } = &mut cell {
        stars.clear();
    }
    cell
}

fn ci_prefix(pct: f64, alternative: AlternativeHypothesis) -> String {
    if alternative == AlternativeHypothesis::TwoSided { format!("{pct}%") } else { format!("One-sided {pct}%") }
}

fn one_sample_t_alt_label(alternative: AlternativeHypothesis, is_ratio: bool) -> &'static str {
    match (alternative, is_ratio) {
        (AlternativeHypothesis::TwoSided, false) => "Two-sided (H1: mean != mu0)",
        (AlternativeHypothesis::Greater, false) => "One-sided: Greater (H1: mean > mu0)",
        (AlternativeHypothesis::Less, false) => "One-sided: Less (H1: mean < mu0)",
        (AlternativeHypothesis::TwoSided, true) => "Two-sided (H1: GM != hypothetical)",
        (AlternativeHypothesis::Greater, true) => "One-sided: Greater (H1: GM > hypothetical)",
        (AlternativeHypothesis::Less, true) => "One-sided: Less (H1: GM < hypothetical)",
    }
}

fn one_sample_wilcoxon_alt_label(alternative: AlternativeHypothesis) -> &'static str {
    match alternative {
        AlternativeHypothesis::TwoSided => "Two-sided (H1: median != hypothetical)",
        AlternativeHypothesis::Greater => "One-sided: Greater (H1: median > hypothetical)",
        AlternativeHypothesis::Less => "One-sided: Less (H1: median < hypothetical)",
    }
}

fn push_family_scalars(res: &mut ResultSheet, col_indices: &[usize], raw_p: &[f64], adj_p: &[f64], is_fdr: bool) {
    let m = col_indices.len();
    #[allow(clippy::cast_precision_loss)]
    push_scalar(res, "MultiplicityFamilySize", None, m as f64);
    let mut min_adj = f64::INFINITY;
    for ((&col_idx, &rp), &ap) in col_indices.iter().zip(raw_p.iter()).zip(adj_p.iter()) {
        push_scalar(res, "PValue", Some(col_idx), rp);
        push_scalar(res, "AdjustedPValue", Some(col_idx), ap);
        if is_fdr {
            push_scalar(res, "FdrQValue", Some(col_idx), ap);
        }
        if ap.is_finite() && ap < min_adj {
            min_adj = ap;
        }
    }
    if min_adj.is_finite() {
        push_scalar(res, "MinAdjustedP", None, min_adj);
    }
}

fn annotate_single_column_tab_scope(res: &mut ResultSheet, tab_id: &str, kind_label: &str, primary_label: &str, total_cols: usize) {
    let note = format!(
        "Single-column scope: {kind_label} was evaluated on the primary column \"{primary_label}\" only (1 of {total_cols} selected columns); run single-column analyses to evaluate individual remaining columns."
    );
    if tab_id == "bayes-factor-robustness"
        && let Some(main_tab) = res.tabs.first_mut()
    {
        for row in &mut main_tab.rows {
            if row.len() == 1 && total_cols > 1 {
                row.resize(total_cols, ResultCell::Text(String::from("\u{2014}")));
            }
        }
        main_tab.footnotes.push(note.clone());
    }
    if let Some(tab) = res.tabs.iter_mut().find(|t| t.id == tab_id) {
        if tab_id == "bayes-factor-robustness" {
            tab.title = format!("Bayes Factor Robustness ({primary_label}; 1 of {total_cols})");
        }
        tab.footnotes.push(note.clone());
    }
    res.checklist.push(checklist_item(
        format!("{kind_label} scope"),
        ChecklistStatus::Info,
        Some(format!("{primary_label} (1 of {total_cols} columns)")),
        note,
    ));
}

struct MultiOneSampleTConfig<'a> {
    tg: &'a TwoGroupSpec,
    alternative: AlternativeHypothesis,
    bf_prior_r: Option<f64>,
    fmt: SheetFormatCtx,
}

fn populate_multi_column_t_sheet(
    res: &mut ResultSheet,
    labels: &[String],
    col_indices: &[usize],
    outs: &[OneSampleTResult],
    raw_values: Option<&[&[f64]]>,
    cfg: MultiOneSampleTConfig<'_>,
) -> Result<(), StatsError> {
    let MultiOneSampleTConfig { tg, alternative, bf_prior_r, fmt } = cfg;
    let proc_eff = validate_one_sample_multiplicity(&tg.multiplicity)?;
    let sig_alpha = tg.multiplicity.effective_significance_alpha(fmt.conf.alpha());
    let raw_p: Vec<f64> = outs.iter().map(|o| o.p_value).collect();
    let (adj_p, is_fdr) = try_adjust_p_values(&raw_p, proc_eff, sig_alpha)?;
    let show_stars = res.analysis.show_significance_stars;
    let pct = fmt.conf.percent();
    let ci_lbl = ci_prefix(pct, alternative);
    let alt_label = one_sample_t_alt_label(alternative, false);
    let adj_header = adjusted_p_column_header(Some(tg.multiplicity.method), is_fdr);

    let mut tab = TabBuilder::new("one-sample-t", "One-sample t test", ResultTabKind::MainSummary).headers(labels.iter().map(String::as_str));
    tab.push_row("Hypothetical mean", outs.iter().map(|o| num_cell(o.hypothetical_mean)));
    tab.push_row("Sample mean", outs.iter().map(|o| num_cell(o.sample_mean)));
    tab.push_row("Discrepancy", outs.iter().map(|o| num_cell(o.discrepancy)));
    tab.push_row(format!("{ci_lbl} CI (marginal)"), outs.iter().map(|o| ci_cell(o.ci.0, o.ci.1)));
    tab.push_row("Hedges' g", outs.iter().map(|o| opt_num_cell(o.hedges_g)));
    tab.push_row("g CI (marginal)", outs.iter().map(|o| opt_ci_cell(o.hedges_g_ci)));
    tab.push_row("t statistic", outs.iter().map(|o| num_cell(o.t_statistic)));
    tab.push_row("df", outs.iter().map(|o| num_cell(o.df)));
    tab.push_row("Raw P value", raw_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, false)));
    tab.push_row(adj_header, adj_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, show_stars)));
    tab.push_row("Alternative", vec![ResultCell::Text(alt_label.to_owned()); outs.len()]);
    tab.push_row("N", outs.iter().map(|o| count_cell(o.n)));

    if alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!(
            "Evaluated for the pre-specified directional alternative: {alt_label}. Each reported one-sided confidence interval excludes 0 iff raw P < alpha."
        ));
    }
    tab.push_footnote(format_one_sample_family_footnote(&tg.multiplicity, outs.len(), fmt.conf));
    res.tabs.push(tab.build());

    push_family_scalars(res, col_indices, &raw_p, &adj_p, is_fdr);
    for (&col_idx, out) in col_indices.iter().zip(outs.iter()) {
        push_scalar(res, "t", Some(col_idx), out.t_statistic);
    }

    if let Some(ref eq) = tg.equivalence
        && let (Some(lbl), Some(out)) = (labels.first(), outs.first())
    {
        let scoped_hdr = format!("{lbl} (1 of {})", outs.len());
        append_tost_or_warn(res, &scoped_hdr, tost_from_one_sample_result(out, eq.clone(), fmt.conf), fmt);
        annotate_single_column_tab_scope(res, "tost-equivalence", "TOST equivalence", lbl, outs.len());
    }
    if let Some(r) = bf_prior_r
        && let (Some(lbl), Some(out)) = (labels.first(), outs.first())
    {
        append_jzs_bayes_factor_or_warn(res, out.t_statistic, out.n as f64, out.df, r, matches!(alternative, AlternativeHypothesis::TwoSided));
        annotate_single_column_tab_scope(res, "bayes-factor-robustness", "JZS Bayes factor", lbl, outs.len());
    }

    let ns: Vec<usize> = outs.iter().map(|o| o.n).collect();
    append_small_sample_note(&mut res.checklist, &ns, "observations");
    if let Some(vals_list) = raw_values {
        let mut departures = Vec::new();
        for (lbl, &vals) in labels.iter().zip(vals_list.iter()) {
            if let Ok(sw) = shapiro_wilk(vals, fmt.conf.alpha())
                && !sw.passed
            {
                let p_str = curvebook_math::format_checklist_p_value(sw.p_value);
                let p_clause = if p_str.starts_with('<') { format!("p {p_str}") } else { format!("p = {p_str}") };
                departures.push(format!("{lbl} (W = {:.4}, {p_clause})", sw.statistic));
            }
        }
        if departures.is_empty() {
            res.checklist.push(checklist_item(
                "One-sample Gaussian assumption",
                ChecklistStatus::Info,
                Some(format!("m = {} columns", outs.len())),
                "One-sample t tests assume independent observations from approximately Gaussian populations.",
            ));
        } else {
            res.checklist.push(checklist_item(
                "One-sample Gaussian assumption",
                ChecklistStatus::Warn,
                Some(departures.join("; ")),
                format!("Shapiro\u{2013}Wilk test indicates departure from Gaussian normality in {} of {} columns.", departures.len(), outs.len()),
            ));
        }
    } else {
        res.checklist.push(checklist_item(
            "Pre-summarized input mode",
            ChecklistStatus::Info,
            Some(format!("m = {} columns", outs.len())),
            "Moments were reconstructed from entered Mean, Spread, and N; Gaussian normality tests require raw replicates.",
        ));
    }
    Ok(())
}

/// Execute multi-column one-sample Student *t* test on raw columns (`cols.len() >= 2`).
pub(super) fn run_multi_column_one_sample_t(
    res: &mut ResultSheet,
    cols: &[ExtractedColumn],
    hypothetical: f64,
    tg: &TwoGroupSpec,
    alternative: AlternativeHypothesis,
    bf_prior_r: Option<f64>,
    fmt: SheetFormatCtx,
) -> Result<(), StatsError> {
    let mut labels = Vec::with_capacity(cols.len());
    let mut indices = Vec::with_capacity(cols.len());
    let mut outs = Vec::with_capacity(cols.len());
    let mut vals_refs = Vec::with_capacity(cols.len());
    let mut total_n = 0_usize;
    let mut total_ignored = 0_usize;
    let mut total_excluded = 0_usize;
    let mut ignored_cols = Vec::new();

    for col in cols {
        let out = one_sample_t_test_with_alternative(&col.values, hypothetical, alternative, fmt.conf)?;
        labels.push(col.label.clone());
        indices.push(col.index);
        outs.push(out);
        vals_refs.push(col.values.as_slice());
        total_n = total_n.saturating_add(col.values.len());
        total_ignored = total_ignored.saturating_add(col.non_numeric_count);
        total_excluded = total_excluded.saturating_add(col.excluded_count);
        if col.non_numeric_count > 0 {
            ignored_cols.push((col.label.clone(), col.non_numeric_count));
        }
    }

    populate_multi_column_t_sheet(res, &labels, &indices, &outs, Some(&vals_refs), MultiOneSampleTConfig { tg, alternative, bf_prior_r, fmt })?;
    res.observation_accounting = Some(unpaired_observation_accounting(total_n, total_ignored, total_excluded));
    if !ignored_cols.is_empty() {
        append_ignored_text_checklist_and_footnote(res, "one-sample t test", &ignored_cols);
    }
    Ok(())
}

/// Execute multi-column one-sample Student *t* test on pre-summarized groups (`groups.len() >= 2`).
pub(super) fn run_multi_column_presummarized_one_sample_t(
    res: &mut ResultSheet,
    groups: &[(usize, String, f64, f64, f64)],
    hypothetical: f64,
    tg: &TwoGroupSpec,
    alternative: AlternativeHypothesis,
    bf_prior_r: Option<f64>,
    fmt: SheetFormatCtx,
) -> Result<(), StatsError> {
    let mut labels = Vec::with_capacity(groups.len());
    let mut indices = Vec::with_capacity(groups.len());
    let mut outs = Vec::with_capacity(groups.len());
    for &(col_idx, ref label, mean, sd, n) in groups {
        let out = one_sample_t_test_from_summary_with_alternative(mean, sd, n, hypothetical, alternative, fmt.conf)?;
        labels.push(label.clone());
        indices.push(col_idx);
        outs.push(out);
    }
    populate_multi_column_t_sheet(res, &labels, &indices, &outs, None, MultiOneSampleTConfig { tg, alternative, bf_prior_r, fmt })
}

/// Execute multi-column one-sample Wilcoxon signed-rank test (`cols.len() >= 2`).
pub(super) fn run_multi_column_one_sample_wilcoxon(
    res: &mut ResultSheet,
    cols: &[ExtractedColumn],
    hypothetical: f64,
    tg: &TwoGroupSpec,
    alternative: AlternativeHypothesis,
    fmt: SheetFormatCtx,
) -> Result<(), StatsError> {
    let proc_eff = validate_one_sample_multiplicity(&tg.multiplicity)?;
    let sig_alpha = tg.multiplicity.effective_significance_alpha(fmt.conf.alpha());

    let mut labels = Vec::with_capacity(cols.len());
    let mut indices = Vec::with_capacity(cols.len());
    let mut outs: Vec<OneSampleWilcoxonResult> = Vec::with_capacity(cols.len());
    let mut total_n = 0_usize;
    let mut total_ignored = 0_usize;
    let mut total_excluded = 0_usize;
    let mut ignored_cols = Vec::new();

    for col in cols {
        let out = one_sample_wilcoxon_with_alternative(&col.values, hypothetical, alternative, fmt.conf)?;
        labels.push(col.label.clone());
        indices.push(col.index);
        outs.push(out);
        total_n = total_n.saturating_add(col.values.len());
        total_ignored = total_ignored.saturating_add(col.non_numeric_count);
        total_excluded = total_excluded.saturating_add(col.excluded_count);
        if col.non_numeric_count > 0 {
            ignored_cols.push((col.label.clone(), col.non_numeric_count));
        }
    }

    let raw_p: Vec<f64> = outs.iter().map(|o| o.p_value).collect();
    let (adj_p, is_fdr) = try_adjust_p_values(&raw_p, proc_eff, sig_alpha)?;
    let show_stars = res.analysis.show_significance_stars;
    let pct = fmt.conf.percent();
    let alt_label = one_sample_wilcoxon_alt_label(alternative);
    let adj_header = adjusted_p_column_header(Some(tg.multiplicity.method), is_fdr);

    let mut tab = TabBuilder::new("one-sample-w", "One-sample Wilcoxon test", ResultTabKind::MainSummary).headers(labels.iter().map(String::as_str));
    tab.push_row("Hypothetical median", outs.iter().map(|o| num_cell(o.hypothetical_median)));
    tab.push_row("Sample median", outs.iter().map(|o| num_cell(o.sample_median)));
    tab.push_row("HL pseudomedian", outs.iter().map(|o| num_cell(o.pseudomedian_hl)));
    tab.push_row(format!("{pct}% CI (marginal)"), outs.iter().map(|o| opt_ci_cell(o.pseudomedian_ci)));
    tab.push_row("HL CI actual (%)", outs.iter().map(|o| opt_num_cell(o.ci_actual_confidence_percent)));
    tab.push_row("W (W+ - W-)", outs.iter().map(|o| num_cell(o.w_stat)));
    tab.push_row("Raw P value", raw_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, false)));
    tab.push_row(adj_header, adj_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, show_stars)));
    tab.push_row("Alternative", vec![ResultCell::Text(alt_label.to_owned()); outs.len()]);
    tab.push_row("N", outs.iter().map(|o| count_cell(o.n_total)));

    if alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!("Evaluated for the pre-specified directional alternative: {alt_label}."));
    }
    tab.push_footnote(
        "Hodges\u{2013}Lehmann pseudomedians and their marginal confidence intervals assume that observations in each column are symmetrically distributed around the population median.",
    );
    tab.push_footnote(format_one_sample_family_footnote(&tg.multiplicity, outs.len(), fmt.conf));

    if outs.iter().all(|o| o.exact_p_used) {
        let raw_mins: Option<Vec<f64>> = outs.iter().map(|o| exact_min_p_signed_rank(o.n_nonzero, alternative)).collect();
        if let Some(raw_mins) = raw_mins {
            let adj_mins = exact_min_p_family_after_multiplicity(&raw_mins, proc_eff, sig_alpha);
            let min_p_kind = if is_fdr {
                "FDR q"
            } else if tg.multiplicity.method.is_unadjusted() {
                "unadjusted P"
            } else {
                "adjusted P"
            };
            let unreachable: Vec<String> = labels
                .iter()
                .zip(adj_mins.iter())
                .filter(|&(_, &min_p)| is_exact_alpha_unreachable(min_p, sig_alpha))
                .map(|(lbl, &min_p)| format!("{lbl} (min {min_p_kind} = {min_p:.4})"))
                .collect();
            if !unreachable.is_empty() {
                let msg = format!(
                    "Smallest attainable exact signed-rank {min_p_kind} exceeds threshold ({sig_alpha:.4}) for {} column(s): {}; significance could not be reached at these sample sizes.",
                    unreachable.len(),
                    unreachable.join(", ")
                );
                tab.push_footnote(msg.clone());
                res.checklist.push(checklist_item(
                    "Attainable significance after multiplicity",
                    ChecklistStatus::Info,
                    Some(format!("{} unreachable column(s)", unreachable.len())),
                    msg,
                ));
            }
        }
    }

    res.tabs.push(tab.build());
    let all_exact = outs.iter().all(|o| o.exact_p_used);
    let any_exact = outs.iter().any(|o| o.exact_p_used);
    res.p_value_method = Some(if all_exact {
        RuntimePValueMethod::ExactSignedRank
    } else if any_exact {
        RuntimePValueMethod::MixedExactAndAsymptotic
    } else {
        RuntimePValueMethod::AsymptoticNormal
    });
    push_family_scalars(res, &indices, &raw_p, &adj_p, is_fdr);
    for (&col_idx, out) in indices.iter().zip(outs.iter()) {
        push_scalar(res, "W", Some(col_idx), out.w_stat);
    }

    let ns: Vec<usize> = outs.iter().map(|o| o.n_total).collect();
    append_small_sample_note(&mut res.checklist, &ns, "observations");
    res.checklist.push(checklist_item(
        "One-sample symmetry",
        ChecklistStatus::Info,
        Some(format!("m = {} columns", outs.len())),
        "One-sample Wilcoxon tests assume observations in each column are symmetrically distributed around the population median.",
    ));
    res.observation_accounting = Some(unpaired_observation_accounting(total_n, total_ignored, total_excluded));
    if !ignored_cols.is_empty() {
        append_ignored_text_checklist_and_footnote(res, "one-sample Wilcoxon test", &ignored_cols);
    }
    Ok(())
}

/// Execute multi-column one-sample ratio *t* test (`cols.len() >= 2`).
pub(super) fn run_multi_column_one_sample_ratio_t(
    res: &mut ResultSheet,
    cols: &[ExtractedColumn],
    hypothetical: f64,
    tg: &TwoGroupSpec,
    alternative: AlternativeHypothesis,
    bf_prior_r: Option<f64>,
    fmt: SheetFormatCtx,
) -> Result<(), StatsError> {
    let proc_eff = validate_one_sample_multiplicity(&tg.multiplicity)?;
    let sig_alpha = tg.multiplicity.effective_significance_alpha(fmt.conf.alpha());

    let mut labels = Vec::with_capacity(cols.len());
    let mut indices = Vec::with_capacity(cols.len());
    let mut outs: Vec<OneSampleRatioTResult> = Vec::with_capacity(cols.len());
    let mut total_n = 0_usize;
    let mut total_ignored = 0_usize;
    let mut total_excluded = 0_usize;
    let mut ignored_cols = Vec::new();

    for col in cols {
        let out = one_sample_ratio_t_test_with_alternative(&col.values, hypothetical, alternative, fmt.conf)?;
        labels.push(col.label.clone());
        indices.push(col.index);
        outs.push(out);
        total_n = total_n.saturating_add(col.values.len());
        total_ignored = total_ignored.saturating_add(col.non_numeric_count);
        total_excluded = total_excluded.saturating_add(col.excluded_count);
        if col.non_numeric_count > 0 {
            ignored_cols.push((col.label.clone(), col.non_numeric_count));
        }
    }

    let raw_p: Vec<f64> = outs.iter().map(|o| o.p_value).collect();
    let (adj_p, is_fdr) = try_adjust_p_values(&raw_p, proc_eff, sig_alpha)?;
    let show_stars = res.analysis.show_significance_stars;
    let pct = fmt.conf.percent();
    let ci_lbl = ci_prefix(pct, alternative);
    let alt_label = one_sample_t_alt_label(alternative, true);
    let adj_header = adjusted_p_column_header(Some(tg.multiplicity.method), is_fdr);

    let mut tab =
        TabBuilder::new("one-sample-ratio-t", "One-sample ratio t test", ResultTabKind::MainSummary).headers(labels.iter().map(String::as_str));
    tab.push_row("Hypothetical GM", outs.iter().map(|o| num_cell(o.hypothetical_geo_mean)));
    tab.push_row("Geometric mean", outs.iter().map(|o| num_cell(o.geometric_mean)));
    tab.push_row("GM CI (marginal)", outs.iter().map(|o| ci_cell(o.geometric_mean_ci.0, o.geometric_mean_ci.1)));
    tab.push_row("Geo. SD factor", outs.iter().map(|o| num_cell(o.geometric_sd_factor)));
    tab.push_row("GM ratio", outs.iter().map(|o| num_cell(o.ratio_gm_over_hypothetical)));
    tab.push_row(format!("{ci_lbl} CI (marginal)"), outs.iter().map(|o| ci_cell(o.ratio_ci.0, o.ratio_ci.1)));
    tab.push_row("Mean of ln(Y)", outs.iter().map(|o| num_cell(o.mean_ln)));
    tab.push_row("Discrepancy (ln)", outs.iter().map(|o| num_cell(o.discrepancy_ln)));
    tab.push_row("ln CI (marginal)", outs.iter().map(|o| ci_cell(o.ci_ln.0, o.ci_ln.1)));
    tab.push_row("Hedges' g (ln)", outs.iter().map(|o| opt_num_cell(o.hedges_g)));
    tab.push_row("g CI (marginal)", outs.iter().map(|o| opt_ci_cell(o.hedges_g_ci)));
    tab.push_row("t statistic", outs.iter().map(|o| num_cell(o.t_statistic)));
    tab.push_row("df", outs.iter().map(|o| num_cell(o.df)));
    tab.push_row("Raw P value", raw_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, false)));
    tab.push_row(adj_header, adj_p.iter().map(|&p| format_p_cell(p, fmt, sig_alpha, show_stars)));
    tab.push_row("Alternative", vec![ResultCell::Text(alt_label.to_owned()); outs.len()]);
    tab.push_row("N", outs.iter().map(|o| count_cell(o.n)));

    tab.push_footnote(
        "One-sample ratio t-test evaluates Student's t on ln(Y) against ln(hypothetical geometric mean) and back-transforms the geometric mean, ratio, and asymmetric marginal confidence intervals.",
    );
    if alternative != AlternativeHypothesis::TwoSided {
        tab.push_footnote(format!(
            "Evaluated for the pre-specified directional alternative: {alt_label}. Each reported one-sided confidence interval excludes 0 (and ratio 1) iff raw P < alpha."
        ));
    }
    tab.push_footnote(format_one_sample_family_footnote(&tg.multiplicity, outs.len(), fmt.conf));
    res.tabs.push(tab.build());

    push_family_scalars(res, &indices, &raw_p, &adj_p, is_fdr);
    for (&col_idx, out) in indices.iter().zip(outs.iter()) {
        push_scalar(res, "t", Some(col_idx), out.t_statistic);
        push_scalar(res, "GeometricMean", Some(col_idx), out.geometric_mean);
        push_scalar(res, "GeometricMeanRatio", Some(col_idx), out.ratio_gm_over_hypothetical);
    }

    if let Some(r) = bf_prior_r
        && let (Some(lbl), Some(out)) = (labels.first(), outs.first())
    {
        append_jzs_bayes_factor_or_warn(res, out.t_statistic, out.n as f64, out.df, r, matches!(alternative, AlternativeHypothesis::TwoSided));
        annotate_single_column_tab_scope(res, "bayes-factor-robustness", "JZS Bayes factor", lbl, outs.len());
    }

    let ns: Vec<usize> = outs.iter().map(|o| o.n).collect();
    append_small_sample_note(&mut res.checklist, &ns, "observations");
    let mut departures = Vec::new();
    for col in cols {
        let logs: Vec<f64> = col.values.iter().map(|v| v.ln()).collect();
        if let Ok(sw) = shapiro_wilk(&logs, fmt.conf.alpha())
            && !sw.passed
        {
            let p_clause = curvebook_stats_core::common::format_checklist_p_clause("p", sw.p_value);
            departures.push(format!("{} (W = {:.4}, {p_clause})", col.label, sw.statistic));
        }
    }
    if departures.is_empty() {
        res.checklist.push(checklist_item(
            "One-sample lognormal assumption",
            ChecklistStatus::Info,
            Some(format!("m = {} columns", outs.len())),
            "One-sample ratio t tests assume strictly positive independent observations from approximately lognormal populations.",
        ));
    } else {
        res.checklist.push(checklist_item(
            "One-sample lognormal assumption",
            ChecklistStatus::Warn,
            Some(departures.join("; ")),
            format!("Shapiro\u{2013}Wilk test on ln(Y) indicates departure from lognormality in {} of {} columns.", departures.len(), outs.len()),
        ));
    }
    res.observation_accounting = Some(unpaired_observation_accounting(total_n, total_ignored, total_excluded));
    if !ignored_cols.is_empty() {
        append_ignored_text_checklist_and_footnote(res, "one-sample ratio t test", &ignored_cols);
    }
    Ok(())
}
