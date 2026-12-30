//! Multiple Negative Binomial (NB2) regression: alternating log-link IRLS and
//! profile-likelihood dispersion MLE with Self–Liang boundary LRT.
//!
//! References:
//! - Schneider, B. E. (1978). Algorithm AS 121: Trigamma function. *JRSS-C*, 27(1), 97-99.
//! - Lawless, J. F. (1987). *Canadian Journal of Statistics*, 15(3), 209-225.
//! - Self, S. G., & Liang, K.-Y. (1987). *JASA*, 82(398), 605-610.
//! - Venables, W. N., & Ripley, B. D. (2002). *Modern Applied Statistics with S* (4th ed., §7.4).
//! - Hilbe, J. M. (2011). *Negative Binomial Regression* (2nd ed.). Cambridge University Press.

use curvebook_doc::{GlmDispersionMode, RegressionCiMethod};
use curvebook_math::ConfidenceLevel;
use curvebook_math::SafeClamp;
use curvebook_math::dist::{chi2_sf, norm_two_sided_isf};
use curvebook_math::linalg::{DenseMatrix, svd};
use curvebook_math::sum::NeumaierSum;

use super::irls_linalg::{WeightedFisherSpec, invert_weighted_fisher_info, standardize_glm_design_robust};
use super::logistic::{
    build_glm_term_estimates, resolve_glm_beta_cis, se_from_standardized_cov, standardize_glm_design, transform_cov_from_standardized, uncenter_beta,
};
use super::poisson::{CountGlmIrlsConfig, PoissonIrlsSolution, run_count_glm_irls_loop, run_poisson_irls_loop};
use super::{GlmFitOpts, MultipleNegBinResult};
use crate::glm_ext::{ProfileCiFitInput, compute_glm_sandwich_cov, profile_ci_negbin_cancellable};
use curvebook_stats_core::error::{CancellableStatsError, StatsError};
use curvebook_stats_core::primitives::regression::compute_vifs;

// ============================================================================
// Multiple Negative Binomial (NB2) Regression (Log-Link Alternating IRLS + Theta MLE)
// ============================================================================

/// Trigamma function $\psi_1(x) = \frac{d^2}{dx^2} \ln\Gamma(x)$ for $x > 0$ via recurrence and
/// Bernoulli asymptotic series (Schneider 1978, AS 121; Abramowitz & Stegun §6.4.12).
fn trigamma_pos(x: f64) -> Option<f64> {
    if !x.is_finite() || x <= 0.0 {
        return None;
    }
    let mut z = x;
    let mut acc = 0.0_f64;
    while z < 10.0 {
        acc += 1.0 / (z * z);
        z += 1.0;
    }
    let inv_z = 1.0 / z;
    let inv_z2 = inv_z * inv_z;
    // B_2 = 1/6, B_4 = -1/30, B_6 = 1/42, B_8 = -1/30, B_10 = 5/66, B_12 = -691/2730, B_14 = 7/6
    const COEFFS: [f64; 7] = [1.0 / 6.0, -1.0 / 30.0, 1.0 / 42.0, -1.0 / 30.0, 5.0 / 66.0, -691.0 / 2730.0, 7.0 / 6.0];
    let mut poly = COEFFS[6];
    for &c in COEFFS[..6].iter().rev() {
        poly = poly.mul_add(inv_z2, c);
    }
    let val = acc + inv_z + 0.5 * inv_z2 + poly * inv_z * inv_z2;
    val.is_finite().then_some(val)
}

/// Evaluate exact NB2 log-likelihood at fixed dispersion `theta > 0`, avoiding catastrophic
/// cancellation for large `theta` via `ln_1p` and exact Pochhammer sums for small integer counts.
fn nb2_log_lik_at_theta(y_counts: &[f64], mus: &[f64], ln_fact: &[f64], theta: f64) -> Option<f64> {
    if !theta.is_finite() || theta <= 0.0 {
        return None;
    }
    let lg_th = curvebook_math::special::ln_gamma(theta).ok()?;
    let mut acc = NeumaierSum::new();
    for ((&yr, &mur), &lnf) in y_counts.iter().zip(mus.iter()).zip(ln_fact.iter()) {
        if !mur.is_finite() || mur < 0.0 || (mur == 0.0 && yr > 0.0) {
            return None;
        }
        let term = if yr <= 64.0 && yr.fract() == 0.0 {
            let k_max = yr as usize;
            let mut poch = 0.0_f64;
            for k in 0..k_max {
                poch += (((k as f64) - mur) / (mur + theta)).ln_1p();
            }
            let y_ln_mu = if yr > 0.0 { yr * mur.ln() } else { 0.0 };
            poch + y_ln_mu - lnf - theta * (mur / theta).ln_1p()
        } else {
            let lg_yt = curvebook_math::special::ln_gamma(yr + theta).ok()?;
            let y_part = if yr > 0.0 { yr * (mur.ln() - (mur + theta).ln()) } else { 0.0 };
            lg_yt - lg_th - lnf + y_part - theta * (mur / theta).ln_1p()
        };
        if !term.is_finite() {
            return None;
        }
        acc.add(term);
    }
    let total = acc.total();
    total.is_finite().then_some(total)
}

