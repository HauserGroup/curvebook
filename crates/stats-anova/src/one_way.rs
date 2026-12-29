//! Ordinary, unequal-variance (Welch and Brown–Forsythe), summary-statistic, and repeated-measures
//! one-way ANOVA, with Mauchly sphericity and Greenhouse–Geisser / Huynh–Feldt corrections.
//!
//! References:
//! - Zar, J. H. (2010). *Biostatistical Analysis* (5th ed.). Pearson Prentice Hall.
//! - Maxwell, S. E., & Delaney, H. D. (2004). *Designing Experiments and Analyzing Data: A Model
//!   Comparison Perspective* (2nd ed.). Lawrence Erlbaum.
//! - NIST Statistical Reference Datasets (StRD), Analysis of Variance:
//!   <https://www.itl.nist.gov/div898/strd/anova/anova.html>
//! - Welch, B. L. (1951). On the comparison of several mean values: an alternative approach.
//!   *Biometrika* 38(3/4):330–336.
//! - Brown, M. B., & Forsythe, A. B. (1974b). The small sample behavior of some statistics which
//!   test the equality of several means. *Technometrics* 16(1):129–132.
//! - Mauchly, J. W. (1940). Significance test for sphericity of a normal *n*-variate distribution.
//!   *Annals of Mathematical Statistics* 11(2):204–209. doi:10.1214/aoms/1177731915
//! - Greenhouse, S. W., & Geisser, S. (1959). On methods in the analysis of profile data.
//!   *Psychometrika* 24(2):95–112. doi:10.1007/BF02289823
//! - Huynh, H., & Feldt, L. S. (1976). Estimation of the Box correction for degrees of freedom from
//!   sample data in randomized block and split-plot designs. *Journal of Educational Statistics*
//!   1(1):69–82. doi:10.3102/10769986001001069

use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_sf, f_sf};
use curvebook_math::linalg::{DenseMatrix, sym_eigen};
use curvebook_math::sum::{NeumaierSum, SummaryMoments, varies_only_by_rounding};

use crate::effect_sizes::{
    clamp_ss_roundoff, compute_anova_effect_sizes, constant_response, f_ratio_p, partial_eta_squared, pow2_scale_exp, scale_pow2,
    variance_homogeneity_tests,
};
use crate::factorial::checked_dense_vec;
use crate::reml::symmetrize_dense;
use crate::results::{
    OneWayAnovaResult, RmOneWayAnovaResult, SphericityResult, TrimmedGroupSummary, TrimmedMeansAnovaResult, UnequalVarianceAnovaResult,
    VarianceHomogeneityResult,
};
use curvebook_stats_core::common::validate_finite_slice;
use curvebook_stats_core::error::StatsError;
use curvebook_stats_core::multiplicity::GroupComparisonInput;
use curvebook_stats_core::primitives::summary::{summarize_trimmed_mean, validate_trim_proportion};

/// Exact power-of-two scaled residual mean square and total sum of squares accompanying an ANOVA
/// result so downstream post-hoc routines never lose precision on subnormal (`1e-300` / `5e-324`)
/// scales or confuse genuine zero residual variance with squaring underflow.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ScaledAnovaVariance {
    pub(crate) mse_scaled: f64,
    pub(crate) ss_total_scaled: f64,
    pub(crate) exp: i32,
}

/// Ordinary one-way ANOVA using two-pass `SummaryMoments` and `NeumaierSum` shifted by the grand
/// mean so stiff NIST StRD series (`SmLs01..09`, `SiRstv`, `AtmWtAg`) retain full precision.
///
/// Fixed-effects one-way ANOVA partition `SS_total = SS_between + SS_within` with
/// `F = MS_between / MS_within` on `(k - 1, N - k)` df (Zar, 2010, ch. 10), verified against the
/// NIST StRD ANOVA certified values.
pub fn ordinary_one_way_anova(groups: &[(&str, &[f64])], confidence: ConfidenceLevel) -> Result<OneWayAnovaResult, StatsError> {
    ordinary_one_way_anova_with_scale(groups, confidence).map(|(res, _)| res)
}

pub(crate) fn ordinary_one_way_anova_with_scale(
    groups: &[(&str, &[f64])],
    confidence: ConfidenceLevel,
) -> Result<(OneWayAnovaResult, ScaledAnovaVariance), StatsError> {
    let slices: Vec<&[f64]> = groups.iter().map(|(_, s)| *s).collect();
    let labels: Vec<String> = groups.iter().map(|(l, _)| (*l).to_owned()).collect();
    let (mut res, scaled_var) = ordinary_one_way_anova_slices(&slices, confidence)?;
    res.group_labels = labels;
    // Variance homogeneity tests (Bartlett and Brown-Forsythe) require n >= 2 in every group.
    if slices.iter().all(|s| s.len() >= 2) {
        res.variance_tests = variance_homogeneity_tests(&slices)?;
    }
    Ok((res, scaled_var))
}

