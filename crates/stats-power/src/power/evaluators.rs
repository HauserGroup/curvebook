use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    chi2_isf, f_isf, freedman_logrank_power, ncchi2_sf, ncf_sf, nct_cdf, nct_sf, norm_cdf, norm_isf, norm_sf, norm_two_sided_isf,
    schoenfeld_logrank_power, student_t_isf, student_t_two_sided_isf,
};
use curvebook_math::quad::{QuadOptions, gauss_legendre_32, integrate_adaptive};
use curvebook_math::special::ln_gamma;

use super::context::{PowerEval, ResolvedContext, ResolvedEffect, survival_arm_event_probs, welch_satterthwaite_df};
use super::{CorrelationPowerMethod, MIN_WELCH_CONTINUOUS_N, OneSidedDirection, SurvivalPowerMethod, TailMode, TwoProportionsMethod, cohens_h};
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Core Distribution & Power Evaluators
// ============================================================================

/// Power of a Student *t* test from the noncentral *t* distribution (Owen 1965): two-sided
/// `P(T' > t_c) + P(T' < -t_c)`, one-sided the corresponding single tail, with `T' ~ t'(df, delta)`.
/// Callers supply `delta = d * sqrt(n1 n2 / (n1 + n2))` (unpaired), `d * sqrt(n)` (paired /
/// one-sample) or `sqrt(n f^2)` (regression slope); see Cohen (1988, chs. 2 and 9).
pub(super) fn t_power(df: f64, delta: f64, alpha: f64, tail_mode: TailMode, numerator_df: Option<f64>) -> Result<PowerEval, StatsError> {
    if !df.is_finite() || df <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "df", value: df });
    }
    let (t_crit, power) = match tail_mode {
        TailMode::TwoSided => {
            let tc = student_t_two_sided_isf(alpha, df)?;
            let p = (nct_sf(tc, df, delta)? + nct_cdf(-tc, df, delta)?).clamp_or_lo(0.0, 1.0);
            (tc, p)
        }
        TailMode::OneSided(OneSidedDirection::Greater) => {
            let tc = student_t_isf(alpha, df)?;
            let p = nct_sf(tc, df, delta)?.clamp_or_lo(0.0, 1.0);
            (tc, p)
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            let tc = student_t_isf(alpha, df)?;
            let p = nct_cdf(-tc, df, delta)?.clamp_or_lo(0.0, 1.0);
            (-tc, p)
        }
    };
    Ok(PowerEval { power, actual_df: Some(df), numerator_df, noncentrality_param: delta, critical_value: t_crit })
}

