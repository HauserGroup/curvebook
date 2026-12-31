//! `ResultSheet` builders for contingency table tests, parts-of-whole goodness of fit, exact
//! binomial tests, `2 x 2` effect ratios, and inter-rater kappa agreement.
//!
//! References:
//! - Pearson, K. (1900). On the criterion that a given system of deviations from the probable in the
//!   case of a correlated system of variables is such that it can be reasonably supposed to have
//!   arisen from random sampling. *Philosophical Magazine*, 50(302), 157-175.
//!   `doi:10.1080/14786440009463897`.
//! - Yates, F. (1934). Contingency tables involving small numbers and the chi-squared test.
//!   *Supplement to the Journal of the Royal Statistical Society*, 1(2), 217-235. `doi:10.2307/2983604`.
//! - Wilks, S. S. (1938). The large-sample distribution of the likelihood ratio for testing composite
//!   hypotheses. *Annals of Mathematical Statistics*, 9(1), 60-62. `doi:10.1214/aoms/1177732360`.
//! - Cochran, W. G. (1954). Some methods for strengthening the common chi-squared tests.
//!   *Biometrics*, 10(4), 417-451. `doi:10.2307/3001616`.
//! - McNemar, Q. (1947). Note on the sampling error of the difference between correlated proportions
//!   or percentages. *Psychometrika*, 12(2), 153-157. `doi:10.1007/bf02295996`.
//! - Sterne, T. E. (1954). Some remarks on confidence or fiducial limits. *Biometrika*, 41(1-2),
//!   275-278. `doi:10.1093/biomet/41.1-2.275`.
//! - Cohen, J. (1960). A coefficient of agreement for nominal scales. *Educational and Psychological
//!   Measurement*, 20(1), 37-46. `doi:10.1177/001316446002000104`.
//! - Fleiss, J. L. (1971). Measuring nominal scale agreement among many raters. *Psychological
//!   Bulletin*, 76(5), 378-382. `doi:10.1037/h0031619`.

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, ContingencyMethod, ContingencySpec, DataSheet, DiagnosticCiMethod, KappaWeighting,
    ObservationAccounting, PValueFormat, ResultCell, ResultSheet, ResultTabKind, SubcolumnMode, TableArchetype,
};
use curvebook_math::dist::chi2_sf;
use curvebook_math::{ConfidenceLevel, format_adaptive_scalar};

use super::binomial::exact_binomial_test;
use super::ci_reasons::{TwoByTwoOrientation, append_ci_notes, explain_ci_cell, opt_ratio_cell, two_by_two_ci_reasons};
use super::contingency::{
    BARNARD_MAX_GRID_CELLS, BARNARD_MAX_TOTAL, ReducedContingencyTable, analyze_reduced_contingency, barnard_exact_2x2, checked_sum_u64,
    checked_table_margins, mcnemar_detailed, reduce_zero_margin_table,
};
use super::kappa::{cohens_kappa, fleiss_kappa};
use super::ratios_nnt::{analyze_2x2_ratios, format_2x2_nnt_with_orientation};
use super::types::{
    BarnardExactResult, ContingencyResult, KappaResult, McNemarResult, append_excluded_cells_checklist, append_skipped_blank_margins_note,
    detect_percentages_as_counts_warning, extract_contingency_matrix, filter_blank_contingency_margins,
};
use curvebook_stats_core::CancellableStatsError;
use curvebook_stats_core::common::{
    KvTabBuilder, TabBuilder, append_ignored_text_checklist_and_footnote, checklist_item, ci_cell, enforce_summary_mode_matrix, init_result_sheet,
    is_ignored_non_numeric_cell, num_cell, opt_ci_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, text_cell,
    try_resolve_selected_indices, u64_count_cell, unpaired_observation_accounting,
};
use curvebook_stats_core::error::StatsError;

fn count_parts_of_whole_series_cells(pow: &curvebook_doc::PartsOfWholeTable, series_idx: usize) -> (usize, usize, Vec<(String, usize)>) {
    let Some(ds) = pow.data_sets.get(series_idx) else {
        return (0, 0, Vec::new());
    };
    let mut excluded = 0_usize;
    let mut ignored = 0_usize;
    for subs in &ds.cells {
        if let Some(cell) = subs.first() {
            if cell.excluded {
                excluded += 1;
            } else if is_ignored_non_numeric_cell(cell) {
                ignored += 1;
            }
        }
    }
    let ignored_list = if ignored > 0 { vec![(ds.title.clone(), ignored)] } else { Vec::new() };
    (excluded, ignored, ignored_list)
}

fn validate_and_run_barnard_if_requested(counts: &[Vec<u64>], method: ContingencyMethod) -> Result<Option<BarnardExactResult>, StatsError> {
    let n_rows = counts.len();
    let n_cols = counts.first().map_or(0, Vec::len);
    match method {
        ContingencyMethod::McNemarPaired if n_rows != 2 || n_cols != 2 => {
            Err(StatsError::InvalidParameter { name: "mcnemar_dimensions", value: n_rows.max(n_cols) as f64 })
        }
        ContingencyMethod::CochranArmitageTrend if !((n_rows == 2 && n_cols >= 3) || (n_cols == 2 && n_rows >= 3)) => {
            let bad = if n_rows == 2 || n_cols == 2 { n_rows.max(n_cols) } else { n_rows.min(n_cols) };
            Err(StatsError::InvalidParameter { name: "cochran_armitage_dimensions", value: bad as f64 })
        }
        ContingencyMethod::BarnardExact => {
            if n_rows != 2 || n_cols != 2 || counts.iter().any(|r| r.len() != 2) {
                return Err(StatsError::InvalidParameter { name: "barnard_exact_dimensions", value: n_rows.max(n_cols) as f64 });
            }
            let n1 = counts[0][0]
                .checked_add(counts[0][1])
                .ok_or(StatsError::InvalidParameter { name: "barnard_exact_max_total", value: f64::INFINITY })?;
            let n2 = counts[1][0]
                .checked_add(counts[1][1])
                .ok_or(StatsError::InvalidParameter { name: "barnard_exact_max_total", value: f64::INFINITY })?;
            let total = n1.checked_add(n2).ok_or(StatsError::InvalidParameter { name: "barnard_exact_max_total", value: f64::INFINITY })?;
            let grid_cells = n1.saturating_add(1).saturating_mul(n2.saturating_add(1));
            if total > BARNARD_MAX_TOTAL || grid_cells > BARNARD_MAX_GRID_CELLS {
                return Err(StatsError::InvalidParameter { name: "barnard_exact_max_total", value: total as f64 });
            }
            let br = barnard_exact_2x2(counts[0][0], counts[0][1], counts[1][0], counts[1][1])?;
            if br.used_asymptotic_fallback {
                return Err(StatsError::InvalidParameter { name: "barnard_exact_max_total", value: total as f64 });
            }
            Ok(Some(br))
        }
        _ => Ok(None),
    }
}

struct ContingencyPrimaryOutcome {
    name: &'static str,
    stat: Option<f64>,
    df: Option<f64>,
    p_value: f64,
    footnote: Option<&'static str>,
}

impl ContingencyPrimaryOutcome {
    fn plain(name: &'static str, stat: Option<f64>, df: Option<f64>, p_value: f64) -> Self {
        Self { name, stat, df, p_value, footnote: None }
    }
}

