//! `ResultSheet` builders for multivariate analyses (correlation matrices, PCA / Principal
//! Component Regression, *k*-means++ and hierarchical clustering, and MICE multiple imputation).
//!
//! References:
//! - Pearson, K. (1896). Mathematical contributions to the theory of evolution. III. Regression,
//!   heredity, and panmixia. *Philosophical Transactions of the Royal Society A*, 187, 253-318.
//!   `doi:10.1098/rsta.1896.0007`.
//! - Spearman, C. (1904). The proof and measurement of association between two things. *American
//!   Journal of Psychology*, 15(1), 72-101. `doi:10.2307/1412159`.
//! - Fisher, R. A. (1921). On the "probable error" of a coefficient of correlation deduced from a
//!   small sample. *Metron*, 1, 3-32.
//! - Bonett, D. G., & Wright, T. A. (2000). Sample size requirements for estimating Pearson,
//!   Kendall and Spearman correlations. *Psychometrika*, 65(1), 23-28. `doi:10.1007/BF02294183`.
//! - Jolliffe, I. T. (2002). *Principal Component Analysis* (2nd ed.). New York: Springer.
//! - Arthur, D., & Vassilvitskii, S. (2007). k-means++: The advantages of careful seeding.
//!   *Proceedings of the 18th Annual ACM-SIAM Symposium on Discrete Algorithms (SODA)*, 1027-1035.
//! - Ward, J. H. (1963). Hierarchical grouping to optimize an objective function. *Journal of the
//!   American Statistical Association*, 58(301), 236-244. `doi:10.1080/01621459.1963.10500845`.
//! - Murtagh, F., & Legendre, P. (2014). Ward's hierarchical agglomerative clustering method: Which
//!   algorithms implement Ward's criterion? *Journal of Classification*, 31(3), 274-295.
//!   `doi:10.1007/s00357-014-9161-z`.
//! - Rubin, D. B. (1987). *Multiple Imputation for Nonresponse in Surveys*. Wiley.
//! - Barnard, J., & Rubin, D. B. (1999). Small-sample degrees of freedom with multiple imputation.
//!   *Biometrika*, 86(4), 948-955.

mod clustering;
mod extract;
mod pca_pcr;
#[cfg(test)]
mod tests;

use std::sync::atomic::AtomicBool;

use curvebook_doc::{
    AnalysisKind, AnalysisSpec, ChecklistStatus, ClusterDirection, ClusterDistance, CorrelationMethod, DataSheet, KMeansAlgorithm, MultivariateSpec,
    ObservationAccounting, ObservationAccountingKind, PValueFormat, ResultCell, ResultSheet, ResultTabKind,
};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;

use super::clustering::{
    MAX_CLUSTER_K_SWEEP, MAX_CLUSTERING_N, cophenetic_correlation, cophenetic_distance_matrix, count_distinct_by_dist, count_distinct_rows,
    hierarchical_clustering_from_dist, pairwise_distance_matrix, pairwise_distance_unchecked,
};
use super::correlation::correlation_matrix_with_method_cancellable;
use super::kmeans_consensus::{kmeans_feature_anova, kmeans_with_algorithm_from_dist};
use super::types::{CorrelationUndefinedReason, KMeansResult, MultipleImputationConfig, MultipleImputationResult};
use curvebook_stats_core::common::{
    append_ignored_text_checklist_and_footnote, build_tab, checklist_item, count_cell, enforce_summary_mode_matrix, finite_ci_cell,
    init_result_sheet, num_cell, opt_num_cell, p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, text_cell,
    unpaired_observation_accounting,
};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::exact_min_p::{
    EXACT_MIN_P_CHECKLIST_LABEL, build_family_unreachable_alpha_note, build_unreachable_alpha_note, exact_min_p_family_after_multiplicity,
    exact_min_p_spearman, format_p_threshold, is_exact_alpha_unreachable,
};
use curvebook_stats_core::multiplicity::MultiplicityProcedure;

use clustering::{
    HierarchicalTabMeta, append_column_hierarchical_tabs, append_consensus_clustering_tabs, append_row_hierarchical_tabs, cluster_distance_label,
    cluster_linkage_label,
};
use extract::{extract_complete_matrix_rows_with_accounting, extract_mi_columns, extract_optional_columns_with_accounting};
use pca_pcr::{PcaBranchOpts, run_pcr_branch, run_unsupervised_pca_branch};