pub(crate) fn ordinary_one_way_anova_slices(
    groups: &[&[f64]],
    confidence: ConfidenceLevel,
) -> Result<(OneWayAnovaResult, ScaledAnovaVariance), StatsError> {
    if groups.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: groups.len() });
    }
    let mut group_n = Vec::with_capacity(groups.len());
    let mut group_means = Vec::with_capacity(groups.len());
    let mut group_sds = Vec::with_capacity(groups.len());
    let mut group_scaled_m2 = Vec::with_capacity(groups.len());
    let mut total_n = 0_usize;
    let mut max_dev = 0.0_f64;

    for &g in groups {
        validate_finite_slice(g)?;
        let m = SummaryMoments::from_slice(g)?;
        // Per-group 1-ULP rounding dust at distinct group levels (e.g. [0.3, 0.3, 0.1+0.2] vs
        // [1.3, 1.3, 1.1+0.2]) has zero true within-group variance.
        let is_group_const = g.len() >= 2 && varies_only_by_rounding(g);
        let (s_i, m2_i) = if is_group_const { (0.0, 0.0) } else { m.scaled_m2() };
        if m2_i > 0.0 {
            max_dev = max_dev.max(s_i * m2_i.sqrt());
        }
        group_n.push(g.len());
        group_means.push(if is_group_const { g[0] } else { m.mean });
        group_sds.push(if is_group_const { 0.0 } else { m.sample_sd().unwrap_or(0.0) });
        group_scaled_m2.push((s_i, m2_i));
        total_n += g.len();
    }
    if total_n <= groups.len() {
        return Err(StatsError::InsufficientSampleSize { context: "ANOVA residual df", required: groups.len() + 1, actual: total_n });
    }
    let total_nf = total_n as f64;
    let mut grand_sum_acc = NeumaierSum::new();
    for (&n_i, &m_i) in group_n.iter().zip(group_means.iter()) {
        grand_sum_acc.add(((n_i as f64) / total_nf) * m_i);
    }
    let grand_mean_approx = grand_sum_acc.total();

    // Two-pass refinement on grand mean to preserve precision on large-offset datasets (SmLs07..09).
    let mut shift_corr = NeumaierSum::new();
    for (&n_i, &m_i) in group_n.iter().zip(group_means.iter()) {
        shift_corr.add(((n_i as f64) / total_nf) * (m_i - grand_mean_approx));
    }
    let grand_mean = grand_mean_approx + shift_corr.total();

    for &m_i in &group_means {
        max_dev = max_dev.max((m_i - grand_mean).abs());
    }
    let exp = pow2_scale_exp(max_dev);

    let mut ss_within_acc = NeumaierSum::new();
    for &(s_i, m2_i) in &group_scaled_m2 {
        if m2_i > 0.0 {
            let r = scale_pow2(s_i, -exp);
            ss_within_acc.add(m2_i * (r * r));
        }
    }
    let mut ss_between_acc = NeumaierSum::new();
    for (&n_i, &m_i) in group_n.iter().zip(group_means.iter()) {
        let diff = scale_pow2(m_i - grand_mean, -exp);
        ss_between_acc.add((n_i as f64) * diff * diff);
    }

    let constant = constant_response(&groups.concat()).is_some();
    let ss_between_s = if constant { 0.0 } else { ss_between_acc.total().max(0.0) };
    let ss_within_s = if constant { 0.0 } else { ss_within_acc.total().max(0.0) };
    let ss_total_s = ss_between_s + ss_within_s;

    let df_between = (groups.len() - 1) as f64;
    let df_within = (total_n - groups.len()) as f64;
    let df_total = (total_n - 1) as f64;

    let ms_between_s = ss_between_s / df_between;
    let ms_within_s = ss_within_s / df_within;
    let (f_stat, p_val) = f_ratio_p(ms_between_s, ms_within_s, df_between, df_within)?;

    let r_squared = if ss_total_s > 0.0 { ss_between_s / ss_total_s } else { f64::NAN };
    let effect_sizes = compute_anova_effect_sizes(ss_between_s, ss_within_s, ss_total_s, df_between, df_within, confidence);

    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);
    let ss_between = unscale_ss(ss_between_s);
    let ss_within = unscale_ss(ss_within_s);
    let ss_total = ss_between + ss_within;
    let ms_between = unscale_ss(ms_between_s);
    let ms_within = unscale_ss(ms_within_s);

    Ok((
        OneWayAnovaResult {
            group_labels: (0..groups.len()).map(|i| format!("Group {}", i + 1)).collect(),
            group_n,
            group_means,
            group_sds,
            total_n,
            ss_between,
            ss_within,
            ss_total,
            df_between,
            df_within,
            df_total,
            ms_between,
            ms_within,
            f_statistic: f_stat,
            p_value: p_val,
            r_squared,
            variance_tests: VarianceHomogeneityResult {
                bartlett_chi2: f64::NAN,
                bartlett_df: df_between,
                bartlett_p: f64::NAN,
                brown_forsythe_f: f64::NAN,
                brown_forsythe_df1: df_between,
                brown_forsythe_df2: df_within,
                brown_forsythe_p: f64::NAN,
                available: false,
            },
            effect_sizes,
        },
        ScaledAnovaVariance { mse_scaled: ms_within_s, ss_total_scaled: ss_total_s, exp },
    ))
}

/// One-way ANOVA from pre-summarized `(label, n, mean, sd)` records.
///
/// Same partition as [`ordinary_one_way_anova`] with `SS_within = sum (n_i - 1) s_i^2` and
/// `SS_between = sum n_i (mean_i - grand_mean)^2` (Zar, 2010, ch. 10).
pub fn ordinary_one_way_from_summary(groups: &[GroupComparisonInput], confidence: ConfidenceLevel) -> Result<OneWayAnovaResult, StatsError> {
    ordinary_one_way_from_summary_with_scale(groups, confidence).map(|(res, _)| res)
}

