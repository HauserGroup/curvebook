//! Asymptotic covariance and Wald intervals, studentized residuals, Poisson log-likelihood and
//! information criteria, replicate lack-of-fit tests, ROUT outlier detection, and residual diagnostics.
//!
//! References:
//! - Bates, D. M. & Watts, D. G. (1988). *Nonlinear Regression Analysis and Its Applications*. Wiley.
//! - Seber, G. A. F. & Wild, C. J. (1989). *Nonlinear Regression*. Wiley.
//! - Motulsky, H. & Christopoulos, A. (2004). *Fitting Models to Biological Data Using Linear and Nonlinear Regression*. Oxford University Press.
//! - McCullagh, P. & Nelder, J. A. (1989). *Generalized Linear Models*, 2nd ed. Chapman & Hall.
//! - Willett, J. B. & Singer, J. D. (1988). Another cautionary note about $R^2$: its use in weighted least-squares regression analysis. *The American Statistician* 42(3), 236–238.
//! - Motulsky, H. J. & Brown, R. E. (2006). Detecting outliers when fitting data with nonlinear regression – a new method based on robust nonlinear regression and the false discovery rate. *BMC Bioinformatics* 7, 123.

use curvebook_doc::{CiBound, FitMethod};
use curvebook_math::SafeClamp;
use curvebook_math::dist::f_sf;
use curvebook_math::linalg::DenseMatrix;
use curvebook_math::special::{deviance_bd0, ln_gamma};
use curvebook_math::sum::{NeumaierSum, scaled_sum_squares};

use crate::diagnostics::{
    AiccComparisonResult, CovarianceDiagnostics, HomoscedasticityResult, InformationCriteria, LackOfFitResult, NormalityTestResult,
    RoutDetectionResult, RunsTestResult, anderson_darling_test_at_alpha, combine_runs_tests, dagostino_pearson_test_at_alpha,
    homoscedasticity_spearman_test, lilliefors_ks_test_at_alpha, rout_detect_outliers_core, shapiro_wilk_test_at_alpha,
};
use crate::linear::varies_only_by_rounding;
use crate::solver::irls::compute_unscaled_cov;
use crate::solver::layout::ObsRecord;
use crate::solver::lm::{mat_get, mat_set};
use crate::solver::results::{FittedDatasetResult, NonlinearFitResult, PoissonNonlinearGof, SolverConfig};
use curvebook_fit_models::error::FitError;
use curvebook_fit_models::types::DataPoint;

fn weighted_mean_scaled<'a>(iter: impl Iterator<Item = &'a ObsRecord> + Clone) -> Option<f64> {
    let mut sw_max = 0.0_f64;
    let mut y_max = 0.0_f64;
    for o in iter.clone() {
        if !o.sqrt_weight.is_finite() || o.sqrt_weight < 0.0 || !o.point.y.is_finite() {
            return None;
        }
        sw_max = sw_max.max(o.sqrt_weight);
        y_max = y_max.max(o.point.y.abs());
    }
    if sw_max <= 0.0 {
        return None;
    }
    if y_max == 0.0 {
        return Some(0.0);
    }
    let mut w_sum = NeumaierSum::new();
    let mut wy_sum = NeumaierSum::new();
    for o in iter {
        let sw_s = o.sqrt_weight / sw_max;
        let w_s = sw_s * sw_s;
        w_sum.add(w_s);
        wy_sum.add(w_s * (o.point.y / y_max));
    }
    let total_w = w_sum.total();
    if !total_w.is_finite() || total_w <= 0.0 {
        return None;
    }
    let y_bar = (wy_sum.total() / total_w) * y_max;
    y_bar.is_finite().then_some(y_bar)
}

pub(in crate::solver) fn obs_y_ss(obs: &[ObsRecord]) -> f64 {
    let (scale, ssq) = scaled_sum_squares(obs.iter().map(|o| o.sqrt_weight * o.point.y));
    if !scale.is_finite() {
        return scale;
    }
    if scale == 0.0 {
        return f64::MIN_POSITIVE;
    }
    let total = (scale * scale) * ssq;
    if total.is_finite() { total.max(f64::MIN_POSITIVE) } else { total }
}

/// Centred weighted total sum of squares `Σ w_i (y_i - y_bar_w)^2`, where
/// `y_bar_w = (Σ w_i y_i) / (Σ w_i)`. Falls back to [`obs_y_ss`] when responses are constant
/// or total weight is non-positive so zero-variance datasets do not collapse the denominator.
pub(in crate::solver) fn obs_y_centered_ss(obs: &[ObsRecord]) -> f64 {
    if varies_only_by_rounding(obs.iter().map(|o| o.point.y)) {
        return obs_y_ss(obs);
    }
    let Some(y_bar) = weighted_mean_scaled(obs.iter()) else {
        return obs_y_ss(obs);
    };
    let (scale, ssq) = scaled_sum_squares(obs.iter().map(|o| o.sqrt_weight * (o.point.y - y_bar)));
    if !scale.is_finite() || scale == 0.0 {
        return obs_y_ss(obs);
    }
    let total_tss = (scale * scale) * ssq;
    if total_tss.is_finite() && total_tss > 0.0 { total_tss } else { obs_y_ss(obs) }
}

/// Symmetric Wald intervals `theta_j +/- t_{df, alpha/2} * SE_j` from the linearised covariance
/// (Bates & Watts 1988; Seber & Wild 1989), reported as open when the fit is ambiguous.
pub(in crate::solver) fn wald_ci_bounds(cov: &CovarianceDiagnostics, df: usize) -> Vec<(CiBound, CiBound)> {
    cov.standard_errors
        .iter()
        .zip(cov.symmetric_ci_lower.iter().zip(cov.symmetric_ci_upper.iter()))
        .map(|(&se, (&lo, &hi))| {
            if !cov.ambiguous && df > 0 && se.is_finite() && lo.is_finite() && hi.is_finite() {
                (CiBound::Finite(lo), CiBound::Finite(hi))
            } else {
                (CiBound::Open, CiBound::Open)
            }
        })
        .collect()
}

pub(in crate::solver) fn unscaled_cov_from_diag_or_j(
    cov: &CovarianceDiagnostics,
    df: usize,
    weighted_ss: f64,
    j_mat: &DenseMatrix,
) -> Option<DenseMatrix> {
    let k = cov.covariance_matrix.len();
    if cov.ambiguous || cov.numerical_rank < k || k == 0 || j_mat.ncols() == 0 {
        return None;
    }
    let sigma2 = if df > 0 { weighted_ss / (df as f64) } else { 0.0 };
    let diag_safe =
        cov.covariance_matrix.iter().enumerate().take(k).all(|(i, row)| row.get(i).is_some_and(|&v| v.is_finite() && v > f64::MIN_POSITIVE * 1e6));
    if sigma2 > 0.0 && sigma2.is_finite() && diag_safe {
        let mut mat = DenseMatrix::zeros(k, k).ok()?;
        let inv_s2 = 1.0 / sigma2;
        for (i, row) in cov.covariance_matrix.iter().enumerate().take(k) {
            for (j, &v) in row.iter().enumerate().take(k) {
                let scaled = v * inv_s2;
                if !scaled.is_finite() {
                    return None;
                }
                mat_set(&mut mat, i, j, scaled);
            }
        }
        return Some(mat);
    }
    compute_unscaled_cov(j_mat)
}