/// Exact unconditional power of Welch's unequal-variance two-sample *t*-test via
/// Jan & Shieh (2011, Eq. 3) and Moser, Stevens & Watts (1989).
///
/// Conditions on the variance-ratio Beta variable
/// `B = U_1 / (U_1 + U_2) ~ Beta((n1 - 1)/2, (n2 - 1)/2)` and integrates the conditional
/// noncentral-*t* rejection probability over `theta in [0, pi/2]` via `B = sin^2(theta)`,
/// which removes the integrable endpoint singularities at `n1 = 2` or `n2 = 2` (requiring
/// `n1 >= 2` and `n2 >= 2`, i.e., `nu1 >= 1` and `nu2 >= 1`).
pub(super) fn welch_exact_power(
    n1: f64,
    n2: f64,
    mean_diff: f64,
    sd1: f64,
    sd2: f64,
    alpha: f64,
    tail_mode: TailMode,
) -> Result<PowerEval, StatsError> {
    if !n1.is_finite() || n1 < MIN_WELCH_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    if !n2.is_finite() || n2 < MIN_WELCH_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2 });
    }
    if !mean_diff.is_finite() {
        return Err(StatsError::InvalidParameter { name: "mean_diff", value: mean_diff });
    }
    if !sd1.is_finite() || sd1 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd", value: sd1 });
    }
    if !sd2.is_finite() || sd2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sd_group2", value: sd2 });
    }

    let nu1 = n1 - 1.0;
    let nu2 = n2 - 1.0;
    let s1 = sd1 / n1.sqrt();
    let s2 = sd2 / n2.sqrt();
    let scale = s1.max(s2);
    let u1 = s1 / scale;
    let u2 = s2 / scale;
    let u_sum = u1 * u1 + u2 * u2;
    let w1 = (u1 * u1) / u_sum;
    let w2 = (u2 * u2) / u_sum;
    let se = scale * u_sum.sqrt();
    let delta = mean_diff / se;
    let df0 = welch_satterthwaite_df(n1, n2, sd1, sd2)?;

    if !delta.is_finite() {
        let t_crit = match tail_mode {
            TailMode::TwoSided => student_t_two_sided_isf(alpha, df0)?,
            TailMode::OneSided(OneSidedDirection::Greater) => student_t_isf(alpha, df0)?,
            TailMode::OneSided(OneSidedDirection::Less) => -student_t_isf(alpha, df0)?,
        };
        let power = match tail_mode {
            TailMode::TwoSided => 1.0,
            TailMode::OneSided(OneSidedDirection::Greater) => {
                if delta.is_sign_positive() {
                    1.0
                } else {
                    0.0
                }
            }
            TailMode::OneSided(OneSidedDirection::Less) => {
                if delta.is_sign_negative() {
                    1.0
                } else {
                    0.0
                }
            }
        };
        return Ok(PowerEval { power, actual_df: Some(df0), numerator_df: None, noncentrality_param: delta, critical_value: t_crit });
    }

    // Extreme variance-ratio or very large sample-size limits: exact to < 1e-10.
    if w1 <= 1e-15 {
        return t_power(nu2, delta, alpha, tail_mode, None);
    }
    if w2 <= 1e-15 {
        return t_power(nu1, delta, alpha, tail_mode, None);
    }
    if nu1.min(nu2) >= 1e5 {
        return t_power(df0, delta, alpha, tail_mode, None);
    }

    let t_crit_nom = match tail_mode {
        TailMode::TwoSided => student_t_two_sided_isf(alpha, df0)?,
        TailMode::OneSided(OneSidedDirection::Greater) => student_t_isf(alpha, df0)?,
        TailMode::OneSided(OneSidedDirection::Less) => -student_t_isf(alpha, df0)?,
    };

    let nu_tot = nu1 + nu2;
    let log_norm = 2.0_f64.ln() + ln_gamma(0.5 * nu_tot)? - ln_gamma(0.5 * nu1)? - ln_gamma(0.5 * nu2)?;
    let integrand = |theta: f64| -> f64 {
        let s = theta.sin();
        let c = theta.cos();
        let lp = if (nu1 - 1.0).abs() < f64::EPSILON && (nu2 - 1.0).abs() < f64::EPSILON {
            log_norm
        } else {
            let t1 = if (nu1 - 1.0).abs() < f64::EPSILON {
                0.0
            } else if s <= 0.0 {
                return 0.0;
            } else {
                (nu1 - 1.0) * s.ln()
            };
            let t2 = if (nu2 - 1.0).abs() < f64::EPSILON {
                0.0
            } else if c <= 0.0 {
                return 0.0;
            } else {
                (nu2 - 1.0) * c.ln()
            };
            log_norm + t1 + t2
        };
        if !lp.is_finite() || lp < -745.0 {
            return 0.0;
        }
        let dens = lp.exp();
        let b = s * s;
        let om_b = c * c;
        let a1 = (w1 * b) / nu1;
        let a2 = (w2 * om_b) / nu2;
        let s_a = a1 + a2;
        let denom_df = (a1 * a1) / nu1 + (a2 * a2) / nu2;
        if !s_a.is_finite() || !denom_df.is_finite() || denom_df <= 0.0 {
            return 0.0;
        }
        let nu_hat = (s_a * s_a) / denom_df;
        let scale_t = (nu_tot * s_a).sqrt();
        let p_cond = match tail_mode {
            TailMode::TwoSided => {
                let Ok(tc) = student_t_two_sided_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                let (Ok(hi), Ok(lo)) = (nct_sf(crit, nu_tot, delta), nct_cdf(-crit, nu_tot, delta)) else {
                    return f64::NAN;
                };
                (hi + lo).clamp_or_lo(0.0, 1.0)
            }
            TailMode::OneSided(OneSidedDirection::Greater) => {
                let Ok(tc) = student_t_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                nct_sf(crit, nu_tot, delta).map_or(f64::NAN, |p| p.clamp_or_lo(0.0, 1.0))
            }
            TailMode::OneSided(OneSidedDirection::Less) => {
                let Ok(tc) = student_t_isf(alpha, nu_hat) else {
                    return f64::NAN;
                };
                let crit = tc * scale_t;
                nct_cdf(-crit, nu_tot, delta).map_or(f64::NAN, |p| p.clamp_or_lo(0.0, 1.0))
            }
        };
        p_cond * dens
    };

    let opts = QuadOptions { abs_tol: 1e-10, rel_tol: 1e-9, max_subdivisions: 256 };
    let half_pi = std::f64::consts::FRAC_PI_2;
    let integral = if nu1 > 1.0 && nu2 > 1.0 {
        let theta_mode = ((nu1 - 1.0) / (nu_tot - 2.0)).clamp_or_lo(0.0, 1.0).sqrt().asin();
        let (lo, hi) = if nu_tot > 200.0 {
            let sigma_theta = (2.0 * nu_tot).sqrt().recip();
            ((theta_mode - 12.0 * sigma_theta).max(0.0), (theta_mode + 12.0 * sigma_theta).min(half_pi))
        } else {
            (0.0, half_pi)
        };
        let left = integrate_adaptive(integrand, lo, theta_mode, opts)?;
        let right = integrate_adaptive(integrand, theta_mode, hi, opts)?;
        left + right
    } else {
        integrate_adaptive(integrand, 0.0, half_pi, opts)?
    };

    Ok(PowerEval {
        power: integral.clamp_or_lo(0.0, 1.0),
        actual_df: Some(df0),
        numerator_df: None,
        noncentrality_param: delta,
        critical_value: t_crit_nom,
    })
}