pub(crate) fn ordinary_one_way_from_summary_with_scale(
    groups: &[GroupComparisonInput],
    confidence: ConfidenceLevel,
) -> Result<(OneWayAnovaResult, ScaledAnovaVariance), StatsError> {
    if groups.len() < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: groups.len() });
    }
    const MAX_EXACT_INT_F64: f64 = 9_007_199_254_740_992.0; // 2^53
    let max_n = MAX_EXACT_INT_F64.min(usize::MAX as f64);
    let mut total_n_f = 0.0_f64;
    for g in groups {
        if !g.n.is_finite() || g.n < 1.0 || g.n.fract() != 0.0 || g.n > max_n {
            return Err(StatsError::InvalidParameter { name: "group_n", value: g.n });
        }
        if !g.mean.is_finite() || !g.sd.is_finite() || g.sd < 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_summary", value: g.sd });
        }
        total_n_f += g.n;
        if !total_n_f.is_finite() || total_n_f > max_n {
            return Err(StatsError::InvalidParameter { name: "group_n", value: total_n_f });
        }
    }
    let mut grand_sum = NeumaierSum::new();
    for g in groups {
        grand_sum.add((g.n / total_n_f) * g.mean);
    }
    let grand_approx = grand_sum.total();
    let mut grand_corr = NeumaierSum::new();
    for g in groups {
        grand_corr.add((g.n / total_n_f) * (g.mean - grand_approx));
    }
    let grand_mean = grand_approx + grand_corr.total();
    if !grand_mean.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "grand_mean", value: grand_mean }));
    }

    let max_dev = groups.iter().map(|g| (g.mean - grand_mean).abs().max(g.sd)).fold(0.0_f64, f64::max);
    let exp = pow2_scale_exp(max_dev);

    let mut ss_within = NeumaierSum::new();
    let mut ss_between = NeumaierSum::new();
    for g in groups {
        if g.n > 1.0 && g.sd > 0.0 {
            let sd_s = scale_pow2(g.sd, -exp);
            ss_within.add((g.n - 1.0) * sd_s * sd_s);
        }
        let d_s = scale_pow2(g.mean - grand_mean, -exp);
        ss_between.add(g.n * d_s * d_s);
    }
    let constant = groups.iter().all(|g| g.sd == 0.0) && constant_response(&groups.iter().map(|g| g.mean).collect::<Vec<f64>>()).is_some();
    let ssb_s = if constant { 0.0 } else { ss_between.total().max(0.0) };
    let ssw_s = if constant { 0.0 } else { ss_within.total().max(0.0) };
    let sst_s = ssb_s + ssw_s;

    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);
    let ssb = unscale_ss(ssb_s);
    let ssw = unscale_ss(ssw_s);
    let sst = ssb + ssw;
    if !ssb.is_finite() || !ssw.is_finite() || !sst.is_finite() {
        return Err(StatsError::Math(curvebook_math::MathError::DomainError { name: "sum_of_squares", value: sst }));
    }

    let dfb = (groups.len() - 1) as f64;
    let dfw = total_n_f - (groups.len() as f64);
    if dfw <= 0.0 {
        return Err(StatsError::InsufficientSampleSize {
            context: "ANOVA summary residual df",
            required: groups.len() + 1,
            actual: total_n_f as usize,
        });
    }
    let msb_s = ssb_s / dfb;
    let msw_s = ssw_s / dfw;
    let (f_stat, p_val) = f_ratio_p(msb_s, msw_s, dfb, dfw)?;
    let effect_sizes = compute_anova_effect_sizes(ssb_s, ssw_s, sst_s, dfb, dfw, confidence);

    Ok((
        OneWayAnovaResult {
            group_labels: groups.iter().map(|g| g.label.clone()).collect(),
            group_n: groups.iter().map(|g| g.n.round() as usize).collect(),
            group_means: groups.iter().map(|g| g.mean).collect(),
            group_sds: groups.iter().map(|g| g.sd).collect(),
            total_n: total_n_f.round() as usize,
            ss_between: ssb,
            ss_within: ssw,
            ss_total: sst,
            df_between: dfb,
            df_within: dfw,
            df_total: total_n_f - 1.0,
            ms_between: unscale_ss(msb_s),
            ms_within: unscale_ss(msw_s),
            f_statistic: f_stat,
            p_value: p_val,
            r_squared: if sst_s > 0.0 { ssb_s / sst_s } else { f64::NAN },
            variance_tests: VarianceHomogeneityResult {
                bartlett_chi2: f64::NAN,
                bartlett_df: dfb,
                bartlett_p: f64::NAN,
                brown_forsythe_f: f64::NAN,
                brown_forsythe_df1: dfb,
                brown_forsythe_df2: dfw,
                brown_forsythe_p: f64::NAN,
                available: false,
            },
            effect_sizes,
        },
        ScaledAnovaVariance { mse_scaled: msw_s, ss_total_scaled: sst_s, exp },
    ))
}