/// Build an unscaled PSD covariance matrix `(J_stable^T J_stable)^{-1}` embedded in the full
/// `k x k` parameter space (with zeros on unstable rows/columns) so curve bands, leverages, and
/// Hougaard skewness stay strictly positive semidefinite under greedy Hessian reduction (`AUD-03-04`).
pub(in crate::solver) fn unscaled_cov_for_stable_subspace(
    cov: &CovarianceDiagnostics,
    df: usize,
    weighted_ss: f64,
    j_mat: &DenseMatrix,
    stable_indices: &[usize],
) -> Option<DenseMatrix> {
    let k = cov.covariance_matrix.len();
    if k == 0 || stable_indices.is_empty() || cov.numerical_rank < stable_indices.len() {
        return None;
    }
    let mut mat = DenseMatrix::zeros(k, k).ok()?;
    let sigma2 = if df > 0 { weighted_ss / (df as f64) } else { 0.0 };
    let diag_safe = stable_indices
        .iter()
        .all(|&i| cov.covariance_matrix.get(i).and_then(|r| r.get(i)).is_some_and(|&v| v.is_finite() && v > f64::MIN_POSITIVE * 1e6));
    if sigma2 > 0.0 && sigma2.is_finite() && diag_safe {
        let inv_s2 = 1.0 / sigma2;
        for &i in stable_indices {
            for &j in stable_indices {
                let v = cov.covariance_matrix.get(i).and_then(|r| r.get(j)).copied().unwrap_or(f64::NAN);
                let scaled = v * inv_s2;
                if !scaled.is_finite() {
                    return None;
                }
                mat_set(&mut mat, i, j, scaled);
            }
        }
        return Some(mat);
    }
    let j_stable = crate::solver::identifiability::submatrix_columns(j_mat, stable_indices).ok()?;
    let sub = compute_unscaled_cov(&j_stable)?;
    for (si, &oi) in stable_indices.iter().enumerate() {
        for (sj, &oj) in stable_indices.iter().enumerate() {
            let v = mat_get(&sub, si, sj);
            if !v.is_finite() {
                return None;
            }
            mat_set(&mut mat, oi, oj, v);
        }
    }
    Some(mat)
}

/// Converged IRLS log-weight normalizing diagnostic sum `-sum_i n_i ln(w_i)` for
/// `WeightingSource::PredictedY` (`w_i = 1 / |y_hat_i|^k`, `sqrt_weight = sqrt(w_i * rep_n)`).
///
/// Retained as an explicit IRLS weight-vector diagnostic while Gaussian likelihood criteria
/// (`AICc`, `BIC`, `LRT`) are withheld under fixed-weight `PredictedY` IRLS (`R30.11`).
pub(in crate::solver) fn predicted_y_neg_log_weight_sum(obs: &[ObsRecord]) -> Option<f64> {
    let mut acc = NeumaierSum::new();
    for rec in obs {
        if !rec.sqrt_weight.is_finite() || rec.sqrt_weight <= 0.0 || rec.rep_n == 0 {
            return None;
        }
        let rep_f = rec.rep_n as f64;
        // w_i = sqrt_weight^2 / rep_n  =>  -ln(w_i) = ln(rep_n) - 2 ln(sqrt_weight)
        let neg_ln_w = rep_f.ln() - 2.0 * rec.sqrt_weight.ln();
        if !neg_ln_w.is_finite() {
            return None;
        }
        acc.add(rep_f * neg_ln_w);
    }
    let total = acc.total();
    total.is_finite().then_some(total)
}

/// Total sum of squares around the replicate-weighted mean in overflow/underflow-safe
/// `(scale, scaled_ssq)` form (`tss = scale^2 * scaled_ssq`), treating values that vary only by
/// rounding error as zero between-row variation.
pub(in crate::solver) fn total_sum_of_squares_scaled(records: impl Iterator<Item = (f64, f64, f64)> + Clone) -> (f64, f64) {
    let (mut n, mut sum) = (0.0_f64, NeumaierSum::new());
    for (y, reps, _) in records.clone() {
        n += reps;
        sum.add(reps * y);
    }
    let mean = sum.total() / n;
    let constant = varies_only_by_rounding(records.clone().map(|(y, _, _)| y));
    let mut scale = 0.0_f64;
    for (y, reps, ss_within) in records.clone() {
        if !constant {
            let v = reps.sqrt() * (y - mean);
            if !v.is_finite() {
                return (f64::NAN, f64::NAN);
            }
            scale = scale.max(v.abs());
        }
        if !ss_within.is_finite() || ss_within < 0.0 {
            return (f64::NAN, f64::NAN);
        }
        if ss_within > 0.0 {
            scale = scale.max(ss_within.sqrt());
        }
    }
    if scale == 0.0 {
        return (0.0, 0.0);
    }
    let mut ssq = NeumaierSum::new();
    for (y, reps, ss_within) in records {
        if !constant {
            let u = (reps.sqrt() * (y - mean)) / scale;
            ssq.add(u * u);
        }
        if ss_within > 0.0 {
            let w_s = ss_within.sqrt() / scale;
            ssq.add(w_s * w_s);
        }
    }
    (scale, ssq.total())
}

/// Residual sum of squares in overflow/underflow-safe `(scale, scaled_ssq)` form
/// (`rss = scale^2 * scaled_ssq`).
pub(in crate::solver) fn residual_sum_of_squares_scaled(records: impl Iterator<Item = (f64, f64, f64)> + Clone) -> (f64, f64) {
    let mut scale = 0.0_f64;
    for (r, reps, ss_within) in records.clone() {
        let v = reps.sqrt() * r;
        if !v.is_finite() || !ss_within.is_finite() || ss_within < 0.0 {
            return (f64::NAN, f64::NAN);
        }
        scale = scale.max(v.abs());
        if ss_within > 0.0 {
            scale = scale.max(ss_within.sqrt());
        }
    }
    if scale == 0.0 {
        return (0.0, 0.0);
    }
    let mut ssq = NeumaierSum::new();
    for (r, reps, ss_within) in records {
        let u = (reps.sqrt() * r) / scale;
        ssq.add(u * u);
        if ss_within > 0.0 {
            let w_s = ss_within.sqrt() / scale;
            ssq.add(w_s * w_s);
        }
    }
    (scale, ssq.total())
}

/// Scale-safe `R^2 = 1 - (r_scale / t_scale)^2 * (r_ssq / t_ssq)` (`NaN` when `tss <= 0` or `n <= 1`).
pub(in crate::solver) fn compute_r_squared_scaled((r_scale, r_ssq): (f64, f64), (t_scale, t_ssq): (f64, f64), n_obs: usize) -> f64 {
    if n_obs <= 1 || !t_scale.is_finite() || t_scale <= 0.0 || !t_ssq.is_finite() || t_ssq <= 0.0 || !r_scale.is_finite() || !r_ssq.is_finite() {
        return f64::NAN;
    }
    if r_scale == 0.0 || r_ssq == 0.0 {
        return 1.0;
    }
    let ratio_scale = r_scale / t_scale;
    let frac = (ratio_scale * ratio_scale) * (r_ssq / t_ssq);
    if frac.is_finite() { 1.0 - frac } else { f64::NAN }
}

/// Scale-safe root-mean-square `scale * sqrt(ssq / denom)` (`NaN` when `denom <= 0` or inputs invalid).
pub(in crate::solver) fn scaled_rms((scale, ssq): (f64, f64), denom: f64) -> f64 {
    if denom > 0.0 && scale.is_finite() && scale >= 0.0 && ssq.is_finite() && ssq >= 0.0 {
        let v = scale * (ssq / denom).sqrt();
        if v.is_finite() { v } else { f64::NAN }
    } else {
        f64::NAN
    }
}