pub(super) fn z_critical_value(alpha: f64, tail_mode: TailMode) -> Result<f64, StatsError> {
    Ok(match tail_mode {
        TailMode::TwoSided => norm_two_sided_isf(alpha)?,
        TailMode::OneSided(_) => norm_isf(alpha)?,
    })
}

/// Normal-approximation power for Cohen's `h` (Cohen 1988, ch. 6): `delta = h * sqrt(n1 n2 / (n1 + n2))`.
pub(super) fn two_proportions_h_power(n1: f64, n2: f64, h: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    let n_eff = ((n1 * n2) / (n1 + n2)).sqrt();
    let delta = h * n_eff;
    let z_crit = z_critical_value(alpha, tail_mode)?;
    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => (z_crit, (norm_sf(z_crit - delta) + norm_cdf(-z_crit - delta)).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf(z_crit - delta).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_cdf(-z_crit - delta).clamp_or_lo(0.0, 1.0)),
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: delta, critical_value: crit_out })
}

/// Normal-approximation power for `D = p1 - p2`: upper tail `P(Z > (z_a * SE0 + c - D) / SE1)`, lower
/// tail the same with `+D` (two-sided sums both). `SE0` is pooled (Fleiss, Levin & Paik 2003) or
/// unpooled `SE0 = SE1` (Chow, Shao & Wang 2008); the optional continuity correction is
/// `c = (1/n1 + 1/n2) / 2` (Fleiss, Tytun & Ury 1980).
pub(super) fn two_proportions_p_power(ctx: &ResolvedContext, n1: f64, n2: f64, p1: f64, p2: f64) -> Result<PowerEval, StatsError> {
    if ctx.two_proportions_mode == TwoProportionsMethod::CohensH {
        let h = cohens_h(p1, p2)?;
        return two_proportions_h_power(n1, n2, h, ctx.alpha, ctx.tail_mode);
    }

    let delta = p1 - p2;
    let p_bar = (n1 * p1 + n2 * p2) / (n1 + n2);
    let inv_n = 1.0 / n1 + 1.0 / n2;
    let se1 = (p1 * (1.0 - p1) / n1 + p2 * (1.0 - p2) / n2).sqrt();
    let se0 = match ctx.two_proportions_mode {
        TwoProportionsMethod::PooledNullUnpooledAlt => (p_bar * (1.0 - p_bar) * inv_n).sqrt(),
        TwoProportionsMethod::Unpooled => se1,
        TwoProportionsMethod::CohensH => se1,
    };
    if !se0.is_finite() || se0 <= 0.0 || !se1.is_finite() || se1 <= 0.0 {
        return Err(StatsError::ZeroVariance { context: "two-proportions standard error" });
    }

    let c = if ctx.continuity_correction { 0.5 * inv_n } else { 0.0 };
    let z_crit = z_critical_value(ctx.alpha, ctx.tail_mode)?;
    let (crit_out, power) = match ctx.tail_mode {
        TailMode::TwoSided => {
            let upper = norm_sf((z_crit * se0 + c - delta) / se1);
            let lower = norm_sf((z_crit * se0 + c + delta) / se1);
            (z_crit, (upper + lower).clamp_or_lo(0.0, 1.0))
        }
        TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf((z_crit * se0 + c - delta) / se1).clamp_or_lo(0.0, 1.0)),
        TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_sf((z_crit * se0 + c + delta) / se1).clamp_or_lo(0.0, 1.0)),
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: delta / se0, critical_value: crit_out })
}

