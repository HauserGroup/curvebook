//! `ResultSheet` builders for two-group comparisons, Bland–Altman method comparison, and
//! multiple row-wise *t*-tests.
//!
//! # References
//!
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall. Ch. 7–9.
//! - Student (1908). The probable error of a mean. *Biometrika* 6(1):1–25. doi:10.1093/biomet/6.1.1
//! - Welch, B. L. (1947). The generalization of 'Student's' problem when several different population
//!   variances are involved. *Biometrika* 34(1–2):28–35. doi:10.1093/biomet/34.1-2.28
//! - Wilcoxon, F. (1945). Individual comparisons by ranking methods. *Biometrics Bulletin* 1(6):80–83.
//!   doi:10.2307/3001968
//! - Mann, H. B., & Whitney, D. R. (1947). On a test of whether one of two random variables is
//!   stochastically larger than the other. *Annals of Mathematical Statistics* 18(1):50–60.
//!   doi:10.1214/aoms/1177730491
//! - Brunner, E., & Munzel, U. (2000). The nonparametric Behrens-Fisher problem: Asymptotic theory
//!   and a small-sample approximation. *Biometrical Journal* 42(1):17–25.
//!   doi:10.1002/(SICI)1521-4036(200001)42:1<17::AID-BIMJ17>3.0.CO;2-U
//! - Neubert, K., & Brunner, E. (2007). A studentized permutation test for the non-parametric
//!   Behrens-Fisher problem. *Computational Statistics & Data Analysis* 51(10):5192–5204.
//!   doi:10.1016/j.csda.2006.08.024
//! - Pratt, J. W. (1959). Remarks on zeros and ties in the Wilcoxon signed rank procedures.
//!   *Journal of the American Statistical Association* 54(287):655–667. doi:10.1080/01621459.1959.10501526
//! - Bland, J. M., & Altman, D. G. (1986). Statistical methods for assessing agreement between two
//!   methods of clinical measurement. *Lancet* 327(8476):307–310. doi:10.1016/S0140-6736(86)90837-8
//! - Bland, J. M., & Altman, D. G. (1999). Measuring agreement in method comparison studies.
//!   *Statistical Methods in Medical Research* 8(2):135–160. doi:10.1177/096228029900800204
//! - Schuirmann, D. J. (1987). A comparison of the Two One-Sided Tests Procedure and the Power
//!   Approach for assessing the equivalence of average bioavailability. *Journal of Pharmacokinetics
//!   and Biopharmaceutics* 15(6):657–680. doi:10.1007/BF01068419
//! - Lakens, D. (2017). Equivalence tests: A practical primer for t tests, correlations, and
//!   meta-analyses. *Social Psychological and Personality Science* 8(4):355–362.
//!   doi:10.1177/1948550617697177
//! - Rouder, J. N., Speckman, P. L., Sun, D., Morey, R. D., & Iverson, G. (2009). Bayesian *t*
//!   tests for accepting and rejecting the null hypothesis. *Psychonomic Bulletin & Review*
//!   16(2):225–237. doi:10.3758/PBR.16.2.225
//! - Jeffreys, H. (1961). *Theory of Probability* (3rd ed.). Oxford University Press.
//! - Ly, A., Verhagen, J., & Wagenmakers, E.-J. (2016). Harold Jeffreys's default Bayes factor
//!   hypothesis tests: Explanation, extension, and application in psychology. *Journal of
//!   Mathematical Psychology* 72:19–32.

mod bland_altman;
mod extract;
mod one_sample;
mod populate;
mod populate_nonparametric;
mod tost;

pub use bland_altman::{run_bland_altman_analysis, run_multiple_row_t_tests_analysis};

use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::analysis::AlternativeHypothesis;
use curvebook_doc::{
    AnalysisKind, AnalysisSpec, BootstrapCiMethod, BootstrapCiSpec, ChecklistStatus, DataSheet, ObservationAccounting, PValueFormat,
    ResultBootstrapDistribution, ResultCell, ResultSheet, ResultTabKind, TableArchetype, TwoGroupMethod, TwoGroupSpec,
};
use curvebook_math::{ConfidenceLevel, SafeClamp};

use super::bayes::{
    JZS_DEFAULT_PRIOR_SCALE_R, JZS_ULTRAWIDE_PRIOR_SCALE_R, JZS_WIDE_PRIOR_SCALE_R, jzs_robustness_curve_partial, jzs_t_bayes_factor,
    two_group_method_supports_jzs_bayes_factor,
};
use super::nonparametric::{
    MannWhitneyPMethod, brunner_munzel_with_options, ks_two_sample, mann_whitney_u_with_alternative, paired_sign_test_with_alternative,
    wilcoxon_matched_pairs_with_alternative,
};
use super::parametric::{
    TostResult, UnpairedTResult, lognormal_unpaired_t_test_with_alternative, one_sample_t_test_from_summary_with_alternative,
    paired_t_test_with_alternative, ratio_paired_t_test_with_alternative, tost_from_one_sample_result, tost_from_paired_result,
    tost_from_unpaired_result, two_group_method_supports_bootstrap_ci, two_group_method_supports_tost, unpaired_t_test_from_summary_with_alternative,
    unpaired_t_test_with_alternative, welch_t_test_from_summary_with_alternative, welch_t_test_with_alternative,
};
use super::shift_function::doksum_shift_function_cancellable;
use super::yuen::{yuen_paired_test, yuen_unpaired_test};
use crate::CancellableStatsError;
use crate::bootstrap::{
    bootstrap_two_group_paired_with_distributions_cancellable, bootstrap_two_group_unpaired_with_distributions_cancellable, validate_bootstrap_spec,
};
use crate::column::{one_sample_t_test_with_alternative, summarize_pre_summarized_points};
use crate::common::{
    TabBuilder, append_ignored_text_checklist_and_footnote, append_listwise_filtered_checklist_and_footnote, append_uncheckable_assumptions,
    append_zero_variance_groups_warning, checklist_item, count_cell, detect_zero_variance_slices, detect_zero_variance_summaries,
    enforce_summary_mode_matrix, extract_numeric_columns, extract_paired_values_with_report, init_result_sheet, num_cell, opt_ci_cell, push_scalar,
    sanitize_result_sheet_floats, try_resolve_selected_indices, unpaired_observation_accounting,
};
use crate::error::StatsError;
use crate::lognormal::{lognormal_welch_t_test_with_alternative, one_sample_ratio_t_test_with_alternative, validate_and_ln_transform};

use extract::{
    MvPairedRunCtx, MvTwoGroupExtraction, extract_two_group_wide_columns, resolve_mv_one_sample_selection, resolve_mv_two_group_inputs,
    run_mv_paired_by_subject_comparison,
};
use one_sample::{
    run_multi_column_one_sample_ratio_t, run_multi_column_one_sample_t, run_multi_column_one_sample_wilcoxon,
    run_multi_column_presummarized_one_sample_t,
};
use populate::{
    append_paired_normality_checklist, append_unpaired_normality_checklist, append_yuen_bootstrap_tab, populate_one_sample_ratio_t_sheet,
    populate_one_sample_t_sheet_impl, populate_paired_t_sheet, populate_paired_yuen_sheet, populate_shift_function_sheet, populate_unpaired_t_sheet,
    populate_unpaired_t_sheet_impl, populate_unpaired_yuen_sheet,
};
use populate_nonparametric::{
    populate_brunner_munzel_sheet, populate_ks_sheet, populate_mann_whitney_sheet, populate_one_sample_w_sheet, populate_paired_sign_sheet,
    populate_wilcoxon_paired_sheet, resolve_brunner_munzel_p_method,
};
use tost::populate_tost_sheet;