/// Scale-invariant relative rounding tolerance multiplier for residual RMS vs response magnitude
/// in IEEE-754 binary64 (Higham 2002, *Accuracy and Stability of Numerical Algorithms*, 2nd ed.,
/// Ch. 3–4; Seber & Wild 1989, Ch. 2).
pub(in crate::solver) const ROUNDING_DUST_EPS_MULT: f64 = 64.0;

/// Distinguishes resolved residuals from exact-zero and ULP-level rounding-dust residuals (`R39.30`, F1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::solver) enum ResidualResolution {
    /// Residual magnitude exceeds the IEEE-754 rounding-dust threshold (or non-finite / within-row error exists).
    Resolved,
    /// Non-zero weighted residuals within `ROUNDING_DUST_EPS_MULT * f64::EPSILON` relative RMS.
    RoundingDust,
    /// Exact zero weighted residuals on finite observations with zero within-row error.
    ExactZero,
}

impl ResidualResolution {
    #[must_use]
    pub(in crate::solver) const fn is_unresolved(self) -> bool {
        matches!(self, Self::RoundingDust | Self::ExactZero)
    }
}

/// Classify whether weighted residuals represent exact zero residual error, pure IEEE-754 rounding
/// dust relative to the weighted response scale, or resolved scatter (`F1`, `F3`).
///
/// Always validates finiteness of `obs`, `weighted_res`, and `y_hat` before returning an
/// unresolved variant, and never treats fits with `ss_within > 0` or empty `obs` as unresolved.
pub(in crate::solver) fn classify_residual_resolution(
    obs: &[ObsRecord],
    weighted_res: &[f64],
    y_hat: &[f64],
    weighted_ss: f64,
) -> ResidualResolution {
    if obs.is_empty() || !weighted_ss.is_finite() || obs.iter().any(|o| !o.ss_within.is_finite() || o.ss_within > 0.0) {
        return ResidualResolution::Resolved;
    }
    if weighted_res.len() != obs.len() || y_hat.len() != obs.len() {
        return if is_rounding_dust_ss(obs, weighted_ss) { ResidualResolution::RoundingDust } else { ResidualResolution::Resolved };
    }
    if weighted_res.iter().any(|r| !r.is_finite()) {
        return ResidualResolution::Resolved;
    }
    let (r_scale, r_ssq) = scaled_sum_squares(weighted_res.iter().copied());
    if !r_scale.is_finite() || !r_ssq.is_finite() {
        return ResidualResolution::Resolved;
    }
    let mut max_wy = 0.0_f64;
    for (o, &yh) in obs.iter().zip(y_hat.iter()) {
        if !o.sqrt_weight.is_finite() || !o.point.y.is_finite() || !yh.is_finite() {
            return ResidualResolution::Resolved;
        }
        let wy = (o.sqrt_weight * o.point.y).abs();
        let wyh = (o.sqrt_weight * yh).abs();
        if !wy.is_finite() || !wyh.is_finite() {
            return ResidualResolution::Resolved;
        }
        max_wy = max_wy.max(wy).max(wyh);
    }
    if r_scale == 0.0 || r_ssq == 0.0 {
        return ResidualResolution::ExactZero;
    }
    if max_wy > 0.0 && max_wy.is_finite() {
        let rel_rms = (r_scale / max_wy) * (r_ssq / (obs.len() as f64)).sqrt();
        if rel_rms.is_finite() && rel_rms <= ROUNDING_DUST_EPS_MULT * f64::EPSILON {
            ResidualResolution::RoundingDust
        } else {
            ResidualResolution::Resolved
        }
    } else {
        ResidualResolution::Resolved
    }
}

/// Whether weighted residuals represent exact zero residual error or pure IEEE-754 rounding dust
/// relative to the weighted response scale (never true when `ss_within > 0`, non-finite values are
/// present, or `obs` is empty).
pub(in crate::solver) fn is_rounding_dust_residuals(obs: &[ObsRecord], weighted_res: &[f64], y_hat: &[f64], weighted_ss: f64) -> bool {
    classify_residual_resolution(obs, weighted_res, y_hat, weighted_ss).is_unresolved()
}

/// Whether `weighted_ss` is zero or pure floating-point rounding dust relative to the weighted
/// response scale of `obs` (only when within-row `ss_within == 0`).
pub(in crate::solver) fn is_rounding_dust_ss(obs: &[ObsRecord], weighted_ss: f64) -> bool {
    if obs.is_empty() || !weighted_ss.is_finite() || weighted_ss < 0.0 {
        return false;
    }
    if obs.iter().any(|o| !o.ss_within.is_finite() || o.ss_within > 0.0) {
        return false;
    }
    let mut max_wy = 0.0_f64;
    for o in obs {
        if !o.sqrt_weight.is_finite() || !o.point.y.is_finite() {
            return false;
        }
        let wy = (o.sqrt_weight * o.point.y).abs();
        if !wy.is_finite() {
            return false;
        }
        max_wy = max_wy.max(wy);
    }
    if weighted_ss == 0.0 {
        return true;
    }
    if max_wy > 0.0 && max_wy.is_finite() {
        let rel_rms = (weighted_ss.sqrt() / max_wy) / (obs.len() as f64).sqrt();
        rel_rms.is_finite() && rel_rms <= ROUNDING_DUST_EPS_MULT * f64::EPSILON
    } else {
        false
    }
}

/// Overflow/underflow-safe `(scale, ssq)` representation of a single dataset's `weighted_ss`.
pub(in crate::solver) fn dataset_weighted_ss_scaled(ds: &FittedDatasetResult) -> (f64, f64) {
    if ds.weighted_ss.is_finite() && ds.weighted_ss > f64::MIN_POSITIVE * 1e6 {
        return (ds.weighted_ss.sqrt(), 1.0);
    }
    let (wr_s, wr_q) = scaled_sum_squares(ds.weighted_residuals.iter().copied());
    let rmse_pair = ds.weighted_rmse.filter(|w| w.is_finite() && *w > 0.0 && ds.n_obs > 0).map(|w| (w, ds.n_obs as f64));
    let wr_norm = if wr_s.is_finite() && wr_q.is_finite() { wr_s * wr_q.sqrt() } else { 0.0 };
    if let Some((rs, rq)) = rmse_pair
        && rs * rq.sqrt() > wr_norm
    {
        return (rs, rq);
    }
    if wr_s.is_finite() && wr_q.is_finite() && wr_s > 0.0 && wr_q > 0.0 {
        return (wr_s, wr_q);
    }
    if ds.weighted_ss.is_finite() && ds.weighted_ss > 0.0 { (ds.weighted_ss.sqrt(), 1.0) } else { (0.0, 0.0) }
}