/// Welch's and Brown–Forsythe's unequal-variance one-way ANOVA from group summaries.
///
/// Welch (1951) `W` with weights `w_i = n_i / s_i^2`, denominator
/// `1 + 2 (k - 2) / (k^2 - 1) * sum (1 - w_i / sum w)^2 / (n_i - 1)`, and
/// `df2 = (k^2 - 1) / (3 sum (1 - w_i / sum w)^2 / (n_i - 1))`. Brown & Forsythe (1974b)
/// `F* = sum n_i (mean_i - grand_mean)^2 / sum (1 - n_i / N) s_i^2` on `(k - 1, f)` df, with `f`
/// from the Satterthwaite (1946) approximation.
pub fn unequal_variance_one_way_anova(groups: &[GroupComparisonInput]) -> Result<UnequalVarianceAnovaResult, StatsError> {
    let k = groups.len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: k });
    }
    let kf = k as f64;
    let mut s_max = 0.0_f64;
    let mut total_n = 0.0_f64;

    let mut zero_var_groups = Vec::new();
    for g in groups {
        if !g.n.is_finite() || g.n < 2.0 || g.n.fract() != 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_n", value: g.n });
        }
        if !g.mean.is_finite() || !g.sd.is_finite() || g.sd < 0.0 {
            return Err(StatsError::InvalidParameter { name: "group_sd", value: g.sd });
        }
        if g.sd == 0.0 {
            zero_var_groups.push(g.label.clone());
            continue;
        }
        s_max = s_max.max(g.sd);
        total_n += g.n;
    }
    if !zero_var_groups.is_empty() {
        return Err(StatsError::ZeroVarianceGroups { context: "Welch/Brown-Forsythe one-way ANOVA", groups: zero_var_groups });
    }

    // Power-of-two scaling of `sd` prevents subnormal (`5e-324`) `sd / sqrt(n)` underflow to 0.0,
    // and weight-normalized mean sums prevent `n * mean` overflow near `1e308`.
    let exp = pow2_scale_exp(s_max);
    let s_max_s = scale_pow2(s_max, -exp);
    let mut se_scaled = Vec::with_capacity(k);
    let mut se_min_s = f64::INFINITY;
    for g in groups {
        let se_i_s = scale_pow2(g.sd, -exp) / g.n.sqrt();
        if se_i_s > 0.0 {
            se_min_s = se_min_s.min(se_i_s);
        }
        se_scaled.push(se_i_s);
    }

    let mut grand_acc = NeumaierSum::new();
    for g in groups {
        grand_acc.add((g.n / total_n) * g.mean);
    }
    let grand_approx = grand_acc.total();
    let mut grand_corr = NeumaierSum::new();
    for g in groups {
        grand_corr.add((g.n / total_n) * (g.mean - grand_approx));
    }
    let grand_mean = grand_approx + grand_corr.total();

    // Scale Welch precision weights by `se_min_s` so every `w_rel_i = (se_min_s / se_i_s)^2` lies
    // in `(0, 1]` and never overflows or underflows all weights.
    let mut weights = Vec::with_capacity(k);
    let mut w_rel_sum = 0.0_f64;
    for &se_i_s in &se_scaled {
        let ratio = se_min_s / se_i_s;
        let wr = ratio * ratio;
        weights.push(wr);
        w_rel_sum += wr;
    }
    let mut w_shift_acc = NeumaierSum::new();
    for (g, &wr) in groups.iter().zip(weights.iter()) {
        w_shift_acc.add((wr / w_rel_sum) * (g.mean - grand_mean));
    }
    let x_bar_w = grand_mean + w_shift_acc.total();

    let mut welch_num = 0.0_f64;
    let mut lambda_sum = 0.0_f64;
    let mut ssb_num = 0.0_f64;
    let mut bf_denom = 0.0_f64;
    let mut bf_satt_denom = 0.0_f64;
    for ((g, &wr), &se_i_s) in groups.iter().zip(weights.iter()).zip(se_scaled.iter()) {
        let z_w = scale_pow2(g.mean - x_bar_w, -exp) / se_i_s;
        welch_num += z_w * z_w;
        let frac = 1.0 - wr / w_rel_sum;
        lambda_sum += (frac * frac) / (g.n - 1.0);

        let dm_scaled = scale_pow2(g.mean - grand_mean, -exp) / s_max_s;
        ssb_num += g.n * dm_scaled * dm_scaled;
        let sd_scaled = scale_pow2(g.sd, -exp) / s_max_s;
        let v_scaled = sd_scaled * sd_scaled;
        let term = (1.0 - g.n / total_n) * v_scaled;
        bf_denom += term;
        bf_satt_denom += (term * term) / (g.n - 1.0);
    }

    let welch_df1 = kf - 1.0;
    let lambda_factor = 3.0 * lambda_sum / (kf * kf - 1.0);
    let welch_w = (welch_num / welch_df1) / (1.0 + (2.0 * (kf - 2.0) / 3.0) * lambda_factor);
    let welch_df2 = if lambda_sum > 0.0 { (kf * kf - 1.0) / (3.0 * lambda_sum) } else { 1.0 };
    let welch_p = f_sf(welch_w, welch_df1, welch_df2)?;

    let bf_f_star = if bf_denom > 0.0 { ssb_num / bf_denom } else { 0.0 };
    let bf_df2 = if bf_satt_denom > 0.0 { (bf_denom * bf_denom) / bf_satt_denom } else { 1.0 };
    let bf_p = f_sf(bf_f_star, welch_df1, bf_df2)?;

    Ok(UnequalVarianceAnovaResult {
        welch_w,
        welch_df1,
        welch_df2,
        welch_p,
        brown_forsythe_f_star: bf_f_star,
        brown_forsythe_df1: welch_df1,
        brown_forsythe_df2: bf_df2,
        brown_forsythe_p: bf_p,
    })
}