fn hyp2f1_half_half(c: f64, w: f64) -> Result<f64, StatsError> {
    if w <= 0.85 || c >= 16.0 {
        let mut sum = 1.0;
        let mut term = 1.0;
        for k in 0..2500 {
            let kf = k as f64;
            term *= ((0.5 + kf) * (0.5 + kf)) / ((c + kf) * (kf + 1.0)) * w;
            sum += term;
            if term.abs() <= 1e-16 * sum.abs() {
                return Ok(sum);
            }
        }
        return Ok(sum);
    }
    // Euler integral representation with t = u^2 and u = 1 - s^2 handles c < 16 as w -> 1 cleanly.
    let log_norm = 4.0_f64.ln() - (ln_gamma(0.5)? + ln_gamma(c - 0.5)? - ln_gamma(c)?);
    let norm = log_norm.exp();
    let one_minus_w = (1.0 - w).max(1e-15);
    let s_split = one_minus_w.powf(0.25).clamp_or_lo(1e-5, 0.5);
    let integrand = |s: f64| -> f64 {
        if s <= 0.0 {
            return 0.0;
        }
        let s2 = s * s;
        let one_minus_u2 = s2 * (2.0 - s2);
        let denom = ((1.0 - w) + w * one_minus_u2).max(1e-300).sqrt();
        s * ((c - 1.5) * one_minus_u2.ln()).exp() / denom
    };
    let i1 = gauss_legendre_32(integrand, 0.0, s_split);
    let i2 = gauss_legendre_32(integrand, s_split, 1.0);
    Ok(norm * (i1 + i2))
}