/// Evaluate NB2 profile score $U(\theta) = \partial \ell / \partial \theta$ and observed
/// information $I_{\text{obs}}(\theta) = -\partial^2 \ell / \partial \theta^2$ (Lawless 1987).
fn nb2_theta_score_and_info(y_counts: &[f64], mus: &[f64], theta: f64) -> Option<(f64, f64)> {
    if !theta.is_finite() || theta <= 0.0 {
        return None;
    }
    let psi_th = curvebook_math::special::digamma(theta).ok()?;
    let tri_th = trigamma_pos(theta)?;
    let mut score_acc = NeumaierSum::new();
    let mut info_acc = NeumaierSum::new();
    for (&yr, &mur) in y_counts.iter().zip(mus.iter()) {
        if !mur.is_finite() || mur < 0.0 || (mur == 0.0 && yr > 0.0) {
            return None;
        }
        let (dpsi, dtrig) = if yr <= 64.0 && yr.fract() == 0.0 {
            let k_max = yr as usize;
            let mut s1 = 0.0_f64;
            let mut s2 = 0.0_f64;
            for k in 0..k_max {
                let d = theta + (k as f64);
                let inv = 1.0 / d;
                s1 += inv;
                s2 += inv * inv;
            }
            (s1, s2)
        } else {
            let psi_yt = curvebook_math::special::digamma(yr + theta).ok()?;
            let tri_yt = trigamma_pos(yr + theta)?;
            (psi_yt - psi_th, tri_th - tri_yt)
        };
        let denom = mur + theta;
        let sc = dpsi - (mur / theta).ln_1p() + (mur - yr) / denom;
        let inf = dtrig - 1.0 / theta + 2.0 / denom - (yr + theta) / (denom * denom);
        if !sc.is_finite() || !inf.is_finite() {
            return None;
        }
        score_acc.add(sc);
        info_acc.add(inf);
    }
    let s = score_acc.total();
    let i = info_acc.total();
    (s.is_finite() && i.is_finite()).then_some((s, i))
}

#[derive(Debug, Clone, Copy)]
enum ThetaMleEstimate {
    Finite { theta: f64, se_theta: f64, log_lik: f64 },
    PoissonLimit,
}