fn resolve_contingency_primary(
    out: &mut ResultSheet,
    sheet: &DataSheet,
    counts: &[Vec<u64>],
    res: &ContingencyResult,
    barnard_res: Option<&BarnardExactResult>,
    method: ContingencyMethod,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ContingencyPrimaryOutcome, CancellableStatsError> {
    let n_rows = counts.len();
    let n_cols = counts.first().map_or(0, Vec::len);
    match method {
        ContingencyMethod::PearsonChiSquare { yates_continuity } => {
            let yates_applied = yates_continuity && n_rows == 2 && n_cols == 2;
            let lbl = if yates_applied { "Chi-square (Yates)" } else { "Pearson chi-square" };
            let footnote = if yates_continuity && !yates_applied {
                Some("Yates' continuity correction applies only to 2 x 2 tables; uncorrected Pearson chi-square is reported.")
            } else {
                None
            };
            Ok(ContingencyPrimaryOutcome { name: lbl, stat: Some(res.chi_square), df: Some(res.df), p_value: res.chi_square_p, footnote })
        }
        ContingencyMethod::LikelihoodRatioG2 => {
            Ok(ContingencyPrimaryOutcome::plain("Likelihood-ratio G2", Some(res.g_squared), Some(res.df), res.g_squared_p))
        }
        ContingencyMethod::FisherExact => {
            let is_2x2 = n_rows == 2 && n_cols == 2;
            let (fallback_cap, cap_label) = if is_2x2 {
                (super::contingency::FISHER_AUTO_CHI_SQUARE_FALLBACK_MAX_TOTAL, "1,000,000")
            } else {
                (super::contingency::FISHER_RXC_MAX_TOTAL, "50,000")
            };
            let exceeds_total = res.total_count > fallback_cap;
            let exceeds_cells = !is_2x2 && n_rows.saturating_mul(n_cols) > super::contingency::FISHER_RXC_MAX_CELLS;
            if exceeds_total || exceeds_cells {
                out.p_value_method = Some(curvebook_doc::RuntimePValueMethod::AsymptoticChiSquare);
                let (title, summary, note, name) = if exceeds_total {
                    let note = if is_2x2 {
                        "Total count N exceeds 1,000,000; Fisher's exact test automatically fell back to asymptotic Pearson chi-square."
                    } else {
                        "Total count N exceeds 50,000 for an R x C table; Fisher's exact test automatically fell back to asymptotic Pearson chi-square."
                    };
                    (
                        "Fisher exact large-N fallback",
                        format!("N = {} > {cap_label} -> Pearson chi-square (df = {})", res.total_count, res.df),
                        note,
                        "Pearson chi-square (Fisher large-N fallback)",
                    )
                } else {
                    (
                        "Fisher exact large-table fallback",
                        format!("{n_rows} x {n_cols} = {} cells > 4,096 -> Pearson chi-square (df = {})", n_rows.saturating_mul(n_cols), res.df),
                        "Table cell count R x C exceeds 4,096; Fisher's exact test automatically fell back to asymptotic Pearson chi-square.",
                        "Pearson chi-square (Fisher large-table fallback)",
                    )
                };
                out.checklist.push(checklist_item(title, ChecklistStatus::Info, Some(summary), note));
                Ok(ContingencyPrimaryOutcome { name, stat: Some(res.chi_square), df: Some(res.df), p_value: res.chi_square_p, footnote: Some(note) })
            } else if is_2x2 {
                let fp = res.fisher_exact_p.ok_or(StatsError::InvalidParameter { name: "fisher_exact_max_total", value: res.total_count as f64 })?;
                out.p_value_method = Some(curvebook_doc::RuntimePValueMethod::ExactHypergeometric);
                Ok(ContingencyPrimaryOutcome::plain("Fisher's exact test", None, None, fp))
            } else {
                let mc_p = match res.fisher_exact_p {
                    Some(fp) => fp,
                    None => {
                        let p = super::contingency::fisher_exact_rxc_cancellable(counts, cancelled)?;
                        push_scalar(out, "Fisher's exact P", None, p);
                        p
                    }
                };
                out.p_value_method = Some(curvebook_doc::RuntimePValueMethod::MonteCarloPermutation {
                    evaluations: super::contingency::FISHER_RXC_MONTE_CARLO_DRAWS as u64,
                    seed: Some(super::contingency::FISHER_RXC_MONTE_CARLO_SEED),
                });
                push_scalar(out, "Fisher's exact Monte Carlo draws", None, super::contingency::FISHER_RXC_MONTE_CARLO_DRAWS as f64);
                let note = "R x C Fisher's exact test uses a deterministic Monte Carlo permutation test (10,000 draws, seed = 866747720389103617; max N = 50,000).";
                Ok(ContingencyPrimaryOutcome { name: "Fisher's exact test (Monte Carlo)", stat: None, df: None, p_value: mc_p, footnote: Some(note) })
            }
        }
        ContingencyMethod::BarnardExact => {
            let br = barnard_res.ok_or(StatsError::InvalidParameter { name: "barnard_exact_dimensions", value: n_rows.max(n_cols) as f64 })?;
            Ok(ContingencyPrimaryOutcome::plain("Barnard's exact test", Some(br.statistic), None, br.p_value))
        }
        ContingencyMethod::CochranArmitageTrend => {
            let ca_p = res
                .cochran_armitage_p
                .ok_or(StatsError::InvalidParameter { name: "cochran_armitage_dimensions", value: n_rows.max(n_cols) as f64 })?;
            Ok(ContingencyPrimaryOutcome::plain("Cochran-Armitage trend", res.cochran_armitage_z, None, ca_p))
        }
        ContingencyMethod::McNemarPaired => {
            let err = if n_rows == 2 && n_cols == 2 {
                StatsError::InvalidParameter { name: "mcnemar_max_total", value: res.total_count as f64 }
            } else {
                StatsError::InvalidParameter { name: "mcnemar_dimensions", value: n_rows.max(n_cols) as f64 }
            };
            let mc_p = res.mcnemar_exact_p.ok_or(err)?;
            Ok(ContingencyPrimaryOutcome::plain("McNemar's test", res.mcnemar_chi2, Some(1.0), mc_p))
        }
        ContingencyMethod::CohenKappa { .. } | ContingencyMethod::FleissKappa | ContingencyMethod::ExactBinomial => {
            Err(StatsError::IncompatibleTable { analysis: "contingency analysis", actual: sheet.archetype.kind() }.into())
        }
    }
}

/// Execute a [`ContingencySpec`] against a `Contingency`, `PartsOfWhole`, or binary `Column` [`DataSheet`].
pub fn run_contingency_analysis(sheet: &DataSheet, spec: &AnalysisSpec, cont_spec: &ContingencySpec) -> Result<ResultSheet, StatsError> {
    match run_contingency_analysis_cancellable(sheet, spec, cont_spec, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "contingency_cancelled" }),
    }
}

/// Cooperative-cancellation variant of [`run_contingency_analysis`].
pub fn run_contingency_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cont_spec: &ContingencySpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::Contingency(cont_spec.clone()))?;
    let mut result = run_contingency_analysis_inner(sheet, spec, cont_spec, cancelled)?;
    sanitize_result_sheet_floats(&mut result)?;
    Ok(result)
}

fn append_reduced_margins_note(out: &mut ResultSheet, reduced: &ReducedContingencyTable) {
    if reduced.dropped_rows == 0 && reduced.dropped_cols == 0 {
        return;
    }
    let msg = format!(
        "Dropped {} empty (all-zero) row(s) and {} empty (all-zero) column(s); analysis evaluated on the reduced {} x {} table.",
        reduced.dropped_rows, reduced.dropped_cols, reduced.n_rows, reduced.n_cols
    );
    if let Some(tab) = out.tabs.iter_mut().find(|t| t.id == "contingency-main") {
        tab.footnotes.push(msg.clone());
    }
    out.checklist.push(checklist_item(
        "Empty margin reduction",
        ChecklistStatus::Info,
        Some(format!("{} row(s), {} col(s) dropped -> {} x {}", reduced.dropped_rows, reduced.dropped_cols, reduced.n_rows, reduced.n_cols)),
        msg,
    ));
}