fn hotelling_ln_prefactor(n: f64) -> Result<f64, StatsError> {
    let x = n - 1.0;
    let half_ln_2pi = 0.5 * (2.0 * std::f64::consts::PI).ln();
    if x < 100.0 {
        return Ok((n - 2.0).ln() + ln_gamma(x)? - ln_gamma(x + 0.5)? - half_ln_2pi);
    }
    // Tricomi & Erdelyi (1951) asymptotic difference for ln(Gamma(x) / Gamma(x + 1/2)).
    let inv = 1.0 / x;
    let inv2 = inv * inv;
    Ok(0.5 * x.ln() + (-inv).ln_1p() + 0.125 * inv - (1.0 / 192.0) * (inv * inv2) + (1.0 / 640.0) * (inv * inv2 * inv2) - half_ln_2pi)
}

fn hotelling_ln_sech(delta: f64) -> f64 {
    let ad = delta.abs();
    if ad <= 1.0 {
        let s = (0.5 * ad).sinh();
        -(2.0 * s * s).ln_1p()
    } else {
        -ad - (-2.0 * ad).exp().ln_1p() + std::f64::consts::LN_2
    }
}

fn hotelling_pdf_z(z: f64, n: f64, rho: f64, ln_c: f64, zeta: f64) -> Result<f64, StatsError> {
    let delta = z - zeta;
    let ln_s = hotelling_ln_sech(delta);
    let prod = rho * delta.tanh();
    let one_plus_rt = if prod < -0.5 {
        let e2 = (-2.0 * delta.abs()).exp();
        ((1.0 - rho.abs()) + (1.0 + rho.abs()) * e2) / (1.0 + e2)
    } else {
        1.0 + prod
    };
    let exponent = ln_c + (n - 2.0) * ln_s + 0.5 * one_plus_rt.max(1e-300).ln();
    if exponent < -745.0 {
        return Ok(0.0);
    }
    let r = z.tanh();
    let w = if rho * r > 0.5 {
        let e2z = (-2.0 * z.abs()).exp();
        let one_m_rr = ((1.0 - rho.abs()) + (1.0 + rho.abs()) * e2z) / (1.0 + e2z);
        1.0 - 0.5 * one_m_rr
    } else {
        0.5 * (1.0 + rho * r)
    };
    Ok(exponent.exp() * hyp2f1_half_half(n - 0.5, w.min(1.0 - 1e-16))?)
}

fn integrate_hotelling_z(n: f64, rho: f64, a: f64, b: f64, mu: f64, sig: f64) -> Result<f64, StatsError> {
    if !(a.is_finite() && b.is_finite()) || b <= a {
        return Ok(0.0);
    }
    let ln_c = hotelling_ln_prefactor(n)?;
    let zeta = rho.atanh();
    let mut pts = Vec::with_capacity(28);
    pts.push(a);
    for &k in &[-160.0, -96.0, -48.0, -24.0, -14.0, -7.0, -3.5, -1.5, -0.5, 0.5, 1.5, 3.5, 7.0, 14.0, 24.0, 48.0, 96.0, 160.0] {
        let p = mu + k * sig;
        if p > a && p < b {
            pts.push(p);
        }
    }
    pts.push(b);
    let mut err: Option<StatsError> = None;
    let mut total = 0.0;
    for win in pts.windows(2) {
        let (u, v) = (win[0], win[1]);
        if v - u <= 1e-15 {
            continue;
        }
        total += gauss_legendre_32(
            |z| {
                if err.is_some() {
                    return 0.0;
                }
                match hotelling_pdf_z(z, n, rho, ln_c, zeta) {
                    Ok(val) => val,
                    Err(e) => {
                        err = Some(e);
                        0.0
                    }
                }
            },
            u,
            v,
        );
        if let Some(e) = err {
            return Err(e);
        }
    }
    Ok(total)
}

