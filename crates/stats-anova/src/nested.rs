//! Nested (hierarchical) one-way ANOVA and the nested *t*-test.
//!
//! References:
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.
//! - Satterthwaite, F. E. (1946). An approximate distribution of estimates of variance components.
//!   *Biometrics Bulletin* 2(6):110–114. doi:10.2307/3002019
//! - Kenward, M. G., & Roger, J. H. (1997). Small sample inference for fixed effects from
//!   restricted maximum likelihood. *Biometrics* 53(3):983–997. doi:10.2307/2533558

use curvebook_doc::MixedModelDfMethod;
use curvebook_math::dist::f_sf;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::sum::{NeumaierSum, SummaryMoments};

use crate::effect_sizes::{clamp_ss_roundoff, constant_response, f_ratio_p, pow2_scale_exp, scale_pow2, scaled_diff, scaled_weighted_mean};
use crate::factorial::checked_dense_vec;
use crate::reml::{RemlContrastCore, fit_random_intercept_reml_with_method_and_core};
use crate::results::NestedAnovaResult;
use curvebook_stats_core::error::StatsError;

/// Fit nested hierarchical one-way ANOVA (Groups -> Biological-Unit Subclusters -> Technical
/// Replicates), computing exact Satterthwaite / Fai & Cornelius (1996) and Kenward & Roger (1997)
/// denominator degrees of freedom for unequal cluster sizes and variance components
/// `(sigma_subcluster^2, sigma_error^2)`.
///
/// The two-level nested partition (groups, subclusters within groups, error) and the subcluster
/// *F*-test follow Zar (2010, ch. 15). The among-groups test is the REML small-sample
/// Kenward–Roger Wald *F*-test from [`fit_random_intercept_reml`](crate::fit_random_intercept_reml) (Patterson & Thompson, 1971;
/// Kenward & Roger, 1997). For two groups, the nested `t` is the signed square root of that
/// adjusted Wald *F*.
pub fn nested_one_way_anova(table: &curvebook_doc::NestedTable, two_group_t_test: bool) -> Result<NestedAnovaResult, StatsError> {
    nested_one_way_anova_with_df_method(table, two_group_t_test, MixedModelDfMethod::KenwardRoger)
}

/// Variant of [`nested_one_way_anova`] selecting [`MixedModelDfMethod`] (Kenward–Roger vs Satterthwaite)
/// for the among-groups REML Wald *F* / nested *t* test and denominator *df*.
pub fn nested_one_way_anova_with_df_method(
    table: &curvebook_doc::NestedTable,
    two_group_t_test: bool,
    df_method: MixedModelDfMethod,
) -> Result<NestedAnovaResult, StatsError> {
    let selected: Vec<usize> = (0..table.groups.len()).collect();
    nested_one_way_anova_selected(table, &selected, two_group_t_test, df_method)
}

pub(crate) fn nested_one_way_anova_selected(
    table: &curvebook_doc::NestedTable,
    selected_groups: &[usize],
    two_group_t_test: bool,
    df_method: MixedModelDfMethod,
) -> Result<NestedAnovaResult, StatsError> {
    nested_one_way_anova_with_reml_status(table, selected_groups, two_group_t_test, df_method).map(|(res, _, _, _)| res)
}