fn append_mcnemar_outputs(out: &mut ResultSheet, mc: &McNemarResult, confidence: ConfidenceLevel, p_fmt: PValueFormat) -> Result<(), StatsError> {
    push_scalar(out, "McNemar chi-square", None, mc.chi_square_yates);
    push_scalar(out, "McNemar exact P", None, mc.exact_p_value);
    if let Some(or_val) = mc.discordant_odds_ratio {
        push_scalar(out, "Discordant odds ratio", None, or_val);
    }
    if let Some((or_lo, or_hi)) = mc.discordant_or_ci {
        push_scalar(out, "Discordant OR CI lower", None, or_lo);
        push_scalar(out, "Discordant OR CI upper", None, or_hi);
    }
    let or_cell = match mc.discordant_odds_ratio {
        Some(v) if v.is_finite() => num_cell(v),
        Some(_) => ResultCell::Text(String::from("∞")),
        None => ResultCell::Empty,
    };
    let disc_total = mc.b.checked_add(mc.c).ok_or(StatsError::InvalidParameter { name: "mcnemar_discordant_total", value: f64::INFINITY })?;
    let disc_prop_cell = if disc_total > 0 { num_cell((mc.b as f64) / (disc_total as f64)) } else { ResultCell::Empty };
    let dor_reason = "Undefined: zero discordant pairs (b = c = 0)";
    let mut mc_tab =
        TabBuilder::new("contingency-mcnemar", "McNemar discordant pairs & exact odds ratio", ResultTabKind::ParametersAndConfidenceIntervals)
            .headers([String::from("Estimate"), format!("{}% exact CI", confidence.percent())])
            .row("Discordant pair ratio (b / c)", [text_cell(format!("{} / {}", mc.b, mc.c)), ResultCell::Empty])
            .row("Discordant odds ratio (Clopper-Pearson)", [or_cell, explain_ci_cell(mc.discordant_or_ci, dor_reason)])
            .row("Discordant proportion b / (b + c)", [disc_prop_cell, ci_cell(mc.discordant_p_ci.0, mc.discordant_p_ci.1)])
            .row("McNemar chi-square (Yates)", [num_cell(mc.chi_square_yates), ResultCell::Empty])
            .row("McNemar exact P value", [p_cell_at_alpha(mc.exact_p_value, p_fmt, confidence.alpha()), ResultCell::Empty]);
    if mc.discordant_or_ci.is_none() {
        append_ci_notes(&mut mc_tab, out, &[format!("Discordant odds ratio CI unavailable ({dor_reason}).")]);
    }
    out.tabs.push(mc_tab.build());
    Ok(())
}

fn append_2x2_ratios_tab(
    out: &mut ResultSheet,
    counts: &[Vec<u64>],
    cont_spec: &ContingencySpec,
    confidence: ConfidenceLevel,
    orient: TwoByTwoOrientation<'_>,
) -> Result<(), StatsError> {
    let mapped_t_row = match cont_spec.nnt_treatment_row {
        Some(r) => Some(
            orient.kept_rows.iter().position(|&kept| kept == r).ok_or(StatsError::InvalidParameter { name: "nnt_treatment_row", value: r as f64 })?,
        ),
        None => None,
    };
    let mapped_o_col = match cont_spec.nnt_outcome_column {
        Some(c) => Some(orient.kept_cols.iter().position(|&kept| kept == c).ok_or_else(|| {
            let err_col = orient.selected_cols.get(c).copied().unwrap_or(c);
            StatsError::InvalidParameter { name: "nnt_outcome_column", value: err_col as f64 }
        })?),
        None => None,
    };
    let r2x2 = analyze_2x2_ratios(counts[0][0], counts[0][1], counts[1][0], counts[1][1], confidence)?;
    let (rd_lo, rd_hi) = r2x2.rd_newcombe_ci.unwrap_or((r2x2.risk_difference, r2x2.risk_difference));
    let (nnt_val, nnt_pt_label, nnt_ci_label, nnt_ci_bounds, nnt_basis) = format_2x2_nnt_with_orientation(
        r2x2.risk_difference,
        rd_lo,
        rd_hi,
        (mapped_t_row, mapped_o_col, cont_spec.nnt_outcome_is_adverse),
        (orient.row0_label, orient.row1_label, orient.col0_label),
    );
    let mut tab = TabBuilder::new("contingency-ratios", "Effect sizes & diagnostic proportions", ResultTabKind::ParametersAndConfidenceIntervals)
        .headers([String::from("Estimate"), format!("{}% CI", confidence.percent())]);
    let mut push_opt = |k: &str, v: Option<f64>| {
        if let Some(x) = v {
            push_scalar(out, k, None, x);
        }
    };
    let reasons = two_by_two_ci_reasons(counts, &r2x2, cont_spec);
    if cont_spec.compute_odds_and_risk_ratios {
        push_opt("Odds ratio", r2x2.odds_ratio);
        push_opt("Reciprocal odds ratio", r2x2.reciprocal_odds_ratio);
        push_opt("Relative risk", r2x2.relative_risk);
        push_opt("Risk difference", Some(r2x2.risk_difference));
        push_opt("NNT", nnt_val);
        tab.push_row(
            "Odds ratio (Baptista-Pike CI)",
            [opt_ratio_cell(r2x2.odds_ratio), explain_ci_cell(r2x2.or_baptista_pike_ci, reasons.or_reason)],
        )
        .push_row("Relative risk (Koopman CI)", [opt_ratio_cell(r2x2.relative_risk), explain_ci_cell(r2x2.rr_koopman_ci, reasons.rr_reason)])
        .push_row(
            "Reciprocal of odds ratio (1/OR)",
            [opt_ratio_cell(r2x2.reciprocal_odds_ratio), explain_ci_cell(r2x2.reciprocal_or_ci, reasons.rec_or_reason)],
        )
        .push_row("Risk difference (Newcombe CI)", [num_cell(r2x2.risk_difference), explain_ci_cell(r2x2.rd_newcombe_ci, reasons.rd_reason)])
        .push_row("Number needed to treat (NNT)", [text_cell(nnt_pt_label), text_cell(nnt_ci_label)])
        .push_row("NNT magnitude (1 / |RD|)", [opt_num_cell(nnt_val), opt_ci_cell(nnt_ci_bounds)])
        .push_footnote(nnt_basis);
    }
    if cont_spec.compute_sensitivity_specificity {
        push_opt("Sensitivity", r2x2.sensitivity);
        push_opt("Specificity", r2x2.specificity);
        push_opt("PPV", Some(r2x2.ppv));
        push_opt("NPV", Some(r2x2.npv));
        let (ci_lbl, sens_ci, spec_ci, ppv_ci, npv_ci) = match cont_spec.diagnostic_ci_method {
            DiagnosticCiMethod::Wilson => {
                ("Wilson CI", r2x2.sensitivity_wilson_ci, r2x2.specificity_wilson_ci, r2x2.ppv_wilson_ci, r2x2.npv_wilson_ci)
            }
            DiagnosticCiMethod::ClopperPearson => (
                "Clopper-Pearson CI",
                r2x2.sensitivity_clopper_pearson_ci,
                r2x2.specificity_clopper_pearson_ci,
                r2x2.ppv_clopper_pearson_ci,
                r2x2.npv_clopper_pearson_ci,
            ),
        };
        tab.push_row(format!("Sensitivity ({ci_lbl})"), [opt_num_cell(r2x2.sensitivity), explain_ci_cell(sens_ci, reasons.sens_reason)])
            .push_row(format!("Specificity ({ci_lbl})"), [opt_num_cell(r2x2.specificity), explain_ci_cell(spec_ci, reasons.spec_reason)])
            .push_row(format!("PPV ({ci_lbl})"), [num_cell(r2x2.ppv), ci_cell(ppv_ci.0, ppv_ci.1)])
            .push_row(format!("NPV ({ci_lbl})"), [num_cell(r2x2.npv), ci_cell(npv_ci.0, npv_ci.1)]);
    }
    append_ci_notes(&mut tab, out, &reasons.notes);
    out.tabs.push(tab.build());
    Ok(())
}