/// Exact overflow- and saturation-free conversion `atanh(t / sqrt(t^2 + df)) = asinh(t / sqrt(df))`.
#[inline]
fn t_to_fisher_z(t_crit: f64, df: f64) -> f64 {
    let ratio = t_crit / df.sqrt();
    if ratio.is_finite() { ratio.asinh() } else { t_crit.signum() * (std::f64::consts::LN_2 + t_crit.abs().ln() - 0.5 * df.ln()) }
}

fn hotelling_correlation_power(n: f64, r: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    if !n.is_finite() || n <= 2.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
    }
    let df = n - 2.0;
    if r == 0.0 {
        return t_power(df, 0.0, alpha, tail_mode, None);
    }
    let t_crit = match tail_mode {
        TailMode::TwoSided => student_t_two_sided_isf(alpha, df)?,
        TailMode::OneSided(_) => student_t_isf(alpha, df)?,
    };
    let z_crit = t_to_fisher_z(t_crit, df);
    let sig = 1.0 / df.sqrt();
    let span = (14.0 * sig).max(52.0 / df);

    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => {
            let rho = r.abs();
            let mu = rho.atanh() + rho / (2.0 * (n - 1.0));
            let (z_lo, z_hi) = (mu - span, mu + span);
            let p_mid = integrate_hotelling_z(n, rho, (-z_crit).max(z_lo), z_crit.min(z_hi), mu, sig)?;
            let p = if p_mid <= 0.5 {
                1.0 - p_mid
            } else {
                let p_left = integrate_hotelling_z(n, rho, z_lo, (-z_crit).min(z_hi), mu, sig)?;
                let p_right = integrate_hotelling_z(n, rho, z_crit.max(z_lo), z_hi, mu, sig)?;
                p_left + p_right
            };
            (t_crit, p.clamp_or_lo(0.0, 1.0))
        }
        TailMode::OneSided(dir) => {
            let (rho, crit) = match dir {
                OneSidedDirection::Greater => (r, t_crit),
                OneSidedDirection::Less => (-r, -t_crit),
            };
            let mu = rho.atanh() + rho / (2.0 * (n - 1.0));
            let (z_lo, z_hi) = (mu - span, mu + span);
            let p = if z_crit >= mu {
                integrate_hotelling_z(n, rho, z_crit.max(z_lo), z_hi, mu, sig)?
            } else {
                1.0 - integrate_hotelling_z(n, rho, z_lo, z_crit.min(z_hi), mu, sig)?
            };
            (crit, p.clamp_or_lo(0.0, 1.0))
        }
    };
    let ncp_eff = (r / (1.0 - r * r).sqrt()) * (n - 1.0).sqrt();
    Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: ncp_eff, critical_value: crit_out })
}

