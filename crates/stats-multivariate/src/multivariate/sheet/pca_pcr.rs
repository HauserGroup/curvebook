//! Unsupervised PCA and Principal Component Regression (PCR) `ResultSheet` builders.

use curvebook_doc::{
    AnalysisSpec, ChecklistStatus, DataSheet, PcaRetentionRule, ResultCell, ResultSheet, ResultTabKind, TableArchetype, VariableRole,
};
use curvebook_math::SafeClamp;
use curvebook_math::dist::student_t_two_sided_p;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::SummaryMoments;
use curvebook_math::varies_only_by_rounding;

use super::super::pca::{compute_pca_extra_matrices, select_pca_retained_components};
use super::super::types::PcaResult;
use super::extract::{extract_complete_matrix_rows_with_accounting, extract_raw_optional_columns};
use curvebook_stats_core::common::{
    append_ignored_text_checklist_and_footnote, build_tab, checklist_item, count_cell, finite_ci_cell, init_result_sheet, num_cell, opt_num_cell,
    p_cell_at_alpha, push_scalar, sanitize_result_sheet_floats, t_crit_two_sided,
};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_regression::regression::multiple_linear_regression;

fn squared_unit_cell(v: f64, overflowed: &mut bool) -> ResultCell {
    if v.is_finite() {
        num_cell(v)
    } else if v.is_infinite() {
        *overflowed = true;
        ResultCell::Text(String::from("Exceeds f64 range"))
    } else {
        ResultCell::Empty
    }
}

fn append_pca_extra_matrix_tabs(
    out: &mut ResultSheet,
    mat: &DenseMatrix,
    pca: &PcaResult,
    var_labels: &[String],
    obs_labels: &[String],
) -> Result<(), StatsError> {
    let pc_labels_all: Vec<String> = (1..=pca.eigenvalues.len()).map(|i| format!("PC{i}")).collect();
    let extra = compute_pca_extra_matrices(mat, pca)?;
    let scaled_rows: Vec<Vec<ResultCell>> = extra.scaled_data.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
    out.tabs.push(build_tab(
        "pca-standardized-data",
        if pca.standardized { "PCA standardized data matrix" } else { "PCA centered data matrix" },
        ResultTabKind::Residuals,
        var_labels.to_vec(),
        obs_labels.to_vec(),
        scaled_rows,
    ));
    let mut cov_overflow = false;
    let cov_rows: Vec<Vec<ResultCell>> =
        extra.cov_or_corr.iter().map(|r| r.iter().map(|&v| squared_unit_cell(v, &mut cov_overflow)).collect()).collect();
    let mut cov_tab = build_tab(
        "pca-cov-corr-matrix",
        if pca.standardized { "PCA correlation matrix" } else { "PCA covariance matrix" },
        ResultTabKind::CovarianceMatrix,
        var_labels.to_vec(),
        var_labels.to_vec(),
        cov_rows,
    );
    if cov_overflow {
        cov_tab.footnotes.push(String::from(
            "One or more squared-unit covariance entries exceed IEEE-754 f64::MAX (~1.8e308); loadings, variance proportions, scores, and squared cosines remain exact.",
        ));
    }
    out.tabs.push(cov_tab);
    let cos2_rows: Vec<Vec<ResultCell>> = extra.variable_cos2.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
    out.tabs.push(build_tab(
        "pca-squared-cosines",
        "PCA variable squared cosines (cos^2)",
        ResultTabKind::Diagnostics,
        pc_labels_all.clone(),
        var_labels.to_vec(),
        cos2_rows,
    ));
    let contrib_rows: Vec<Vec<ResultCell>> = pca.variable_contributions_pct.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
    out.tabs.push(build_tab(
        "pca-variable-contributions",
        "PCA variable contributions (%)",
        ResultTabKind::Diagnostics,
        pc_labels_all,
        var_labels.to_vec(),
        contrib_rows,
    ));
    Ok(())
}