/// Maximize NB2 profile log-likelihood over $\theta \in [10^{-4}, 10^5]$ via damped Newton-Raphson
/// on $\ln \theta$ with golden-section fallback; detects the Poisson boundary ($\theta \to \infty$).
fn estimate_theta_mle(y_counts: &[f64], mus: &[f64], ln_fact: &[f64], ll_poisson: f64, theta_hint: Option<f64>) -> ThetaMleEstimate {
    const THETA_MIN: f64 = 1.0e-4;
    const THETA_POISSON_LIMIT: f64 = 1.0e5;
    let u_min = THETA_MIN.ln();
    let u_max = THETA_POISSON_LIMIT.ln();

    // Coarse log-grid scan to locate the global maximum bracket and guard against local traps.
    let grid_n = 48_usize;
    let mut best_u = u_max;
    let mut best_ll = ll_poisson;
    let mut best_idx = grid_n;
    for idx in 0..=grid_n {
        let u = u_min + (u_max - u_min) * (idx as f64) / (grid_n as f64);
        let th = u.exp();
        if let Some(ll) = nb2_log_lik_at_theta(y_counts, mus, ln_fact, th)
            && ll > best_ll
        {
            best_ll = ll;
            best_u = u;
            best_idx = idx;
        }
    }
    if let Some(th0) = theta_hint
        && th0.is_finite()
        && th0 > THETA_MIN
        && th0 < THETA_POISSON_LIMIT
        && let Some(ll0) = nb2_log_lik_at_theta(y_counts, mus, ln_fact, th0)
        && ll0 > best_ll
    {
        best_ll = ll0;
        best_u = th0.ln();
    }

    // If no finite theta on the grid improves over the Poisson log-likelihood, check the
    // Dean-Lawless overdispersion score at alpha = 0 (theta -> inf): S_0 = 0.5 * sum[(y-mu)^2 - y].
    let mut s0_acc = NeumaierSum::new();
    for (&yr, &mur) in y_counts.iter().zip(mus.iter()) {
        s0_acc.add((yr - mur).powi(2) - yr);
    }
    if best_ll <= ll_poisson + 1.0e-11 && s0_acc.total() <= 0.0 {
        return ThetaMleEstimate::PoissonLimit;
    }

    // Damped Newton-Raphson on u = ln(theta), where d ell / du = theta * U(theta)
    // and -d^2 ell / du^2 = theta^2 * I_obs(theta) - theta * U(theta).
    let mut u = best_u.clamp_or_lo(u_min, u_max);
    let mut ll_curr = best_ll;
    let mut converged = false;
    for _ in 0..40 {
        let th = u.exp();
        let Some((sc, inf)) = nb2_theta_score_and_info(y_counts, mus, th) else {
            break;
        };
        let g_u = th * sc;
        if g_u.abs() < 1.0e-10 * (1.0 + ll_curr.abs()) {
            converged = true;
            break;
        }
        let h_u = th * th * inf - g_u;
        let denom = if h_u > 1.0e-12 {
            h_u
        } else if th * th * inf > 1.0e-12 {
            th * th * inf
        } else {
            break;
        };
        let raw_step = (g_u / denom).clamp_or_lo(-3.0, 3.0);
        let mut scale = 1.0_f64;
        let mut accepted = false;
        for _ in 0..20 {
            let cand_u = (u + scale * raw_step).clamp_or_lo(u_min, u_max);
            if let Some(ll_c) = nb2_log_lik_at_theta(y_counts, mus, ln_fact, cand_u.exp())
                && ll_c >= ll_curr - 1.0e-12
            {
                let du = (cand_u - u).abs();
                u = cand_u;
                ll_curr = ll_c;
                accepted = true;
                if du < 1.0e-10 {
                    converged = true;
                }
                break;
            }
            scale *= 0.5;
        }
        if converged || !accepted {
            break;
        }
    }

    // Golden-section polish if Newton did not reach tight stationarity.
    if !converged {
        let du = (u_max - u_min) / (grid_n as f64);
        let mut a = if best_idx > 0 { (best_u - 2.0 * du).max(u_min) } else { u_min };
        let mut b = (best_u + 2.0 * du).min(u_max);
        let inv_phi = 0.5 * (5.0_f64.sqrt() - 1.0);
        let mut c = b - inv_phi * (b - a);
        let mut d = a + inv_phi * (b - a);
        let mut fc = nb2_log_lik_at_theta(y_counts, mus, ln_fact, c.exp()).unwrap_or(f64::NEG_INFINITY);
        let mut fd = nb2_log_lik_at_theta(y_counts, mus, ln_fact, d.exp()).unwrap_or(f64::NEG_INFINITY);
        for _ in 0..60 {
            if (b - a).abs() < 1.0e-10 {
                break;
            }
            if fc > fd {
                b = d;
                d = c;
                fd = fc;
                c = b - inv_phi * (b - a);
                fc = nb2_log_lik_at_theta(y_counts, mus, ln_fact, c.exp()).unwrap_or(f64::NEG_INFINITY);
            } else {
                a = c;
                c = d;
                fc = fd;
                d = a + inv_phi * (b - a);
                fd = nb2_log_lik_at_theta(y_counts, mus, ln_fact, d.exp()).unwrap_or(f64::NEG_INFINITY);
            }
        }
        let u_gs = 0.5 * (a + b);
        if let Some(ll_gs) = nb2_log_lik_at_theta(y_counts, mus, ln_fact, u_gs.exp())
            && ll_gs > ll_curr
        {
            u = u_gs;
            ll_curr = ll_gs;
        }
    }

    let theta_hat = u.exp();
    if !theta_hat.is_finite() || theta_hat >= THETA_POISSON_LIMIT * 0.99 || ll_curr <= ll_poisson + 1.0e-10 {
        return ThetaMleEstimate::PoissonLimit;
    }
    let se_theta = match nb2_theta_score_and_info(y_counts, mus, theta_hat) {
        Some((_, inf)) if inf.is_finite() && inf > 0.0 => (1.0 / inf).sqrt(),
        _ => f64::NAN,
    };
    ThetaMleEstimate::Finite { theta: theta_hat, se_theta, log_lik: ll_curr }
}