/// Heteroscedastic one-way ANOVA on trimmed means (Wilcox 2017, §7.1, `t1way`).
///
/// Compares population trimmed means $\mu_{t,1} = \dots = \mu_{t,J}$ across $J \ge 2$ independent
/// groups without assuming equal variances, using Winsorized variances $d_j = SSD_{wj} / (h_j (h_j - 1))$,
/// precision weights $w_j = 1 / d_j$, and Welch-type degrees of freedom $(\nu_1 = J - 1, \nu_2)$.
///
/// At `trim_proportion == 0.0`, reproduces Welch's (1951) heteroscedastic one-way ANOVA identically;
/// at $J = 2$, reduces identically to two-sided unpaired Yuen's test ($F_t = T_y^2$, $\nu_2 = \hat{\nu}_y$).
///
/// # References
/// - Wilcox, R. R. (2017). *Introduction to Robust Estimation and Hypothesis Testing* (4th ed.).
///   Academic Press. §7.1 (heteroscedastic one-way ANOVA for trimmed means).
/// - Welch, B. L. (1951). On the comparison of several mean values: an alternative approach.
///   *Biometrika*, 38(3/4), 330–336.
pub fn trimmed_means_one_way_anova(groups: &[&[f64]], trim_proportion: f64) -> Result<TrimmedMeansAnovaResult, StatsError> {
    validate_trim_proportion(trim_proportion)?;
    let j = groups.len();
    if j < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "trimmed-means one-way ANOVA groups", required: 2, actual: j });
    }

    let mut summaries = Vec::with_capacity(j);
    let mut se_min = f64::INFINITY;

    for grp in groups {
        let tm = summarize_trimmed_mean(grp, trim_proportion, ConfidenceLevel::DEFAULT_95)?;
        if tm.effective_n < 2 {
            return Err(StatsError::InsufficientSampleSize {
                context: "trimmed-means one-way ANOVA (group remaining observations after trimming)",
                required: 2,
                actual: tm.effective_n,
            });
        }
        let se_j = tm.trimmed_se.unwrap_or(0.0);
        if !se_j.is_finite() || se_j <= 0.0 {
            return Err(StatsError::ZeroVariance { context: "trimmed-means one-way ANOVA (zero Winsorized variance in at least one group)" });
        }
        se_min = se_min.min(se_j);
        summaries.push(TrimmedGroupSummary {
            n: tm.n,
            trimmed_per_tail: tm.trimmed_per_tail,
            effective_n: tm.effective_n,
            trimmed_mean: tm.trimmed_mean,
            winsorized_var: tm.winsorized_variance.unwrap_or(0.0),
            winsorized_sd: tm.winsorized_sd.unwrap_or(0.0),
            trimmed_se: se_j,
        });
    }

    // Scale-invariant relative precision weights w_rel_j = (se_min / se_j)^2 in (0, 1] so
    // extreme spread ratios across groups never overflow to +inf / NaN (CB-698).
    let mut w_rel = Vec::with_capacity(j);
    let mut u_rel = 0.0_f64;
    let mut w_mean_sum = 0.0_f64;
    for s in &summaries {
        let ratio = se_min / s.trimmed_se;
        let wr = ratio * ratio;
        w_rel.push(wr);
        u_rel += wr;
        w_mean_sum += wr * s.trimmed_mean;
    }

    let x_tilde = w_mean_sum / u_rel;
    let jf = j as f64;
    let mut num_sum = 0.0_f64;
    let mut b_sum = 0.0_f64;
    for (s, &wr) in summaries.iter().zip(w_rel.iter()) {
        let z = (s.trimmed_mean - x_tilde) / s.trimmed_se;
        num_sum += z * z;
        let frac = 1.0 - wr / u_rel;
        b_sum += (frac * frac) / ((s.effective_n - 1) as f64);
    }

    let df1 = jf - 1.0;
    let a_stat = num_sum / df1;
    let b_denom = 1.0 + (2.0 * (jf - 2.0) / (jf * jf - 1.0)) * b_sum;
    let f_statistic = a_stat / b_denom;
    let df2 = if b_sum > 0.0 { (jf * jf - 1.0) / (3.0 * b_sum) } else { 1.0 };
    let p_value = f_sf(f_statistic, df1, df2)?;

    Ok(TrimmedMeansAnovaResult { trim_proportion, f_statistic, df1, df2, p_value, grand_weighted_trimmed_mean: x_tilde, groups: summaries })
}

/// Repeated-measures one-way ANOVA on complete subject blocks (`n` rows × `k` conditions), with
/// Mauchly's sphericity test, Greenhouse–Geisser `epsilon_hat`, and Huynh–Feldt `epsilon_tilde`.
///
/// Subjects × treatments (randomized-block) partition with `F = MS_treatment / MS_residual` on
/// `(k - 1, (n - 1)(k - 1))` df (Zar, 2010, ch. 12; Maxwell & Delaney, 2004, ch. 11). Corrected
/// p-values multiply both df by Greenhouse & Geisser (1959) or Huynh & Feldt (1976) epsilon.
pub fn rm_one_way_anova(blocks: &[Vec<f64>]) -> Result<RmOneWayAnovaResult, StatsError> {
    rm_one_way_anova_with_scale(blocks).map(|(res, _)| res)
}