/// Overflow/underflow-safe `(scale, ssq)` representation of `fit.weighted_ss = scale^2 * ssq`,
/// recovering full precision from `weighted_residuals` / `weighted_rmse` when `weighted_ss`
/// underflowed at extreme scales (`<= 1e-165`).
pub(in crate::solver) fn fit_weighted_ss_scaled(fit: &NonlinearFitResult) -> (f64, f64) {
    if fit.weighted_ss.is_finite() && fit.weighted_ss > f64::MIN_POSITIVE * 1e6 {
        return (fit.weighted_ss.sqrt(), 1.0);
    }
    let (wr_s, wr_q) = scaled_sum_squares(fit.datasets.iter().flat_map(|ds| ds.weighted_residuals.iter().copied()));
    let rmse_pair = fit.weighted_rmse.filter(|w| w.is_finite() && *w > 0.0 && fit.n_obs > 0).map(|w| (w, fit.n_obs as f64));
    let wr_norm = if wr_s.is_finite() && wr_q.is_finite() { wr_s * wr_q.sqrt() } else { 0.0 };
    if let Some((rs, rq)) = rmse_pair
        && rs * rq.sqrt() > wr_norm
    {
        return (rs, rq);
    }
    if wr_s.is_finite() && wr_q.is_finite() && wr_s > 0.0 && wr_q > 0.0 {
        return (wr_s, wr_q);
    }
    if fit.weighted_ss.is_finite() && fit.weighted_ss > 0.0 { (fit.weighted_ss.sqrt(), 1.0) } else { (0.0, 0.0) }
}

/// Scale-normalized `(ss_a_norm, ss_b_norm)` pair preserving the exact ratio `SS_a / SS_b` for
/// nested Extra-SS *F* and Gaussian LRT comparisons even when raw `weighted_ss` underflows.
pub(in crate::solver) fn normalized_ss_pair(fit_a: &NonlinearFitResult, fit_b: &NonlinearFitResult) -> (f64, f64) {
    let (sa, qa) = fit_weighted_ss_scaled(fit_a);
    let (sb, qb) = fit_weighted_ss_scaled(fit_b);
    let common = sa.max(sb);
    if !common.is_finite() || common <= 0.0 {
        return (0.0, 0.0);
    }
    let ua = sa / common;
    let ub = sb / common;
    ((ua * ua) * qa, (ub * ub) * qb)
}

/// Whether a least-squares [`NonlinearFitResult`]'s `weighted_ss` is zero or pure floating-point
/// rounding dust relative to the weighted response scale.
pub(in crate::solver) fn fit_is_zero_or_dust_ss(fit: &NonlinearFitResult) -> bool {
    let (res_s, res_q) = fit_weighted_ss_scaled(fit);
    if !res_s.is_finite() || !res_q.is_finite() {
        return false;
    }
    if res_s == 0.0 || res_q == 0.0 {
        return true;
    }
    let mut max_wy = 0.0_f64;
    for ds in &fit.datasets {
        for ((&yh, &r), &wr) in ds.y_hat.iter().zip(ds.residuals.iter()).zip(ds.weighted_residuals.iter()) {
            let y = yh + r;
            if !y.is_finite() || !yh.is_finite() {
                continue;
            }
            if r.abs() > 0.0 && wr.is_finite() {
                let sw = (wr / r).abs();
                if sw.is_finite() {
                    let wy = (sw * y).abs();
                    let wyh = (sw * yh).abs();
                    if wy.is_finite() && wy > max_wy {
                        max_wy = wy;
                    }
                    if wyh.is_finite() && wyh > max_wy {
                        max_wy = wyh;
                    }
                }
            }
        }
    }
    if max_wy > 0.0 && max_wy.is_finite() {
        let rel_rms = (res_s / max_wy) * (res_q / (fit.n_obs.max(1) as f64)).sqrt();
        rel_rms.is_finite() && rel_rms <= ROUNDING_DUST_EPS_MULT * f64::EPSILON
    } else {
        false
    }
}

/// Total sum of squares around the replicate-weighted mean of `(y, replicates, within-replicate SS)`
/// records. Values that differ only by rounding error contribute no between-row variation.
pub(in crate::solver) fn total_sum_of_squares(records: impl Iterator<Item = (f64, f64, f64)> + Clone) -> f64 {
    let (scale, ssq) = total_sum_of_squares_scaled(records);
    if !scale.is_finite() || !ssq.is_finite() { f64::NAN } else { (scale * scale) * ssq }
}

/// Unweighted coefficient of determination `R^2 = 1 - rss / tss` (`NaN` when `tss <= 0` or `n <= 1`).
pub(in crate::solver) fn compute_r_squared(raw_rss: f64, tss: f64, n_obs: usize) -> f64 {
    if n_obs > 1 && tss > 0.0 && tss.is_finite() && raw_rss.is_finite() { 1.0 - raw_rss / tss } else { f64::NAN }
}

/// Adjusted coefficient of determination `1 - (1 - R^2) * (n - 1) / df` (`NaN` when `df <= 0` or `n <= 1`).
pub(in crate::solver) fn compute_adj_r_squared_with_df(r_squared: f64, n_obs: usize, df: f64) -> f64 {
    if n_obs > 1 && df > 0.0 && r_squared.is_finite() { 1.0 - (1.0 - r_squared) * ((n_obs - 1) as f64) / df } else { f64::NAN }
}

/// Adjusted coefficient of determination `1 - (1 - R^2) * (n - 1) / df` (`NaN` when `df == 0` or `n <= 1`).
pub(in crate::solver) fn compute_adj_r_squared(r_squared: f64, n_obs: usize, df: usize) -> f64 {
    compute_adj_r_squared_with_df(r_squared, n_obs, df as f64)
}

/// Root-mean-square error `sqrt(rss / n)` (`NaN` when `n == 0` or `rss` invalid).
pub(in crate::solver) fn compute_rmse(rss: f64, n_obs: usize) -> f64 {
    if n_obs > 0 && rss.is_finite() && rss >= 0.0 { (rss / (n_obs as f64)).sqrt() } else { f64::NAN }
}

/// Weighted goodness-of-fit metrics per Willett & Singer (1988).
#[derive(Debug, Clone, Copy, Default)]
pub(in crate::solver) struct WeightedGofMetrics {
    pub(in crate::solver) weighted_r_squared: Option<f64>,
    pub(in crate::solver) weighted_adj_r_squared: Option<f64>,
    pub(in crate::solver) weighted_rmse: Option<f64>,
    pub(in crate::solver) weighted_sy_x: Option<f64>,
}

/// Compute Willett & Singer (1988) Weighted $R^2$, Weighted Adjusted $R^2$, Weighted RMSE,
/// and Weighted $S_{y.x}$ using the observation weights active at convergence.
#[cfg(test)]
pub(in crate::solver) fn compute_weighted_gof(obs: &[ObsRecord], weighted_ss: f64, n_obs: usize, df: usize) -> WeightedGofMetrics {
    compute_weighted_gof_scaled(obs, weighted_ss, 1.0, n_obs, df)
}

/// Scale-safe variant of [`compute_weighted_gof`] when `obs.sqrt_weight` and `weighted_ss` have
/// been rescaled by `weight_scale > 0` (`weighted_ss_scaled = weight_scale^2 * weighted_ss`).
pub(in crate::solver) fn compute_weighted_gof_scaled(
    obs: &[ObsRecord],
    weighted_ss_scaled: f64,
    weight_scale: f64,
    n_obs: usize,
    df: usize,
) -> WeightedGofMetrics {
    if obs.is_empty() || n_obs == 0 || !weighted_ss_scaled.is_finite() || weighted_ss_scaled < 0.0 || !weight_scale.is_finite() || weight_scale <= 0.0
    {
        return WeightedGofMetrics::default();
    }
    for rec in obs {
        if !rec.sqrt_weight.is_finite() || rec.sqrt_weight < 0.0 || !rec.point.y.is_finite() {
            return WeightedGofMetrics::default();
        }
    }
    let constant_y = varies_only_by_rounding(obs.iter().map(|rec| rec.point.y));
    let weighted_r_squared = if n_obs > 1
        && let Some(y_bar_w) = weighted_mean_scaled(obs.iter())
    {
        let mut wtss_acc = NeumaierSum::new();
        for rec in obs {
            if !constant_y {
                let wd = rec.sqrt_weight * (rec.point.y - y_bar_w);
                wtss_acc.add(wd * wd);
            }
            wtss_acc.add(rec.ss_within);
        }
        let wtss = wtss_acc.total();
        if wtss > 0.0 && wtss.is_finite() { Some(1.0 - weighted_ss_scaled / wtss) } else { None }
    } else {
        None
    };
    let weighted_adj_r_squared = weighted_r_squared.and_then(|wr2| {
        let adj = compute_adj_r_squared(wr2, n_obs, df);
        adj.is_finite().then_some(adj)
    });
    let weighted_rmse = {
        let v = compute_rmse(weighted_ss_scaled, n_obs) / weight_scale;
        v.is_finite().then_some(v)
    };
    let weighted_sy_x = if df > 0 {
        let v = (weighted_ss_scaled / (df as f64)).sqrt() / weight_scale;
        v.is_finite().then_some(v)
    } else {
        None
    };
    WeightedGofMetrics { weighted_r_squared, weighted_adj_r_squared, weighted_rmse, weighted_sy_x }
}