/// Power for `H0: rho = 0` via Fisher's (1921) *z* (plain or with the `pwr.r.test` *t*-critical
/// hybrid), the exact bivariate-normal distribution of *r* (`ExactTTransform`; Fisher 1915;
/// Hotelling 1953), or the fixed-*x* conditional slope *t*-test (`ConditionalSlopeT`); see
/// [`CorrelationPowerMethod`].
pub(super) fn correlation_power(method: CorrelationPowerMethod, n: f64, r: f64, alpha: f64, tail_mode: TailMode) -> Result<PowerEval, StatsError> {
    let df = n - 2.0;
    match method {
        CorrelationPowerMethod::FisherZ => {
            if !n.is_finite() || n <= 3.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let sqrt_n3 = (n - 3.0).sqrt();
            let delta_z = r.atanh() * sqrt_n3;
            let z_crit = z_critical_value(alpha, tail_mode)?;
            let (crit_out, power) = match tail_mode {
                TailMode::TwoSided => (z_crit, (norm_sf(z_crit - delta_z) + norm_cdf(-z_crit - delta_z)).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Greater) => (z_crit, norm_sf(z_crit - delta_z).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Less) => (-z_crit, norm_cdf(-z_crit - delta_z).clamp_or_lo(0.0, 1.0)),
            };
            Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: delta_z, critical_value: crit_out })
        }
        CorrelationPowerMethod::FisherZWithTCrit => {
            if !n.is_finite() || n <= 3.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let t_crit = match tail_mode {
                TailMode::TwoSided => student_t_two_sided_isf(alpha, df)?,
                TailMode::OneSided(_) => student_t_isf(alpha, df)?,
            };
            let zrc = t_to_fisher_z(t_crit, df);
            let zr = r.atanh() + r / (2.0 * (n - 1.0));
            let sqrt_n3 = (n - 3.0).sqrt();
            let (crit_out, power) = match tail_mode {
                TailMode::TwoSided => {
                    let p = norm_sf((zrc - zr) * sqrt_n3) + norm_cdf((-zrc - zr) * sqrt_n3);
                    (t_crit, p.clamp_or_lo(0.0, 1.0))
                }
                TailMode::OneSided(OneSidedDirection::Greater) => (t_crit, norm_sf((zrc - zr) * sqrt_n3).clamp_or_lo(0.0, 1.0)),
                TailMode::OneSided(OneSidedDirection::Less) => (-t_crit, norm_cdf((-zrc - zr) * sqrt_n3).clamp_or_lo(0.0, 1.0)),
            };
            Ok(PowerEval { power, actual_df: Some(df), numerator_df: None, noncentrality_param: zr * sqrt_n3, critical_value: crit_out })
        }
        CorrelationPowerMethod::ExactTTransform => hotelling_correlation_power(n, r, alpha, tail_mode),
        CorrelationPowerMethod::ConditionalSlopeT => {
            if !n.is_finite() || n <= 2.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n });
            }
            let delta = (r / (1.0 - r * r).sqrt()) * n.sqrt();
            t_power(df, delta, alpha, tail_mode, None)
        }
    }
}

/// Evaluate power at a given design. Besides [`t_power`] and the proportion / correlation helpers,
/// one-way ANOVA uses noncentral *F* with `lambda = k n f^2` on `(k - 1, k (n - 1))` df and the
/// chi-square family uses noncentral chi-square with `lambda = N w^2` (Cohen 1988, chs. 7 and 8).
pub(super) fn eval_power_at(ctx: &ResolvedContext, n1: f64, n2_explicit: Option<f64>) -> Result<PowerEval, StatsError> {
    let eff_n2 = n2_explicit.or(ctx.fixed_n2);
    match &ctx.effect {
        ResolvedEffect::UnpairedT { d, welch_sds, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if let Some((mean_diff, sd1, sd2)) = welch_sds {
                welch_exact_power(n1, n2, *mean_diff, *sd1, *sd2, ctx.alpha, ctx.tail_mode)
            } else {
                let df = n1 + n2 - 2.0;
                if n1 < 1.0 || n2 < 1.0 || df <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                let delta = *d * ((n1 * n2) / (n1 + n2)).sqrt();
                t_power(df, delta, ctx.alpha, ctx.tail_mode, None)
            }
        }
        ResolvedEffect::SingleT { d, .. } => {
            let df = n1 - 1.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = *d * n1.sqrt();
            t_power(df, delta, ctx.alpha, ctx.tail_mode, None)
        }
        ResolvedEffect::Anova { k, f, .. } => {
            let df1 = (*k - 1) as f64;
            let df2 = (*k as f64) * (n1 - 1.0);
            if df2 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let f_crit = f_isf(ctx.alpha, df1, df2)?;
            let lambda = (*k as f64) * n1 * (*f) * (*f);
            let power = ncf_sf(f_crit, df1, df2, lambda)?.clamp_or_lo(0.0, 1.0);
            Ok(PowerEval { power, actual_df: Some(df2), numerator_df: Some(df1), noncentrality_param: lambda, critical_value: f_crit })
        }
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if n1 < 1.0 || n2 < 1.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            two_proportions_p_power(ctx, n1, n2, *p1, *p2)
        }
        ResolvedEffect::TwoProportions { h, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if n1 < 1.0 || n2 < 1.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            two_proportions_h_power(n1, n2, *h, ctx.alpha, ctx.tail_mode)
        }
        ResolvedEffect::Correlation { r } => correlation_power(ctx.correlation_method, n1, *r, ctx.alpha, ctx.tail_mode),
        ResolvedEffect::ChiSquare { df, w } => {
            if !n1.is_finite() || n1 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let chi2_crit = chi2_isf(ctx.alpha, *df)?;
            let lambda = n1 * (*w) * (*w);
            let power = ncchi2_sf(chi2_crit, *df, lambda)?.clamp_or_lo(0.0, 1.0);
            Ok(PowerEval { power, actual_df: Some(*df), numerator_df: None, noncentrality_param: lambda, critical_value: chi2_crit })
        }
        ResolvedEffect::LinearRegression { f2, sign, .. } => {
            let df = n1 - 2.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = *sign * (n1 * (*f2)).sqrt();
            t_power(df, delta, ctx.alpha, ctx.tail_mode, Some(1.0))
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let n2 = eff_n2.unwrap_or(ctx.allocation_ratio * n1);
            if !n1.is_finite() || !n2.is_finite() || n1 <= 0.0 || n2 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let k_eff = n2 / n1;
            let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
            let total_events = n1 * e1 + n2 * e2;
            survival_power_from_events(ctx.survival_method, total_events, *hr, ctx.alpha, k_eff, ctx.tail_mode)
        }
    }
}