fn build_correlation_ci_tab(
    res: &super::types::CorrelationMatrixResult,
    method: CorrelationMethod,
    confidence: ConfidenceLevel,
) -> (curvebook_doc::ResultTab, usize, Option<String>) {
    let p_vars = res.labels.len();
    let conf_pct = confidence.percent();
    let coef_sym = match method {
        CorrelationMethod::Pearson => "r",
        CorrelationMethod::Spearman => "rho",
        CorrelationMethod::KendallTauB => "tau_b",
    };
    let mut undefined_pairs = 0_usize;
    let mut insufficient_pairs = 0_usize;
    let mut constant_pairs = 0_usize;
    let mut constant_var_names: Vec<String> = Vec::new();
    let mut constant_complete_only = false;
    let mut ci_row_labels = Vec::new();
    let mut ci_rows = Vec::new();
    let mut pair_idx = 0_usize;
    for i in 0..p_vars {
        for j in (i + 1)..p_vars {
            pair_idx += 1;
            let r_val = res.r_matrix[i][j];
            let n_ij = res.n_matrix[i][j];
            let ci_opt = res.ci_matrix.get(i).and_then(|row| row.get(j)).copied().flatten();
            let reason_opt = res.undefined_reasons.get(i).and_then(|row| row.get(j)).and_then(Option::as_ref);
            let (ci_cell, note) = if r_val.is_finite() {
                match ci_opt {
                    Some((lo, hi)) => (finite_ci_cell(lo, hi), String::from("Marginal (unadjusted) CI")),
                    None if method == CorrelationMethod::KendallTauB => {
                        (ResultCell::Empty, String::from("Not computed (asymptotic CI not available for Kendall's tau-b)"))
                    }
                    None if n_ij < 4 => (ResultCell::Empty, String::from("Undefined (n < 4)")),
                    None if r_val.abs() >= 1.0 - 1e-12 => (ResultCell::Empty, format!("Undefined at |{coef_sym}| = 1 (perfect collinearity)")),
                    None => (ResultCell::Empty, String::from("Undefined")),
                }
            } else {
                undefined_pairs += 1;
                let msg = match reason_opt {
                    Some(CorrelationUndefinedReason::ConstantVariables { variables, across_complete_pairs }) => {
                        constant_pairs += 1;
                        constant_complete_only |= *across_complete_pairs;
                        for v in variables {
                            if !constant_var_names.contains(v) {
                                constant_var_names.push(v.clone());
                            }
                        }
                        let suffix = if *across_complete_pairs { " across complete pairs" } else { "" };
                        if variables.len() >= 2 {
                            format!("Undefined: {} and {} are constant{suffix}", variables[0], variables[1])
                        } else if let Some(v) = variables.first() {
                            format!("Undefined: {v} is constant{suffix}")
                        } else {
                            format!("Undefined: zero variance{suffix}")
                        }
                    }
                    Some(CorrelationUndefinedReason::InsufficientPairs { n }) => {
                        insufficient_pairs += 1;
                        format!("Undefined (n = {n} < 3 complete pairs)")
                    }
                    None => {
                        insufficient_pairs += 1;
                        String::from("Undefined (constant column or < 3 complete pairs)")
                    }
                };
                (ResultCell::Empty, msg)
            };
            ci_row_labels.push(format!("Pair {pair_idx}"));
            ci_rows.push(vec![
                text_cell(res.labels[i].clone()),
                text_cell(res.labels[j].clone()),
                if r_val.is_finite() { num_cell(r_val) } else { ResultCell::Empty },
                count_cell(n_ij),
                ci_cell,
                text_cell(note),
            ]);
        }
    }
    let mut tab_ci = build_tab(
        "corr-matrix-ci",
        format!("{conf_pct}% marginal confidence intervals"),
        ResultTabKind::ParametersAndConfidenceIntervals,
        vec![
            String::from("Variable A"),
            String::from("Variable B"),
            coef_sym.to_owned(),
            String::from("n"),
            format!("{conf_pct}% Marginal CI"),
            String::from("Note"),
        ],
        ci_row_labels,
        ci_rows,
    );
    let ci_method_note = match method {
        CorrelationMethod::Pearson => {
            "Marginal (unadjusted) Pearson r confidence intervals use the Fisher (1921) z-transform (n >= 4, |r| < 1); matrix P values separately receive Benjamini-Hochberg FDR adjustment."
        }
        CorrelationMethod::Spearman => {
            "Marginal (unadjusted) Spearman rho confidence intervals use the Bonett & Wright (2000) variance-stabilized Fisher-z transform with midranks for ties (n >= 4, |rho| < 1); matrix P values separately receive Benjamini-Hochberg FDR adjustment."
        }
        CorrelationMethod::KendallTauB => {
            "Confidence intervals are not computed for Kendall's tau-b; matrix P values receive Benjamini-Hochberg FDR adjustment."
        }
    };
    tab_ci.footnotes.push(String::from(ci_method_note));
    let undefined_summary = if undefined_pairs > 0 {
        let mut parts = Vec::new();
        if constant_pairs > 0 {
            let scope = if constant_complete_only { " (across complete pairs)" } else { "" };
            parts.push(format!(
                "{constant_pairs} pair(s) undefined due to constant (zero-variance) variable(s): {}{scope}",
                constant_var_names.join(", ")
            ));
        }
        if insufficient_pairs > 0 {
            parts.push(format!("{insufficient_pairs} pair(s) omitted for insufficient complete observations (n < 3)"));
        }
        let msg = format!(
            "{undefined_pairs} variable pair(s) had undefined correlation ({}); omitted from display and excluded from Benjamini-Hochberg FDR adjustment.",
            parts.join("; ")
        );
        tab_ci.footnotes.push(msg.clone());
        Some(msg)
    } else {
        None
    };
    (tab_ci, undefined_pairs, undefined_summary)
}