pub(crate) fn rm_one_way_anova_with_scale(blocks: &[Vec<f64>]) -> Result<(RmOneWayAnovaResult, ScaledAnovaVariance), StatsError> {
    let n = blocks.len();
    if n < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "repeated-measures subjects", required: 2, actual: n });
    }
    let k = blocks[0].len();
    if k < 2 {
        return Err(StatsError::InsufficientSampleSize { context: "ANOVA groups", required: 2, actual: k });
    }
    for row in blocks {
        if row.len() != k {
            return Err(StatsError::DimensionMismatch { expected: k, actual: row.len() });
        }
        validate_finite_slice(row)?;
    }

    let nf = n as f64;
    let kf = k as f64;
    let mut grand_sum = NeumaierSum::new();
    let mut row_means = Vec::with_capacity(n);
    let mut col_sums = vec![NeumaierSum::new(); k];
    let mut data_max_abs = 0.0_f64;

    let inv_total = 1.0 / (nf * kf);
    for row in blocks {
        let mut rsum = NeumaierSum::new();
        for (c, &v) in row.iter().enumerate() {
            data_max_abs = data_max_abs.max(v.abs());
            rsum.add(v / kf);
            col_sums[c].add(v / nf);
            grand_sum.add(v * inv_total);
        }
        row_means.push(rsum.total());
    }
    let grand_mean = grand_sum.total();
    let col_means: Vec<f64> = col_sums.iter().map(NeumaierSum::total).collect();

    let mut max_dev = 0.0_f64;
    for &cm in &col_means {
        max_dev = max_dev.max((cm - grand_mean).abs());
    }
    for &rm in &row_means {
        max_dev = max_dev.max((rm - grand_mean).abs());
    }
    for (r, row) in blocks.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            max_dev = max_dev.max((v - row_means[r] - col_means[c] + grand_mean).abs());
        }
    }
    let exp = pow2_scale_exp(max_dev);

    let mut ss_treat = NeumaierSum::new();
    for &cm in &col_means {
        let d = scale_pow2(cm - grand_mean, -exp);
        ss_treat.add(nf * d * d);
    }
    let mut ss_subj = NeumaierSum::new();
    for &rm in &row_means {
        let d = scale_pow2(rm - grand_mean, -exp);
        ss_subj.add(kf * d * d);
    }
    let mut ss_resid = NeumaierSum::new();
    for (r, row) in blocks.iter().enumerate() {
        for (c, &v) in row.iter().enumerate() {
            let res = scale_pow2(v - row_means[r] - col_means[c] + grand_mean, -exp);
            ss_resid.add(res * res);
        }
    }

    let obs_count = n * k;
    let scaled_max_abs = scale_pow2(data_max_abs, -exp);
    let sst_s = clamp_ss_roundoff(ss_treat.total(), scaled_max_abs, obs_count);
    let sss_s = clamp_ss_roundoff(ss_subj.total(), scaled_max_abs, obs_count);
    let ssr_s = clamp_ss_roundoff(ss_resid.total(), scaled_max_abs, obs_count);

    let dft = kf - 1.0;
    let dfs = nf - 1.0;
    let dfr = dft * dfs;
    let mst_s = sst_s / dft;
    let mss_s = sss_s / dfs;
    let msr_s = ssr_s / dfr;

    let (f_treat, p_uncorr) = f_ratio_p(mst_s, msr_s, dft, dfr)?;
    let (f_subj, p_subj) = f_ratio_p(mss_s, msr_s, dfs, dfr)?;

    let sphericity = compute_sphericity(blocks)?;
    let gg_df1 = (dft * sphericity.greenhouse_geisser_eps).max(1.0);
    let gg_df2 = (dfr * sphericity.greenhouse_geisser_eps).max(1.0);
    let hf_df1 = (dft * sphericity.huynh_feldt_eps).max(1.0);
    let hf_df2 = (dfr * sphericity.huynh_feldt_eps).max(1.0);
    let p_gg = f_sf(f_treat, gg_df1, gg_df2)?;
    let p_hf = f_sf(f_treat, hf_df1, hf_df2)?;

    let partial_eta2 = partial_eta_squared(sst_s, ssr_s, sst_s + sss_s + ssr_s).unwrap_or(f64::NAN);

    let unscale_ss = |v: f64| scale_pow2(scale_pow2(v, exp), exp);
    let sst = unscale_ss(sst_s);
    let sss = unscale_ss(sss_s);
    let ssr = unscale_ss(ssr_s);
    let ss_total = sst + sss + ssr;
    let mst = unscale_ss(mst_s);
    let mss = unscale_ss(mss_s);
    let msr = unscale_ss(msr_s);

    Ok((
        RmOneWayAnovaResult {
            n_subjects: n,
            k_conditions: k,
            ss_treatment: sst,
            ss_subjects: sss,
            ss_residual: ssr,
            ss_total,
            df_treatment: dft,
            df_subjects: dfs,
            df_residual: dfr,
            ms_treatment: mst,
            ms_subjects: mss,
            ms_residual: msr,
            f_treatment: f_treat,
            p_uncorrected: p_uncorr,
            p_greenhouse_geisser: p_gg,
            p_huynh_feldt: p_hf,
            f_subjects: f_subj,
            p_subjects: p_subj,
            sphericity,
            partial_eta_squared: partial_eta2,
        },
        ScaledAnovaVariance { mse_scaled: msr_s, ss_total_scaled: sst_s + sss_s + ssr_s, exp },
    ))
}

pub(crate) fn helmert_contrast_matrix(k: usize) -> Result<DenseMatrix, StatsError> {
    if k <= 1 {
        return Ok(DenseMatrix::zeros(0, k)?);
    }
    let p = k - 1;
    let mut h_mat = DenseMatrix::zeros(p, k)?;
    for i in 0..p {
        let m = (i + 1) as f64;
        let norm = (m * (m + 1.0)).sqrt();
        for j in 0..=i {
            h_mat.set(i, j, 1.0 / norm)?;
        }
        h_mat.set(i, i + 1, -m / norm)?;
    }
    Ok(h_mat)
}

pub(crate) fn unit_row_vector(k: usize) -> Result<DenseMatrix, StatsError> {
    let val = if k > 0 { 1.0 / (k as f64).sqrt() } else { 0.0 };
    Ok(DenseMatrix::from_row_major(1, k, vec![val; k])?)
}