fn append_contingency_percentage_tabs(
    out: &mut ResultSheet,
    counts: &[Vec<u64>],
    row_labels: &[String],
    col_labels: &[String],
) -> Result<(), StatsError> {
    let (r_sums, c_sums, total_count) = checked_table_margins(counts)?;
    let pct_cell = |num: u64, den: u64| if den > 0 { num_cell(100.0 * (num as f64) / (den as f64)) } else { ResultCell::Empty };
    let (mut row_tab, mut col_tab, mut tot_tab) = (
        TabBuilder::new("contingency-pct-row", "Row percentages (%)", ResultTabKind::DescriptiveSummary).headers(col_labels.iter().cloned()),
        TabBuilder::new("contingency-pct-col", "Column percentages (%)", ResultTabKind::DescriptiveSummary).headers(col_labels.iter().cloned()),
        TabBuilder::new("contingency-pct-total", "Total percentages (%)", ResultTabKind::DescriptiveSummary).headers(col_labels.iter().cloned()),
    );
    for (r, row) in counts.iter().enumerate() {
        let (r_lbl, r_den) = (row_labels.get(r).map_or_else(|| format!("Row {}", r + 1), Clone::clone), r_sums.get(r).copied().unwrap_or(0));
        row_tab.push_row(r_lbl.clone(), row.iter().map(|&v| pct_cell(v, r_den)));
        col_tab.push_row(r_lbl.clone(), row.iter().enumerate().map(|(c, &v)| pct_cell(v, c_sums.get(c).copied().unwrap_or(0))));
        tot_tab.push_row(r_lbl, row.iter().map(|&v| pct_cell(v, total_count)));
    }
    out.tabs.extend([row_tab.build(), col_tab.build(), tot_tab.build()]);
    Ok(())
}