fn run_correlation_matrix_branch(
    out: &mut ResultSheet,
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    method: CorrelationMethod,
    p_fmt: PValueFormat,
    cancelled: Option<&AtomicBool>,
) -> Result<(), CancellableStatsError> {
    let extracted = extract_optional_columns_with_accounting(sheet, &spec.selected_data_sets)?;
    let refs: Vec<(&str, &[Option<f64>])> = extracted.labels.iter().zip(extracted.cols.iter()).map(|(l, v)| (l.as_str(), v.as_slice())).collect();
    let res = correlation_matrix_with_method_cancellable(&refs, method, spec.confidence_level, cancelled)?;

    let tab_title = match method {
        CorrelationMethod::Pearson => "Pearson correlation matrix (r)",
        CorrelationMethod::Spearman => "Spearman correlation matrix (rho)",
        CorrelationMethod::KendallTauB => "Kendall's tau-b correlation matrix",
    };
    let mut tab_r = build_tab(
        "corr-matrix-r",
        tab_title,
        ResultTabKind::MainSummary,
        res.labels.clone(),
        res.labels.clone(),
        res.r_matrix.iter().map(|row| row.iter().map(|&v| num_cell(v)).collect()).collect(),
    );
    let alpha = spec.confidence_level.alpha();
    let matrix_p_rows = |mat: &[Vec<f64>]| -> Vec<Vec<ResultCell>> {
        mat.iter()
            .enumerate()
            .map(|(i, row)| {
                row.iter()
                    .enumerate()
                    .map(|(j, &v)| if i == j || !v.is_finite() { ResultCell::Empty } else { p_cell_at_alpha(v, p_fmt, alpha) })
                    .collect()
            })
            .collect()
    };
    let mut tab_p = build_tab(
        "corr-matrix-p",
        "Correlation P values",
        ResultTabKind::ParametersAndConfidenceIntervals,
        res.labels.clone(),
        res.labels.clone(),
        matrix_p_rows(&res.p_matrix),
    );
    let mut tab_q = build_tab(
        "corr-matrix-fdr",
        "BH FDR-adjusted q values",
        ResultTabKind::MultipleComparisons,
        res.labels.clone(),
        res.labels.clone(),
        matrix_p_rows(&res.fdr_q_matrix),
    );
    let tab_n = build_tab(
        "corr-matrix-n",
        "Pairwise sample sizes (n)",
        ResultTabKind::Diagnostics,
        res.labels.clone(),
        res.labels.clone(),
        res.n_matrix.iter().map(|row| row.iter().map(|&n| count_cell(n)).collect()).collect(),
    );
    let p_vars = res.labels.len();
    let (tab_ci, undefined_pairs, undefined_summary) = build_correlation_ci_tab(&res, method, spec.confidence_level);
    if let Some(ref msg) = undefined_summary {
        tab_r.footnotes.push(msg.clone());
        tab_p.footnotes.push(msg.clone());
        tab_q.footnotes.push(msg.clone());
    }
    if method == CorrelationMethod::Spearman {
        let mut defined_raw_mins = Vec::new();
        let mut is_exact_pair = Vec::new();
        for i in 0..p_vars {
            for j in (i + 1)..p_vars {
                if res.r_matrix[i][j].is_finite() {
                    let n_ij = res.n_matrix[i][j];
                    let exact = n_ij <= 9;
                    let raw_min = if exact { exact_min_p_spearman(n_ij).unwrap_or(1.0) } else { 0.0 };
                    defined_raw_mins.push(raw_min);
                    is_exact_pair.push(exact);
                }
            }
        }
        let adj_mins = exact_min_p_family_after_multiplicity(&defined_raw_mins, MultiplicityProcedure::BenjaminiHochbergFdr, alpha);
        let exact_count = is_exact_pair.iter().filter(|&&e| e).count();
        let total_pairs = adj_mins.len();
        let unreachable_note = if total_pairs == 1 {
            if exact_count == 1 { build_unreachable_alpha_note(adj_mins[0], alpha) } else { None }
        } else if exact_count == total_pairs {
            build_family_unreachable_alpha_note(&adj_mins, alpha, "Benjamini-Hochberg FDR adjustment")
        } else if exact_count > 0 && alpha.is_finite() && alpha > 0.0 {
            let mut unreachable_count = 0_usize;
            let mut max_unreachable = 0.0_f64;
            for (&p_min, &exact) in adj_mins.iter().zip(&is_exact_pair) {
                if exact && is_exact_alpha_unreachable(p_min, alpha) {
                    unreachable_count += 1;
                    if p_min > max_unreachable {
                        max_unreachable = p_min;
                    }
                }
            }
            if unreachable_count > 0 {
                let alpha_str = format_p_threshold(alpha);
                let max_str = format_p_threshold(max_unreachable);
                let msg = format!(
                    "{unreachable_count} of {exact_count} exact test(s) (out of {total_pairs} pairwise test(s); exact for n <= 9) have a smallest attainable P value exceeding alpha = {alpha_str} after Benjamini-Hochberg FDR adjustment (up to {max_str}); significance could not be reached for those pairs."
                );
                let metric = format!(
                    "{unreachable_count}/{exact_count} exact ({total_pairs} total) unreachable (up to p_min = {max_str}, alpha = {alpha_str})"
                );
                Some((msg.clone(), checklist_item(EXACT_MIN_P_CHECKLIST_LABEL, ChecklistStatus::Info, Some(metric), msg)))
            } else {
                None
            }
        } else {
            None
        };
        if let Some((footnote, item)) = unreachable_note {
            tab_p.footnotes.push(footnote.clone());
            tab_q.footnotes.push(footnote);
            out.checklist.push(item);
        }
    }
    out.tabs.extend([tab_r, tab_p, tab_q, tab_ci, tab_n]);
    out.p_value_method = res.p_value_method;

    let min_n = res.n_matrix.iter().flat_map(|r| r.iter()).copied().min().unwrap_or(0);
    let checklist_expl = if let Some(msg) = undefined_summary {
        msg
    } else {
        String::from(
            "Upper-triangle P values are adjusted for false discovery rate via Benjamini-Hochberg; reported confidence intervals are marginal (unadjusted).",
        )
    };
    out.checklist.push(checklist_item(
        "Pairwise sample sizes & multiplicity",
        if min_n >= 10 && undefined_pairs == 0 { ChecklistStatus::Info } else { ChecklistStatus::Warn },
        Some(format!("min pairwise n = {min_n}, {} variables, {undefined_pairs} undefined pair(s)", res.labels.len())),
        checklist_expl,
    ));
    let analyzed_cells: usize = extracted.cols.iter().map(|c| c.iter().filter(|v| v.is_some_and(f64::is_finite)).count()).sum();
    let ignored_total: usize = extracted.ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    out.observation_accounting = Some(unpaired_observation_accounting(analyzed_cells, ignored_total, extracted.excluded_cells));
    append_ignored_text_checklist_and_footnote(out, "correlation matrix", &extracted.ignored_non_numeric);
    Ok(())
}

/// Deterministic RNG seed used by k-means++ initialization and Gap-statistic reference draws.
pub const KMEANS_DEFAULT_SEED: u64 = 0xC105_7E57;

/// Execute a [`MultivariateSpec`] (`Pca`, `CorrelationMatrix`, or `Clustering`) on a `DataSheet`.
pub fn run_multivariate_analysis(sheet: &DataSheet, spec: &AnalysisSpec, mv_spec: &MultivariateSpec) -> Result<ResultSheet, StatsError> {
    match run_multivariate_analysis_inner(sheet, spec, mv_spec, None) {
        Ok(rs) => Ok(rs),
        Err(CancellableStatsError::Stats(e)) => Err(e),
        Err(CancellableStatsError::Cancelled) => Err(StatsError::EmptyInput),
    }
}