/// Evaluate two-arm log-rank survival power from total expected events `D`, hazard ratio `HR`,
/// allocation ratio `k = n2 / n1`, and significance level `alpha` via Schoenfeld (1983) or
/// Freedman (1982).
pub(super) fn survival_power_from_events(
    method: SurvivalPowerMethod,
    total_events: f64,
    hr: f64,
    alpha: f64,
    k: f64,
    tail_mode: TailMode,
) -> Result<PowerEval, StatsError> {
    if !total_events.is_finite() || total_events <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "target_events", value: total_events });
    }
    let z_crit = z_critical_value(alpha, tail_mode)?;
    if (hr - 1.0).abs() == 0.0 {
        let crit_out = if matches!(tail_mode, TailMode::OneSided(OneSidedDirection::Less)) { -z_crit } else { z_crit };
        return Ok(PowerEval { power: alpha, actual_df: None, numerator_df: None, noncentrality_param: 0.0, critical_value: crit_out });
    }
    let signed_drift = match method {
        SurvivalPowerMethod::Schoenfeld => (total_events * k).sqrt() / (1.0 + k) * hr.ln(),
        SurvivalPowerMethod::Freedman => (total_events * k).sqrt() * (hr - 1.0) / (1.0 + k * hr),
    };
    let (crit_out, power) = match tail_mode {
        TailMode::TwoSided => {
            let p = match method {
                SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, true)?,
                SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, true)?,
            };
            (z_crit, p)
        }
        TailMode::OneSided(OneSidedDirection::Greater) => {
            let p = if hr > 1.0 {
                match method {
                    SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, false)?,
                    SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, false)?,
                }
            } else {
                norm_cdf(signed_drift - z_crit).clamp_or_lo(0.0, 1.0)
            };
            (z_crit, p)
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            let p = if hr < 1.0 {
                match method {
                    SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_power(total_events, hr, alpha, k, false)?,
                    SurvivalPowerMethod::Freedman => freedman_logrank_power(total_events, hr, alpha, k, false)?,
                }
            } else {
                norm_cdf(-signed_drift - z_crit).clamp_or_lo(0.0, 1.0)
            };
            (-z_crit, p)
        }
    };
    Ok(PowerEval { power, actual_df: None, numerator_df: None, noncentrality_param: signed_drift, critical_value: crit_out })
}