pub(crate) fn kronecker_dense(a: &DenseMatrix, b: &DenseMatrix) -> Result<DenseMatrix, StatsError> {
    let ra = a.nrows();
    let ca = a.ncols();
    let rb = b.nrows();
    let cb = b.ncols();
    let rows =
        ra.checked_mul(rb).ok_or(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY }))?;
    let cols =
        ca.checked_mul(cb).ok_or(StatsError::Math(curvebook_math::MathError::InvalidParameter { name: "matrix_elements", value: f64::INFINITY }))?;
    let mut data = checked_dense_vec(rows, cols)?;
    for ia in 0..ra {
        for ja in 0..ca {
            let av = a.get(ia, ja).unwrap_or(0.0);
            for ib in 0..rb {
                let r = ia * rb + ib;
                for jb in 0..cb {
                    let c = ja * cb + jb;
                    data[r * cols + c] = av * b.get(ib, jb).unwrap_or(0.0);
                }
            }
        }
    }
    Ok(DenseMatrix::from_row_major(rows, cols, data)?)
}

/// Scale-normalized pooled within-group covariance matrix `(1 / max_dev^2) * S_pool` for
/// scale-invariant sphericity calculations (Mauchly's W, Greenhouse–Geisser, Huynh–Feldt)
/// without overflow or underflow at extreme observation scales (`|x| ~ 1e±160`).
pub(crate) fn pooled_within_group_cov(groups: &[Vec<Vec<f64>>]) -> Result<DenseMatrix, StatsError> {
    let k = groups.first().and_then(|g| g.first()).map_or(0, Vec::len);
    if k == 0 {
        return Err(StatsError::EmptyInput);
    }
    let mut total_df = 0.0_f64;
    let mut group_means: Vec<Option<Vec<f64>>> = Vec::with_capacity(groups.len());
    let mut max_dev = 0.0_f64;
    for grp in groups {
        let n_g = grp.len();
        if n_g < 2 {
            group_means.push(None);
            continue;
        }
        let ng_f = n_g as f64;
        let mut sums = vec![NeumaierSum::new(); k];
        for row in grp {
            if row.len() != k {
                return Err(StatsError::DimensionMismatch { expected: k, actual: row.len() });
            }
            for (c, &v) in row.iter().enumerate() {
                sums[c].add(v / ng_f);
            }
        }
        let means: Vec<f64> = sums.into_iter().map(|s| s.total()).collect();
        for row in grp {
            for (c, &v) in row.iter().enumerate() {
                max_dev = max_dev.max((v - means[c]).abs());
            }
        }
        total_df += ng_f - 1.0;
        group_means.push(Some(means));
    }
    if total_df <= 0.0 {
        return Err(StatsError::InsufficientSampleSize { context: "within-group covariance df", required: 2, actual: 0 });
    }
    let mut s_sum = checked_dense_vec(k, k)?;
    if max_dev == 0.0 || !max_dev.is_finite() {
        return Ok(DenseMatrix::from_row_major(k, k, s_sum)?);
    }
    for (grp, means_opt) in groups.iter().zip(group_means.iter()) {
        let Some(means) = means_opt else {
            continue;
        };
        for r in 0..k {
            for c in r..k {
                let mut acc = NeumaierSum::new();
                for row in grp {
                    let dr = (row[r] - means[r]) / max_dev;
                    let dc = (row[c] - means[c]) / max_dev;
                    acc.add(dr * dc);
                }
                s_sum[r * k + c] += acc.total();
            }
        }
    }
    for r in 0..k {
        for c in r..k {
            let val = s_sum[r * k + c] / total_df;
            s_sum[r * k + c] = val;
            s_sum[c * k + r] = val;
        }
    }
    Ok(DenseMatrix::from_row_major(k, k, s_sum)?)
}