/// Cooperative-cancellation variant of [`run_multivariate_analysis`].
pub fn run_multivariate_analysis_cancellable(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    mv_spec: &MultivariateSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    run_multivariate_analysis_inner(sheet, spec, mv_spec, cancelled)
}

fn format_wcss_metric(wcss: f64) -> String {
    if wcss.is_finite() { curvebook_math::format_adaptive_scalar(wcss, 4) } else { String::from("exceeds f64 range") }
}

fn squared_unit_cell(v: f64, overflowed: &mut bool) -> ResultCell {
    if v.is_infinite() && v.is_sign_positive() {
        *overflowed = true;
        ResultCell::Text(String::from("Exceeds f64 range"))
    } else {
        num_cell(v)
    }
}

fn append_kmeans_descriptive_anova_tab(out: &mut ResultSheet, anova_rows: &[super::kmeans_consensus::KMeansFeatureAnovaRow]) {
    // CB-1622: Cluster labels are selected on these same variables, so ANOVA F statistics are
    // descriptive separation summaries only; omit nominal P values to avoid post-selection inflation.
    let mut squared_overflow = false;
    let a_labels: Vec<String> = anova_rows.iter().map(|r| r.variable.clone()).collect();
    let a_cells: Vec<Vec<ResultCell>> = anova_rows
        .iter()
        .map(|r| {
            vec![
                squared_unit_cell(r.ss_between, &mut squared_overflow),
                num_cell(r.df_between),
                squared_unit_cell(r.ms_between, &mut squared_overflow),
                squared_unit_cell(r.ss_within, &mut squared_overflow),
                num_cell(r.df_within),
                squared_unit_cell(r.ms_within, &mut squared_overflow),
                num_cell(r.f_statistic),
                num_cell(r.r_squared),
            ]
        })
        .collect();
    let mut anova_tab = build_tab(
        "kmeans-anova",
        "K-means cluster ANOVA summary (descriptive only)",
        ResultTabKind::AnovaTable,
        vec![
            String::from("SS Between"),
            String::from("DF Between"),
            String::from("MS Between"),
            String::from("SS Within"),
            String::from("DF Within"),
            String::from("MS Within"),
            String::from("F (descriptive)"),
            String::from("R squared"),
        ],
        a_labels,
        a_cells,
    );
    anova_tab.footnotes.push(String::from(
        "Descriptive only: clusters were chosen to separate these same variables, so F statistics do not follow a valid null F distribution; nominal P values are omitted because post-selection testing inflates false positives.",
    ));
    if squared_overflow {
        anova_tab.footnotes.push(String::from(
            "One or more squared-unit SS/MS values exceed IEEE-754 double precision (~1.8e308) and are marked \"Exceeds f64 range\"; scale-invariant F and R squared are computed in exact power-of-2 scaled coordinates.",
        ));
    }
    out.tabs.push(anova_tab);
    if squared_overflow {
        out.checklist.push(checklist_item(
            "Squared-unit cluster ANOVA scale overflow",
            ChecklistStatus::Warn,
            Some(String::from("SS/MS > f64::MAX")),
            "Raw squared-unit SS/MS values exceed IEEE-754 double precision; scale-invariant F and R squared were computed in exact power-of-2 scaled coordinates.",
        ));
    }
    out.checklist.push(checklist_item(
        "Post-selection cluster ANOVA",
        ChecklistStatus::Warn,
        Some(String::from("Descriptive F / R squared only (P values omitted)")),
        "Cluster labels were fitted on the same variables summarized in the cluster ANOVA table; F statistics are descriptive separation metrics and not valid hypothesis tests.",
    ));
}

fn append_kmeans_sweep_curve_tab(out: &mut ResultSheet, sweep_results: &[KMeansResult], dist_metric: ClusterDistance, dist_label: &str) {
    let mut wcss_overflow = false;
    let s_labels: Vec<String> = sweep_results.iter().map(|r| format!("k = {}", r.k)).collect();
    let s_rows: Vec<Vec<ResultCell>> = sweep_results
        .iter()
        .map(|r| {
            let wcss_cell = if dist_metric == ClusterDistance::Euclidean { squared_unit_cell(r.wcss, &mut wcss_overflow) } else { num_cell(r.wcss) };
            vec![count_cell(r.k), wcss_cell, num_cell(r.mean_silhouette)]
        })
        .collect();
    let (disp_col, curve_title) = if dist_metric == ClusterDistance::Euclidean {
        (String::from("WCSS"), String::from("Candidate-k elbow (WCSS) & silhouette curve"))
    } else {
        (format!("Total within-cluster {dist_label} dissimilarity"), format!("Candidate-k elbow ({dist_label} dissimilarity) & silhouette curve"))
    };
    let mut sweep_tab = build_tab(
        "kmeans-sweep-curve",
        curve_title,
        ResultTabKind::ModelComparison,
        vec![String::from("Clusters (k)"), disp_col, String::from("Mean silhouette")],
        s_labels,
        s_rows,
    );
    if dist_metric != ClusterDistance::Euclidean {
        sweep_tab.footnotes.push(format!(
            "Under {dist_label} distance, within-cluster dispersion sums unsquared point-to-centroid {dist_label} distances minimized by Lloyd's algorithm."
        ));
    }
    if wcss_overflow {
        sweep_tab.footnotes.push(String::from(
            "Euclidean WCSS in squared input units exceeds IEEE-754 double precision (~1.8e308); partitions and silhouettes were computed in exact power-of-2 scaled coordinates.",
        ));
    }
    out.tabs.push(sweep_tab);
}

struct KMeansSelectCtx<'a> {
    rows: &'a [Vec<f64>],
    dist_mat: &'a [Vec<f64>],
    dist_metric: ClusterDistance,
    km_algo: KMeansAlgorithm,
    n_distinct: usize,
}