#[derive(Clone, Copy)]
pub(super) struct GroupPairMeta<'a> {
    pub(super) idx_a: usize,
    pub(super) idx_b: usize,
    pub(super) lbl_a: &'a str,
    pub(super) lbl_b: &'a str,
}

#[derive(Clone, Copy)]
pub(super) struct SheetFormatCtx {
    pub(super) conf: ConfidenceLevel,
    pub(super) p_fmt: PValueFormat,
}

#[derive(Clone, Copy)]
pub(super) struct BootstrapRunCtx<'a> {
    pub(super) boot_spec: BootstrapCiSpec,
    pub(super) conf: ConfidenceLevel,
    pub(super) cancelled: Option<&'a AtomicBool>,
}

fn extract_pre_summarized_group(
    col_tab: &curvebook_doc::ColumnTable,
    col_idx: usize,
    conf: ConfidenceLevel,
) -> Result<(String, f64, f64, f64), StatsError> {
    let ds = col_tab.data_sets.get(col_idx).ok_or(StatsError::MissingColumn { index: col_idx })?;
    let mut pts = Vec::new();
    for r in 0..ds.row_count() {
        if let Some(pt) = col_tab.summarized_point(r, col_idx)? {
            pts.push(pt);
        }
    }
    if pts.is_empty() {
        return Err(StatsError::EmptyInput);
    }
    let pooled = summarize_pre_summarized_points(&ds.title, &pts, conf)?;
    if pooled.total_n < 2.0 {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        return Err(StatsError::InsufficientSampleSize {
            context: "pre-summarized t-test group",
            required: 2,
            actual: pooled.total_n.max(0.0) as usize,
        });
    }
    let sd = pooled.sd.ok_or(StatsError::InsufficientSampleSize { context: "pre-summarized t-test SD", required: 2, actual: 1 })?;
    Ok((pooled.label, pooled.mean, sd, pooled.total_n))
}

/// Execute [`TwoGroupSpec`] on a [`DataSheet`] and emit a complete [`ResultSheet`].
pub fn run_two_group_analysis(sheet: &DataSheet, spec: &AnalysisSpec, tg: &TwoGroupSpec) -> Result<ResultSheet, StatsError> {
    match run_two_group_analysis_cancellable(sheet, spec, tg, None) {
        Ok(res) => Ok(res),
        Err(CancellableStatsError::Stats(err)) => Err(err),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "cancelled" }),
    }
}

/// Execute [`TwoGroupSpec`] on a [`DataSheet`] with cooperative cancellation via `cancelled`.
pub fn run_two_group_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    if cancelled.is_some_and(|flag| flag.load(Ordering::Relaxed)) {
        return Err(CancellableStatsError::Cancelled);
    }
    let mut res = run_two_group_analysis_inner(sheet, spec, tg, cancelled)?;
    append_uncheckable_assumptions(&mut res.checklist, None);
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

fn validate_bayes_factor_spec(tg: &TwoGroupSpec) -> Result<Option<f64>, StatsError> {
    let Some(bf) = tg.bayes_factor else {
        return Ok(None);
    };
    if matches!(tg.method, TwoGroupMethod::WelchT | TwoGroupMethod::LognormalWelchT) {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_unsupported_for_welch_t", value: 0.0 });
    }
    if !two_group_method_supports_jzs_bayes_factor(tg.method) {
        return Err(StatsError::InvalidParameter { name: "bayes_factor_unsupported_for_nonparametric", value: 0.0 });
    }
    if !bf.prior_scale_r.is_finite() || bf.prior_scale_r <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "bayes_factor.prior_scale_r", value: bf.prior_scale_r });
    }
    Ok(Some(bf.prior_scale_r))
}

fn bayes_factor_cell(val: f64, log10_val: f64) -> ResultCell {
    if val.is_finite() {
        num_cell(val)
    } else if val.is_sign_positive() && log10_val.is_finite() {
        ResultCell::Text(format!("> 1e308 (10^{log10_val:.2})"))
    } else {
        ResultCell::Text(String::from("> 1e308"))
    }
}

fn append_tost_or_warn(res: &mut ResultSheet, header: &str, outcome: Result<TostResult, StatsError>, fmt: SheetFormatCtx) {
    match outcome {
        Ok(tost) => populate_tost_sheet(res, header, &tost, fmt),
        Err(err) => {
            if let Some(main_tab) = res.tabs.first_mut() {
                main_tab.footnotes.push(format!("TOST equivalence test unavailable: {err}"));
            }
            res.checklist.push(checklist_item(
                "TOST equivalence test",
                ChecklistStatus::Warn,
                Some(String::from("Unavailable")),
                format!("TOST equivalence test could not be computed ({err}); primary t-test results are preserved."),
            ));
        }
    }
}

fn append_jzs_bayes_factor_or_warn(res: &mut ResultSheet, t_stat: f64, effective_n: f64, df: f64, prior_scale_r: f64, two_tailed: bool) {
    if let Err(err) = append_jzs_bayes_factor_outputs(res, t_stat, effective_n, df, prior_scale_r, two_tailed) {
        if let Some(main_tab) = res.tabs.first_mut() {
            main_tab.footnotes.push(format!("JZS Bayes factor unavailable: {err}"));
        }
        res.checklist.push(checklist_item(
            "JZS Bayes factor",
            ChecklistStatus::Warn,
            Some(String::from("Unavailable")),
            format!("JZS Bayes factor could not be computed ({err}); primary t-test results are preserved."),
        ));
    }
}