/// Compute Mauchly's `W` and Greenhouse–Geisser / Huynh–Feldt sphericity epsilons from a covariance
/// matrix `S` (`df_e` error df, `n_subj` total subjects across `n_groups` independent groups) via
/// an orthonormal contrast projection `M S M^T`.
///
/// - Mauchly (1940) `W = det(C) / (tr(C)/p)^p` using chi-square approximation on `p(p + 1)/2 - 1` df
///   when `df_e >= p`; when `df_e < p` (singular Wishart), Mauchly's `p` is reported as `NaN` (inestimable).
/// - Greenhouse & Geisser (1959) `epsilon_hat = (sum lambda)^2 / (p sum lambda^2)` bounded in `[1/p, 1]`
///   (falling back to the conservative lower bound `1/p` when `df_e < 1` or contrast variance is zero).
/// - Huynh & Feldt (1976, p. 74) with the split-plot `(N - g + 1)` correction of Lecoutre (1991,
///   *J. Educ. Stat.* 16:371–372): `epsilon_tilde = ((N - g + 1) p epsilon_hat - 2) / (p (df_e - p epsilon_hat))`,
///   clamped to `[epsilon_hat, 1]`.
pub(crate) fn compute_sphericity_from_cov_contrast(
    s_cov: &DenseMatrix,
    contrast: &DenseMatrix,
    df_e: f64,
    n_subj: f64,
    n_groups: f64,
) -> Result<SphericityResult, StatsError> {
    let p = contrast.nrows();
    if p <= 1 {
        return Ok(SphericityResult {
            mauchly_w: 1.0,
            mauchly_chi2: 0.0,
            mauchly_df: 0.0,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: 1.0,
            huynh_feldt_eps: 1.0,
        });
    }
    let pf = p as f64;
    let lower_bound = 1.0 / pf;
    let m_df = 0.5 * pf * (pf + 1.0) - 1.0;
    if !df_e.is_finite() || df_e < 1.0 {
        return Ok(SphericityResult {
            mauchly_w: f64::NAN,
            mauchly_chi2: f64::NAN,
            mauchly_df: m_df,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: lower_bound,
            huynh_feldt_eps: lower_bound,
        });
    }
    let c_cov_raw = symmetrize_dense(&contrast.matmul(s_cov)?.matmul(&contrast.transpose())?)?;
    let mut c_max = 0.0_f64;
    for r in 0..p {
        for c in 0..p {
            c_max = c_max.max(c_cov_raw.get(r, c).unwrap_or(0.0).abs());
        }
    }
    if !c_max.is_finite() || c_max <= 0.0 {
        return Ok(SphericityResult {
            mauchly_w: f64::NAN,
            mauchly_chi2: f64::NAN,
            mauchly_df: m_df,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: lower_bound,
            huynh_feldt_eps: lower_bound,
        });
    }
    let mut c_scaled_data = checked_dense_vec(p, p)?;
    for r in 0..p {
        for c in 0..p {
            c_scaled_data[r * p + c] = c_cov_raw.get(r, c).unwrap_or(0.0) / c_max;
        }
    }
    let c_cov = DenseMatrix::from_row_major(p, p, c_scaled_data)?;
    let eig = sym_eigen(&c_cov)?;
    let eigvals: Vec<f64> = eig.eigenvalues.iter().map(|&x| x.max(0.0)).collect();
    let max_eig = eigvals.iter().copied().fold(0.0_f64, f64::max);
    if !max_eig.is_finite() || max_eig <= 0.0 {
        return Ok(SphericityResult {
            mauchly_w: f64::NAN,
            mauchly_chi2: f64::NAN,
            mauchly_df: m_df,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: lower_bound,
            huynh_feldt_eps: lower_bound,
        });
    }
    let eig_rel: Vec<f64> = eigvals.iter().map(|&l| l / max_eig).collect();
    let tr: f64 = eig_rel.iter().sum();
    let tr_sq: f64 = eig_rel.iter().map(|&l| l * l).sum();
    if !tr.is_finite() || tr <= 0.0 || !tr_sq.is_finite() || tr_sq <= 0.0 {
        return Ok(SphericityResult {
            mauchly_w: f64::NAN,
            mauchly_chi2: f64::NAN,
            mauchly_df: m_df,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: lower_bound,
            huynh_feldt_eps: lower_bound,
        });
    }
    let eps_gg = ((tr * tr) / (pf * tr_sq)).clamp_or_lo(lower_bound, 1.0);
    let n_eff = n_subj - n_groups + 1.0;
    let hf_num = n_eff * pf * eps_gg - 2.0;
    let hf_denom = pf * (df_e - pf * eps_gg);
    let eps_hf = if df_e <= 1.0 {
        eps_gg
    } else if hf_denom > 0.0 {
        (hf_num / hf_denom).clamp_or_lo(eps_gg, 1.0)
    } else if hf_num > 0.0 {
        1.0
    } else {
        eps_gg
    };

    if df_e < pf {
        return Ok(SphericityResult {
            mauchly_w: 0.0,
            mauchly_chi2: f64::NAN,
            mauchly_df: m_df,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: eps_gg,
            huynh_feldt_eps: eps_hf,
        });
    }

    // Normalize eigenvalues by mean_eig = tr / p before taking logs so Mauchly W is scale-invariant.
    let mean_eig = tr / pf;
    let ln_w: f64 = eig_rel.iter().map(|&v| (v / mean_eig).max(1e-15).ln()).sum::<f64>().min(0.0);
    let w = ln_w.exp().clamp_or_lo(1e-15, 1.0);
    let f_scale = (1.0 - (2.0 * pf * pf + pf + 2.0) / (6.0 * pf * df_e)).max(0.0);
    let chi2 = (-df_e * f_scale * ln_w).max(0.0);
    let mauchly_p = if m_df > 0.0 { chi2_sf(chi2, m_df)? } else { 1.0 };

    Ok(SphericityResult { mauchly_w: w, mauchly_chi2: chi2, mauchly_df: m_df, mauchly_p, greenhouse_geisser_eps: eps_gg, huynh_feldt_eps: eps_hf })
}

pub(crate) fn compute_sphericity(blocks: &[Vec<f64>]) -> Result<SphericityResult, StatsError> {
    let n = blocks.len();
    let k = blocks.first().map_or(0, Vec::len);
    if k <= 2 {
        return Ok(SphericityResult {
            mauchly_w: 1.0,
            mauchly_chi2: 0.0,
            mauchly_df: 0.0,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: 1.0,
            huynh_feldt_eps: 1.0,
        });
    }
    if n < 2 {
        let pf = (k - 1) as f64;
        let lb = 1.0 / pf;
        return Ok(SphericityResult {
            mauchly_w: f64::NAN,
            mauchly_chi2: f64::NAN,
            mauchly_df: 0.5 * pf * (pf + 1.0) - 1.0,
            mauchly_p: f64::NAN,
            greenhouse_geisser_eps: lb,
            huynh_feldt_eps: lb,
        });
    }
    let s_cov = pooled_within_group_cov(&[blocks.to_vec()])?;
    let h_mat = helmert_contrast_matrix(k)?;
    let nf = n as f64;
    compute_sphericity_from_cov_contrast(&s_cov, &h_mat, nf - 1.0, nf, 1.0)
}