fn select_kmeans_solution(
    ctx: &KMeansSelectCtx<'_>,
    k_means_k: Option<usize>,
    consensus_res: Option<&super::kmeans_consensus::ConsensusOptimalKResult>,
    sweep_results: &[KMeansResult],
) -> Result<KMeansResult, StatsError> {
    let n = ctx.rows.len();
    if let Some(k) = k_means_k {
        if let Some(found) = sweep_results.iter().find(|r| r.k == k) {
            return Ok(found.clone());
        }
        return kmeans_with_algorithm_from_dist(ctx.rows, k, ctx.dist_metric, ctx.km_algo, KMEANS_DEFAULT_SEED, ctx.dist_mat, ctx.n_distinct);
    }
    if let Some(cons) = consensus_res {
        return Ok(cons.best_fit.clone());
    }
    if let Some(best) = sweep_results
        .iter()
        .filter(|r| n < 3 || r.k < n)
        .max_by(|a, b| {
            if (a.mean_silhouette - b.mean_silhouette).abs() <= 1.0e-12 { b.k.cmp(&a.k) } else { a.mean_silhouette.total_cmp(&b.mean_silhouette) }
        })
        .or_else(|| sweep_results.first())
    {
        return Ok(best.clone());
    }
    kmeans_with_algorithm_from_dist(
        ctx.rows,
        ctx.n_distinct.clamp_or_lo(1, 2),
        ctx.dist_metric,
        ctx.km_algo,
        KMEANS_DEFAULT_SEED,
        ctx.dist_mat,
        ctx.n_distinct,
    )
}