fn run_contingency_analysis_inner(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cont_spec: &ContingencySpec,
    cancelled: Option<&std::sync::atomic::AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    let mut out = init_result_sheet(spec)?;
    let confidence = spec.confidence_level;
    let p_fmt = spec.p_value_format;

    if matches!(cont_spec.method, ContingencyMethod::ExactBinomial) {
        return Ok(run_exact_binomial_analysis(sheet, spec, cont_spec, out, confidence, p_fmt)?);
    }

    if let TableArchetype::PartsOfWhole(pow) = &sheet.archetype {
        let incompat = |analysis: &'static str| Err(StatsError::IncompatibleTable { analysis, actual: sheet.archetype.kind() }.into());
        return match cont_spec.method {
            ContingencyMethod::ExactBinomial => Ok(run_exact_binomial_analysis(sheet, spec, cont_spec, out, confidence, p_fmt)?),
            ContingencyMethod::PearsonChiSquare { yates_continuity: false } | ContingencyMethod::LikelihoodRatioG2 => {
                Ok(run_parts_of_whole_gof(pow, spec, cont_spec, out, confidence, p_fmt)?)
            }
            ContingencyMethod::PearsonChiSquare { yates_continuity: true } => incompat("Yates' continuity-corrected chi-square"),
            ContingencyMethod::FisherExact => incompat("Fisher's exact test"),
            ContingencyMethod::BarnardExact => incompat("Barnard's exact test"),
            ContingencyMethod::CochranArmitageTrend => incompat("Cochran-Armitage trend test"),
            ContingencyMethod::McNemarPaired => incompat("McNemar's paired test"),
            ContingencyMethod::CohenKappa { .. } => incompat("Cohen's kappa"),
            ContingencyMethod::FleissKappa => incompat("Fleiss' kappa"),
        };
    }

    let TableArchetype::Contingency(table) = &sheet.archetype else {
        return Err(StatsError::IncompatibleTable { analysis: "contingency analysis", actual: sheet.archetype.kind() }.into());
    };
    table.validate_counts()?;
    let selected_cols = try_resolve_selected_indices(&spec.selected_data_sets, table.data_sets.len())?;
    if selected_cols.is_empty() {
        return Err(StatsError::EmptyInput.into());
    }
    let n_rows = table.row_count();
    let extracted = extract_contingency_matrix(table, &selected_cols)?;
    out.observation_accounting = Some(extracted.accounting);
    append_excluded_cells_checklist(&mut out, extracted.accounting.excluded_cells, true);
    if let Ok((r_sums, c_sums, _)) = checked_table_margins(&extracted.counts)
        && let Some((metric, explanation)) = detect_percentages_as_counts_warning(&r_sums, &c_sums)
    {
        out.checklist.push(checklist_item("Possible percentages entered as counts", ChecklistStatus::Warn, Some(metric), explanation));
    }

    match cont_spec.method {
        ContingencyMethod::CohenKappa { weighting } => {
            return Ok(run_cohen_kappa_sheet(&extracted.counts, weighting, confidence, p_fmt, out)?);
        }
        ContingencyMethod::FleissKappa => {
            return Ok(run_fleiss_kappa_sheet(&extracted.counts, confidence, p_fmt, out)?);
        }
        ContingencyMethod::McNemarPaired => {
            return Ok(run_mcnemar_sheet(table, &selected_cols, &extracted.counts, cont_spec, confidence, p_fmt, out)?);
        }
        _ => {}
    }

    let row_labels: Vec<String> = (0..n_rows)
        .map(|r| table.row_titles.get(r).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Row {}", r + 1), ToOwned::to_owned))
        .collect();
    let col_labels: Vec<String> = selected_cols
        .iter()
        .map(|&c_src| {
            table
                .data_sets
                .get(c_src)
                .map(|c| c.title.trim())
                .filter(|s| !s.is_empty())
                .map_or_else(|| format!("Column {}", c_src + 1), ToOwned::to_owned)
        })
        .collect();
    let filtered = filter_blank_contingency_margins(&extracted, &row_labels, &col_labels);
    let reduced = reduce_zero_margin_table(&filtered.counts)?;
    let yates = matches!(cont_spec.method, ContingencyMethod::PearsonChiSquare { yates_continuity: true });
    let barnard_res = validate_and_run_barnard_if_requested(&reduced.counts, cont_spec.method)?;

    let res = super::contingency::analyze_reduced_contingency_cancellable(&reduced, yates, confidence, cancelled)?;
    push_scalar(&mut out, "Chi-square", None, res.chi_square);
    push_scalar(&mut out, "Chi-square P value", None, res.chi_square_p);
    push_scalar(&mut out, "G-squared", None, res.g_squared);
    push_scalar(&mut out, "G-squared P value", None, res.g_squared_p);
    push_scalar(&mut out, "Cramer's V", None, res.cramers_v);
    if let Some(fp) = res.fisher_exact_p {
        push_scalar(&mut out, "Fisher's exact P", None, fp);
    }
    if let Some(ca_z) = res.cochran_armitage_z {
        push_scalar(&mut out, "Cochran-Armitage Z", None, ca_z);
    }
    if let Some(ca_p) = res.cochran_armitage_p {
        push_scalar(&mut out, "Cochran-Armitage P", None, ca_p);
    }
    if let Some(br) = &barnard_res {
        push_scalar(&mut out, "Barnard's exact P", None, br.p_value);
        push_scalar(&mut out, "Barnard nuisance pi", None, br.nuisance_pi);
        push_scalar(&mut out, "Barnard Z-pooled", None, br.statistic);
    }

    let primary = resolve_contingency_primary(&mut out, sheet, &reduced.counts, &res, barnard_res.as_ref(), cont_spec.method, cancelled)?;

    let mut headers = vec![String::from("Statistic"), String::from("df"), String::from("P value")];
    let mut row_main = vec![opt_num_cell(primary.stat), opt_num_cell(primary.df), p_cell_at_alpha(primary.p_value, p_fmt, confidence.alpha())];
    if cont_spec.compute_phi_and_cramers_v {
        headers.push(String::from("Cramer's V / Phi"));
        headers.push(format!("{}% CI", confidence.percent()));
        row_main.push(num_cell(res.phi.unwrap_or(res.cramers_v)));
        row_main.push(explain_ci_cell(res.cramers_v_ci, "Undefined: noncentral chi-square CI unavailable"));
    }
    let mut main_tab =
        TabBuilder::new("contingency-main", "Contingency analysis", ResultTabKind::MainSummary).headers(headers).row(primary.name, row_main);
    if cont_spec.compute_phi_and_cramers_v && res.cramers_v_ci.is_none() {
        main_tab.push_footnote("Cramer's V / Phi CI unavailable because noncentral chi-square inversion did not converge for this table.");
    }
    if let Some(note) = primary.footnote {
        main_tab.push_footnote(note);
    }
    out.tabs.push(main_tab.build());
    append_skipped_blank_margins_note(
        &mut out,
        &filtered.skipped_blank_rows,
        &filtered.skipped_blank_cols,
        matches!(cont_spec.method, ContingencyMethod::CochranArmitageTrend),
        res.cochran_armitage_p.is_some(),
    );
    append_reduced_margins_note(&mut out, &reduced);

    if reduced.n_rows == 2 && reduced.n_cols == 2 && (cont_spec.compute_odds_and_risk_ratios || cont_spec.compute_sensitivity_specificity) {
        let orig_r0 = filtered.non_blank_rows[reduced.active_rows[0]];
        let orig_r1 = filtered.non_blank_rows[reduced.active_rows[1]];
        let sel_c0 = filtered.non_blank_cols[reduced.active_cols[0]];
        let sel_c1 = filtered.non_blank_cols[reduced.active_cols[1]];
        let (row0_lbl, row1_lbl, col0_lbl) = resolve_2x2_orientation_labels(table, orig_r0, orig_r1, selected_cols[sel_c0]);
        let orient = TwoByTwoOrientation {
            kept_rows: [orig_r0, orig_r1],
            kept_cols: [sel_c0, sel_c1],
            selected_cols: &selected_cols,
            row0_label: &row0_lbl,
            row1_label: &row1_lbl,
            col0_label: &col0_lbl,
        };
        append_2x2_ratios_tab(&mut out, &reduced.counts, cont_spec, confidence, orient)?;
    }

    append_contingency_percentage_tabs(&mut out, &extracted.counts, &row_labels, &col_labels)?;

    if let Some(br) = &barnard_res {
        let p_clause = curvebook_stats_core::common::format_p_clause_from_str("max P", &p_fmt.format_p(br.p_value));
        out.checklist.push(checklist_item(
            "Barnard unconditional nuisance maximization",
            ChecklistStatus::Info,
            Some(format!("{p_clause} at pi = {:.4}, Z_pooled = {:.4}", br.nuisance_pi, br.statistic)),
            if br.used_asymptotic_fallback {
                "Table total exceeded the exact unconditional grid cap; asymptotic pooled score P value was reported."
            } else {
                "Unconditional exact test maximized the two-binomial null probability across nuisance pi in [0, 1] without fixing column margins."
            },
        ));
    }

    let expected_ok =
        res.min_expected_count >= 5.0 || ((res.n_rows > 2 || res.n_cols > 2) && res.cells_lt5_fraction <= 0.2 && res.min_expected_count >= 1.0);
    out.checklist.push(checklist_item(
        "Minimum expected cell count",
        if expected_ok { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("min E = {}, {:.1}% cells < 5", format_adaptive_scalar(res.min_expected_count, 3), 100.0 * res.cells_lt5_fraction)),
        if expected_ok {
            "Expected cell counts satisfy Cochran's guidelines for asymptotic chi-square approximation."
        } else {
            "Small expected counts detected (< 5); large-sample chi-square asymptotic accuracy is reduced."
        },
    ));

    Ok(out)
}

fn resolve_2x2_orientation_labels(table: &curvebook_doc::ContingencyTable, r0_idx: usize, r1_idx: usize, c0_idx: usize) -> (String, String, String) {
    let row_lbl = |idx: usize| {
        table.row_titles.get(idx).map(|s| s.trim()).filter(|s| !s.is_empty()).map_or_else(|| format!("Row {}", idx + 1), ToOwned::to_owned)
    };
    let col0_lbl = table
        .data_sets
        .get(c0_idx)
        .map(|c| c.title.trim())
        .filter(|s| !s.is_empty())
        .map_or_else(|| format!("Column {}", c0_idx + 1), ToOwned::to_owned);
    (row_lbl(r0_idx), row_lbl(r1_idx), col0_lbl)
}

/// Dispatch McNemar's paired `2 x 2` test directly on the unreduced table so valid zero-margin
/// paired tables are not rejected and asymmetric `>= 3 x 3` tables cannot be misaligned into `2 x 2`.
fn run_mcnemar_sheet(
    table: &curvebook_doc::ContingencyTable,
    selected_cols: &[usize],
    counts: &[Vec<u64>],
    cont_spec: &ContingencySpec,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    mut out: ResultSheet,
) -> Result<ResultSheet, StatsError> {
    let n_rows = counts.len();
    let n_cols = counts.first().map_or(0, Vec::len);
    if n_rows != 2 || n_cols != 2 || counts.iter().any(|r| r.len() != 2) {
        return Err(StatsError::InvalidParameter { name: "mcnemar_dimensions", value: n_rows.max(n_cols) as f64 });
    }
    let (r_sums, c_sums, total_count) = checked_table_margins(counts)?;
    if total_count == 0 {
        return Err(StatsError::EmptyInput);
    }

    let mc = mcnemar_detailed(counts[0][1], counts[1][0], confidence)?;
    let all_margins_positive = !r_sums.contains(&0) && !c_sums.contains(&0);

    let mut headers = vec![String::from("Statistic"), String::from("df"), String::from("P value")];
    let mut row_main = vec![num_cell(mc.chi_square_yates), num_cell(1.0), p_cell_at_alpha(mc.exact_p_value, p_fmt, confidence.alpha())];

    let mut aux_res: Option<ContingencyResult> = None;
    if all_margins_positive {
        let reduced = ReducedContingencyTable {
            counts: counts.to_vec(),
            active_rows: vec![0, 1],
            active_cols: vec![0, 1],
            r_sums: r_sums.clone(),
            c_sums: c_sums.clone(),
            total_count,
            n_rows: 2,
            n_cols: 2,
            dropped_rows: 0,
            dropped_cols: 0,
        };
        let res = analyze_reduced_contingency(&reduced, false, confidence)?;
        push_scalar(&mut out, "Chi-square", None, res.chi_square);
        push_scalar(&mut out, "Chi-square P value", None, res.chi_square_p);
        push_scalar(&mut out, "G-squared", None, res.g_squared);
        push_scalar(&mut out, "G-squared P value", None, res.g_squared_p);
        push_scalar(&mut out, "Cramer's V", None, res.cramers_v);
        if let Some(fp) = res.fisher_exact_p {
            push_scalar(&mut out, "Fisher's exact P", None, fp);
        }
        aux_res = Some(res);
    }

    if cont_spec.compute_phi_and_cramers_v {
        headers.push(String::from("Cramer's V / Phi"));
        headers.push(format!("{}% CI", confidence.percent()));
        if let Some(res) = &aux_res {
            row_main.push(num_cell(res.phi.unwrap_or(res.cramers_v)));
            row_main.push(explain_ci_cell(res.cramers_v_ci, "Undefined: noncentral chi-square CI unavailable"));
        } else {
            row_main.push(text_cell("Undefined: zero margin"));
            row_main.push(text_cell("Undefined: zero margin"));
        }
    }

    let mut main_tab =
        TabBuilder::new("contingency-main", "Contingency analysis", ResultTabKind::MainSummary).headers(headers).row("McNemar's test", row_main);
    if !all_margins_positive {
        main_tab.push_footnote(
            "One or more row or column margins are zero; paired 2 x 2 cell alignment was preserved for McNemar's test while auxiliary chi-square and Phi/Cramer's V were omitted.",
        );
    }
    out.tabs.push(main_tab.build());

    append_mcnemar_outputs(&mut out, &mc, confidence, p_fmt)?;

    if (cont_spec.compute_odds_and_risk_ratios || cont_spec.compute_sensitivity_specificity) && r_sums[0] > 0 && r_sums[1] > 0 {
        let c0_idx = selected_cols.first().copied().unwrap_or(0);
        let (row0_lbl, row1_lbl, col0_lbl) = resolve_2x2_orientation_labels(table, 0, 1, c0_idx);
        let orient = TwoByTwoOrientation {
            kept_rows: [0, 1],
            kept_cols: [0, 1],
            selected_cols,
            row0_label: &row0_lbl,
            row1_label: &row1_lbl,
            col0_label: &col0_lbl,
        };
        append_2x2_ratios_tab(&mut out, counts, cont_spec, confidence, orient)?;
    }

    if let Some(res) = &aux_res {
        let expected_ok = res.min_expected_count >= 5.0;
        out.checklist.push(checklist_item(
            "Minimum expected cell count",
            if expected_ok { ChecklistStatus::Info } else { ChecklistStatus::Warn },
            Some(format!("min E = {}, {:.1}% cells < 5", format_adaptive_scalar(res.min_expected_count, 3), 100.0 * res.cells_lt5_fraction)),
            if expected_ok {
                "Expected cell counts satisfy Cochran's guidelines for asymptotic chi-square approximation."
            } else {
                "Small expected counts detected (< 5); large-sample chi-square asymptotic accuracy is reduced."
            },
        ));
    } else {
        out.checklist.push(checklist_item(
            "Paired table zero margin",
            ChecklistStatus::Info,
            Some(format!("b = {}, c = {}", counts[0][1], counts[1][0])),
            "McNemar's paired test evaluated directly on the unreduced 2 x 2 discordant pairs (b, c) without dropping empty margins.",
        ));
    }

    Ok(out)
}

fn push_kappa_outputs(
    out: &mut ResultSheet,
    res: &KappaResult,
    row_label: &str,
    diag_rows: &[(&str, f64)],
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) {
    push_scalar(out, "kappa", None, res.kappa);
    push_scalar(out, "se", None, res.se);
    push_scalar(out, "z", None, res.z_statistic);
    push_scalar(out, "p_value", None, res.p_value);
    let ci_valid = res.se > 0.0 && res.ci.0.is_finite() && res.ci.1.is_finite();
    if ci_valid {
        push_scalar(out, "ci_lower", None, res.ci.0);
        push_scalar(out, "ci_upper", None, res.ci.1);
    }
    push_scalar(out, "observed_agreement", None, res.observed_agreement);
    push_scalar(out, "expected_agreement", None, res.expected_agreement);

    let ci_display = if ci_valid {
        ci_cell(res.ci.0, res.ci.1)
    } else {
        ResultCell::ConfidenceInterval { lower: curvebook_doc::CiBound::Unavailable, upper: curvebook_doc::CiBound::Unavailable }
    };
    let mut tab = TabBuilder::new("contingency-kappa", "Inter-rater agreement (kappa)", ResultTabKind::MainSummary)
        .headers([
            String::from("Kappa"),
            String::from("ASE (SE)"),
            format!("{}% CI", confidence.percent()),
            String::from("Z"),
            String::from("P value"),
        ])
        .row(
            row_label,
            [num_cell(res.kappa), num_cell(res.se), ci_display, num_cell(res.z_statistic), p_cell_at_alpha(res.p_value, p_fmt, confidence.alpha())],
        );
    if !ci_valid {
        tab.push_footnote(
            "Asymptotic Wald CI is unavailable because the non-null standard error is zero (degenerate perfect or boundary agreement).",
        );
    }
    out.tabs.push(tab.build());

    let mut diag = KvTabBuilder::new("contingency-kappa-diagnostics", "Agreement decomposition diagnostics", ResultTabKind::Diagnostics, "Value");
    for &(label, val) in diag_rows {
        diag.push_num(label, val);
    }
    out.tabs.push(diag.build());
}

fn run_cohen_kappa_sheet(
    counts: &[Vec<u64>],
    weighting: KappaWeighting,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    mut out: ResultSheet,
) -> Result<ResultSheet, StatsError> {
    let res = cohens_kappa(counts, weighting, confidence)?;
    let k = counts.len();
    let (_, _, total) = checked_table_margins(counts)?;
    let label = match weighting {
        KappaWeighting::Unweighted => "Cohen's kappa (unweighted)",
        KappaWeighting::Linear => "Cohen's kappa (linear weighted)",
        KappaWeighting::Quadratic => "Cohen's kappa (quadratic weighted)",
    };
    push_kappa_outputs(
        &mut out,
        &res,
        label,
        &[
            ("Observed agreement (P_o)", res.observed_agreement),
            ("Chance-expected agreement (P_e)", res.expected_agreement),
            ("Chance-corrected denominator (1 - P_e)", 1.0 - res.expected_agreement),
            ("Subjects / total paired ratings (N)", total as f64),
            ("Categories (K)", k as f64),
        ],
        confidence,
        p_fmt,
    );
    let excess_ok = (1.0 - res.expected_agreement) > 0.05;
    out.checklist.push(checklist_item(
        "Marginal agreement & category balance",
        ChecklistStatus::Info,
        Some(format!("N = {total}, K = {k}, P_o = {:.4}, P_e = {:.4}", res.observed_agreement, res.expected_agreement)),
        if excess_ok {
            "Cohen's kappa compares observed concordance against marginal chance agreement on square K x K classifications."
        } else {
            "High marginal concentration yields P_e near 1.0 (kappa paradox regime), limiting sensitivity to discordant pairs."
        },
    ));
    Ok(out)
}

fn run_fleiss_kappa_sheet(
    counts: &[Vec<u64>],
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
    mut out: ResultSheet,
) -> Result<ResultSheet, StatsError> {
    let res = fleiss_kappa(counts, confidence)?;
    let n = counts.len();
    let k = counts.first().map_or(0, Vec::len);
    let m = counts.first().map_or(Ok(0), |r| checked_sum_u64(r, "fleiss_raters_per_subject"))?;
    push_kappa_outputs(
        &mut out,
        &res,
        "Fleiss' multi-rater kappa",
        &[
            ("Mean observed agreement (P_bar)", res.observed_agreement),
            ("Chance-expected agreement (P_e)", res.expected_agreement),
            ("Chance-corrected denominator (1 - P_e)", 1.0 - res.expected_agreement),
            ("Subjects (N)", n as f64),
            ("Categories (K)", k as f64),
            ("Raters per subject (m)", m as f64),
        ],
        confidence,
        p_fmt,
    );
    let excess_ok = (1.0 - res.expected_agreement) > 0.05;
    out.checklist.push(checklist_item(
        "Multi-rater design & chance agreement",
        ChecklistStatus::Info,
        Some(format!("N = {n} subjects, m = {m} raters, K = {k}, P_bar = {:.4}, P_e = {:.4}", res.observed_agreement, res.expected_agreement)),
        if excess_ok {
            "Fleiss' kappa evaluates chance-corrected nominal agreement with equal rater counts per subject."
        } else {
            "Category prevalence concentration drives P_e near 1.0, amplifying sensitivity to small disagreement shifts."
        },
    ));
    Ok(out)
}

fn resolve_parts_of_whole_series_index(pow: &curvebook_doc::PartsOfWholeTable, selected: &[usize]) -> Result<usize, StatsError> {
    let n_series = pow.data_sets.len();
    if n_series == 0 {
        return Err(StatsError::EmptyInput);
    }
    for &idx in selected {
        if idx >= n_series {
            return Err(StatsError::MissingColumn { index: idx });
        }
    }
    if selected.is_empty() {
        if n_series == 1 { Ok(0) } else { Err(StatsError::InvalidParameter { name: "selected_data_sets", value: n_series as f64 }) }
    } else if selected.len() == 1 {
        Ok(selected[0])
    } else {
        Err(StatsError::InvalidParameter { name: "selected_data_sets", value: selected.len() as f64 })
    }
}

pub(super) fn validate_integer_count(v: f64, name: &'static str) -> Result<u64, StatsError> {
    const TWO_POW_64: f64 = (1_u128 << 64) as f64;
    if !v.is_finite() || v < 0.0 || v.fract() != 0.0 || v >= TWO_POW_64 {
        return Err(StatsError::InvalidParameter { name, value: v });
    }
    #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
    Ok(v as u64)
}

struct ExactBinomialExtraction {
    successes: u64,
    total: u64,
    accounting: ObservationAccounting,
    from_contingency: bool,
    ignored_non_numeric: Vec<(String, usize)>,
}

fn extract_exact_binomial_counts(sheet: &DataSheet, spec: &AnalysisSpec) -> Result<ExactBinomialExtraction, StatsError> {
    match &sheet.archetype {
        TableArchetype::PartsOfWhole(pow) => {
            let series_idx = resolve_parts_of_whole_series_index(pow, &spec.selected_data_sets)?;
            let slices = pow.fractions_for_series(series_idx)?;
            if slices.len() != 2 {
                return Err(StatsError::DimensionMismatch { expected: 2, actual: slices.len() });
            }
            let k = validate_integer_count(slices[0].value, "binomial_count")?;
            let f = validate_integer_count(slices[1].value, "binomial_count")?;
            let n = k.checked_add(f).ok_or(StatsError::InvalidParameter { name: "exact_binomial_total", value: f64::INFINITY })?;
            if n == 0 {
                return Err(StatsError::EmptyInput);
            }
            let (excluded, ignored, ignored_non_numeric) = count_parts_of_whole_series_cells(pow, series_idx);
            Ok(ExactBinomialExtraction {
                successes: k,
                total: n,
                accounting: unpaired_observation_accounting(slices.len(), ignored, excluded),
                from_contingency: false,
                ignored_non_numeric,
            })
        }
        TableArchetype::Contingency(table) => {
            table.validate_counts()?;
            let selected_cols = try_resolve_selected_indices(&spec.selected_data_sets, table.data_sets.len())?;
            if selected_cols.is_empty() {
                return Err(StatsError::EmptyInput);
            }
            let n_rows = table.row_count();
            let n_cols = selected_cols.len();
            if !matches!((n_rows, n_cols), (1, 2) | (2, 1)) {
                return Err(StatsError::DimensionMismatch { expected: 2, actual: n_rows * n_cols });
            }
            let extracted = extract_contingency_matrix(table, &selected_cols)?;
            let (counts, accounting) = (extracted.counts, extracted.accounting);
            let (k, f) = if n_rows == 1 { (counts[0][0], counts[0][1]) } else { (counts[0][0], counts[1][0]) };
            let n = k.checked_add(f).ok_or(StatsError::InvalidParameter { name: "exact_binomial_total", value: f64::INFINITY })?;
            if n == 0 {
                return Err(StatsError::EmptyInput);
            }
            Ok(ExactBinomialExtraction { successes: k, total: n, accounting, from_contingency: true, ignored_non_numeric: Vec::new() })
        }
        TableArchetype::Column(col_table) => {
            if !matches!(col_table.subcolumn_mode, SubcolumnMode::Single | SubcolumnMode::RawReplicates(1)) {
                return Err(StatsError::RequiresRawReplicates);
            }
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, col_table.data_sets.len())?;
            if !spec.selected_data_sets.is_empty() && indices.len() != 1 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: indices.len() as f64 });
            }
            let &col_idx = indices.first().ok_or(StatsError::EmptyInput)?;
            let ds = &col_table.data_sets[col_idx];
            let mut analyzed = 0_usize;
            let mut excluded = 0_usize;
            let mut ignored = 0_usize;
            let mut k = 0_u64;
            for subs in &ds.cells {
                let Some(cell) = subs.first() else { continue };
                if cell.excluded {
                    excluded += 1;
                } else if let Some(v) = cell.active_number() {
                    if v == 1.0 {
                        k += 1;
                    } else if v != 0.0 {
                        return Err(StatsError::InvalidParameter { name: "binary_value", value: v });
                    }
                    analyzed += 1;
                } else if is_ignored_non_numeric_cell(cell) {
                    ignored += 1;
                }
            }
            if analyzed == 0 {
                return Err(StatsError::EmptyInput);
            }
            let ignored_non_numeric = if ignored > 0 { vec![(ds.title.clone(), ignored)] } else { Vec::new() };
            Ok(ExactBinomialExtraction {
                successes: k,
                total: analyzed as u64,
                accounting: unpaired_observation_accounting(analyzed, ignored, excluded),
                from_contingency: false,
                ignored_non_numeric,
            })
        }
        _ => Err(StatsError::IncompatibleTable { analysis: "exact binomial test", actual: sheet.archetype.kind() }),
    }
}