/// Compute full Poisson nonlinear regression GOF metrics (`nll`, `nll_saturated`, `nll_null`,
/// `deviance`, `null_deviance`, `pseudo_r2_deviance`, `pearson_chi2`, `dispersion`;
/// McCullagh & Nelder 1989).
pub(in crate::solver) fn compute_poisson_gof(obs: &[ObsRecord], y_hat: &[f64], df: usize) -> Option<PoissonNonlinearGof> {
    if obs.is_empty() || obs.len() != y_hat.len() {
        return None;
    }
    let mut sum_y = NeumaierSum::new();
    let mut n_total: usize = 0;
    for rec in obs {
        if !rec.point.y.is_finite() || rec.point.y < 0.0 {
            return None;
        }
        let rep = rec.rep_n.max(1);
        n_total = n_total.saturating_add(rep);
        sum_y.add((rep as f64) * rec.point.y);
    }
    let constant_y = varies_only_by_rounding(obs.iter().map(|rec| rec.point.y));
    let y_bar = if constant_y { obs.first().map_or(0.0, |rec| rec.point.y) } else { sum_y.total() / (n_total as f64) };
    let mut nll_mod = NeumaierSum::new();
    let mut nll_sat = NeumaierSum::new();
    let mut nll_null = NeumaierSum::new();
    let mut dev_mod = NeumaierSum::new();
    let mut dev_null = NeumaierSum::new();
    let mut pearson = NeumaierSum::new();

    for (rec, &mu) in obs.iter().zip(y_hat.iter()) {
        let y = rec.point.y;
        if !mu.is_finite() || mu <= 0.0 {
            return None;
        }
        let w_rep = (rec.rep_n.max(1)) as f64;
        let lg = ln_gamma(y + 1.0).ok()?;
        let y_ln_mu = if y > 0.0 { y * mu.ln() } else { 0.0 };
        nll_mod.add(w_rep * -(y_ln_mu - mu - lg));

        let y_ln_y = if y > 0.0 { y * y.ln() } else { 0.0 };
        nll_sat.add(w_rep * -(y_ln_y - y - lg));

        let y_ln_bar = if y > 0.0 && y_bar > 0.0 { y * y_bar.ln() } else { 0.0 };
        nll_null.add(w_rep * -(y_ln_bar - y_bar - lg));

        dev_mod.add(2.0 * w_rep * deviance_bd0(y, mu));
        if !constant_y && y_bar > 0.0 {
            dev_null.add(2.0 * w_rep * deviance_bd0(y, y_bar));
        }

        let r = y - mu;
        pearson.add(w_rep * (r * r) / mu);
    }

    let nll = nll_mod.total();
    let nll_saturated = nll_sat.total();
    let nll_null_val = nll_null.total();
    let deviance = dev_mod.total();
    let null_deviance = dev_null.total();
    let pearson_chi2 = pearson.total();
    if !nll.is_finite() || !nll_saturated.is_finite() || !deviance.is_finite() || !pearson_chi2.is_finite() {
        return None;
    }
    let pseudo_r2_deviance = if null_deviance > 0.0 && null_deviance.is_finite() { 1.0 - deviance / null_deviance } else { f64::NAN };
    let dispersion = if df > 0 { pearson_chi2 / (df as f64) } else { f64::NAN };
    Some(PoissonNonlinearGof { nll, nll_saturated, nll_null: nll_null_val, deviance, null_deviance, pseudo_r2_deviance, pearson_chi2, dispersion })
}

/// Internally studentised residuals `e_i / (s * sqrt(1 - h_ii))` with tangent-plane leverage
/// `h_ii = J_i (J^T J)^{-1} J_i^T` from the weighted Jacobian (Cook & Weisberg 1982, applied to
/// the linearised model). Leverage is set to zero (plain standardised residuals) when the fit
/// is ambiguous or `K > 64`.
///
/// Reference: Cook, R. D. & Weisberg, S. (1982). *Residuals and Influence in Regression*. Chapman & Hall.
pub(in crate::solver) fn compute_studentized_residuals(
    j_mat: &DenseMatrix,
    w_res: &[f64],
    cov_unscaled: Option<&DenseMatrix>,
    sigma_w: f64,
    ambiguous: bool,
) -> Vec<f64> {
    let n = w_res.len();
    if !sigma_w.is_finite() || sigma_w <= 0.0 {
        return vec![0.0; n];
    }
    let k = j_mat.ncols();
    let use_leverage = !ambiguous && cov_unscaled.is_some() && k > 0 && k <= 64 && j_mat.nrows() == n;
    let mut out = Vec::with_capacity(n);
    for (i, &wr) in w_res.iter().enumerate() {
        let h_ii = if use_leverage && let Some(cov_u) = cov_unscaled {
            let mut h = 0.0_f64;
            for a in 0..k {
                let ja = mat_get(j_mat, i, a);
                for b in 0..k {
                    h += ja * mat_get(cov_u, a, b) * mat_get(j_mat, i, b);
                }
            }
            h.clamp_or_lo(0.0, 1.0 - 1e-12)
        } else {
            0.0
        };
        out.push(wr / (sigma_w * (1.0 - h_ii).sqrt()));
    }
    out
}

pub(in crate::solver) fn canonical_x_bits(x: &[f64]) -> Vec<u64> {
    x.iter().map(|&v| if v == 0.0 { 0.0_f64.to_bits() } else { v.to_bits() }).collect()
}

pub(in crate::solver) fn poisson_log_likelihood_from_obs(obs: &[ObsRecord], y_hat: &[f64]) -> Option<f64> {
    if obs.len() != y_hat.len() || obs.is_empty() {
        return None;
    }
    let mut sum = NeumaierSum::new();
    for (rec, &mu) in obs.iter().zip(y_hat.iter()) {
        let y = rec.point.y;
        if !y.is_finite() || y < 0.0 || !mu.is_finite() || mu <= 0.0 {
            return None;
        }
        let w_rep = (rec.rep_n.max(1)) as f64;
        let lg = ln_gamma(y + 1.0).ok()?;
        let y_ln_mu = if y > 0.0 { y * mu.ln() } else { 0.0 };
        sum.add(w_rep * (y_ln_mu - mu - lg));
    }
    let ll = sum.total();
    ll.is_finite().then_some(ll)
}