fn eval_negbin_half_dev(z_mat: &DenseMatrix, y_counts: &[f64], theta: f64, b: &[f64]) -> Option<(f64, Vec<f64>, Vec<f64>)> {
    let n = y_counts.len();
    let mut half_dev = NeumaierSum::new();
    let mut mu_vec = Vec::with_capacity(n);
    let mut eta_vec = Vec::with_capacity(n);
    for (r, &yr) in y_counts.iter().enumerate() {
        let mut eta = 0.0_f64;
        for (c, &bc) in b.iter().enumerate() {
            eta += z_mat.get(r, c).unwrap_or(0.0) * bc;
        }
        if !eta.is_finite() || eta > 700.0 {
            return None;
        }
        let mu = eta.exp();
        if !mu.is_finite() {
            return None;
        }
        let contrib = if yr > 0.0 { yr * (yr.ln() - eta) - (yr + theta) * ((yr - mu) / (mu + theta)).ln_1p() } else { theta * (mu / theta).ln_1p() };
        if !contrib.is_finite() {
            return None;
        }
        half_dev.add(contrib);
        mu_vec.push(mu);
        eta_vec.push(eta);
    }
    Some((half_dev.total().max(0.0), mu_vec, eta_vec))
}

fn run_negbin_irls_loop(
    z_mat: &DenseMatrix,
    y_counts: &[f64],
    beta_z: Vec<f64>,
    theta: f64,
    has_const_intercept: bool,
) -> Result<PoissonIrlsSolution, StatsError> {
    run_count_glm_irls_loop(
        z_mat,
        y_counts,
        beta_z,
        CountGlmIrlsConfig {
            eta_err_name: "negbin_eta",
            algo_name: "Negative Binomial NB2 IRLS",
            step_tol: 1.0e-8,
            check_separation: true,
            has_const_intercept,
        },
        |b| eval_negbin_half_dev(z_mat, y_counts, theta, b),
        |yr, mu| {
            if mu.is_finite() && mu > 0.0 {
                let inv = 1.0 / (1.0 + mu / theta);
                (inv * (yr - mu), mu * inv)
            } else {
                (yr, 0.0)
            }
        },
    )
}

pub(super) struct NegBinFitBundle {
    pub(super) result: MultipleNegBinResult,
    pub(super) cov_canonical: DenseMatrix,
    pub(super) cov_effective: DenseMatrix,
    pub(super) beta_cis: Vec<(f64, f64)>,
    pub(super) used_profile_ci: bool,
    pub(super) crit_val: f64,
}

/// Fit overdispersed count-data Multiple Negative Binomial (NB2) Regression (`y >= 0` integer
/// counts, log link, `Var(Y) = mu + mu^2 / theta`) via alternating IRLS and profile-likelihood
/// dispersion MLE (Lawless 1987; Venables & Ripley 2002 §7.4; Hilbe 2011; Self & Liang 1987).
pub fn multiple_negbin_regression(
    x: &DenseMatrix,
    y_counts: &[f64],
    term_names: &[String],
    compute_vif: bool,
    confidence: ConfidenceLevel,
) -> Result<MultipleNegBinResult, StatsError> {
    let bundle = multiple_negbin_regression_with_options(
        x,
        y_counts,
        term_names,
        GlmFitOpts { compute_vif, dispersion_mode: GlmDispersionMode::Canonical, ci_method: RegressionCiMethod::Wald, confidence, cancelled: None },
    )?;
    Ok(bundle.result)
}

fn negbin_fisher_weights_and_pearson_chi2(y_counts: &[f64], mus: &[f64], theta_hat: f64, poisson_limit_reached: bool) -> (Vec<f64>, f64) {
    let mut info_weights = Vec::with_capacity(y_counts.len());
    let mut pearson_acc = NeumaierSum::new();
    for (&yr, &mur) in y_counts.iter().zip(mus.iter()) {
        let mu_pos = if mur.is_finite() && mur > 0.0 { mur } else { 0.0 };
        let (w_i, var_i) = if poisson_limit_reached {
            (mu_pos, mu_pos)
        } else if mu_pos > 0.0 && theta_hat.is_finite() && theta_hat > 0.0 {
            let factor = 1.0 + mu_pos / theta_hat;
            (mu_pos / factor, mu_pos * factor)
        } else {
            (0.0, 0.0)
        };
        info_weights.push(w_i);
        if var_i > 0.0 {
            let diff = yr - mu_pos;
            pearson_acc.add(diff * (diff / var_i));
        } else if yr != 0.0 {
            pearson_acc.add(f64::INFINITY);
        }
    }
    (info_weights, pearson_acc.total())
}