fn append_jzs_bayes_factor_outputs(
    res: &mut ResultSheet,
    t_stat: f64,
    effective_n: f64,
    df: f64,
    prior_scale_r: f64,
    two_tailed: bool,
) -> Result<(), StatsError> {
    let bf = jzs_t_bayes_factor(t_stat, effective_n, df, prior_scale_r)?;

    if let Some(main_tab) = res.tabs.first_mut() {
        main_tab.row_labels.push(String::from("Bayes factor (BF10)"));
        main_tab.rows.push(vec![bayes_factor_cell(bf.bf10, bf.log10_bf10)]);
        main_tab.row_labels.push(String::from("Bayes factor (BF01)"));
        main_tab.rows.push(vec![bayes_factor_cell(bf.bf01, -bf.log10_bf10)]);
        main_tab.row_labels.push(String::from("log10(BF10)"));
        main_tab.rows.push(vec![num_cell(bf.log10_bf10)]);
        main_tab.row_labels.push(String::from("JZS Cauchy prior scale (r)"));
        main_tab.rows.push(vec![num_cell(bf.prior_scale_r)]);
        let sided_note = if two_tailed { "" } else { " Evaluated for the default two-sided alternative H1: delta != 0." };
        main_tab.footnotes.push(format!(
            "Default two-sided JZS Bayes factor (Rouder et al. 2009; Jeffreys 1961; Ly, Verhagen & Wagenmakers 2016) with Cauchy prior scale r = {:.4} on standardized effect size delta (N_eff = {:.4}, df = {:.4}).{sided_note}",
            bf.prior_scale_r, bf.effective_n, bf.df
        ));
        if !bf.bf10.is_finite() || !bf.bf01.is_finite() {
            main_tab.footnotes.push(format!(
                "BF10 or BF01 exceeds IEEE-754 double precision (~1.8e308); use the exact finite log10(BF10) = {:.4} (scalar `Log10BF10`).",
                bf.log10_bf10
            ));
        }
    }

    push_scalar(res, "Log10BF10", None, bf.log10_bf10);
    if bf.bf10.is_finite() {
        push_scalar(res, "BF10", None, bf.bf10);
    }
    if bf.bf01.is_finite() {
        push_scalar(res, "BF01", None, bf.bf01);
    }
    push_scalar(res, "BayesFactorPriorScaleR", None, bf.prior_scale_r);

    let curve = jzs_robustness_curve_partial(t_stat, effective_n, df, prior_scale_r, Some(bf))?;
    let mut rob_tab = TabBuilder::new("bayes-factor-robustness", "Bayes Factor Robustness (BF vs r)", ResultTabKind::CurveCoordinates).headers([
        "Prior scale (r)",
        "BF10",
        "BF01",
        "log10(BF10)",
    ]);
    let mut failed_points: Vec<String> = Vec::new();
    for entry in &curve {
        let r = entry.prior_scale_r;
        let tag = if (r - JZS_DEFAULT_PRIOR_SCALE_R).abs() <= 1e-9 {
            format!("r = {:.4} (medium)", r)
        } else if (r - JZS_WIDE_PRIOR_SCALE_R).abs() <= 1e-9 {
            format!("r = {:.4} (wide)", r)
        } else if (r - JZS_ULTRAWIDE_PRIOR_SCALE_R).abs() <= 1e-9 {
            format!("r = {:.4} (ultrawide)", r)
        } else {
            format!("r = {:.4}", r)
        };
        match &entry.result {
            Ok(pt) => {
                rob_tab.push_row(
                    tag,
                    vec![
                        num_cell(pt.prior_scale_r),
                        bayes_factor_cell(pt.bf10, pt.log10_bf10),
                        bayes_factor_cell(pt.bf01, -pt.log10_bf10),
                        num_cell(pt.log10_bf10),
                    ],
                );
            }
            Err(err) => {
                failed_points.push(format!("{tag}: {err}"));
                rob_tab.push_row(
                    tag,
                    vec![
                        num_cell(r),
                        ResultCell::Text(String::from("Unavailable")),
                        ResultCell::Text(String::from("Unavailable")),
                        ResultCell::Text(String::from("Unavailable")),
                    ],
                );
            }
        }
    }
    rob_tab.push_footnote(
        "Prior-sensitivity curve evaluating the two-sided JZS Bayes factor BF10 across Cauchy prior scales r from 0.1 to 2.0 (including standard presets sqrt(2)/2, 1.0, and sqrt(2)).",
    );
    if !failed_points.is_empty() {
        let joined = failed_points.join("; ");
        let msg = format!(
            "Selected-prior Bayes factor (r = {:.4}) succeeded, while {} sensitivity grid point(s) could not be evaluated: {joined}.",
            bf.prior_scale_r,
            failed_points.len()
        );
        rob_tab.push_footnote(msg.clone());
        if let Some(main_tab) = res.tabs.first_mut() {
            main_tab.footnotes.push(msg.clone());
        }
        res.checklist.push(checklist_item(
            "JZS Bayes factor sensitivity grid",
            ChecklistStatus::Warn,
            Some(format!("{} unavailable sensitivity point(s)", failed_points.len())),
            msg,
        ));
    }
    res.tabs.push(rob_tab.build());
    Ok(())
}

fn map_welch_zero_variance(err: StatsError, context: &'static str, lbl_a: &str, lbl_b: &str) -> StatsError {
    match err {
        StatsError::ZeroVariance { .. } => StatsError::ZeroVarianceGroups { context, groups: vec![lbl_a.to_owned(), lbl_b.to_owned()] },
        other => other,
    }
}

fn run_lognormal_welch_with_alternative(
    a: &[f64],
    b: &[f64],
    alternative: AlternativeHypothesis,
    conf: ConfidenceLevel,
) -> Result<UnpairedTResult, StatsError> {
    lognormal_welch_t_test_with_alternative(a, b, alternative, conf)
}

fn run_pre_summarized_two_group(
    col_tab: &curvebook_doc::ColumnTable,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    alternative: AlternativeHypothesis,
    bf_prior_r: Option<f64>,
    fmt: SheetFormatCtx,
    res: &mut ResultSheet,
) -> Result<(), CancellableStatsError> {
    let conf = fmt.conf;
    let is_two_sided = matches!(alternative, AlternativeHypothesis::TwoSided);
    match tg.method {
        TwoGroupMethod::OneSampleT { hypothetical } => {
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, col_tab.data_sets.len())?;
            if !spec.selected_data_sets.is_empty() && indices.len() >= 2 {
                let mut groups = Vec::with_capacity(indices.len());
                for &idx in &indices {
                    let (label, mean, sd, n) = extract_pre_summarized_group(col_tab, idx, conf)?;
                    groups.push((idx, label, mean, sd, n));
                }
                run_multi_column_presummarized_one_sample_t(res, &groups, hypothetical, tg, alternative, bf_prior_r, fmt)?;
                return Ok(());
            }
            let &first_idx = indices.first().ok_or(StatsError::EmptyInput)?;
            let (label, mean, sd, n) = extract_pre_summarized_group(col_tab, first_idx, conf)?;
            let out = one_sample_t_test_from_summary_with_alternative(mean, sd, n, hypothetical, alternative, conf)?;
            populate_one_sample_t_sheet_impl(res, &label, None, &out, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(res, &label, tost_from_one_sample_result(&out, eq.clone(), conf), fmt);
            }
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(res, out.t_statistic, n, out.df, r, is_two_sided);
            }
            Ok(())
        }
        TwoGroupMethod::UnpairedT | TwoGroupMethod::WelchT => {
            let indices = try_resolve_selected_indices(&spec.selected_data_sets, col_tab.data_sets.len())?;
            if !spec.selected_data_sets.is_empty() && indices.len() != 2 {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: indices.len() as f64 }.into());
            }
            if indices.len() < 2 {
                return Err(StatsError::InsufficientSampleSize { context: "two-group comparison columns", required: 2, actual: indices.len() }.into());
            }
            let (idx_a, idx_b) = if tg.effective_difference_direction().is_reversed() { (indices[1], indices[0]) } else { (indices[0], indices[1]) };
            let (lbl_a, mean_a, sd_a, n_a) = extract_pre_summarized_group(col_tab, idx_a, conf)?;
            let (lbl_b, mean_b, sd_b, n_b) = extract_pre_summarized_group(col_tab, idx_b, conf)?;
            let is_welch = matches!(tg.method, TwoGroupMethod::WelchT);
            let out = if is_welch {
                welch_t_test_from_summary_with_alternative((mean_a, sd_a, n_a), (mean_b, sd_b, n_b), alternative, conf)
                    .map_err(|e| map_welch_zero_variance(e, "Welch's t test", &lbl_a, &lbl_b))?
            } else {
                unpaired_t_test_from_summary_with_alternative((mean_a, sd_a, n_a), (mean_b, sd_b, n_b), alternative, conf)?
            };
            let pair = GroupPairMeta { idx_a, idx_b, lbl_a: &lbl_a, lbl_b: &lbl_b };
            populate_unpaired_t_sheet_impl(res, pair, &out, tg.compute_effect_sizes, fmt, false);
            let zero_var = detect_zero_variance_summaries([(lbl_a.as_str(), n_a, mean_a, sd_a), (lbl_b.as_str(), n_b, mean_b, sd_b)]);
            append_zero_variance_groups_warning(&mut res.checklist, &zero_var);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(res, &format!("{lbl_a} vs. {lbl_b}"), tost_from_unpaired_result(&out, is_welch, eq.clone(), conf), fmt);
            }
            if let Some(r) = bf_prior_r {
                let n_eff = (n_a * n_b) / (n_a + n_b);
                append_jzs_bayes_factor_or_warn(res, out.t_statistic, n_eff, out.df, r, is_two_sided);
            }
            Ok(())
        }
        _ => Err(StatsError::RequiresRawReplicates.into()),
    }
}