#[derive(Clone, Copy)]
pub(super) struct PcaBranchOpts<'a> {
    pub(super) standardize: bool,
    pub(super) parallel_analysis_seed: Option<u64>,
    pub(super) retention_rule: PcaRetentionRule,
    pub(super) emit_extra_matrices: bool,
    pub(super) cancelled: Option<&'a std::sync::atomic::AtomicBool>,
}

pub(super) fn run_unsupervised_pca_branch(
    out: &mut ResultSheet,
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    opts: PcaBranchOpts<'_>,
) -> Result<(), CancellableStatsError> {
    let PcaBranchOpts { standardize, parallel_analysis_seed, retention_rule, emit_extra_matrices, cancelled } = opts;
    let extracted = extract_complete_matrix_rows_with_accounting(sheet, &spec.selected_data_sets)?;
    let (labels, obs_labels, rows) = (extracted.labels, extracted.obs_labels, extracted.rows);
    let n = rows.len();
    let p = labels.len();
    let flat: Vec<f64> = rows.into_iter().flat_map(|r| r.into_iter()).collect();
    let mat = DenseMatrix::from_row_major(n, p, flat)?;
    let pca = super::super::pca::pca_analysis_cancellable(&mat, &labels, standardize, parallel_analysis_seed, cancelled)?;
    let retained = select_pca_retained_components(&pca, retention_rule)?;
    append_pca_outputs(out, &pca, labels.clone(), retained, retention_rule, parallel_analysis_seed);
    let pc_labels_all: Vec<String> = (1..=pca.eigenvalues.len()).map(|i| format!("PC{i}")).collect();
    let score_rows_all: Vec<Vec<ResultCell>> = pca.scores.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
    if emit_extra_matrices {
        append_pca_extra_matrix_tabs(out, &mat, &pca, &labels, &obs_labels)?;
    }
    out.tabs.push(build_tab("pca-scores", "PCA observation component scores", ResultTabKind::Residuals, pc_labels_all, obs_labels, score_rows_all));
    out.observation_accounting = Some(extracted.accounting);
    append_ignored_text_checklist_and_footnote(out, "PCA", &extracted.ignored_non_numeric);
    Ok(())
}