pub(super) fn multiple_negbin_regression_with_options(
    x: &DenseMatrix,
    y_counts: &[f64],
    term_names: &[String],
    opts: GlmFitOpts<'_>,
) -> Result<NegBinFitBundle, StatsError> {
    let GlmFitOpts { compute_vif, dispersion_mode, ci_method, confidence, cancelled } = opts;
    if dispersion_mode == GlmDispersionMode::QuasiPoisson {
        return Err(StatsError::IncompatibleAnalysisSpec { expected: "Poisson GLM family for QuasiPoisson dispersion mode" });
    }
    let n = x.nrows();
    let p = x.ncols();
    if y_counts.len() != n {
        return Err(StatsError::DimensionMismatch { expected: n, actual: y_counts.len() });
    }
    if term_names.len() != p {
        return Err(StatsError::DimensionMismatch { expected: p, actual: term_names.len() });
    }
    if n <= p || p == 0 {
        return Err(StatsError::InsufficientSampleSize { context: "GLM regression", required: p + 1, actual: n });
    }
    for &yc in y_counts {
        if !yc.is_finite() || yc < 0.0 || yc.fract() != 0.0 {
            return Err(StatsError::InvalidParameter { name: "negbin_y", value: yc });
        }
    }
    let (z_mat, _, _, has_const_intercept) = standardize_glm_design(x)?;
    let z_rank = svd(&z_mat)?.rank();
    if z_rank < p {
        return Err(StatsError::Math(curvebook_math::MathError::SingularMatrix { rank: z_rank, expected_rank: p }));
    }
    let (u_mat, centers_u, scales_u, _) = standardize_glm_design_robust(x)?;

    let nf = n as f64;
    let mut y_sum = NeumaierSum::new();
    for &yc in y_counts {
        y_sum.add(yc);
    }
    let y_mean_raw = y_sum.total() / nf;
    if y_mean_raw <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "negbin_events", value: 0.0 });
    }
    let y_mean = y_mean_raw.max(1e-6);
    let mut beta_init = vec![0.0_f64; p];
    if has_const_intercept {
        beta_init[0] = y_mean.ln();
    }

    // Step 1: Fit nested Poisson GLM to initialize beta and obtain exact l_Poisson for the LRT.
    // `run_poisson_irls_loop` already enforces the exact log-link separation check.
    let pois_sol = run_poisson_irls_loop(&u_mat, y_counts, beta_init, has_const_intercept)?;
    if !pois_sol.converged {
        return Err(StatsError::NotConverged { algorithm: "Negative Binomial NB2 IRLS" });
    }

    let ln_fact: Vec<f64> = y_counts.iter().map(|&y| curvebook_math::special::ln_gamma(y + 1.0).unwrap_or(0.0)).collect();
    let mut ll_pois_acc = NeumaierSum::new();
    for ((&yr, &er), (&mr, &lnf)) in y_counts.iter().zip(pois_sol.etas.iter()).zip(pois_sol.mus.iter().zip(ln_fact.iter())) {
        ll_pois_acc.add(yr * er - mr - lnf);
    }
    let ll_poisson = ll_pois_acc.total();

    // Step 2: Alternating IRLS for beta and profile-likelihood MLE for theta.
    let mut beta_z = pois_sol.beta_z;
    let mut mus = pois_sol.mus;
    let mut hd_curr = pois_sol.hd_curr;
    let mut poisson_limit_reached = false;
    let mut theta_hat = f64::INFINITY;
    let mut se_theta = f64::NAN;
    let mut ll_curr = ll_poisson;
    let mut outer_converged = false;

    match estimate_theta_mle(y_counts, &mus, &ln_fact, ll_poisson, None) {
        ThetaMleEstimate::PoissonLimit => {
            poisson_limit_reached = true;
            outer_converged = true;
        }
        ThetaMleEstimate::Finite { theta, se_theta: se0, log_lik } => {
            theta_hat = theta;
            se_theta = se0;
            ll_curr = log_lik;
            for _outer in 0..40 {
                let prev_theta = theta_hat;
                let prev_ll = ll_curr;
                let prev_beta = beta_z.clone();

                let irls = run_negbin_irls_loop(&u_mat, y_counts, beta_z, theta_hat, has_const_intercept)?;
                if !irls.converged {
                    return Err(StatsError::NotConverged { algorithm: "Negative Binomial NB2 IRLS" });
                }
                beta_z = irls.beta_z;
                mus = irls.mus;
                hd_curr = irls.hd_curr;

                match estimate_theta_mle(y_counts, &mus, &ln_fact, ll_poisson, Some(theta_hat)) {
                    ThetaMleEstimate::PoissonLimit => {
                        // Fall back cleanly to the converged Poisson limit solution.
                        let pois_refit = run_poisson_irls_loop(&u_mat, y_counts, beta_z, has_const_intercept)?;
                        beta_z = pois_refit.beta_z;
                        mus = pois_refit.mus;
                        hd_curr = pois_refit.hd_curr;
                        poisson_limit_reached = true;
                        theta_hat = f64::INFINITY;
                        se_theta = f64::NAN;
                        ll_curr = ll_poisson;
                        outer_converged = true;
                        break;
                    }
                    ThetaMleEstimate::Finite { theta: t_new, se_theta: se_new, log_lik: ll_new } => {
                        theta_hat = t_new;
                        se_theta = se_new;
                        ll_curr = ll_new;
                    }
                }
                let max_b_diff = beta_z.iter().zip(prev_beta.iter()).map(|(a, b)| (a - b).abs()).fold(0.0_f64, f64::max);
                let ll_diff = (ll_curr - prev_ll).abs();
                let th_diff = (theta_hat - prev_theta).abs();
                if ll_diff <= 1.0e-10 * (1.0 + ll_curr.abs()) && th_diff <= 1.0e-8 * theta_hat.max(1.0) && max_b_diff <= 1.0e-8 {
                    outer_converged = true;
                    break;
                }
            }
        }
    }

    if !outer_converged {
        return Err(StatsError::NotConverged { algorithm: "Negative Binomial NB2 IRLS" });
    }

    // Recompute half-deviance at final (beta_z, theta_hat) so deviance is exact at final theta.
    if !poisson_limit_reached && let Some((hd_final, mus_final, _)) = eval_negbin_half_dev(&u_mat, y_counts, theta_hat, &beta_z) {
        hd_curr = hd_final;
        mus = mus_final;
    }

    let beta = uncenter_beta(&beta_z, &centers_u, &scales_u, has_const_intercept);
    let mu_null = if has_const_intercept { y_mean } else { 1.0 };
    // Conditional null deviance evaluated at the full-model dispersion `theta_hat` (MASS::glm.nb$null.deviance).
    let dev_null = if poisson_limit_reached {
        let ln_mu0 = mu_null.ln();
        let mut hd0 = NeumaierSum::new();
        for &yr in y_counts {
            if yr > 0.0 {
                hd0.add(yr * (yr.ln() - ln_mu0) - (yr - mu_null));
            } else {
                hd0.add(mu_null);
            }
        }
        (2.0 * hd0.total()).max(0.0)
    } else {
        let mut hd0 = NeumaierSum::new();
        for &yr in y_counts {
            if yr > 0.0 {
                hd0.add(yr * (yr / mu_null).ln() - (yr + theta_hat) * ((yr - mu_null) / (mu_null + theta_hat)).ln_1p());
            } else {
                hd0.add(theta_hat * (mu_null / theta_hat).ln_1p());
            }
        }
        (2.0 * hd0.total()).max(0.0)
    };
    let dev_resid = (2.0 * hd_curr).max(0.0);

    // Freely fit the intercept-only (or beta=0) null NB2 model over its own dispersion `theta_null`
    // for the omnibus likelihood-ratio test (matching `MASS::glm.nb` `anova(null, full)`).
    let (ll_null, theta_null) = if p == 1 && has_const_intercept {
        (ll_curr, theta_hat)
    } else {
        let ln_mu0 = mu_null.ln();
        let mut l0_pois = NeumaierSum::new();
        for (&yr, &lnf) in y_counts.iter().zip(ln_fact.iter()) {
            l0_pois.add(yr * ln_mu0 - mu_null - lnf);
        }
        let ll_pois_null = l0_pois.total();
        let mu_null_vec = vec![mu_null; n];
        match estimate_theta_mle(y_counts, &mu_null_vec, &ln_fact, ll_pois_null, None) {
            ThetaMleEstimate::PoissonLimit => (ll_pois_null, f64::INFINITY),
            ThetaMleEstimate::Finite { theta, log_lik, .. } => (log_lik, theta),
        }
    };

    // Fisher information & Pearson chi-square at final (mu, theta).
    let (info_weights, pearson_chi2) = negbin_fisher_weights_and_pearson_chi2(y_counts, &mus, theta_hat, poisson_limit_reached);
    let need_zw = dispersion_mode == GlmDispersionMode::RobustSandwich;
    let wcov = invert_weighted_fisher_info(&WeightedFisherSpec {
        u_mat: &u_mat,
        weights: &info_weights,
        centers: &centers_u,
        scales: &scales_u,
        has_const_intercept,
        w_null: y_mean,
        converged: true,
        need_z_w_mat: need_zw,
    })?;
    let cov_canonical = transform_cov_from_standardized(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept)?;

    let df_resid = (n - p) as f64;
    let dispersion = pearson_chi2 / df_resid.max(1.0);
    let z_crit = norm_two_sided_isf(confidence.alpha())?;
    let zero_resid_fit =
        y_counts.iter().zip(mus.iter()).all(|(&yr, &mr)| mr.is_finite() && (yr - mr).abs() <= 64.0 * f64::EPSILON * yr.abs().max(mr.abs()));
    let (cov_effective, se_effective) = match dispersion_mode {
        GlmDispersionMode::Canonical | GlmDispersionMode::QuasiPoisson => {
            let se_eff = se_from_standardized_cov(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept);
            (cov_canonical.clone(), se_eff)
        }
        GlmDispersionMode::RobustSandwich => {
            if zero_resid_fit {
                (DenseMatrix::from_row_major(p, p, vec![f64::NAN; p * p])?, vec![f64::NAN; p])
            } else if let Some(zw_mat) = wcov.z_w_mat.as_ref() {
                let score_res: Vec<f64> = y_counts
                    .iter()
                    .zip(mus.iter())
                    .map(|(&y, &m)| if poisson_limit_reached { y - m } else { (theta_hat / (theta_hat + m)) * (y - m) })
                    .collect();
                let hc1 = nf / df_resid.max(1.0);
                let cov_z_sand = compute_glm_sandwich_cov(zw_mat, &score_res, &wcov.cov_z_w, hc1)?;
                let cov_eff = transform_cov_from_standardized(&cov_z_sand, &wcov.means_w, &wcov.scales_w, has_const_intercept)?;
                let se_eff = se_from_standardized_cov(&cov_z_sand, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                (cov_eff, se_eff)
            } else {
                let se_eff = se_from_standardized_cov(&wcov.cov_z_w, &wcov.means_w, &wcov.scales_w, has_const_intercept);
                (cov_canonical.clone(), se_eff)
            }
        }
    };

    let vifs = if compute_vif { compute_vifs(x, None, has_const_intercept, &vec![false; p]) } else { vec![None; p] };

    let (beta_cis, used_profile_ci) = resolve_glm_beta_cis(
        &beta,
        &se_effective,
        z_crit,
        ci_method == RegressionCiMethod::ProfileLikelihood && dispersion_mode != GlmDispersionMode::RobustSandwich,
        || {
            let fit_input = ProfileCiFitInput { x, y: y_counts, beta_hat: &beta, se_hat: &se_effective, ll_max: ll_curr, confidence };
            match profile_ci_negbin_cancellable(&fit_input, theta_hat, cancelled) {
                Ok(v) => Ok(v),
                Err(CancellableStatsError::Stats(e)) => Err(e),
                Err(CancellableStatsError::Cancelled) => Err(StatsError::NotConverged { algorithm: "glm_profile_ci_cancelled" }),
            }
        },
    )?;
    let terms = build_glm_term_estimates(term_names, &beta, &se_effective, &beta_cis, &vifs, None)?;

    let lr_chi2 = if p == 1 && has_const_intercept { 0.0 } else { (2.0 * (ll_curr - ll_null)).max(0.0) };
    let lr_df = if has_const_intercept { (p - 1).max(1) as f64 } else { p as f64 };
    let lr_p = chi2_sf(lr_chi2, lr_df)?;

    // Self & Liang (1987) boundary mixture LRT: H0: 1/theta = 0 (Poisson) vs H1: 1/theta > 0 (NB2).
    // Null distribution is 0.5 * chi2_0 + 0.5 * chi2_1 => P = 0.5 * chi2_sf(lrt, 1) for lrt > 0, 1.0 at 0.
    let raw_lrt = if poisson_limit_reached { 0.0 } else { (2.0 * (ll_curr - ll_poisson)).max(0.0) };
    let (lrt_vs_poisson_chi2, lrt_vs_poisson_p) = if raw_lrt > 1.0e-12 { (raw_lrt, 0.5 * chi2_sf(raw_lrt, 1.0)?) } else { (0.0, 1.0) };

    // Information criteria include theta as an estimated parameter (k = p + 1, matching MASS::glm.nb).
    let k_params = (p + 1) as f64;
    let aic = -2.0 * ll_curr + 2.0 * k_params;
    let aicc = if nf - k_params - 1.0 > 0.0 { aic + (2.0 * k_params * (k_params + 1.0)) / (nf - k_params - 1.0) } else { f64::INFINITY };
    let bic = -2.0 * ll_curr + k_params * nf.ln();

    let result = MultipleNegBinResult {
        n,
        converged: true,
        poisson_limit_reached,
        theta: theta_hat,
        se_theta,
        theta_null,
        terms,
        log_lik_null: ll_null,
        log_lik_model: ll_curr,
        log_lik_poisson: ll_poisson,
        deviance_null: dev_null,
        deviance_residual: dev_resid,
        pearson_chi2,
        df_residual: df_resid,
        dispersion_pearson: dispersion,
        lr_chi2,
        lr_df,
        lr_p,
        lrt_vs_poisson_chi2,
        lrt_vs_poisson_p,
        aic,
        aicc,
        bic,
        predicted_means: mus,
    };
    Ok(NegBinFitBundle { result, cov_canonical, cov_effective, beta_cis, used_profile_ci, crit_val: z_crit })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trigamma_pos_matches_exact_closed_forms_identities_and_rejects_non_positive() {
        let pi_sq = std::f64::consts::PI * std::f64::consts::PI;

        // Exact closed-form values (Abramowitz & Stegun §6.4):
        // psi_1(1) = pi^2 / 6, psi_1(2) = pi^2 / 6 - 1, psi_1(1/2) = pi^2 / 2.
        let p1 = trigamma_pos(1.0).unwrap();
        let p2 = trigamma_pos(2.0).unwrap();
        let p_half = trigamma_pos(0.5).unwrap();
        assert!((p1 - pi_sq / 6.0).abs() < 1e-14, "psi_1(1)={p1}");
        assert!((p2 - (pi_sq / 6.0 - 1.0)).abs() < 1e-14, "psi_1(2)={p2}");
        assert!((p_half - pi_sq / 2.0).abs() < 1e-14, "psi_1(0.5)={p_half}");

        // Recurrence psi_1(x) - psi_1(x + 1) = 1 / x^2 across both recurrence and asymptotic branches.
        for x in [0.25_f64, 1.5, 9.5, 10.0, 15.0] {
            let lhs = trigamma_pos(x).unwrap() - trigamma_pos(x + 1.0).unwrap();
            let rhs = 1.0 / (x * x);
            assert!((lhs - rhs).abs() <= 1e-14 * rhs.max(1.0), "recurrence failed at x={x}: lhs={lhs}, rhs={rhs}");
        }

        // Duplication formula (A&S §6.4.8): psi_1(2x) = (psi_1(x) + psi_1(x + 0.5)) / 4.
        for x in [1.25_f64, 12.0] {
            let lhs = trigamma_pos(2.0 * x).unwrap();
            let rhs = 0.25 * (trigamma_pos(x).unwrap() + trigamma_pos(x + 0.5).unwrap());
            assert!((lhs - rhs).abs() < 1e-14, "duplication failed at x={x}: lhs={lhs}, rhs={rhs}");
        }

        // Strict positivity and monotonicity on (0, inf).
        assert!(p_half > p1 && p1 > p2 && p2 > 0.0);
        assert!(trigamma_pos(100.0).unwrap() > 0.01 && trigamma_pos(100.0).unwrap() < 0.0101);

        // Domain rejection for non-positive and non-finite inputs.
        assert_eq!(trigamma_pos(0.0), None);
        assert_eq!(trigamma_pos(-0.0), None);
        assert_eq!(trigamma_pos(-1.0), None);
        assert_eq!(trigamma_pos(-100.0), None);
        assert_eq!(trigamma_pos(f64::NAN), None);
        assert_eq!(trigamma_pos(f64::INFINITY), None);
        assert_eq!(trigamma_pos(f64::NEG_INFINITY), None);
    }
}