fn two_group_residual_definition(method: TwoGroupMethod) -> Option<(curvebook_doc::ResidualKind, &'static str)> {
    match method {
        TwoGroupMethod::UnpairedT => Some((curvebook_doc::ResidualKind::PooledRaw, "Unpaired Student's t-test")),
        TwoGroupMethod::WelchT => Some((curvebook_doc::ResidualKind::GroupStandardized, "Welch unequal-variance t-test")),
        TwoGroupMethod::LognormalUnpairedT => Some((curvebook_doc::ResidualKind::PooledLog, "Lognormal unpaired t-test")),
        TwoGroupMethod::LognormalWelchT => Some((curvebook_doc::ResidualKind::LogGroupStandardized, "Lognormal Welch t-test")),
        TwoGroupMethod::PairedT => Some((curvebook_doc::ResidualKind::PairedCenteredDifference, "Paired t-test")),
        TwoGroupMethod::RatioPairedT => Some((curvebook_doc::ResidualKind::PairedCenteredLogDifference, "Ratio paired t-test")),
        _ => None,
    }
}

fn validate_two_group_options(sheet: &DataSheet, tg: &TwoGroupSpec) -> Result<Option<f64>, StatsError> {
    if let Some(ref eq) = tg.equivalence {
        if !two_group_method_supports_tost(tg.method) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "TOST equivalence testing is supported for UnpairedT, WelchT, PairedT, and OneSampleT",
            });
        }
        if !eq.lower.is_finite() || !eq.upper.is_finite() || eq.lower >= eq.upper {
            return Err(StatsError::InvalidParameter { name: "equivalence_bounds", value: eq.lower });
        }
    }
    if let Some(boot_spec) = tg.bootstrap_ci {
        validate_bootstrap_spec(boot_spec)?;
        if !two_group_method_supports_bootstrap_ci(tg.method) {
            return Err(StatsError::IncompatibleAnalysisSpec {
                expected: "bootstrap confidence intervals are supported only for two-group comparisons (not one-sample tests)",
            });
        }
        if sheet.archetype.primary_subcolumn_mode().is_some_and(curvebook_doc::SubcolumnMode::is_pre_summarized) {
            return Err(StatsError::RequiresRawReplicates);
        }
    }
    validate_bayes_factor_spec(tg)
}