pub(crate) fn nested_one_way_anova_with_reml_status(
    table: &curvebook_doc::NestedTable,
    selected_groups: &[usize],
    two_group_t_test: bool,
    df_method: MixedModelDfMethod,
) -> Result<(NestedAnovaResult, RemlContrastCore, bool, bool), StatsError> {
    let g_count = selected_groups.len();
    if g_count < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "nested ANOVA groups", required: 2, actual: g_count });
    }
    if two_group_t_test && g_count != 2 {
        return Err(StatsError::InvalidParameter { name: "nested_t_test_groups", value: g_count as f64 });
    }

    let mut group_labels = Vec::with_capacity(g_count);
    let mut group_n = Vec::with_capacity(g_count);
    let mut subcluster_data: Vec<(usize, Vec<f64>)> = Vec::new();
    let mut total_obs = 0_usize;

    for (local_g_idx, &orig_g_idx) in selected_groups.iter().enumerate() {
        let group = table.groups.get(orig_g_idx).ok_or(StatsError::MissingColumn { index: orig_g_idx })?;
        group_labels.push(group.title.clone());
        let mut g_n = 0_usize;
        for b_idx in 0..group.biological_unit_count() {
            let reps = table.active_technical_replicates(orig_g_idx, b_idx);
            if !reps.is_empty() {
                g_n += reps.len();
                total_obs += reps.len();
                subcluster_data.push((local_g_idx, reps));
            }
        }
        if g_n == 0 {
            let title = group.title.trim();
            return Err(StatsError::ReferenceLevelWithoutData {
                level: if title.is_empty() { format!("Column {}", orig_g_idx + 1) } else { title.to_owned() },
            });
        }
        group_n.push(g_n);
    }

    // A response that varies only by rounding is analysed as exactly zero around its level.
    let constant = constant_response(&subcluster_data.iter().flat_map(|(_, reps)| reps.iter().copied()).collect::<Vec<f64>>());
    if constant.is_some() {
        subcluster_data.iter_mut().for_each(|(_, reps)| reps.fill(0.0));
    }

    let n_subclusters = subcluster_data.len();
    if n_subclusters <= g_count {
        return Err(StatsError::InsufficientSampleSize { context: "nested subclusters", required: g_count + 1, actual: n_subclusters });
    }
    if total_obs <= n_subclusters {
        return Err(StatsError::InsufficientSampleSize { context: "nested technical replicates", required: n_subclusters + 1, actual: total_obs });
    }

    let mut sub_moments = Vec::with_capacity(n_subclusters);
    let mut data_max_abs = 0.0_f64;
    for (_, reps) in &subcluster_data {
        let m = SummaryMoments::from_slice(reps)?;
        for &v in reps {
            data_max_abs = data_max_abs.max(v.abs());
        }
        sub_moments.push(m);
    }
    let grand_mean = scaled_weighted_mean(subcluster_data.iter().zip(&sub_moments).map(|((_, reps), m)| (reps.len() as f64, m.mean)));
    let group_means: Vec<f64> = (0..g_count)
        .map(|g| {
            scaled_weighted_mean(
                subcluster_data.iter().zip(&sub_moments).filter(|((g_idx, _), _)| *g_idx == g).map(|((_, reps), m)| (reps.len() as f64, m.mean)),
            )
        })
        .collect();

    let mut max_dev = 0.0_f64;
    for &gm in &group_means {
        max_dev = max_dev.max((0.5 * gm - 0.5 * grand_mean).abs() * 2.0);
    }
    for ((g_idx, _), m) in subcluster_data.iter().zip(sub_moments.iter()) {
        let (s_m, m2_m) = m.scaled_m2();
        max_dev = max_dev.max((0.5 * m.mean - 0.5 * group_means[*g_idx]).abs() * 2.0);
        if m2_m > 0.0 {
            max_dev = max_dev.max(s_m * m2_m.sqrt());
        }
    }
    let exp = if max_dev.is_finite() { pow2_scale_exp(max_dev) } else { 1023 };

    let mut ss_groups = NeumaierSum::new();
    let mut ss_sub = NeumaierSum::new();
    let mut ss_err = NeumaierSum::new();

    for (g_idx, &g_mean) in group_means.iter().enumerate() {
        let d = scaled_diff(g_mean, grand_mean, exp);
        ss_groups.add((group_n[g_idx] as f64) * d * d);
    }

    // Build REML matrix as well for exact unbalanced Satterthwaite & Kenward-Roger df.
    let mut x_data = checked_dense_vec(total_obs, g_count)?;
    let mut y_vec = Vec::with_capacity(total_obs);
    let mut cluster_ids = Vec::with_capacity(total_obs);
    let mut row_cursor = 0_usize;

    for (cid, ((g_idx, reps), m)) in subcluster_data.iter().zip(sub_moments.iter()).enumerate() {
        let g_mean = group_means[*g_idx];
        let n_ij = reps.len() as f64;
        let d_sub = scaled_diff(m.mean, g_mean, exp);
        ss_sub.add(n_ij * d_sub * d_sub);
        let (s_m, m2_m) = m.scaled_m2();
        if m2_m > 0.0 {
            let r = scale_pow2(s_m, -exp);
            ss_err.add(m2_m * (r * r));
        }

        for &v in reps {
            x_data[row_cursor * g_count] = 1.0;
            if *g_idx > 0 {
                x_data[row_cursor * g_count + *g_idx] = 1.0;
            }
            y_vec.push(v);
            cluster_ids.push(cid);
            row_cursor += 1;
        }
    }

    let scaled_max_abs = scale_pow2(data_max_abs, -exp);
    let ssg_s = clamp_ss_roundoff(ss_groups.total(), scaled_max_abs, total_obs);
    let sss_s = clamp_ss_roundoff(ss_sub.total(), scaled_max_abs, total_obs);
    let sse_s = clamp_ss_roundoff(ss_err.total(), scaled_max_abs, total_obs);

    let df1_g = (g_count - 1) as f64;
    let df1_sub = (n_subclusters - g_count) as f64;
    let df2_err = (total_obs - n_subclusters) as f64;

    let msg_s = ssg_s / df1_g;
    let mss_s = sss_s / df1_sub;
    let mse_s = sse_s / df2_err;

    let (f_sub, p_sub) = f_ratio_p(mss_s, mse_s, df1_sub, df2_err)?;

    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);
    let ssg = unscale_ss(ssg_s);
    let sss = unscale_ss(sss_s);
    let sse = unscale_ss(sse_s);
    let msg = unscale_ss(msg_s);
    let mss = unscale_ss(mss_s);
    let mse = unscale_ss(mse_s);

    let x_mat = DenseMatrix::from_row_major(total_obs, g_count, x_data)?;
    let (reml, mut core) = fit_random_intercept_reml_with_method_and_core(&x_mat, &y_vec, &cluster_ids, &[("Group", 1, g_count - 1)], df_method)?;

    if let Some(level) = constant {
        core.restore_intercept(level);
    }

    let f_g = reml.fixed_terms.first().and_then(|t| t.f_statistic).unwrap_or(if mss_s > 0.0 {
        msg_s / mss_s
    } else if msg_s > 0.0 {
        f64::INFINITY
    } else {
        0.0
    });
    let df2_satt = reml.satterthwaite_df.first().copied().unwrap_or(df1_sub);
    let df2_kr = reml.kenward_roger_df.first().copied().unwrap_or(df1_sub);
    let df2_active = match df_method {
        MixedModelDfMethod::KenwardRoger => df2_kr,
        MixedModelDfMethod::Satterthwaite => df2_satt,
    };
    let p_g = match reml.fixed_terms.first().and_then(|t| t.p_value) {
        Some(p) => p,
        None => f_sf(f_g, df1_g, df2_active)?,
    };

    let t_nested = if two_group_t_test {
        // Treatment coding has E[y | group 0] = beta[0] and E[y | group 1] = beta[0] + beta[1],
        // so the REML GLS difference (mu_0 - mu_1) equals -beta[1] * y_scale.
        let gls_diff_0_minus_1 = -core.beta.get(1).copied().unwrap_or(0.0) * core.y_scale;
        let sign = if gls_diff_0_minus_1 >= 0.0 { 1.0 } else { -1.0 };
        Some(sign * f_g.sqrt())
    } else {
        None
    };

    Ok((
        NestedAnovaResult {
            group_labels,
            f_among_groups: f_g,
            df1_groups: df1_g,
            df2_groups_satterthwaite: df2_satt,
            df2_groups_kenward_roger: df2_kr,
            p_among_groups: p_g,
            t_nested,
            f_among_subclusters: f_sub,
            df1_subclusters: df1_sub,
            df2_error: df2_err,
            p_among_subclusters: p_sub,
            ss_groups: ssg,
            ss_subclusters: sss,
            ss_error: sse,
            ms_groups: msg,
            ms_subclusters: mss,
            ms_error: mse,
            variance_subclusters: reml.sigma2_random,
            variance_error: reml.sigma2_error,
            icc_subclusters: reml.icc,
            total_observations: total_obs,
        },
        core,
        reml.converged,
        reml.at_boundary,
    ))
}