pub(in crate::solver) fn information_criteria_from_poisson_ll(ll: f64, n_obs: usize, k_free: usize) -> Option<InformationCriteria> {
    // Poisson likelihood fixes dispersion phi = 1, so effective K = k_free (no +1 variance parameter).
    if !ll.is_finite() || n_obs <= k_free + 1 {
        return None;
    }
    let k = k_free as f64;
    let n = n_obs as f64;
    let neg2_ll = -2.0 * ll;
    let aic = neg2_ll + 2.0 * k;
    let aicc = aic + (2.0 * k * (k + 1.0)) / (n - k - 1.0);
    let bic = neg2_ll + k * n.ln();
    Some(InformationCriteria { aicc, bic, n_obs, k_params_plus_sigma: k_free })
}

pub(in crate::solver) fn poisson_information_criteria(obs: &[ObsRecord], y_hat: &[f64], k_free: usize) -> Option<InformationCriteria> {
    let n_obs: usize = obs.iter().map(|o| o.rep_n.max(1)).sum();
    poisson_log_likelihood_from_obs(obs, y_hat).and_then(|ll| information_criteria_from_poisson_ll(ll, n_obs, k_free))
}

pub(in crate::solver) fn compare_poisson_aicc(aicc_a: f64, aicc_b: f64) -> Result<AiccComparisonResult, FitError> {
    if !aicc_a.is_finite() || !aicc_b.is_finite() {
        return Err(FitError::InvalidParameter { name: "comparison", reason: "Poisson AICc values must be finite for model comparison".to_owned() });
    }
    let delta_aicc = aicc_b - aicc_a;
    let min_aicc = aicc_a.min(aicc_b);
    let exp_a = (-0.5 * (aicc_a - min_aicc)).exp();
    let exp_b = (-0.5 * (aicc_b - min_aicc)).exp();
    let denom = exp_a + exp_b;
    let weight_a = exp_a / denom;
    let weight_b = exp_b / denom;
    let preferred_index = usize::from(aicc_b < aicc_a);
    let evidence_ratio = (0.5 * delta_aicc.abs()).exp();
    Ok(AiccComparisonResult { aicc_a, aicc_b, delta_aicc, weight_a, weight_b, evidence_ratio, preferred_index })
}

pub(in crate::solver) fn group_pure_error_ss_ls(obs: &[ObsRecord], idxs: &[usize]) -> Option<f64> {
    let mut sum_within = 0.0_f64;
    for &i in idxs {
        let rec = obs.get(i)?;
        let sw = rec.sqrt_weight;
        let y = rec.point.y;
        if !sw.is_finite() || sw < 0.0 || !y.is_finite() || !rec.ss_within.is_finite() || rec.ss_within < 0.0 {
            return None;
        }
        sum_within += rec.ss_within;
    }
    if idxs.len() <= 1 || varies_only_by_rounding(idxs.iter().filter_map(|&i| obs.get(i).map(|o| o.point.y))) {
        return Some(sum_within);
    }
    let y_bar_w = weighted_mean_scaled(idxs.iter().filter_map(|&i| obs.get(i)))?;
    let mut ss_between = NeumaierSum::new();
    for &i in idxs {
        let rec = obs.get(i)?;
        let wd = rec.sqrt_weight * (rec.point.y - y_bar_w);
        ss_between.add(wd * wd);
    }
    let total = sum_within + ss_between.total();
    total.is_finite().then_some(total)
}

pub(in crate::solver) fn group_pure_error_deviance_poisson(obs: &[ObsRecord], idxs: &[usize]) -> Option<f64> {
    if idxs.len() <= 1 || varies_only_by_rounding(idxs.iter().filter_map(|&i| obs.get(i).map(|o| o.point.y))) {
        return Some(0.0);
    }
    let mut sum_y = 0.0_f64;
    let mut sum_n = 0.0_f64;
    for &i in idxs {
        let rec = obs.get(i)?;
        let y = rec.point.y;
        if !y.is_finite() || y < 0.0 {
            return None;
        }
        let w_rep = (rec.rep_n.max(1)) as f64;
        sum_y += w_rep * y;
        sum_n += w_rep;
    }
    if !sum_n.is_finite() || sum_n <= 0.0 {
        return None;
    }
    let y_bar = sum_y / sum_n;
    if !y_bar.is_finite() || y_bar <= 0.0 {
        return (sum_y == 0.0).then_some(0.0);
    }
    let mut acc = NeumaierSum::new();
    for &i in idxs {
        let rec = obs.get(i)?;
        let w_rep = (rec.rep_n.max(1)) as f64;
        acc.add(2.0 * w_rep * deviance_bd0(rec.point.y, y_bar));
    }
    let dev = acc.total();
    dev.is_finite().then_some(dev)
}

/// Observation-consistent replicates lack-of-fit test honoring replicate summary moments
/// (`sqrt(n)`, `(n-1)*sd^2`), WLS weights (`1/Y^2`, `1/SD^2`, etc.), and Poisson deviance.
pub(in crate::solver) fn replicates_lack_of_fit_obs(
    obs: &[ObsRecord],
    weighted_ss: f64,
    df: usize,
    method: FitMethod,
    alpha: f64,
) -> Option<LackOfFitResult> {
    if obs.is_empty() || !weighted_ss.is_finite() || weighted_ss < 0.0 || df == 0 {
        return None;
    }
    if method == FitMethod::PoissonDeviance && obs.iter().any(|o| o.rep_n > 1) {
        // Within-row Poisson deviance pure error requires individual raw counts, not (Mean, SD, N).
        return None;
    }
    let mut groups: std::collections::BTreeMap<(usize, Vec<u64>), Vec<usize>> = std::collections::BTreeMap::new();
    let mut n_total: usize = 0;
    for (idx, rec) in obs.iter().enumerate() {
        if rec.point.x.iter().any(|x| !x.is_finite()) {
            return None;
        }
        n_total = n_total.saturating_add(rec.rep_n);
        groups.entry((rec.ds_local_idx, canonical_x_bits(&rec.point.x))).or_default().push(idx);
    }
    let n_groups = groups.len();
    let df_pure_error = n_total.saturating_sub(n_groups);
    if df_pure_error == 0 {
        return None;
    }
    let df_lack_of_fit = df.saturating_sub(df_pure_error);
    if df_lack_of_fit == 0 {
        return None;
    }

    let mut pe_acc = NeumaierSum::new();
    for idxs in groups.values() {
        let g_pe =
            if method == FitMethod::PoissonDeviance { group_pure_error_deviance_poisson(obs, idxs)? } else { group_pure_error_ss_ls(obs, idxs)? };
        pe_acc.add(g_pe);
    }
    let ss_pure_error = pe_acc.total();
    if !ss_pure_error.is_finite() {
        return None;
    }
    let raw_lof = (weighted_ss - ss_pure_error).max(0.0);
    let ss_lack_of_fit = if raw_lof <= 64.0 * f64::EPSILON * ss_pure_error { 0.0 } else { raw_lof };
    let ms_pe = ss_pure_error / (df_pure_error as f64);
    let ms_lof = ss_lack_of_fit / (df_lack_of_fit as f64);
    if !ms_pe.is_finite() || !ms_lof.is_finite() || ms_pe <= 0.0 {
        return None;
    }
    let f_stat = ms_lof / ms_pe;
    let p_value = f_sf(f_stat, df_lack_of_fit as f64, df_pure_error as f64).ok()?;
    Some(LackOfFitResult { ss_pure_error, df_pure_error, ss_lack_of_fit, df_lack_of_fit, f_stat, p_value, significant_lack_of_fit: p_value < alpha })
}