fn run_two_group_analysis_inner(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    tg: &TwoGroupSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::TwoGroupComparison(tg.clone()))?;
    let bf_prior_r = validate_two_group_options(sheet, tg)?;
    let alternative = tg.effective_alternative();
    let is_two_sided = matches!(alternative, AlternativeHypothesis::TwoSided);
    let mut res = init_result_sheet(spec)?;
    let conf = spec.confidence_level;
    let p_fmt = spec.p_value_format;
    let fmt = SheetFormatCtx { conf, p_fmt };

    let res_kind = two_group_residual_definition(tg.method);
    if let Some((rk, lbl)) = res_kind {
        res.residual_definition = Some(curvebook_doc::ResidualDefinition::new(rk, lbl));
    }

    if let TableArchetype::Column(col_tab) = &sheet.archetype
        && col_tab.subcolumn_mode.is_pre_summarized()
    {
        if let Some((rk, lbl)) = res_kind {
            res.checklist.push(curvebook_stats_core::residuals::build_residual_normality_checklist(
                &curvebook_stats_core::residuals::ModelResiduals::omitted(rk, lbl, curvebook_stats_core::residuals::SUMMARY_ONLY_RESIDUALS_REASON),
                conf.alpha(),
            ));
        }
        run_pre_summarized_two_group(col_tab, spec, tg, alternative, bf_prior_r, fmt, &mut res)?;
        return Ok(res);
    }

    match tg.method {
        TwoGroupMethod::OneSampleT { hypothetical } => {
            let sel = resolve_mv_one_sample_selection(sheet, &spec.selected_data_sets, tg.mv_response_column)?;
            let cols = extract_numeric_columns(sheet, &sel)?;
            if cols.len() >= 2 {
                run_multi_column_one_sample_t(&mut res, &cols, hypothetical, tg, alternative, bf_prior_r, fmt)?;
                return Ok(res);
            }
            let first = cols.first().ok_or(StatsError::EmptyInput)?;
            let out = one_sample_t_test_with_alternative(&first.values, hypothetical, alternative, conf)?;
            populate_one_sample_t_sheet_impl(&mut res, &first.label, Some(&first.values), &out, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(&mut res, &first.label, tost_from_one_sample_result(&out, eq.clone(), conf), fmt);
            }
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, out.n as f64, out.df, r, is_two_sided);
            }
            res.observation_accounting = Some(unpaired_observation_accounting(first.values.len(), first.non_numeric_count, first.excluded_count));
            if first.non_numeric_count > 0 {
                append_ignored_text_checklist_and_footnote(&mut res, "one-sample t test", &[(first.label.clone(), first.non_numeric_count)]);
            }
            return Ok(res);
        }
        TwoGroupMethod::OneSampleWilcoxon { hypothetical } => {
            let sel = resolve_mv_one_sample_selection(sheet, &spec.selected_data_sets, tg.mv_response_column)?;
            let cols = extract_numeric_columns(sheet, &sel)?;
            if cols.len() >= 2 {
                run_multi_column_one_sample_wilcoxon(&mut res, &cols, hypothetical, tg, alternative, fmt)?;
                return Ok(res);
            }
            let first = cols.first().ok_or(StatsError::EmptyInput)?;
            let out = crate::column::one_sample_wilcoxon_with_alternative(&first.values, hypothetical, alternative, conf)?;
            populate_one_sample_w_sheet(&mut res, &first.label, &out, fmt);
            res.observation_accounting = Some(unpaired_observation_accounting(first.values.len(), first.non_numeric_count, first.excluded_count));
            if first.non_numeric_count > 0 {
                append_ignored_text_checklist_and_footnote(&mut res, "one-sample Wilcoxon test", &[(first.label.clone(), first.non_numeric_count)]);
            }
            return Ok(res);
        }
        TwoGroupMethod::OneSampleRatioT { hypothetical } => {
            let sel = resolve_mv_one_sample_selection(sheet, &spec.selected_data_sets, tg.mv_response_column)?;
            let cols = extract_numeric_columns(sheet, &sel)?;
            if cols.len() >= 2 {
                run_multi_column_one_sample_ratio_t(&mut res, &cols, hypothetical, tg, alternative, bf_prior_r, fmt)?;
                return Ok(res);
            }
            let first = cols.first().ok_or(StatsError::EmptyInput)?;
            let out = one_sample_ratio_t_test_with_alternative(&first.values, hypothetical, alternative, conf)?;
            populate_one_sample_ratio_t_sheet(&mut res, &first.label, &first.values, &out, alternative, fmt);
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, out.n as f64, out.df, r, is_two_sided);
            }
            res.observation_accounting = Some(unpaired_observation_accounting(first.values.len(), first.non_numeric_count, first.excluded_count));
            if first.non_numeric_count > 0 {
                append_ignored_text_checklist_and_footnote(&mut res, "one-sample ratio t test", &[(first.label.clone(), first.non_numeric_count)]);
            }
            return Ok(res);
        }
        _ => {}
    }

    let is_lognormal = matches!(tg.method, TwoGroupMethod::RatioPairedT | TwoGroupMethod::LognormalUnpairedT | TwoGroupMethod::LognormalWelchT);

    if let Some(subject_col) = tg.subject_variable {
        let run_ctx = MvPairedRunCtx { alternative, conf, bf_prior_r, is_two_sided, fmt, cancelled };
        run_mv_paired_by_subject_comparison(&mut res, sheet, spec, tg, subject_col, run_ctx)?;
        return Ok(res);
    }

    if let Some(mv_in) = resolve_mv_two_group_inputs(sheet, spec, tg)? {
        let MvTwoGroupExtraction { mut group_a, mut group_b, skipped_missing, ignored_non_numeric, accounting } = mv_in;
        if tg.effective_difference_direction().is_reversed() {
            std::mem::swap(&mut group_a, &mut group_b);
        }
        let (lvl_a, lvl_b) = (group_a, group_b);
        if matches!(
            tg.method,
            TwoGroupMethod::PairedT
                | TwoGroupMethod::RatioPairedT
                | TwoGroupMethod::WilcoxonSignedRank
                | TwoGroupMethod::PairedSignTest
                | TwoGroupMethod::PairedYuenT
        ) {
            return Err(StatsError::InvalidParameter { name: "paired_method_on_mv_categorical_grouping", value: 0.0 }.into());
        }
        let pair = GroupPairMeta { idx_a: 0, idx_b: 1, lbl_a: &lvl_a.label, lbl_b: &lvl_b.label };
        match tg.method {
            TwoGroupMethod::UnpairedT => {
                let out = unpaired_t_test_with_alternative(&lvl_a.values, &lvl_b.values, alternative, conf)?;
                populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
                if let Some(ref eq) = tg.equivalence {
                    append_tost_or_warn(
                        &mut res,
                        &format!("{} vs. {}", lvl_a.label, lvl_b.label),
                        tost_from_unpaired_result(&out, false, eq.clone(), conf),
                        fmt,
                    );
                }
                if let Some(r) = bf_prior_r {
                    let n_eff = (out.n_a as f64 * out.n_b as f64) / (out.n_a as f64 + out.n_b as f64);
                    append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, n_eff, out.df, r, is_two_sided);
                }
                append_unpaired_normality_checklist(&mut res.checklist, &lvl_a.values, &lvl_b.values, false, false, conf.alpha());
            }
            TwoGroupMethod::WelchT => {
                let out = welch_t_test_with_alternative(&lvl_a.values, &lvl_b.values, alternative, conf)
                    .map_err(|e| map_welch_zero_variance(e, "Welch's t test", &lvl_a.label, &lvl_b.label))?;
                populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
                if let Some(ref eq) = tg.equivalence {
                    append_tost_or_warn(
                        &mut res,
                        &format!("{} vs. {}", lvl_a.label, lvl_b.label),
                        tost_from_unpaired_result(&out, true, eq.clone(), conf),
                        fmt,
                    );
                }
                append_unpaired_normality_checklist(&mut res.checklist, &lvl_a.values, &lvl_b.values, false, true, conf.alpha());
            }
            TwoGroupMethod::LognormalUnpairedT => {
                let out = lognormal_unpaired_t_test_with_alternative(&lvl_a.values, &lvl_b.values, alternative, conf)?;
                populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
                if let Some(r) = bf_prior_r {
                    let n_eff = (out.n_a as f64 * out.n_b as f64) / (out.n_a as f64 + out.n_b as f64);
                    append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, n_eff, out.df, r, is_two_sided);
                }
                append_unpaired_normality_checklist(&mut res.checklist, &lvl_a.values, &lvl_b.values, true, false, conf.alpha());
            }
            TwoGroupMethod::MannWhitneyU => {
                let out = mann_whitney_u_with_alternative(&lvl_a.values, &lvl_b.values, alternative, conf, MannWhitneyPMethod::Auto)?;
                populate_mann_whitney_sheet(&mut res, pair, &out, fmt);
            }
            TwoGroupMethod::BrunnerMunzel => {
                let p_method = resolve_brunner_munzel_p_method(tg);
                let out = brunner_munzel_with_options(&lvl_a.values, &lvl_b.values, alternative, conf, p_method, cancelled)?;
                populate_brunner_munzel_sheet(&mut res, pair, &out, fmt);
            }
            TwoGroupMethod::KolmogorovSmirnov => {
                let out = ks_two_sample(&lvl_a.values, &lvl_b.values)?;
                populate_ks_sheet(&mut res, pair, &out, fmt);
            }
            TwoGroupMethod::LognormalWelchT => {
                let out = run_lognormal_welch_with_alternative(&lvl_a.values, &lvl_b.values, alternative, conf)
                    .map_err(|e| map_welch_zero_variance(e, "Lognormal Welch's t test", &lvl_a.label, &lvl_b.label))?;
                populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
                append_unpaired_normality_checklist(&mut res.checklist, &lvl_a.values, &lvl_b.values, true, true, conf.alpha());
            }
            TwoGroupMethod::ShiftFunction => {
                let boot_spec = tg.bootstrap_ci.unwrap_or_default();
                let out = doksum_shift_function_cancellable(&lvl_a.values, &lvl_b.values, conf, boot_spec, cancelled)?;
                populate_shift_function_sheet(&mut res, pair, &out, conf);
            }
            TwoGroupMethod::YuenT => {
                let out = yuen_unpaired_test(&lvl_a.values, &lvl_b.values, tg.trim_proportion, alternative, conf)?;
                populate_unpaired_yuen_sheet(&mut res, pair, &out, fmt);
            }
            TwoGroupMethod::PairedT
            | TwoGroupMethod::RatioPairedT
            | TwoGroupMethod::WilcoxonSignedRank
            | TwoGroupMethod::PairedSignTest
            | TwoGroupMethod::PairedYuenT
            | TwoGroupMethod::OneSampleT { .. }
            | TwoGroupMethod::OneSampleWilcoxon { .. }
            | TwoGroupMethod::OneSampleRatioT { .. } => {}
        }
        res.observation_accounting = Some(accounting);
        let zero_var =
            detect_zero_variance_slices([(lvl_a.label.as_str(), lvl_a.values.as_slice()), (lvl_b.label.as_str(), lvl_b.values.as_slice())]);
        append_zero_variance_groups_warning(&mut res.checklist, &zero_var);
        append_listwise_filtered_checklist_and_footnote(&mut res, "Two-group comparison", skipped_missing, lvl_a.values.len() + lvl_b.values.len());
        append_ignored_text_checklist_and_footnote(&mut res, "two-group comparison", &ignored_non_numeric);
        if tg.method != TwoGroupMethod::ShiftFunction
            && let Some(boot_spec) = tg.bootstrap_ci
        {
            append_selected_two_group_bootstrap_tab(
                &mut res,
                pair,
                (&lvl_a.values, &lvl_b.values),
                false,
                is_lognormal,
                tg,
                BootstrapRunCtx { boot_spec, conf, cancelled },
            )?;
        }
        return Ok(res);
    }

    let cols = extract_two_group_wide_columns(sheet, &spec.selected_data_sets)?;
    if cols.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "two-group comparison columns", required: 2, actual: cols.len() }.into());
    }
    let (ca, cb) = if tg.effective_difference_direction().is_reversed() { (&cols[1], &cols[0]) } else { (&cols[0], &cols[1]) };
    let pair = GroupPairMeta { idx_a: ca.index, idx_b: cb.index, lbl_a: &ca.label, lbl_b: &cb.label };
    let unpaired_ignored = || -> Vec<(String, usize)> {
        [ca, cb].into_iter().filter(|c| c.non_numeric_count > 0).map(|c| (c.label.clone(), c.non_numeric_count)).collect()
    };
    let unpaired_accounting = || {
        unpaired_observation_accounting(
            ca.values.len().saturating_add(cb.values.len()),
            ca.non_numeric_count.saturating_add(cb.non_numeric_count),
            ca.excluded_count.saturating_add(cb.excluded_count),
        )
    };

    let mut paired_bootstrap_data: Option<(Vec<f64>, Vec<f64>)> = None;
    match tg.method {
        TwoGroupMethod::UnpairedT => {
            let out = unpaired_t_test_with_alternative(&ca.values, &cb.values, alternative, conf)?;
            populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(
                    &mut res,
                    &format!("{} vs. {}", ca.label, cb.label),
                    tost_from_unpaired_result(&out, false, eq.clone(), conf),
                    fmt,
                );
            }
            if let Some(r) = bf_prior_r {
                let n_eff = (out.n_a as f64 * out.n_b as f64) / (out.n_a as f64 + out.n_b as f64);
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, n_eff, out.df, r, is_two_sided);
            }
            append_unpaired_normality_checklist(&mut res.checklist, &ca.values, &cb.values, false, false, conf.alpha());
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "unpaired t test", &unpaired_ignored());
        }
        TwoGroupMethod::WelchT => {
            let out = welch_t_test_with_alternative(&ca.values, &cb.values, alternative, conf)
                .map_err(|e| map_welch_zero_variance(e, "Welch's t test", &ca.label, &cb.label))?;
            populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(
                    &mut res,
                    &format!("{} vs. {}", ca.label, cb.label),
                    tost_from_unpaired_result(&out, true, eq.clone(), conf),
                    fmt,
                );
            }
            append_unpaired_normality_checklist(&mut res.checklist, &ca.values, &cb.values, false, true, conf.alpha());
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Welch t test", &unpaired_ignored());
        }
        TwoGroupMethod::LognormalUnpairedT => {
            let out = lognormal_unpaired_t_test_with_alternative(&ca.values, &cb.values, alternative, conf)?;
            populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(r) = bf_prior_r {
                let n_eff = (out.n_a as f64 * out.n_b as f64) / (out.n_a as f64 + out.n_b as f64);
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, n_eff, out.df, r, is_two_sided);
            }
            append_unpaired_normality_checklist(&mut res.checklist, &ca.values, &cb.values, true, false, conf.alpha());
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "lognormal unpaired t test", &unpaired_ignored());
        }
        TwoGroupMethod::PairedT => {
            let report = extract_paired_values_with_report(sheet, ca.index, cb.index)?;
            let out = paired_t_test_with_alternative(&report.xs, &report.ys, alternative, conf)?;
            populate_paired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(ref eq) = tg.equivalence {
                append_tost_or_warn(&mut res, &format!("{} vs. {}", ca.label, cb.label), tost_from_paired_result(&out, eq.clone(), conf), fmt);
            }
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, out.n_pairs as f64, out.df, r, is_two_sided);
            }
            append_paired_normality_checklist(&mut res.checklist, &report.xs, &report.ys, false, conf.alpha());
            report_paired_extraction(&mut res, "Paired t test", &ca.label, &cb.label, &report);
            paired_bootstrap_data = Some((report.xs, report.ys));
        }
        TwoGroupMethod::RatioPairedT => {
            let report = extract_paired_values_with_report(sheet, ca.index, cb.index)?;
            let out = ratio_paired_t_test_with_alternative(&report.xs, &report.ys, alternative, conf)?;
            populate_paired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            if let Some(r) = bf_prior_r {
                append_jzs_bayes_factor_or_warn(&mut res, out.t_statistic, out.n_pairs as f64, out.df, r, is_two_sided);
            }
            append_paired_normality_checklist(&mut res.checklist, &report.xs, &report.ys, true, conf.alpha());
            report_paired_extraction(&mut res, "Ratio paired t test", &ca.label, &cb.label, &report);
            paired_bootstrap_data = Some((report.xs, report.ys));
        }
        TwoGroupMethod::MannWhitneyU => {
            let out = mann_whitney_u_with_alternative(&ca.values, &cb.values, alternative, conf, MannWhitneyPMethod::Auto)?;
            populate_mann_whitney_sheet(&mut res, pair, &out, fmt);
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Mann-Whitney test", &unpaired_ignored());
        }
        TwoGroupMethod::BrunnerMunzel => {
            let p_method = resolve_brunner_munzel_p_method(tg);
            let out = brunner_munzel_with_options(&ca.values, &cb.values, alternative, conf, p_method, cancelled)?;
            populate_brunner_munzel_sheet(&mut res, pair, &out, fmt);
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Brunner-Munzel test", &unpaired_ignored());
        }
        TwoGroupMethod::WilcoxonSignedRank => {
            let report = extract_paired_values_with_report(sheet, ca.index, cb.index)?;
            let out = wilcoxon_matched_pairs_with_alternative(&report.xs, &report.ys, alternative, conf, true)?;
            populate_wilcoxon_paired_sheet(&mut res, pair, &out, fmt);
            report_paired_extraction(&mut res, "Wilcoxon signed-rank test", &ca.label, &cb.label, &report);
            paired_bootstrap_data = Some((report.xs, report.ys));
        }
        TwoGroupMethod::PairedSignTest => {
            let report = extract_paired_values_with_report(sheet, ca.index, cb.index)?;
            let out = paired_sign_test_with_alternative(&report.xs, &report.ys, alternative, conf)?;
            populate_paired_sign_sheet(&mut res, pair, &out, fmt);
            report_paired_extraction(&mut res, "Paired sign test", &ca.label, &cb.label, &report);
            paired_bootstrap_data = Some((report.xs, report.ys));
        }
        TwoGroupMethod::KolmogorovSmirnov => {
            let out = ks_two_sample(&ca.values, &cb.values)?;
            populate_ks_sheet(&mut res, pair, &out, fmt);
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Kolmogorov-Smirnov test", &unpaired_ignored());
        }
        TwoGroupMethod::LognormalWelchT => {
            let out = run_lognormal_welch_with_alternative(&ca.values, &cb.values, alternative, conf)
                .map_err(|e| map_welch_zero_variance(e, "Lognormal Welch's t test", &ca.label, &cb.label))?;
            populate_unpaired_t_sheet(&mut res, pair, &out, tg.compute_effect_sizes, fmt);
            append_unpaired_normality_checklist(&mut res.checklist, &ca.values, &cb.values, true, true, conf.alpha());
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "lognormal Welch t test", &unpaired_ignored());
        }
        TwoGroupMethod::ShiftFunction => {
            let boot_spec = tg.bootstrap_ci.unwrap_or_default();
            let out = doksum_shift_function_cancellable(&ca.values, &cb.values, conf, boot_spec, cancelled)?;
            populate_shift_function_sheet(&mut res, pair, &out, conf);
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Doksum shift function", &unpaired_ignored());
        }
        TwoGroupMethod::YuenT => {
            let out = yuen_unpaired_test(&ca.values, &cb.values, tg.trim_proportion, alternative, conf)?;
            populate_unpaired_yuen_sheet(&mut res, pair, &out, fmt);
            res.observation_accounting = Some(unpaired_accounting());
            append_ignored_text_checklist_and_footnote(&mut res, "Yuen's trimmed-mean t test", &unpaired_ignored());
        }
        TwoGroupMethod::PairedYuenT => {
            let report = extract_paired_values_with_report(sheet, ca.index, cb.index)?;
            let out = yuen_paired_test(&report.xs, &report.ys, tg.trim_proportion, tg.paired_trimmed_estimand, alternative, conf)?;
            populate_paired_yuen_sheet(&mut res, pair, &out, fmt);
            report_paired_extraction(&mut res, "Paired Yuen trimmed-mean t test", &ca.label, &cb.label, &report);
            paired_bootstrap_data = Some((report.xs, report.ys));
        }
        TwoGroupMethod::OneSampleT { .. } | TwoGroupMethod::OneSampleWilcoxon { .. } | TwoGroupMethod::OneSampleRatioT { .. } => {}
    }
    let (analyzed_a, analyzed_b) = match &paired_bootstrap_data {
        Some((px, py)) => (px.as_slice(), py.as_slice()),
        None => (ca.values.as_slice(), cb.values.as_slice()),
    };
    let zero_var = detect_zero_variance_slices([(ca.label.as_str(), analyzed_a), (cb.label.as_str(), analyzed_b)]);
    append_zero_variance_groups_warning(&mut res.checklist, &zero_var);
    if tg.method != TwoGroupMethod::ShiftFunction
        && let Some(boot_spec) = tg.bootstrap_ci
    {
        let (vals_a, vals_b, is_paired) = match &paired_bootstrap_data {
            Some((px, py)) => (px.as_slice(), py.as_slice(), true),
            None => (ca.values.as_slice(), cb.values.as_slice(), false),
        };
        append_selected_two_group_bootstrap_tab(
            &mut res,
            pair,
            (vals_a, vals_b),
            is_paired,
            is_lognormal,
            tg,
            BootstrapRunCtx { boot_spec, conf, cancelled },
        )?;
    }
    Ok(res)
}