fn run_multivariate_analysis_inner(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    mv_spec: &MultivariateSpec,
    cancelled: Option<&AtomicBool>,
) -> Result<ResultSheet, CancellableStatsError> {
    enforce_summary_mode_matrix(sheet, &AnalysisKind::Multivariate(mv_spec.clone()))?;
    let mut out = init_result_sheet(spec)?;
    let p_fmt = spec.p_value_format;

    match mv_spec {
        MultivariateSpec::CorrelationMatrix { spearman_rank, method } => {
            run_correlation_matrix_branch(&mut out, sheet, spec, CorrelationMethod::resolve(*spearman_rank, *method), p_fmt, cancelled)?;
        }
        MultivariateSpec::Pca { standardize, parallel_analysis_seed, pcr_outcome_column, retention_rule, emit_extra_matrices } => {
            let pca_opts = PcaBranchOpts {
                standardize: *standardize,
                parallel_analysis_seed: *parallel_analysis_seed,
                retention_rule: *retention_rule,
                emit_extra_matrices: *emit_extra_matrices,
                cancelled,
            };
            if let Some(outcome_col) = *pcr_outcome_column {
                return run_pcr_branch(sheet, spec, outcome_col, pca_opts);
            }
            run_unsupervised_pca_branch(&mut out, sheet, spec, pca_opts)?;
        }
        MultivariateSpec::Clustering {
            k_means_k,
            distance,
            linkage,
            k_sweep_max,
            consensus_optimal_k: use_consensus,
            kmeans_algorithm,
            cluster_direction,
            cut_height,
            emit_anova_tab,
        } => {
            if let Some(k_max_req) = k_sweep_max
                && *k_max_req < 2
            {
                return Err(StatsError::InvalidParameter { name: "k_sweep_max", value: *k_max_req as f64 }.into());
            }
            if let Some(h) = cut_height
                && (!h.is_finite() || *h < 0.0)
            {
                return Err(StatsError::InvalidParameter { name: "cut_height", value: *h }.into());
            }
            let extracted = extract_complete_matrix_rows_with_accounting(sheet, &spec.selected_data_sets)?;
            let (var_labels, obs_labels, source_rows, rows) = (extracted.labels, extracted.obs_labels, extracted.source_rows, extracted.rows);
            let n = rows.len();
            if n > MAX_CLUSTERING_N {
                return Err(StatsError::InvalidParameter { name: "clustering_n", value: n as f64 }.into());
            }
            let p = var_labels.len();
            let dist_metric = *distance;
            let link_rule = *linkage;
            let km_algo = *kmeans_algorithm;
            let cluster_rows = matches!(*cluster_direction, ClusterDirection::Rows | ClusterDirection::Both);
            let cluster_cols = matches!(*cluster_direction, ClusterDirection::Columns | ClusterDirection::Both);

            let dist_mat = pairwise_distance_matrix(&rows, dist_metric)?;
            let (row_merges, row_coph_mat, row_cophenetic_r) = if cluster_rows {
                let merges = hierarchical_clustering_from_dist(&dist_mat, link_rule)?;
                let coph_mat = cophenetic_distance_matrix(n, &merges)?;
                let coph_r = cophenetic_correlation(&dist_mat, &coph_mat);
                (Some(merges), Some(coph_mat), coph_r)
            } else {
                (None, None, None)
            };

            let n_distinct = count_distinct_rows(&rows).min(count_distinct_by_dist(&dist_mat));
            let k_max = match k_sweep_max {
                Some(req) => (*req).min(n_distinct).min(MAX_CLUSTER_K_SWEEP),
                None => 6.min(n.saturating_sub(1)).min(n_distinct).max(2.min(n_distinct)),
            };

            let (consensus_res, sweep_results) = if *use_consensus && n >= 4 && k_max >= 2 {
                let (cons, cons_fits) = super::kmeans_consensus::consensus_optimal_k_with_fits_cancellable(
                    &rows,
                    2,
                    k_max,
                    dist_metric,
                    km_algo,
                    KMEANS_DEFAULT_SEED,
                    cancelled,
                )?;
                (Some(cons), cons_fits)
            } else {
                let mut sr: Vec<KMeansResult> = Vec::new();
                for k_try in 2..=k_max {
                    if cancelled.is_some_and(|f| f.load(std::sync::atomic::Ordering::Relaxed)) {
                        return Err(CancellableStatsError::Cancelled);
                    }
                    if let Ok(res) = kmeans_with_algorithm_from_dist(&rows, k_try, dist_metric, km_algo, KMEANS_DEFAULT_SEED, &dist_mat, n_distinct) {
                        sr.push(res);
                    }
                }
                (None, sr)
            };

            let km = select_kmeans_solution(
                &KMeansSelectCtx { rows: &rows, dist_mat: &dist_mat, dist_metric, km_algo, n_distinct },
                *k_means_k,
                consensus_res.as_ref(),
                &sweep_results,
            )?;

            push_scalar(&mut out, "Clusters (k)", None, km.k as f64);
            push_scalar(&mut out, "Total WCSS", None, km.wcss);
            if dist_metric != ClusterDistance::Euclidean {
                push_scalar(&mut out, "Total within-cluster dissimilarity", None, km.wcss);
            }
            push_scalar(&mut out, "Mean silhouette", None, km.mean_silhouette);
            push_scalar(&mut out, "KMeansSeed", None, KMEANS_DEFAULT_SEED as f64);
            if let Some(r_coph) = row_cophenetic_r {
                push_scalar(&mut out, "cophenetic_r", None, r_coph);
            }
            if let Some(ref cons) = consensus_res {
                push_scalar(&mut out, "Consensus optimal k", None, cons.optimal_k as f64);
            }

            let dist_label = cluster_distance_label(dist_metric);
            let link_label = cluster_linkage_label(link_rule);
            let req_algo_label = match km_algo {
                KMeansAlgorithm::Lloyd => "Lloyd",
                KMeansAlgorithm::HartiganWong => "Hartigan-Wong",
                KMeansAlgorithm::MacQueen => "MacQueen",
            };
            let lloyd_fallback = dist_metric != ClusterDistance::Euclidean && km_algo != KMeansAlgorithm::Lloyd;
            let eff_algo_label = if lloyd_fallback { "Lloyd" } else { req_algo_label };

            if k_means_k.is_some() || k_sweep_max.is_some() || !sweep_results.is_empty() || consensus_res.is_some() {
                let mut c_headers = vec![String::from("Cluster"), String::from("Size")];
                c_headers.extend(var_labels.iter().map(|l| format!("Centroid ({l})")));
                let mut c_labels = Vec::with_capacity(km.k);
                let mut c_rows = Vec::with_capacity(km.k);
                for (c_idx, cent) in km.centroids.iter().enumerate() {
                    c_labels.push(format!("Cluster {}", c_idx + 1));
                    let cnt = km.assignments.iter().filter(|&&a| a == c_idx).count();
                    let mut r = vec![count_cell(c_idx + 1), count_cell(cnt)];
                    r.extend(cent.iter().map(|&v| num_cell(v)));
                    c_rows.push(r);
                }
                let mut km_tab = build_tab(
                    "kmeans-clusters",
                    format!("k-means++ cluster centroids ({eff_algo_label}, {dist_label})"),
                    ResultTabKind::MainSummary,
                    c_headers,
                    c_labels,
                    c_rows,
                );
                km_tab.footnotes.push(format!(
                    "Best partition selected across {} deterministic k-means++ restarts (base seed = {KMEANS_DEFAULT_SEED}).",
                    super::kmeans_consensus::KMEANS_MULTISTART_STARTS
                ));
                if dist_metric == ClusterDistance::Cosine {
                    km_tab.footnotes.push(String::from(
                        "Cosine centroids are averages of L2 unit-normalized observation vectors (unit-sphere scale, not original variable units).",
                    ));
                } else if dist_metric == ClusterDistance::Pearson {
                    km_tab.footnotes.push(String::from(
                        "Pearson centroids are averages of row-centered, L2 unit-normalized observation vectors (standardized profile scale, not original variable units).",
                    ));
                }
                if lloyd_fallback {
                    km_tab.footnotes.push(format!(
                        "{req_algo_label} requires Euclidean squared-error updates; fell back to Lloyd's algorithm for {dist_label} dissimilarity."
                    ));
                }
                out.tabs.push(km_tab);
                if lloyd_fallback {
                    out.checklist.push(checklist_item(
                        "K-means algorithm fallback",
                        ChecklistStatus::Info,
                        Some(format!("{req_algo_label} -> Lloyd ({dist_label})")),
                        format!(
                            "{req_algo_label} requires Euclidean distance; Lloyd's algorithm was used to partition observations under {dist_label} dissimilarity."
                        ),
                    ));
                }

                let mut assign_rows = Vec::with_capacity(n);
                for (i, row_vec) in rows.iter().enumerate() {
                    let c_idx = km.assignments[i];
                    let dist_c = pairwise_distance_unchecked(row_vec, &km.centroids[c_idx], dist_metric);
                    let src_row = source_rows.get(i).copied().unwrap_or(i);
                    assign_rows.push(vec![count_cell(c_idx + 1), num_cell(dist_c), count_cell(src_row + 1)]);
                }
                out.tabs.push(build_tab(
                    "kmeans-assignments",
                    "k-means++ observation cluster assignments",
                    ResultTabKind::ParametersAndConfidenceIntervals,
                    vec![String::from("Assigned cluster"), format!("Distance to centroid ({dist_label})"), String::from("Source row")],
                    obs_labels.clone(),
                    assign_rows,
                ));

                if *emit_anova_tab
                    && km.k >= 2
                    && n > km.k
                    && let Ok(anova_rows) = kmeans_feature_anova(&rows, &var_labels, &km.assignments, km.k)
                {
                    append_kmeans_descriptive_anova_tab(&mut out, &anova_rows);
                }

                if let Some(ref cons) = consensus_res {
                    append_consensus_clustering_tabs(&mut out, cons);
                }

                if !sweep_results.is_empty() {
                    append_kmeans_sweep_curve_tab(&mut out, &sweep_results, dist_metric, dist_label);
                }
            }

            let hier_meta = HierarchicalTabMeta { dist_label, link_label, cut_height: *cut_height, both_directions: cluster_rows && cluster_cols };
            if let (Some(merges), Some(coph_mat)) = (&row_merges, &row_coph_mat) {
                append_row_hierarchical_tabs(&mut out, n, merges, coph_mat, &dist_mat, &obs_labels, hier_meta)?;
            }

            let col_cophenetic_r =
                if cluster_cols { append_column_hierarchical_tabs(&mut out, &rows, &var_labels, dist_metric, link_rule, hier_meta)? } else { None };

            let reported_coph_r = if cluster_rows { row_cophenetic_r } else { col_cophenetic_r };
            let coph_row_label =
                if cluster_rows { String::from("Cophenetic correlation (r)") } else { String::from("Column cophenetic correlation (r)") };
            out.tabs.push(build_tab(
                "clustering-diagnostics",
                "Clustering configuration & cophenetic diagnostics",
                ResultTabKind::Diagnostics,
                vec![String::from("Value")],
                vec![
                    coph_row_label,
                    String::from("Distance metric"),
                    String::from("Linkage rule"),
                    String::from("k-means++ restarts"),
                    String::from("Complete observations (n)"),
                    String::from("Variables (p)"),
                ],
                vec![
                    vec![opt_num_cell(reported_coph_r)],
                    vec![ResultCell::Text(dist_label.to_owned())],
                    vec![ResultCell::Text(link_label.to_owned())],
                    vec![count_cell(super::kmeans_consensus::KMEANS_MULTISTART_STARTS)],
                    vec![count_cell(n)],
                    vec![count_cell(p)],
                ],
            ));

            let disp_metric_lbl = if dist_metric == ClusterDistance::Euclidean { "WCSS" } else { "within-cluster dissimilarity" };
            out.checklist.push(checklist_item(
                "Cluster separation quality & cophenetic fit",
                ChecklistStatus::Info,
                Some(format!(
                    "k = {}, silhouette = {}, {disp_metric_lbl} = {}, cophenetic r = {}",
                    km.k,
                    if km.mean_silhouette.is_finite() { format!("{:.3}", km.mean_silhouette) } else { String::from("unavailable") },
                    format_wcss_metric(km.wcss),
                    reported_coph_r.map_or_else(|| String::from("n/a"), |r| format!("{r:.3}"))
                )),
                format!(
                    "Mean silhouette near +1 indicates tight, well-separated clusters under {dist_label} dissimilarity; {link_label} dendrogram cophenetic r measures ultrametric tree fidelity."
                ),
            ));
            out.observation_accounting = Some(extracted.accounting);
            append_ignored_text_checklist_and_footnote(&mut out, "clustering", &extracted.ignored_non_numeric);
        }
        MultivariateSpec::MultipleImputation { imputations_m, max_iters, seed, response_column, predictor_columns } => {
            run_multiple_imputation_branch(
                &mut out,
                sheet,
                spec,
                MiBranchOpts {
                    imputations_m: *imputations_m,
                    max_iters: *max_iters,
                    seed: *seed,
                    response_column: *response_column,
                    predictor_columns,
                    p_fmt,
                    cancelled,
                },
            )?;
        }
    }

    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}