fn run_exact_binomial_analysis(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    cont_spec: &ContingencySpec,
    mut out: ResultSheet,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    let extracted = extract_exact_binomial_counts(sheet, spec)?;
    let (k, n) = (extracted.successes, extracted.total);
    out.observation_accounting = Some(extracted.accounting);
    let p0 = cont_spec.null_proportion.unwrap_or(0.5);
    let res = exact_binomial_test(k, n, p0, confidence)?;

    push_scalar(&mut out, "proportion", None, res.proportion);
    push_scalar(&mut out, "p_value", None, res.p_value_sterne);
    push_scalar(&mut out, "p_value_doubled_tail", None, res.p_value_doubled_tail);
    push_scalar(&mut out, "p_value_lower", None, res.p_value_lower);
    push_scalar(&mut out, "p_value_upper", None, res.p_value_upper);
    push_scalar(&mut out, "null_proportion", None, res.null_proportion);
    push_scalar(&mut out, "clopper_pearson_lower", None, res.clopper_pearson_ci.0);
    push_scalar(&mut out, "clopper_pearson_upper", None, res.clopper_pearson_ci.1);
    push_scalar(&mut out, "wilson_lower", None, res.wilson_ci.0);
    push_scalar(&mut out, "wilson_upper", None, res.wilson_ci.1);
    push_scalar(&mut out, "agresti_coull_lower", None, res.agresti_coull_ci.0);
    push_scalar(&mut out, "agresti_coull_upper", None, res.agresti_coull_ci.1);
    push_scalar(&mut out, "successes", None, res.successes as f64);
    push_scalar(&mut out, "total", None, res.total as f64);

    let alpha = confidence.alpha();
    out.tabs.push(
        TabBuilder::new("exact-binomial-main", "Exact binomial test", ResultTabKind::MainSummary)
            .headers([
                "Successes (k)",
                "Trials (n)",
                "Observed p",
                "Null p0",
                "Exact P (Sterne)",
                "Exact P (doubled tail)",
                "Lower P(X <= k)",
                "Upper P(X >= k)",
            ])
            .row(
                "Binomial proportion vs null",
                [
                    u64_count_cell(res.successes),
                    u64_count_cell(res.total),
                    num_cell(res.proportion),
                    num_cell(res.null_proportion),
                    p_cell_at_alpha(res.p_value_sterne, p_fmt, alpha),
                    p_cell_at_alpha(res.p_value_doubled_tail, p_fmt, alpha),
                    p_cell_at_alpha(res.p_value_lower, p_fmt, alpha),
                    p_cell_at_alpha(res.p_value_upper, p_fmt, alpha),
                ],
            )
            .build(),
    );

    let ci_row = |ci: (f64, f64)| [num_cell(res.proportion), ci_cell(ci.0, ci.1), num_cell(ci.0), num_cell(ci.1)];
    out.tabs.push(
        TabBuilder::new("exact-binomial-cis", "Binomial proportion confidence intervals", ResultTabKind::ParametersAndConfidenceIntervals)
            .headers([String::from("Observed p"), format!("{}% CI", confidence.percent()), String::from("Lower bound"), String::from("Upper bound")])
            .row("Clopper-Pearson (exact)", ci_row(res.clopper_pearson_ci))
            .row("Wilson score", ci_row(res.wilson_ci))
            .row("Agresti-Coull", ci_row(res.agresti_coull_ci))
            .build(),
    );

    let np0 = (n as f64) * p0;
    let nq0 = (n as f64) * (1.0 - p0);
    let min_expected = np0.min(nq0);
    out.tabs.push(
        KvTabBuilder::new("exact-binomial-diagnostics", "Binomial model diagnostics", ResultTabKind::Diagnostics, "Value")
            .num("Expected successes under H0 (n * p0)", np0)
            .num("Expected failures under H0 (n * (1 - p0))", nq0)
            .num("Minimum expected cell count min(n*p0, n*(1-p0))", min_expected)
            .build(),
    );

    out.checklist.push(checklist_item(
        "Exact discrete binomial enumeration",
        ChecklistStatus::Info,
        Some(format!("k = {k}, n = {n}, p0 = {}, min(np0, nq0) = {}", format_adaptive_scalar(p0, 4), format_adaptive_scalar(min_expected, 3))),
        if min_expected >= 5.0 {
            "Exact binomial probabilities were summed directly under Binomial(n, p0); normal-approximation conditions are also met."
        } else {
            "Small expected count min(np0, nq0) < 5 causes normal approximations to diverge from discrete binomial tails; exact binomial enumeration evaluates the discrete distribution directly."
        },
    ));
    append_excluded_cells_checklist(&mut out, extracted.accounting.excluded_cells, extracted.from_contingency);
    append_ignored_text_checklist_and_footnote(&mut out, "Exact binomial test", &extracted.ignored_non_numeric);

    Ok(out)
}