fn append_selected_two_group_bootstrap_tab(
    res: &mut ResultSheet,
    pair: GroupPairMeta<'_>,
    (vals_a, vals_b): (&[f64], &[f64]),
    paired: bool,
    is_lognormal: bool,
    tg: &TwoGroupSpec,
    boot: BootstrapRunCtx<'_>,
) -> Result<(), CancellableStatsError> {
    match tg.method {
        TwoGroupMethod::YuenT => append_yuen_bootstrap_tab(res, pair, vals_a, vals_b, tg.trim_proportion, None, boot),
        TwoGroupMethod::PairedYuenT => {
            append_yuen_bootstrap_tab(res, pair, vals_a, vals_b, tg.trim_proportion, Some(tg.paired_trimmed_estimand), boot)
        }
        _ => append_two_group_bootstrap_tab(res, pair, vals_a, vals_b, paired, is_lognormal, boot),
    }
}

fn append_two_group_bootstrap_tab(
    res: &mut ResultSheet,
    pair: GroupPairMeta<'_>,
    vals_a: &[f64],
    vals_b: &[f64],
    paired: bool,
    is_lognormal: bool,
    boot: BootstrapRunCtx<'_>,
) -> Result<(), CancellableStatsError> {
    let BootstrapRunCtx { boot_spec, conf, cancelled } = boot;
    let (log_a, log_b);
    let (sample_a, sample_b) = if is_lognormal {
        let param_name = if paired { "ratio_paired_x" } else { "lognormal_x" };
        log_a = validate_and_ln_transform(vals_a, param_name)?;
        log_b = validate_and_ln_transform(vals_b, param_name)?;
        (log_a.as_slice(), log_b.as_slice())
    } else {
        (vals_a, vals_b)
    };
    let summary = if paired {
        bootstrap_two_group_paired_with_distributions_cancellable(sample_a, sample_b, conf, boot_spec, cancelled)?
    } else {
        bootstrap_two_group_unpaired_with_distributions_cancellable(sample_a, sample_b, conf, boot_spec, cancelled)?
    };
    let method_label = match boot_spec.method {
        BootstrapCiMethod::Bca => "BCa (bias-corrected and accelerated)",
        BootstrapCiMethod::Percentile => "Percentile",
    };
    let pct = conf.percent();
    let mut tab = TabBuilder::new("bootstrap-ci", "Bootstrap Confidence Intervals", ResultTabKind::ParametersAndConfidenceIntervals).headers([
        "Estimate",
        "Bootstrap SE",
        &format!("{pct}% Bootstrap CI"),
        "Method",
        "Resamples (B)",
        "Seed",
    ]);

    let scale_note = if is_lognormal { " on natural-logarithm-transformed observations (with back-transformed ratio intervals via exp)" } else { "" };
    let mut footnotes: Vec<String> = vec![format!(
        "Nonparametric bootstrap CIs for {} vs. {}{} ({}, B = {}, seed = {}; Efron 1987; Efron & Tibshirani 1993).",
        pair.lbl_a, pair.lbl_b, scale_note, method_label, boot_spec.resamples, boot_spec.seed
    )];

    fn push_dist_record(res: &mut ResultSheet, metric: &str, dist: &crate::bootstrap::BootstrapDistributionResult, is_exp_ratio: bool) {
        let (est, lo, hi, bootstrap_se) = if is_exp_ratio {
            let est = dist.ci.estimate.exp();
            // First-order delta-method ratio-scale SE: SE(exp(theta_hat)) = exp(theta_hat) * SE(theta_hat).
            (est, dist.ci.lower.exp(), dist.ci.upper.exp(), est * dist.ci.bootstrap_se)
        } else {
            (dist.ci.estimate, dist.ci.lower, dist.ci.upper, dist.ci.bootstrap_se)
        };
        if !est.is_finite() || !lo.is_finite() || !hi.is_finite() || !bootstrap_se.is_finite() || bootstrap_se < 0.0 {
            return;
        }
        let Some(ref density) = dist.density else {
            return;
        };
        let (smin, smax) =
            if is_exp_ratio { (density.support_min.exp(), density.support_max.exp()) } else { (density.support_min, density.support_max) };
        if !smin.is_finite() || !smax.is_finite() || smax < smin {
            return;
        }
        let pts: Vec<(f64, f64)> = if is_exp_ratio {
            // Change-of-variables Jacobian for Y = exp(X): f_Y(y) = f_X(ln y) / y.
            // Scaling by exp(ci.estimate) keeps exp(ci.estimate - x) well-conditioned before peak renormalization.
            let mut raw = Vec::with_capacity(density.points.len());
            let mut max_d = 0.0_f64;
            for &(x, d) in &density.points {
                let tx = x.exp();
                let dy = d * (dist.ci.estimate - x).exp();
                if tx.is_finite() && tx > 0.0 && dy.is_finite() && dy >= 0.0 {
                    if dy > max_d {
                        max_d = dy;
                    }
                    raw.push((tx, dy));
                }
            }
            if !max_d.is_finite() || max_d <= 0.0 {
                return;
            }
            raw.into_iter().map(|(tx, dy)| (tx, (dy / max_d).clamp_or_lo(0.0, 1.0))).collect()
        } else {
            density.points.iter().filter_map(|&(x, d)| (x.is_finite() && d.is_finite()).then_some((x, d))).collect()
        };
        if pts.len() < 2 {
            return;
        }
        res.bootstrap_distributions.push(ResultBootstrapDistribution {
            metric: String::from(metric),
            estimate: est,
            lower: lo,
            upper: hi,
            bootstrap_se,
            confidence_percent: dist.ci.confidence_percent,
            resamples: dist.ci.resamples,
            seed: dist.ci.seed,
            method: dist.ci.method,
            density_points: pts,
            support_min: smin,
            support_max: smax,
        });
    }

    struct BootstrapMetricRow<'a> {
        label: &'a str,
        scalar_prefix: &'a str,
        metric_key: &'a str,
        outcome: &'a Result<crate::bootstrap::BootstrapDistributionResult, StatsError>,
    }

    fn push_metric(
        tab: &mut TabBuilder,
        res: &mut ResultSheet,
        footnotes: &mut Vec<String>,
        method_label: &str,
        boot_spec: BootstrapCiSpec,
        row: BootstrapMetricRow<'_>,
    ) {
        let BootstrapMetricRow { label, scalar_prefix, metric_key, outcome } = row;
        let resamples = boot_spec.resamples;
        let seed = boot_spec.seed;
        match outcome {
            Ok(dist) => {
                let ci = &dist.ci;
                tab.push_row(
                    label,
                    [
                        num_cell(ci.estimate),
                        num_cell(ci.bootstrap_se),
                        opt_ci_cell(Some((ci.lower, ci.upper))),
                        ResultCell::Text(String::from(method_label)),
                        count_cell(ci.resamples as usize),
                        ResultCell::Text(ci.seed.to_string()),
                    ],
                );
                push_scalar(res, format!("{scalar_prefix}Lower"), None, ci.lower);
                push_scalar(res, format!("{scalar_prefix}Upper"), None, ci.upper);
                push_scalar(res, format!("{scalar_prefix}Se"), None, ci.bootstrap_se);
                push_dist_record(res, metric_key, dist, false);
                if ci.dropped_resamples > 0 {
                    footnotes.push(format!("{label}: {} degenerate resample(s) out of {} were omitted.", ci.dropped_resamples, ci.resamples));
                }
            }
            Err(reason) => {
                tab.push_row(
                    label,
                    [
                        ResultCell::Empty,
                        ResultCell::Empty,
                        ResultCell::Text(format!("N/A ({reason})")),
                        ResultCell::Text(String::from(method_label)),
                        count_cell(resamples as usize),
                        ResultCell::Text(seed.to_string()),
                    ],
                );
                footnotes.push(format!("{label}: {reason}"));
            }
        }
    }

    let mean_label = match (paired, is_lognormal) {
        (true, true) => "Mean of ln ratios (ln(A / B))",
        (false, true) => "Difference of ln means (ln A - ln B)",
        (true, false) => "Mean of paired differences (A - B)",
        (false, false) => "Mean difference (A - B)",
    };
    let median_label = match (paired, is_lognormal) {
        (true, true) => "Median of ln ratios (ln(A / B))",
        (false, true) => "Median difference (ln scale)",
        (true, false) => "Median of paired differences (A - B)",
        (false, false) => "Median difference (A - B)",
    };
    let hedges_label = match (paired, is_lognormal) {
        (true, true) => "Hedges' gz (ln scale)",
        (false, true) => "Hedges' g (ln scale)",
        (true, false) => "Hedges' gz",
        (false, false) => "Hedges' g",
    };

    push_metric(
        &mut tab,
        res,
        &mut footnotes,
        method_label,
        boot_spec,
        BootstrapMetricRow { label: mean_label, scalar_prefix: "BootstrapMeanDiff", metric_key: "mean_diff", outcome: &summary.mean_difference },
    );
    if is_lognormal && let Ok(ref dist) = summary.mean_difference {
        let ci = dist.ci;
        let ratio_est = ci.estimate.exp();
        let ratio_lo = ci.lower.exp();
        let ratio_hi = ci.upper.exp();
        if ratio_est.is_finite() && ratio_lo.is_finite() && ratio_hi.is_finite() {
            let ratio_label = if paired { "Geometric mean of ratios (A / B)" } else { "Geometric mean ratio (A / B)" };
            tab.push_row(
                ratio_label,
                [
                    num_cell(ratio_est),
                    ResultCell::Empty,
                    opt_ci_cell(Some((ratio_lo, ratio_hi))),
                    ResultCell::Text(String::from(method_label)),
                    count_cell(ci.resamples as usize),
                    ResultCell::Text(ci.seed.to_string()),
                ],
            );
            push_scalar(res, "BootstrapGeometricMeanRatioLower", None, ratio_lo);
            push_scalar(res, "BootstrapGeometricMeanRatioUpper", None, ratio_hi);
            push_dist_record(res, "geom_ratio", dist, true);
        }
    }
    push_metric(
        &mut tab,
        res,
        &mut footnotes,
        method_label,
        boot_spec,
        BootstrapMetricRow {
            label: median_label,
            scalar_prefix: "BootstrapMedianDiff",
            metric_key: "median_diff",
            outcome: &summary.median_difference,
        },
    );
    if is_lognormal && let Ok(ref dist) = summary.median_difference {
        let ci = dist.ci;
        let ratio_est = ci.estimate.exp();
        let ratio_lo = ci.lower.exp();
        let ratio_hi = ci.upper.exp();
        if ratio_est.is_finite() && ratio_lo.is_finite() && ratio_hi.is_finite() {
            let ratio_label = if paired { "Median of ratios (A / B)" } else { "Ratio of geometric medians (exp(diff of ln medians))" };
            tab.push_row(
                ratio_label,
                [
                    num_cell(ratio_est),
                    ResultCell::Empty,
                    opt_ci_cell(Some((ratio_lo, ratio_hi))),
                    ResultCell::Text(String::from(method_label)),
                    count_cell(ci.resamples as usize),
                    ResultCell::Text(ci.seed.to_string()),
                ],
            );
        }
    }
    push_metric(
        &mut tab,
        res,
        &mut footnotes,
        method_label,
        boot_spec,
        BootstrapMetricRow { label: hedges_label, scalar_prefix: "BootstrapHedgesG", metric_key: "hedges_g", outcome: &summary.hedges_g },
    );
    if let Some(ref cliffs) = summary.cliffs_delta {
        push_metric(
            &mut tab,
            res,
            &mut footnotes,
            method_label,
            boot_spec,
            BootstrapMetricRow { label: "Cliff's delta", scalar_prefix: "BootstrapCliffsDelta", metric_key: "cliffs_delta", outcome: cliffs },
        );
    }

    for note in footnotes {
        tab.push_footnote(note);
    }
    res.tabs.push(tab.build());
    push_scalar(res, "BootstrapResamples", None, f64::from(boot_spec.resamples));
    if boot_spec.seed <= BootstrapCiSpec::MAX_SEED {
        push_scalar(res, "BootstrapSeed", None, boot_spec.seed as f64);
    }
    Ok(())
}

fn report_paired_extraction(res: &mut ResultSheet, analysis: &str, lbl_a: &str, lbl_b: &str, report: &crate::common::PairedValuesReport) {
    report.accounting.push_scalars(res);
    res.observation_accounting = Some(ObservationAccounting::from_paired(report.accounting, report.non_numeric_cells, report.excluded_cells));
    append_listwise_filtered_checklist_and_footnote(res, analysis, report.skipped_incomplete_rows, report.xs.len());
    if report.non_numeric_cells > 0 {
        append_ignored_text_checklist_and_footnote(res, analysis, &[(format!("{lbl_a} / {lbl_b}"), report.non_numeric_cells)]);
    }
}