struct MiBranchOpts<'a> {
    imputations_m: usize,
    max_iters: usize,
    seed: u64,
    response_column: Option<usize>,
    predictor_columns: &'a [usize],
    p_fmt: curvebook_doc::PValueFormat,
    cancelled: Option<&'a AtomicBool>,
}

fn run_multiple_imputation_branch(
    out: &mut ResultSheet,
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    opts: MiBranchOpts<'_>,
) -> Result<(), CancellableStatsError> {
    let MiBranchOpts { imputations_m, max_iters, seed, response_column, predictor_columns, p_fmt, cancelled } = opts;
    let extracted = extract_mi_columns(sheet, &spec.selected_data_sets, response_column, predictor_columns)?;
    let config = MultipleImputationConfig {
        imputations_m,
        max_iters,
        seed,
        response_col: extracted.model_response_col,
        predictor_cols: extracted.model_predictor_cols,
        confidence: spec.confidence_level,
    };
    let res = super::mice::mice_predictive_mean_matching_cancellable(&extracted.labels, &extracted.cols, &config, cancelled)?;
    populate_mi_result_sheet(out, &res, p_fmt, spec.confidence_level);
    let mut accounting = ObservationAccounting::new(ObservationAccountingKind::Regression, res.n_rows);
    accounting.omitted_excluded = extracted.dropped_fully_excluded_rows;
    accounting.excluded_cells = extracted.excluded_cells;
    accounting.ignored_non_numeric_cells = extracted.ignored_non_numeric.iter().map(|(_, c)| *c).sum();
    out.observation_accounting = Some(accounting);
    if extracted.dropped_fully_excluded_rows > 0 || extracted.partially_excluded_cells > 0 {
        out.checklist.push(checklist_item(
            "Excluded observations in multiple imputation",
            ChecklistStatus::Info,
            Some(format!(
                "{} fully excluded / empty row(s) omitted; {} excluded cell(s) in partially excluded row(s) withheld and imputed under MAR",
                extracted.dropped_fully_excluded_rows, extracted.partially_excluded_cells
            )),
            "Fully excluded observations (all selected values excluded or absent) are omitted completely without imputation; excluded cells within otherwise active rows are never used directly and are imputed alongside missing measurements.",
        ));
    }
    append_ignored_text_checklist_and_footnote(out, "multiple imputation", &extracted.ignored_non_numeric);
    Ok(())
}