/// ROUT outlier detection per Motulsky & Brown (2006, *BMC Bioinformatics* 7:123): computes RSDR
/// on the base-weighted residuals `r_{w,i} = (y_i - \hat{y}_i) * sqrt(w_i)` so heteroscedastic
/// schemes (such as `1/Y^2`) are standardized to uniform error scale, evaluates two-sided *t*-test
/// *p*-values vs. RSDR, and applies Benjamini–Hochberg step-up FDR **only** across the top 30% of
/// points furthest from the fitted curve (`start = floor(0.70 * N)`). Bottom ~70% residuals are
/// left untested (`q_value = 1.0`, `is_outlier = false`).
pub(in crate::solver) fn rout_detect_outliers_mb2006(
    points: &[DataPoint],
    weighted_residuals: &[f64],
    sqrt_weights: &[f64],
    k_free: usize,
    fdr_q_percent: f64,
) -> Result<RoutDetectionResult, FitError> {
    rout_detect_outliers_core(points, weighted_residuals, sqrt_weights, k_free, fdr_q_percent, "weighted_residuals", "fdr_q_percent")
}

pub(in crate::solver) struct ResidualDiagnosticsBundle {
    pub(in crate::solver) runs_test: Option<RunsTestResult>,
    pub(in crate::solver) lack_of_fit: Option<LackOfFitResult>,
    pub(in crate::solver) normality: Option<NormalityTestResult>,
    pub(in crate::solver) normality_anderson_darling: Option<NormalityTestResult>,
    pub(in crate::solver) normality_lilliefors_ks: Option<NormalityTestResult>,
    pub(in crate::solver) homoscedasticity: Option<HomoscedasticityResult>,
}