fn run_parts_of_whole_gof(
    pow: &curvebook_doc::PartsOfWholeTable,
    spec: &AnalysisSpec,
    cont_spec: &ContingencySpec,
    mut out: ResultSheet,
    confidence: ConfidenceLevel,
    p_fmt: PValueFormat,
) -> Result<ResultSheet, StatsError> {
    let series_idx = resolve_parts_of_whole_series_index(pow, &spec.selected_data_sets)?;
    let slices = pow.fractions_for_series(series_idx)?;
    let (excluded_cells, ignored_cells, ignored_non_numeric) = count_parts_of_whole_series_cells(pow, series_idx);
    let k = slices.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "parts-of-whole goodness-of-fit", required: 2, actual: k });
    }
    let mut total_u64 = 0_u64;
    for slice in &slices {
        let count = validate_integer_count(slice.value, "goodness_of_fit_count")?;
        total_u64 = total_u64.checked_add(count).ok_or(StatsError::InvalidParameter { name: "goodness_of_fit_total", value: f64::INFINITY })?;
    }
    if total_u64 == 0 {
        return Err(StatsError::EmptyInput);
    }
    let total = total_u64 as f64;

    let (proportions, is_custom) = if let Some(weights) = &cont_spec.expected_proportions {
        if weights.len() != k {
            return Err(StatsError::DimensionMismatch { expected: k, actual: weights.len() });
        }
        if let Some(&bad) = weights.iter().find(|&&w| !w.is_finite() || w < 0.0) {
            return Err(StatsError::InvalidParameter { name: "expected_proportions", value: bad });
        }
        let sum: f64 = weights.iter().sum();
        if !sum.is_finite() || sum <= 0.0 {
            return Err(StatsError::InvalidParameter { name: "expected_proportions_sum", value: sum });
        }
        (weights.iter().map(|&w| w / sum).collect::<Vec<_>>(), true)
    } else {
        (vec![1.0 / (k as f64); k], false)
    };

    let mut chi2 = 0.0_f64;
    let mut g2 = 0.0_f64;
    let mut active_categories = 0_usize;
    let mut min_expected = f64::INFINITY;
    let mut lt5_count = 0_usize;
    let mut cat_tab =
        TabBuilder::new("parts-gof-categories", "Category observed vs expected proportions", ResultTabKind::ParametersAndConfidenceIntervals)
            .headers(["Observed", "Observed proportion", "Expected proportion", "Expected count", "Pearson residual"]);

    for (idx, (slice, &p_exp)) in slices.iter().zip(proportions.iter()).enumerate() {
        let obs = slice.value;
        let exp = total * p_exp;
        if exp <= 0.0 && obs > 0.0 {
            return Err(StatsError::InvalidParameter { name: "expected_proportions_zero_for_nonzero_observed", value: obs });
        }
        let pearson_resid = if exp > 0.0 {
            active_categories += 1;
            min_expected = min_expected.min(exp);
            if exp < 5.0 {
                lt5_count += 1;
            }
            let diff = obs - exp;
            chi2 += (diff * diff) / exp;
            if obs > 0.0 {
                g2 += 2.0 * obs * (obs / exp).ln();
            }
            diff / exp.sqrt()
        } else {
            0.0
        };
        let label = if slice.label.trim().is_empty() { format!("Category {}", idx + 1) } else { slice.label.clone() };
        cat_tab.push_row(label, [num_cell(obs), num_cell(obs / total), num_cell(p_exp), num_cell(exp), num_cell(pearson_resid)]);
    }

    if active_categories < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "parts-of-whole goodness-of-fit", required: 2, actual: active_categories });
    }
    let is_g2 = matches!(cont_spec.method, ContingencyMethod::LikelihoodRatioG2);
    let chi2 = if chi2 <= 0.0 { 0.0 } else { chi2 };
    let g2 = if g2 <= 0.0 { 0.0 } else { g2 };
    let df = (active_categories - 1) as f64;
    let p_val = chi2_sf(chi2, df)?;
    let g2_p = chi2_sf(g2, df)?;
    push_scalar(&mut out, "Goodness-of-fit chi-square", None, chi2);
    push_scalar(&mut out, "Likelihood-ratio G-squared", None, g2);
    push_scalar(&mut out, "P value", None, if is_g2 { g2_p } else { p_val });
    push_scalar(&mut out, "Chi-square P value", None, p_val);
    push_scalar(&mut out, "G-squared P value", None, g2_p);

    let title = match (is_g2, is_custom) {
        (true, true) => "Likelihood-ratio G2 goodness of fit (custom expected proportions)",
        (true, false) => "Likelihood-ratio G2 goodness of fit (uniform expected)",
        (false, true) => "Chi-square goodness of fit (custom expected proportions)",
        (false, false) => "Chi-square goodness of fit (uniform expected)",
    };
    let alpha = confidence.alpha();
    let (chi2_row, g2_row) =
        ([num_cell(chi2), num_cell(df), p_cell_at_alpha(p_val, p_fmt, alpha)], [num_cell(g2), num_cell(df), p_cell_at_alpha(g2_p, p_fmt, alpha)]);
    let gof_tab = TabBuilder::new("parts-gof", title, ResultTabKind::MainSummary).headers(["Statistic", "df", "P value"]);
    let gof_tab = if is_g2 {
        gof_tab.row("Likelihood-ratio G2", g2_row).row("Pearson chi-square", chi2_row)
    } else {
        gof_tab.row("Pearson chi-square", chi2_row).row("Likelihood-ratio G2", g2_row)
    };
    out.tabs.extend([gof_tab.build(), cat_tab.build()]);

    let expected_ok = min_expected >= 5.0 || (active_categories > 2 && (lt5_count as f64) / (active_categories as f64) <= 0.2 && min_expected >= 1.0);
    out.checklist.push(checklist_item(
        "Minimum expected category count",
        if expected_ok { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("min E = {}, {lt5_count}/{active_categories} categories < 5", format_adaptive_scalar(min_expected, 3))),
        if expected_ok {
            "Expected category counts satisfy guidelines for asymptotic chi-square goodness-of-fit approximation."
        } else {
            "Small expected category counts (< 5) reduce asymptotic accuracy of Pearson chi-square and G2 tests."
        },
    ));
    out.observation_accounting = Some(unpaired_observation_accounting(k, ignored_cells, excluded_cells));
    append_excluded_cells_checklist(&mut out, excluded_cells, false);
    append_ignored_text_checklist_and_footnote(&mut out, "Goodness-of-fit test", &ignored_non_numeric);

    Ok(out)
}