fn populate_mi_result_sheet(out: &mut ResultSheet, res: &MultipleImputationResult, p_fmt: curvebook_doc::PValueFormat, confidence: ConfidenceLevel) {
    push_scalar(out, "Imputations (m)", None, res.m as f64);
    push_scalar(out, "Max iterations", None, res.max_iters as f64);
    push_scalar(out, "Total missing cells", None, res.total_missing as f64);
    if res.seed <= curvebook_doc::BootstrapCiSpec::MAX_SEED {
        push_scalar(out, "RNG seed", None, res.seed as f64);
    }
    for pm in &res.pooled_means {
        push_scalar(out, format!("{}: Pooled mean", pm.term), None, pm.estimate);
        push_scalar(out, format!("{}: Pooled SE", pm.term), None, pm.pooled_se);
        push_scalar(out, format!("{}: FMI", pm.term), None, pm.fmi);
    }

    let ci_header = format!("{}% CI", confidence.percent());
    let mean_headers = vec![
        String::from("Pooled mean"),
        String::from("Within var (U)"),
        String::from("Between var (B)"),
        String::from("Total var (T)"),
        String::from("Pooled SE"),
        ci_header.clone(),
        String::from("df (Barnard-Rubin)"),
        String::from("RIV"),
        String::from("FMI"),
        String::from("Missing count"),
    ];
    let mut mean_rows = Vec::with_capacity(res.pooled_means.len());
    for (pm, &mis_cnt) in res.pooled_means.iter().zip(res.missing_counts.iter()) {
        mean_rows.push(vec![
            num_cell(pm.estimate),
            num_cell(pm.within_variance),
            num_cell(pm.between_variance),
            num_cell(pm.total_variance),
            num_cell(pm.pooled_se),
            finite_ci_cell(pm.ci.0, pm.ci.1),
            num_cell(pm.df),
            num_cell(pm.riv),
            num_cell(pm.fmi),
            count_cell(mis_cnt),
        ]);
    }
    out.tabs.push(build_tab(
        "mi-pooled-means",
        "Pooled descriptive estimates (Rubin 1987)",
        ResultTabKind::MainSummary,
        mean_headers,
        res.variable_labels.clone(),
        mean_rows,
    ));

    if let Some(reg_terms) = &res.pooled_regression {
        let reg_headers = vec![
            String::from("Pooled estimate"),
            String::from("Pooled SE"),
            ci_header,
            String::from("t"),
            String::from("df"),
            String::from("P value"),
            String::from("Within var (U)"),
            String::from("Between var (B)"),
            String::from("Total var (T)"),
            String::from("RIV"),
            String::from("FMI"),
        ];
        let mut reg_labels = Vec::with_capacity(reg_terms.len());
        let mut reg_rows = Vec::with_capacity(reg_terms.len());
        let mut aliased_terms = Vec::new();
        for term in reg_terms {
            push_scalar(out, format!("Reg {}: Pooled estimate", term.term), None, term.estimate);
            push_scalar(out, format!("Reg {}: Pooled SE", term.term), None, term.pooled_se);
            push_scalar(out, format!("Reg {}: P value", term.term), None, term.p_value);
            push_scalar(out, format!("Reg {}: FMI", term.term), None, term.fmi);
            reg_labels.push(term.term.clone());
            if !term.estimate.is_finite() {
                aliased_terms.push(term.term.clone());
                reg_rows.push(vec![
                    ResultCell::Text(String::from("Aliased")),
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    num_cell(term.df),
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                    ResultCell::Empty,
                ]);
            } else {
                reg_rows.push(vec![
                    num_cell(term.estimate),
                    num_cell(term.pooled_se),
                    finite_ci_cell(term.ci.0, term.ci.1),
                    num_cell(term.t_statistic),
                    num_cell(term.df),
                    p_cell_at_alpha(term.p_value, p_fmt, confidence.alpha()),
                    num_cell(term.within_variance),
                    num_cell(term.between_variance),
                    num_cell(term.total_variance),
                    num_cell(term.riv),
                    num_cell(term.fmi),
                ]);
            }
        }
        let mut reg_tab = build_tab(
            "mi-pooled-regression",
            "Pooled regression parameters (Rubin 1987)",
            ResultTabKind::ParametersAndConfidenceIntervals,
            reg_headers,
            reg_labels,
            reg_rows,
        );
        if !aliased_terms.is_empty() {
            reg_tab.footnotes.push(format!("Aliased predictor(s) across imputed regression fits marked \"Aliased\": {}.", aliased_terms.join(", ")));
        }
        out.tabs.push(reg_tab);
    }

    let diag_headers = vec![
        String::from("Observed n"),
        String::from("Missing count"),
        String::from("Missing %"),
        String::from("Imputations (m)"),
        String::from("FMI"),
    ];
    let diag_rows: Vec<Vec<ResultCell>> = res
        .missing_counts
        .iter()
        .zip(res.pooled_means.iter())
        .map(|(&mis, pm)| {
            let obs = res.n_rows.saturating_sub(mis);
            let pct = if res.n_rows > 0 { 100.0 * (mis as f64) / (res.n_rows as f64) } else { 0.0 };
            vec![count_cell(obs), count_cell(mis), num_cell(pct), count_cell(res.m), num_cell(pm.fmi)]
        })
        .collect();
    out.tabs.push(build_tab(
        "mi-missingness",
        "Missingness & imputation diagnostics",
        ResultTabKind::Diagnostics,
        diag_headers,
        res.variable_labels.clone(),
        diag_rows,
    ));

    let max_fmi = res
        .pooled_means
        .iter()
        .map(|e| e.fmi)
        .chain(res.pooled_regression.iter().flatten().map(|e| e.fmi))
        .filter(|v| v.is_finite())
        .fold(0.0_f64, f64::max);
    let adequacy_status = if res.total_missing == 0 || (res.m as f64) + 1.0e-9 >= (100.0 * max_fmi).ceil().min(50.0) || max_fmi <= 0.25 {
        ChecklistStatus::Info
    } else {
        ChecklistStatus::Warn
    };
    out.checklist.push(checklist_item(
        "Multiple imputation pooling & FMI",
        adequacy_status,
        Some(format!("m = {}, {} missing cell(s), max FMI = {:.3}", res.m, res.total_missing, max_fmi)),
        "Chained equations use Type-1 predictive mean matching with posterior parameter draws and Barnard–Rubin small-sample df; higher FMI indicates greater between-imputation missingness uncertainty.",
    ));
}