pub(in crate::solver) fn compute_residual_diagnostics(
    obs: &[ObsRecord],
    ds_results: &[FittedDatasetResult],
    y_hat_all: &[f64],
    raw_residuals_all: &[f64],
    weighted_ss: f64,
    df: usize,
    config: &SolverConfig,
) -> ResidualDiagnosticsBundle {
    let alpha = config.confidence.alpha();
    let runs_res = if config.compute_runs_test {
        let per_ds_runs: Vec<RunsTestResult> = ds_results.iter().filter_map(|d| d.runs_test.clone()).collect();
        combine_runs_tests(&per_ds_runs, alpha)
    } else {
        None
    };

    let lof_res = if config.compute_lack_of_fit && config.method != FitMethod::RobustCauchy {
        replicates_lack_of_fit_obs(obs, weighted_ss, df, config.method, alpha)
    } else {
        None
    };

    let diag_residuals: Vec<f64> = if config.method == FitMethod::PoissonDeviance {
        obs.iter()
            .zip(y_hat_all.iter())
            .zip(raw_residuals_all.iter())
            .map(|((o, &yh), &r)| if yh.is_finite() && yh > 0.0 { r * ((o.rep_n.max(1) as f64) / yh).sqrt() } else { r * o.sqrt_weight })
            .collect()
    } else {
        obs.iter().zip(raw_residuals_all.iter()).map(|(o, &r)| r * o.sqrt_weight).collect()
    };

    let raw_res_is_dust = raw_residuals_all
        .iter()
        .zip(obs.iter().zip(y_hat_all.iter()))
        .all(|(&r, (o, &yh))| r.is_finite() && r.abs() <= 16.0 * f64::EPSILON * o.point.y.abs().max(yh.abs()));

    let (norm_main, norm_ad, norm_ks) = if config.compute_normality && !raw_res_is_dust {
        (
            shapiro_wilk_test_at_alpha(&diag_residuals, alpha).or_else(|| dagostino_pearson_test_at_alpha(&diag_residuals, alpha)),
            anderson_darling_test_at_alpha(&diag_residuals, alpha),
            lilliefors_ks_test_at_alpha(&diag_residuals, alpha),
        )
    } else {
        (None, None, None)
    };

    let homo_res = if config.compute_homoscedasticity && !raw_res_is_dust && !varies_only_by_rounding(obs.iter().map(|o| o.point.y)) {
        homoscedasticity_spearman_test(y_hat_all, &diag_residuals, alpha)
    } else {
        None
    };

    ResidualDiagnosticsBundle {
        runs_test: runs_res,
        lack_of_fit: lof_res,
        normality: norm_main,
        normality_anderson_darling: norm_ad,
        normality_lilliefors_ks: norm_ks,
        homoscedasticity: homo_res,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn make_obs(ys: &[f64]) -> Vec<ObsRecord> {
        ys.iter()
            .enumerate()
            .map(|(i, &y)| ObsRecord {
                ds_local_idx: 0,
                point: DataPoint::xy(i as f64, y),
                sqrt_weight: 1.0,
                rep_n: 1,
                ss_within: 0.0,
                raw_ss_within: 0.0,
            })
            .collect()
    }

    #[test]
    fn obs_y_centered_ss_is_shift_invariant_and_falls_back_on_constant_y() {
        let base = make_obs(&[1.0, 2.0, 3.0, 4.0, 5.0]);
        let shifted = make_obs(&[1001.0, 1002.0, 1003.0, 1004.0, 1005.0]);
        assert!((obs_y_centered_ss(&base) - 10.0).abs() < 1e-12);
        assert!((obs_y_centered_ss(&shifted) - 10.0).abs() < 1e-9);
        assert!(obs_y_ss(&shifted) > 5_000_000.0);

        let constant = make_obs(&[7.0, 7.0, 7.0]);
        assert!((obs_y_centered_ss(&constant) - obs_y_ss(&constant)).abs() < 1e-12);
    }

    #[test]
    fn unscaled_cov_for_stable_subspace_scales_cov_and_falls_back_to_jacobian() {
        // 4x3 Jacobian: columns 0 and 2 are orthogonal (norm^2 = 4 and 5), column 1 is zero (unstable).
        let j_mat = DenseMatrix::from_row_major(4, 3, vec![1.0, 0.0, -1.5, 1.0, 0.0, -0.5, 1.0, 0.0, 0.5, 1.0, 0.0, 1.5]).unwrap();
        let cov_diag = CovarianceDiagnostics {
            standard_errors: vec![0.5, f64::NAN, 0.4],
            symmetric_ci_lower: vec![0.0; 3],
            symmetric_ci_upper: vec![1.0; 3],
            covariance_matrix: vec![vec![0.5, f64::NAN, 0.1], vec![f64::NAN, f64::NAN, f64::NAN], vec![0.1, f64::NAN, 0.4]],
            correlation_matrix: vec![vec![1.0, f64::NAN, 0.0]; 3],
            dependencies: vec![0.0; 3],
            numerical_rank: 2,
            ambiguous: true,
        };

        // Guard cases: empty cov, empty stable_indices, rank < stable_indices.len().
        let empty_cov = CovarianceDiagnostics { covariance_matrix: Vec::new(), ..cov_diag.clone() };
        assert!(unscaled_cov_for_stable_subspace(&empty_cov, 4, 8.0, &j_mat, &[0, 2]).is_none());
        assert!(unscaled_cov_for_stable_subspace(&cov_diag, 4, 8.0, &j_mat, &[]).is_none());
        let low_rank = CovarianceDiagnostics { numerical_rank: 1, ..cov_diag.clone() };
        assert!(unscaled_cov_for_stable_subspace(&low_rank, 4, 8.0, &j_mat, &[0, 2]).is_none());

        // Non-finite entry on a stable slot returns None.
        let mut bad_cov = cov_diag.clone();
        bad_cov.covariance_matrix[0][2] = f64::NAN;
        assert!(unscaled_cov_for_stable_subspace(&bad_cov, 4, 8.0, &j_mat, &[0, 2]).is_none());

        // Positive sigma2 = weighted_ss / df = 8.0 / 4 = 2.0 -> scales stable block by 1/2, zeros unstable row/col 1.
        let scaled = unscaled_cov_for_stable_subspace(&cov_diag, 4, 8.0, &j_mat, &[0, 2]).unwrap();
        assert!((mat_get(&scaled, 0, 0) - 0.25).abs() < 1e-12);
        assert!((mat_get(&scaled, 0, 2) - 0.05).abs() < 1e-12);
        assert!((mat_get(&scaled, 2, 0) - 0.05).abs() < 1e-12);
        assert!((mat_get(&scaled, 2, 2) - 0.20).abs() < 1e-12);
        for idx in 0..3 {
            assert_eq!(mat_get(&scaled, 1, idx), 0.0);
            assert_eq!(mat_get(&scaled, idx, 1), 0.0);
        }

        // Zero sigma2 (df == 0 or weighted_ss == 0.0) falls back to (J_stable^T J_stable)^{-1} = diag(1/4, 0, 1/5).
        for (df, wss) in [(0, 8.0), (4, 0.0)] {
            let from_j = unscaled_cov_for_stable_subspace(&cov_diag, df, wss, &j_mat, &[0, 2]).unwrap();
            assert!((mat_get(&from_j, 0, 0) - 0.25).abs() < 1e-12);
            assert!(mat_get(&from_j, 0, 2).abs() < 1e-12);
            assert!(mat_get(&from_j, 2, 0).abs() < 1e-12);
            assert!((mat_get(&from_j, 2, 2) - 0.20).abs() < 1e-12);
            assert_eq!(mat_get(&from_j, 1, 1), 0.0);
        }
    }

    #[test]
    fn compute_studentized_residuals_matches_cook_weisberg_and_fallbacks() {
        // Orthogonal design matrix J (4x2): x = [-1.5, -0.5, 0.5, 1.5], (J^T J)^{-1} = diag(1/4, 1/5).
        let j_mat = DenseMatrix::from_row_major(4, 2, vec![1.0, -1.5, 1.0, -0.5, 1.0, 0.5, 1.0, 1.5]).unwrap();
        let cov_u = DenseMatrix::from_row_major(2, 2, vec![0.25, 0.0, 0.0, 0.20]).unwrap();
        let w_res = [1.0, -2.0, 3.0, -1.5];
        let sigma_w = 2.0;

        // Non-positive or non-finite sigma_w -> zeros.
        assert_eq!(compute_studentized_residuals(&j_mat, &w_res, Some(&cov_u), 0.0, false), vec![0.0; 4]);
        assert_eq!(compute_studentized_residuals(&j_mat, &w_res, Some(&cov_u), -1.0, false), vec![0.0; 4]);
        assert_eq!(compute_studentized_residuals(&j_mat, &w_res, Some(&cov_u), f64::NAN, false), vec![0.0; 4]);

        // Exact leverage h_ii = 0.25 + x_i^2 / 5 -> [0.7, 0.3, 0.3, 0.7].
        let stud = compute_studentized_residuals(&j_mat, &w_res, Some(&cov_u), sigma_w, false);
        let h_expected = [0.7_f64, 0.3, 0.3, 0.7];
        for i in 0..4 {
            let exp = w_res[i] / (sigma_w * (1.0 - h_expected[i]).sqrt());
            assert!((stud[i] - exp).abs() < 1e-12, "i={i}: got {}, exp {exp}", stud[i]);
        }

        // Ambiguous fit, missing cov_unscaled, or mismatched rows fall back to h_ii = 0 (w_res / sigma_w).
        let plain: Vec<f64> = w_res.iter().map(|&r| r / sigma_w).collect();
        assert_eq!(compute_studentized_residuals(&j_mat, &w_res, Some(&cov_u), sigma_w, true), plain);
        assert_eq!(compute_studentized_residuals(&j_mat, &w_res, None, sigma_w, false), plain);
        let short_j = DenseMatrix::from_row_major(2, 2, vec![1.0, 0.0, 0.0, 1.0]).unwrap();
        assert_eq!(compute_studentized_residuals(&short_j, &w_res, Some(&cov_u), sigma_w, false), plain);

        // Leverage >= 1.0 is clamped to 1 - 1e-12 so division remains finite.
        let j_hi = DenseMatrix::from_row_major(1, 1, vec![10.0]).unwrap();
        let cov_hi = DenseMatrix::from_row_major(1, 1, vec![1.0]).unwrap();
        let clamped = compute_studentized_residuals(&j_hi, &[1.0], Some(&cov_hi), 2.0, false);
        let exp_clamped = 1.0 / (2.0 * (1.0_f64 - (1.0_f64 - 1e-12)).sqrt());
        assert!((clamped[0] - exp_clamped).abs() < 1e-6, "got {}, exp {exp_clamped}", clamped[0]);
    }

    #[test]
    fn group_pure_error_deviance_poisson_exact_and_edge_cases() {
        let mut obs = make_obs(&[2.0, 8.0, 0.0, 0.0, -1.0, f64::NAN]);
        obs[1].rep_n = 2;

        // Single-point or empty groups have zero pure-error deviance.
        assert_eq!(group_pure_error_deviance_poisson(&obs, &[]), Some(0.0));
        assert_eq!(group_pure_error_deviance_poisson(&obs, &[0]), Some(0.0));

        // All-zero group returns Some(0.0).
        assert_eq!(group_pure_error_deviance_poisson(&obs, &[2, 3]), Some(0.0));

        // Negative or non-finite counts return None.
        assert_eq!(group_pure_error_deviance_poisson(&obs, &[0, 4]), None);
        assert_eq!(group_pure_error_deviance_poisson(&obs, &[0, 5]), None);

        // Weighted replicates: (y=2, rep_n=1) and (y=8, rep_n=2) -> y_bar = (2 + 16)/3 = 6.0.
        // D_PE = 2 * [1*(2*ln(2/6) - (2-6)) + 2*(8*ln(8/6) - (8-6))].
        let got = group_pure_error_deviance_poisson(&obs, &[0, 1]).unwrap();
        let expected = 2.0 * ((2.0 * (2.0_f64 / 6.0).ln() + 4.0) + 2.0 * (8.0 * (8.0_f64 / 6.0).ln() - 2.0));
        assert!((got - expected).abs() < 1e-12, "got {got}, expected {expected}");
    }

    #[test]
    fn poisson_and_weighted_gof_omit_r_squared_on_constant_non_dyadic_y() {
        for ys in [vec![0.1_f64; 6], vec![7.4_f64; 6], vec![0.3, 0.1 + 0.2, 0.3, 0.1 + 0.2, 0.3, 0.1 + 0.2]] {
            let obs = make_obs(&ys);
            let p_gof = compute_poisson_gof(&obs, &ys, 4).expect("poisson gof");
            assert_eq!(p_gof.null_deviance, 0.0);
            assert!(p_gof.pseudo_r2_deviance.is_nan(), "expected NaN pseudo_r2, got {}", p_gof.pseudo_r2_deviance);

            let w_gof = compute_weighted_gof(&obs, 1e-34, obs.len(), 4);
            assert!(w_gof.weighted_r_squared.is_none(), "expected None weighted_r2, got {:?}", w_gof.weighted_r_squared);
        }
    }
}