fn append_pca_outputs(
    out: &mut ResultSheet,
    pca: &PcaResult,
    labels: Vec<String>,
    retained_pcs: usize,
    retention_rule: PcaRetentionRule,
    parallel_analysis_seed: Option<u64>,
) {
    if let Some(ev1) = pca.eigenvalues.first() {
        push_scalar(out, "PC1 eigenvalue", None, *ev1);
    }
    if let Some(vp1) = pca.variance_proportion.first() {
        push_scalar(out, "PC1 variance proportion", None, *vp1);
    }
    push_scalar(out, "Kaiser retained PCs", None, pca.kaiser_components as f64);
    push_scalar(out, "Retained PCs", None, retained_pcs as f64);
    if let Some(seed) = parallel_analysis_seed
        && seed <= curvebook_doc::BootstrapCiSpec::MAX_SEED
    {
        push_scalar(out, "ParallelAnalysisSeed", None, seed as f64);
    }

    let mut headers = vec![String::from("Eigenvalue"), String::from("Variance %"), String::from("Cumulative %")];
    if pca.parallel_analysis_thresholds.is_some() {
        headers.push(String::from("Parallel Analysis (95th pct)"));
    }
    let mut pc_labels = Vec::with_capacity(pca.eigenvalues.len());
    let mut scree_rows = Vec::with_capacity(pca.eigenvalues.len());
    let mut eig_overflow = false;
    for (idx, &ev) in pca.eigenvalues.iter().enumerate() {
        pc_labels.push(format!("PC{}", idx + 1));
        let mut r = vec![
            squared_unit_cell(ev, &mut eig_overflow),
            num_cell(100.0 * pca.variance_proportion[idx]),
            num_cell(100.0 * pca.cumulative_proportion[idx]),
        ];
        if let Some(pa) = &pca.parallel_analysis_thresholds {
            r.push(pa.get(idx).copied().map_or(ResultCell::Empty, |v| squared_unit_cell(v, &mut eig_overflow)));
        }
        scree_rows.push(r);
    }
    let mut scree_tab = build_tab("pca-eigenvalues", "PCA eigenvalues & scree", ResultTabKind::MainSummary, headers, pc_labels.clone(), scree_rows);
    if eig_overflow {
        scree_tab.footnotes.push(String::from(
            "Raw squared-unit eigenvalues exceed IEEE-754 f64::MAX (~1.8e308); variance proportions, cumulative variance, loadings, scores, Kaiser count, and parallel analysis retention count remain exact.",
        ));
        out.checklist.push(checklist_item(
            "Squared-unit PCA scale overflow",
            ChecklistStatus::Warn,
            Some(String::from("Eigenvalues exceed f64::MAX (~1.8e308)")),
            "Unstandardized input magnitudes exceed ~1e154 so squared-unit eigenvalues/covariances overflow IEEE-754 f64; scale-invariant variance proportions, loadings, and retention counts were computed on power-of-two scaled coordinates.",
        ));
    }
    out.tabs.push(scree_tab);

    let load_rows: Vec<Vec<ResultCell>> = pca.loadings.iter().map(|r| r.iter().map(|&v| num_cell(v)).collect()).collect();
    out.tabs.push(build_tab("pca-loadings", "PCA component loadings", ResultTabKind::ParametersAndConfidenceIntervals, pc_labels, labels, load_rows));

    let rule_desc = match retention_rule {
        PcaRetentionRule::KaiserOrParallel => String::from("Kaiser / Parallel Analysis"),
        PcaRetentionRule::EigenvalueCutoff(c) => format!("Eigenvalue > {c:.4}"),
        PcaRetentionRule::FixedCount(k) => format!("Fixed {k} component(s)"),
        PcaRetentionRule::CumulativeVariancePercent(pct) => format!("Cumulative variance >= {pct:.1}%"),
        PcaRetentionRule::SelectAll => String::from("Select all components"),
    };
    let (retention_title, retention_explanation) = if parallel_analysis_seed.is_some() {
        (
            "Component retention (Kaiser & Parallel Analysis)",
            "Horn's parallel analysis compares empirical eigenvalues to 95th-percentile eigenvalues of uncorrelated Gaussian matrices.",
        )
    } else {
        (
            "Component retention",
            "Components were retained using the configured rule; Kaiser's criterion count is reported for reference (Horn's parallel analysis was not run).",
        )
    };
    out.checklist.push(checklist_item(
        retention_title,
        ChecklistStatus::Info,
        Some(format!(
            "Retained = {retained_pcs} PCs ({rule_desc}); Kaiser = {} PCs{}",
            pca.kaiser_components,
            pca.parallel_analysis_components.map_or(String::new(), |c| format!(", Parallel Analysis = {c} PCs"))
        )),
        retention_explanation,
    ));
}

fn validate_pcr_column_indices(sheet: &DataSheet, selected: &[usize], outcome_col: usize) -> Result<Vec<usize>, StatsError> {
    let raw = extract_raw_optional_columns(sheet)?;
    if outcome_col >= raw.cols.len() {
        return Err(StatsError::MissingColumn { index: outcome_col });
    }
    let is_excluded_role = |col: usize| {
        raw.is_label.get(col).copied().unwrap_or(false)
            || matches!(
                &sheet.archetype,
                TableArchetype::MultipleVariables(mv)
                    if mv.variables.get(col).is_some_and(|v| matches!(v.role, VariableRole::Label | VariableRole::Categorical))
            )
    };
    if is_excluded_role(outcome_col) {
        return Err(StatsError::InvalidParameter { name: "pcr_outcome_column", value: outcome_col as f64 });
    }
    let mut pred_indices = Vec::new();
    if selected.is_empty() {
        for (col, values) in raw.cols.iter().enumerate() {
            if col != outcome_col && !is_excluded_role(col) && values.iter().any(Option::is_some) {
                pred_indices.push(col);
            }
        }
    } else {
        for &col in selected {
            if col >= raw.cols.len() {
                return Err(StatsError::MissingColumn { index: col });
            }
            if col == outcome_col {
                return Err(StatsError::InvalidParameter { name: "pcr_outcome_column", value: outcome_col as f64 });
            }
            if is_excluded_role(col) {
                return Err(StatsError::InvalidParameter { name: "selected_data_sets", value: col as f64 });
            }
            if !pred_indices.contains(&col) {
                pred_indices.push(col);
            }
        }
    }
    if pred_indices.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "PCR predictors", required: 2, actual: pred_indices.len() });
    }
    Ok(pred_indices)
}

fn pow2_scale_for_max(max_abs: f64) -> (f64, f64) {
    if !max_abs.is_finite() || max_abs <= 0.0 || (1.0e-120..=1.0e120).contains(&max_abs) {
        return (1.0, 1.0);
    }
    let exp_bits = ((max_abs.to_bits() >> 52) & 0x7ff) as i32;
    let unbiased = (exp_bits - 1023).clamp_or_lo(-950, 950);
    let scale = f64::from_bits(((unbiased + 1023) as u64) << 52);
    let inv_scale = f64::from_bits(((-unbiased + 1023) as u64) << 52);
    (scale, inv_scale)
}

fn scaled_mul_div(a: f64, b: f64, denom: f64) -> f64 {
    let prod = a * b;
    if prod.is_finite() && prod != 0.0 { prod / denom } else { a * (b / denom) }
}

pub(super) fn run_pcr_branch(
    sheet: &DataSheet,
    spec: &AnalysisSpec,
    outcome_col: usize,
    opts: PcaBranchOpts<'_>,
) -> Result<ResultSheet, CancellableStatsError> {
    let PcaBranchOpts { standardize, parallel_analysis_seed, retention_rule, emit_extra_matrices, cancelled } = opts;
    let pred_indices = validate_pcr_column_indices(sheet, &spec.selected_data_sets, outcome_col)?;
    let p = pred_indices.len();
    let mut combined_cols = pred_indices;
    combined_cols.push(outcome_col);

    let extracted = extract_complete_matrix_rows_with_accounting(sheet, &combined_cols)?;
    let (mut all_labels, obs_labels, rows) = (extracted.labels, extracted.obs_labels, extracted.rows);
    let outcome_label = all_labels.pop().unwrap_or_else(|| format!("Column {}", outcome_col + 1));
    let pred_labels = all_labels;
    let n = rows.len();

    let mut flat_x = Vec::with_capacity(n * p);
    let mut y = Vec::with_capacity(n);
    let mut col_vals = vec![Vec::with_capacity(n); p];
    for row in &rows {
        for (j, &xv) in row[..p].iter().enumerate() {
            flat_x.push(xv);
            col_vals[j].push(xv);
        }
        y.push(row[p]);
    }
    let y_moments = SummaryMoments::from_slice(&y)?;
    let y_sd = y_moments.sample_sd().unwrap_or(0.0);
    if varies_only_by_rounding(&y) || !y_sd.is_finite() || y_sd <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "PCR outcome column" }.into());
    }

    let x_mat = DenseMatrix::from_row_major(n, p, flat_x)?;
    let pca = super::super::pca::pca_analysis_cancellable(&x_mat, &pred_labels, standardize, parallel_analysis_seed, cancelled)?;

    let k_avail = pca.loadings.first().map_or(0, Vec::len).min(pca.scores.first().map_or(0, Vec::len));
    if k_avail == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "PCR components", required: 1, actual: 0 }.into());
    }
    let min_vp = (16.0 * f64::EPSILON) * (16.0 * f64::EPSILON);
    let non_null_k = (0..k_avail)
        .take_while(|&c| {
            let vp = pca.variance_proportion.get(c).copied().unwrap_or(0.0);
            if !vp.is_finite() || vp <= min_vp {
                return false;
            }
            let score_col: Vec<f64> = pca.scores.iter().map(|r| r[c]).collect();
            !varies_only_by_rounding(&score_col)
        })
        .count();
    if non_null_k == 0 {
        return Err(StatsError::ZeroVariance { context: "PCR principal components" }.into());
    }
    let k_raw = select_pca_retained_components(&pca, retention_rule)?.max(1);
    let k_ret = k_raw.min(non_null_k).min(n.saturating_sub(2)).max(1);
    if n < k_ret + 2 {
        return Err(StatsError::InsufficientSampleSize { context: "PCR observations", required: k_ret + 2, actual: n }.into());
    }

    let y_max = y.iter().map(|v| v.abs()).fold(0.0_f64, f64::max);
    let (y_scale, inv_y_scale) = pow2_scale_for_max(y_max);
    let y_scaled: Vec<f64> = if y_scale != 1.0 { y.iter().map(|&v| v * inv_y_scale).collect() } else { y.clone() };
    let z_inv_scales: Vec<f64> = (0..k_ret)
        .map(|c| {
            let max_c = pca.scores.iter().map(|r| r[c].abs()).fold(0.0_f64, f64::max);
            pow2_scale_for_max(max_c).1
        })
        .collect();
    let mut score_data = Vec::with_capacity(n * (k_ret + 1));
    for score_row in &pca.scores {
        score_data.push(1.0);
        for (c, &inv_zs) in z_inv_scales.iter().enumerate() {
            score_data.push(score_row[c] * inv_zs);
        }
    }
    let score_mat = DenseMatrix::from_row_major(n, k_ret + 1, score_data)?;
    let mut pc_names = Vec::with_capacity(k_ret + 1);
    pc_names.push(String::from("Intercept"));
    for c in 1..=k_ret {
        pc_names.push(format!("PC{c}"));
    }
    let pc_reg = multiple_linear_regression(&score_mat, &y_scaled, &pc_names, true, true, spec.confidence_level)?;

    let mut means = Vec::with_capacity(p);
    let mut scales = Vec::with_capacity(p);
    for vals in &col_vals {
        let m = SummaryMoments::from_slice(vals)?;
        means.push(m.mean);
        let scale = if standardize { m.sample_sd().ok().filter(|&s| s.is_finite() && s > 0.0).unwrap_or(1.0) } else { 1.0 };
        scales.push(scale);
    }

    // Build separated-scale linear back-transformation rows `(raw_weights, row_divisor)` mapping
    // scaled PC-space estimates `[gamma_u0, gamma_u1..gamma_uk]` -> original predictor coefficients
    // `[beta_0, beta_1..beta_p]` without underflowing/overflowing `w_jc^2` at `1e±165`.
    let mut transform_rows: Vec<(Vec<f64>, f64)> = Vec::with_capacity(p + 1);
    let mut intercept_row = vec![0.0_f64; k_ret + 1];
    intercept_row[0] = 1.0;
    for j in 0..p {
        let mean_over_scale = means[j] / scales[j];
        for c in 0..k_ret {
            intercept_row[c + 1] -= mean_over_scale * (pca.loadings[j][c] * z_inv_scales[c]);
        }
    }
    transform_rows.push((intercept_row, 1.0));
    for j in 0..p {
        let mut pred_row = vec![0.0_f64; k_ret + 1];
        for c in 0..k_ret {
            pred_row[c + 1] = pca.loadings[j][c] * z_inv_scales[c];
        }
        transform_rows.push((pred_row, scales[j]));
    }

    let df_res = pc_reg.df_residual;
    let alpha = spec.confidence_level.alpha();
    let p_fmt = spec.p_value_format;
    let ci_header = format!("{}% CI", spec.confidence_level.percent());
    let t_crit = if df_res > 0.0 { t_crit_two_sided(spec.confidence_level, df_res)? } else { f64::NAN };
    let gamma: Vec<f64> = pc_reg.terms.iter().map(|t| t.estimate).collect();
    let mut back_rows = Vec::with_capacity(p + 1);
    let mut back_names = Vec::with_capacity(p + 1);
    back_names.push(String::from("Intercept"));
    back_names.extend(pred_labels.iter().cloned());

    for (a_row, row_div) in &transform_rows {
        let max_a = a_row.iter().enumerate().filter(|&(idx, _)| idx == 0 || gamma[idx].is_finite()).map(|(_, &a)| a.abs()).fold(0.0_f64, f64::max);
        let (est_u, se_u) = if max_a <= 0.0 || !max_a.is_finite() {
            (0.0, 0.0)
        } else {
            let u_row: Vec<f64> =
                a_row.iter().enumerate().map(|(idx, &a)| if idx > 0 && !gamma[idx].is_finite() { 0.0 } else { a / max_a }).collect();
            let est_unit: f64 = u_row.iter().zip(&gamma).enumerate().map(|(idx, (&u, &g))| if idx > 0 && !g.is_finite() { 0.0 } else { u * g }).sum();
            let var_unit = if pc_reg.cov_beta.len() == k_ret + 1 {
                let mut v = 0.0_f64;
                for (a_idx, &ua) in u_row.iter().enumerate() {
                    if a_idx > 0 && !gamma[a_idx].is_finite() {
                        continue;
                    }
                    for (b_idx, &ub) in u_row.iter().enumerate() {
                        if b_idx > 0 && !gamma[b_idx].is_finite() {
                            continue;
                        }
                        v += ua * pc_reg.cov_beta[a_idx][b_idx] * ub;
                    }
                }
                if v.is_finite() { v.max(0.0) } else { f64::NAN }
            } else {
                let v: f64 = u_row
                    .iter()
                    .zip(&pc_reg.terms)
                    .enumerate()
                    .map(|(idx, (&u, t))| if idx > 0 && !t.estimate.is_finite() { 0.0 } else { (u * t.se).powi(2) })
                    .sum();
                if v.is_finite() { v.max(0.0) } else { f64::NAN }
            };
            (est_unit, var_unit.sqrt())
        };
        let row_scale = scaled_mul_div(max_a, y_scale, *row_div);
        let est = est_u * row_scale;
        let se = se_u * row_scale;
        let t_stat = if se_u.is_finite() && se_u > 0.0 { est_u / se_u } else { f64::NAN };
        let p_val = if t_stat.is_finite() && df_res > 0.0 { student_t_two_sided_p(t_stat, df_res)? } else { f64::NAN };
        let ci =
            if se.is_finite() && se > 0.0 && t_crit.is_finite() { finite_ci_cell(est - t_crit * se, est + t_crit * se) } else { ResultCell::Empty };
        back_rows.push(vec![num_cell(est), num_cell(se), num_cell(t_stat), p_cell_at_alpha(p_val, p_fmt, alpha), ci]);
    }

    let residual_sd = pc_reg.residual_sd * y_scale;
    let rmse = (pc_reg.rss / (n as f64)).sqrt() * y_scale;
    let ic_shift = if y_scale != 1.0 { 2.0 * (n as f64) * y_scale.ln() } else { 0.0 };
    let aic = pc_reg.aic + ic_shift;
    let bic = pc_reg.bic + ic_shift;
    let mut out = init_result_sheet(spec)?;
    push_scalar(&mut out, "PCR R squared", None, pc_reg.r_squared);
    push_scalar(&mut out, "PCR Adjusted R squared", None, pc_reg.adjusted_r_squared);
    push_scalar(&mut out, "PCR F statistic", None, pc_reg.f_statistic);
    push_scalar(&mut out, "PCR F P value", None, pc_reg.f_p_value);
    push_scalar(&mut out, "PCR Sy.x", None, residual_sd);
    push_scalar(&mut out, "PCR RMSE", None, rmse);
    push_scalar(&mut out, "PCR Retained components", None, k_ret as f64);
    push_scalar(&mut out, "PCR Predictor count", None, p as f64);
    push_scalar(&mut out, "PCR Observation count", None, n as f64);
    append_pca_outputs(&mut out, &pca, pred_labels.clone(), k_ret, retention_rule, parallel_analysis_seed);
    if emit_extra_matrices {
        append_pca_extra_matrix_tabs(&mut out, &x_mat, &pca, &pred_labels, &obs_labels)?;
    }

    out.tabs.insert(
        0,
        build_tab(
            "pcr-summary",
            "PCR model summary",
            ResultTabKind::MainSummary,
            vec![String::from("Value")],
            vec![
                format!("Outcome ({outcome_label})"),
                String::from("Retained components (k)"),
                String::from("R squared"),
                String::from("Adjusted R squared"),
                String::from("F statistic"),
                String::from("F P value"),
                String::from("Residual SD (Sy.x)"),
                String::from("RMSE"),
                String::from("AIC"),
                String::from("BIC"),
                String::from("Observations (n)"),
                String::from("Predictors (p)"),
            ],
            vec![
                vec![ResultCell::Text(outcome_label.clone())],
                vec![count_cell(k_ret)],
                vec![num_cell(pc_reg.r_squared)],
                vec![num_cell(pc_reg.adjusted_r_squared)],
                vec![num_cell(pc_reg.f_statistic)],
                vec![p_cell_at_alpha(pc_reg.f_p_value, p_fmt, alpha)],
                vec![num_cell(residual_sd)],
                vec![num_cell(rmse)],
                vec![num_cell(aic)],
                vec![num_cell(bic)],
                vec![count_cell(n)],
                vec![count_cell(p)],
            ],
        ),
    );
    out.tabs.insert(
        1,
        build_tab(
            "pcr-predictors",
            "PCR predictor coefficients (original scale)",
            ResultTabKind::ParametersAndConfidenceIntervals,
            vec![String::from("Estimate"), String::from("SE"), String::from("t"), String::from("P value"), ci_header.clone()],
            back_names,
            back_rows,
        ),
    );
    let comp_rows: Vec<Vec<ResultCell>> = pc_reg
        .terms
        .iter()
        .enumerate()
        .map(|(idx, t)| {
            let factor = if idx == 0 { y_scale } else { y_scale * z_inv_scales[idx - 1] };
            let est = t.estimate * factor;
            let se = t.se * factor;
            let ci_cell = if se.is_finite() && se > 0.0 { finite_ci_cell(t.ci.0 * factor, t.ci.1 * factor) } else { ResultCell::Empty };
            vec![num_cell(est), num_cell(se), num_cell(t.t_statistic), p_cell_at_alpha(t.p_value, p_fmt, alpha), ci_cell, opt_num_cell(t.vif)]
        })
        .collect();
    let comp_names: Vec<String> = pc_reg.terms.iter().map(|t| t.name.clone()).collect();
    out.tabs.insert(
        2,
        build_tab(
            "pcr-components",
            "PCR retained principal component regression",
            ResultTabKind::ParametersAndConfidenceIntervals,
            vec![String::from("Estimate"), String::from("SE"), String::from("t"), String::from("P value"), ci_header, String::from("VIF")],
            comp_names,
            comp_rows,
        ),
    );
    let diag_rows: Vec<Vec<ResultCell>> = (0..n)
        .map(|i| {
            vec![
                num_cell(y[i]),
                num_cell(pc_reg.fitted[i] * y_scale),
                num_cell(pc_reg.residuals[i] * y_scale),
                num_cell(pc_reg.leverage[i]),
                num_cell(pc_reg.cooks_distance[i]),
            ]
        })
        .collect();
    out.tabs.insert(
        3,
        build_tab(
            "pcr-diagnostics",
            "PCR fitted values & residuals",
            ResultTabKind::Diagnostics,
            vec![
                format!("Observed ({outcome_label})"),
                String::from("Predicted Y"),
                String::from("Residual"),
                String::from("Leverage"),
                String::from("Cook's D"),
            ],
            obs_labels,
            diag_rows,
        ),
    );
    out.checklist.push(checklist_item(
        "Supervised PCR outcome exclusion (target leakage guard)",
        ChecklistStatus::Info,
        Some(format!("Outcome = `{outcome_label}` (col {outcome_col}), retained PCs = {k_ret}/{k_avail}")),
        "Outcome column was strictly excluded from PCA decomposition and regressed on retained orthogonal component scores.",
    ));
    out.observation_accounting = Some(extracted.accounting);
    append_ignored_text_checklist_and_footnote(&mut out, "PCR", &extracted.ignored_non_numeric);
    sanitize_result_sheet_floats(&mut out)?;
    Ok(out)
}
