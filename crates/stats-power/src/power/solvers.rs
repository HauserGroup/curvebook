use curvebook_math::SafeClamp;
use curvebook_math::dist::{
    chi2_isf, f_isf, freedman_logrank_detectable_hr, freedman_logrank_events, ncchi2_sf, ncf_sf, norm_ppf, schoenfeld_logrank_detectable_hr,
    schoenfeld_logrank_events, survival_sample_size_from_events,
};
use curvebook_math::roots::brent_root;

use super::context::{
    ResolvedContext, ResolvedEffect, f64_to_checked_usize, scaled_welch_effective_sd, survival_arm_event_probs, survival_pooled_event_prob,
};
use super::evaluators::{
    correlation_power, eval_power_at, survival_power_from_events, t_power, two_proportions_h_power, two_proportions_p_power, welch_exact_power,
    z_critical_value,
};
use super::{
    CorrelationPowerMethod, MAX_CONTINUOUS_N, MIN_WELCH_CONTINUOUS_N, OneSidedDirection, PowerTestFamily, ROOT_TOL, SurvivalPowerMethod, TailMode,
    TwoProportionsMethod, cohens_h,
};
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Root-Finding Solvers (SampleSize & DetectableEffect)
// ============================================================================

pub(super) fn min_continuous_n(ctx: &ResolvedContext) -> f64 {
    min_continuous_n_for(ctx, None)
}

pub(super) fn min_continuous_n_for(ctx: &ResolvedContext, n2_explicit: Option<f64>) -> f64 {
    let eff_n2 = n2_explicit.or(ctx.fixed_n2);
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            if let Some(n2_fix) = eff_n2 {
                return match &ctx.effect {
                    ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => MIN_WELCH_CONTINUOUS_N,
                    _ => (2.25 - n2_fix).max(1.0),
                };
            }
            let k = ctx.allocation_ratio;
            match &ctx.effect {
                ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => {
                    let mut n1 = MIN_WELCH_CONTINUOUS_N.max(MIN_WELCH_CONTINUOUS_N / k);
                    while n1.is_finite() && k * n1 < MIN_WELCH_CONTINUOUS_N {
                        n1 = n1.next_up();
                    }
                    n1
                }
                _ => (2.25 / (1.0 + k)).max(1.0).max((1.0 + 1e-12) / k),
            }
        }
        PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT => 1.25,
        PowerTestFamily::OneWayAnova => {
            let k = match &ctx.effect {
                ResolvedEffect::Anova { k, .. } => *k as f64,
                _ => 2.0,
            };
            1.0 + 0.5 / k
        }
        PowerTestFamily::TwoProportions => {
            if eff_n2.is_some() {
                1.0
            } else {
                1.0_f64.max((1.0 + 1e-12) / ctx.allocation_ratio)
            }
        }
        PowerTestFamily::ChiSquare => 1.0,
        PowerTestFamily::Correlation => match ctx.correlation_method {
            CorrelationPowerMethod::ExactTTransform | CorrelationPowerMethod::ConditionalSlopeT => 2.25,
            CorrelationPowerMethod::FisherZ | CorrelationPowerMethod::FisherZWithTCrit => 3.005,
        },
        PowerTestFamily::SimpleLinearRegression => 2.25,
        PowerTestFamily::LogRankSurvival => {
            if eff_n2.is_some() {
                1.0
            } else {
                1.0_f64.max((1.0 + 1e-12) / ctx.allocation_ratio)
            }
        }
    }
}

/// Contextual minimum valid integer primary sample size `n1`, accounting for
/// `CorrelationPowerMethod` (`3` for `ExactTTransform | ConditionalSlopeT`, `4` for
/// `FisherZ | FisherZWithTCrit`) and homoscedastic `TwoSampleUnpairedT` (`1` when effective
/// `n2 >= 2`, `2` for Welch or `n2 < 2`).
pub(super) fn min_integer_n_for_context(ctx: &ResolvedContext, n2_explicit: Option<f64>) -> Result<usize, StatsError> {
    match ctx.family {
        PowerTestFamily::Correlation => Ok(match ctx.correlation_method {
            CorrelationPowerMethod::ExactTTransform | CorrelationPowerMethod::ConditionalSlopeT => 3,
            CorrelationPowerMethod::FisherZ | CorrelationPowerMethod::FisherZWithTCrit => 4,
        }),
        PowerTestFamily::TwoSampleUnpairedT => {
            if matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. })
                || ctx.allocation_ratio < 0.05
                || ctx.allocation_ratio > 20.0
            {
                return Ok(2);
            }
            let n2_at_one = match n2_explicit.or(ctx.fixed_n2) {
                Some(n2_raw) => f64_to_checked_usize("sample_size_group2", n2_raw.ceil())?.max(1),
                None => f64_to_checked_usize("sample_size", ctx.allocation_ratio.ceil())?.max(1),
            };
            Ok(if n2_at_one >= 2 { 1 } else { 2 })
        }
        _ => Ok(ctx.family.min_integer_n()),
    }
}

pub(super) fn min_curve_integer_n(ctx: &ResolvedContext) -> Result<usize, StatsError> {
    let base = min_integer_n_for_context(ctx, None)?;
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            if let Some(n2_fix) = ctx.fixed_n2 {
                let need = match &ctx.effect {
                    ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => 2,
                    _ => {
                        let n2_int = f64_to_checked_usize("sample_size_group2", n2_fix.ceil())?.max(1);
                        3usize.saturating_sub(n2_int).max(1)
                    }
                };
                return Ok(base.max(need));
            }
            let require_pair = matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. })
                || ctx.allocation_ratio < 0.05
                || ctx.allocation_ratio > 20.0;
            let need = if require_pair {
                let start = (MIN_WELCH_CONTINUOUS_N / ctx.allocation_ratio).ceil().max(MIN_WELCH_CONTINUOUS_N);
                let mut n = f64_to_checked_usize("sample_size", start)?;
                while (n as f64) * ctx.allocation_ratio < MIN_WELCH_CONTINUOUS_N {
                    n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
                }
                n
            } else {
                let start = (1.0 / ctx.allocation_ratio).max(2.25 / (1.0 + ctx.allocation_ratio)).ceil().max(1.0);
                let mut n = f64_to_checked_usize("sample_size", start)?;
                while (n as f64) * ctx.allocation_ratio < 1.0 || (n as f64) + (n as f64) * ctx.allocation_ratio - 2.0 <= 0.0 {
                    n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
                }
                n
            };
            Ok(base.max(need))
        }
        PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival => {
            if ctx.fixed_n2.is_some() {
                return Ok(base.max(1));
            }
            let mut n = f64_to_checked_usize("sample_size", (1.0 / ctx.allocation_ratio).ceil())?;
            while (n as f64) * ctx.allocation_ratio < 1.0 {
                n = n.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
            }
            Ok(base.max(n))
        }
        _ => Ok(base),
    }
}

fn validate_directional_effect_for_sample_size(ctx: &ResolvedContext, target_power: f64) -> Result<(), StatsError> {
    let signed = match &ctx.effect {
        ResolvedEffect::UnpairedT { d, .. } | ResolvedEffect::SingleT { d, .. } => *d,
        ResolvedEffect::Anova { f, .. } => *f,
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } => *p1 - *p2,
        ResolvedEffect::TwoProportions { p1: Some(_), p2: None, .. } => {
            return Err(StatsError::InvalidParameter { name: "p2", value: f64::NAN });
        }
        ResolvedEffect::TwoProportions { h, .. } => *h,
        ResolvedEffect::Correlation { r } => *r,
        ResolvedEffect::ChiSquare { w, .. } => *w,
        ResolvedEffect::LinearRegression { f2, sign, .. } => *sign * f2.sqrt(),
        ResolvedEffect::LogRankSurvival { hr, .. } => hr.ln(),
    };

    if signed == 0.0 {
        return Err(StatsError::InvalidParameter { name: "effect_size", value: 0.0 });
    }
    if target_power <= ctx.alpha {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    match ctx.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) if signed < 0.0 => {
            return Err(StatsError::InvalidParameter { name: "effect_size", value: signed });
        }
        TailMode::OneSided(OneSidedDirection::Less) if signed > 0.0 => {
            return Err(StatsError::InvalidParameter { name: "effect_size", value: signed });
        }
        _ => {}
    }
    Ok(())
}

fn asymptotic_n_guess(ctx: &ResolvedContext, target_power: f64) -> f64 {
    let z_alpha = z_critical_value(ctx.alpha, ctx.tail_mode).unwrap_or(1.96);
    let z_beta = norm_ppf(target_power).unwrap_or(0.84);
    let z_sum = (z_alpha + z_beta).abs().max(0.5);
    let k = ctx.allocation_ratio;

    match &ctx.effect {
        ResolvedEffect::UnpairedT { d, .. } => ((z_sum / d.abs().max(1e-6)).powi(2) * (1.0 + k) / k).max(4.0),
        ResolvedEffect::SingleT { d, .. } => ((z_sum / d.abs().max(1e-6)).powi(2) + 1.5).max(4.0),
        ResolvedEffect::Anova { f, k: groups, .. } => {
            let num = (z_sum + ((*groups - 1) as f64).sqrt()).powi(2);
            (num / ((*groups as f64) * f.abs().max(1e-6).powi(2))).max(4.0)
        }
        ResolvedEffect::TwoProportions { p1: Some(p1), p2: Some(p2), .. } if ctx.two_proportions_mode != TwoProportionsMethod::CohensH => {
            let delta = (p1 - p2).abs().max(1e-6);
            let p_bar = (*p1 + k * *p2) / (1.0 + k);
            let s0 = (p_bar * (1.0 - p_bar) * (1.0 + 1.0 / k)).sqrt();
            let s1 = (*p1 * (1.0 - *p1) + *p2 * (1.0 - *p2) / k).sqrt();
            ((z_alpha * s0 + z_beta * s1) / delta).powi(2).max(2.0)
        }
        ResolvedEffect::TwoProportions { p1: Some(_), p2: None, .. } => 10.0,
        ResolvedEffect::TwoProportions { h, .. } => ((z_sum / h.abs().max(1e-6)).powi(2) * (1.0 + k) / k).max(2.0),
        ResolvedEffect::Correlation { r } => ((z_sum / r.atanh().abs().max(1e-6)).powi(2) + 3.0).max(5.0),
        ResolvedEffect::ChiSquare { w, df } => ((z_sum + df.sqrt()).powi(2) / w.abs().max(1e-6).powi(2)).max(2.0),
        ResolvedEffect::LinearRegression { f2, .. } => ((z_sum * z_sum) / f2.abs().max(1e-8) + 2.0).max(4.0),
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let p_bar = survival_pooled_event_prob(*hr, *p_e1, *p_e2, k).max(1e-6);
            let ln_hr = hr.ln().abs().max(1e-6);
            let events = ((1.0 + k) * (1.0 + k) / k) * (z_sum / ln_hr).powi(2);
            (events / ((1.0 + k) * p_bar)).max(2.0)
        }
    }
}

pub(super) fn solve_continuous_n(ctx: &ResolvedContext) -> Result<f64, StatsError> {
    let target_power = ctx.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
    validate_directional_effect_for_sample_size(ctx, target_power)?;

    let n_min = min_continuous_n(ctx);
    if ctx.family == PowerTestFamily::ChiSquare
        && let ResolvedEffect::ChiSquare { df, w } = &ctx.effect
    {
        let chi2_crit = chi2_isf(ctx.alpha, *df)?;
        let lambda = solve_chi2_lambda(chi2_crit, *df, target_power)?;
        let n_cont = (lambda / (*w * *w)).max(n_min);
        if !n_cont.is_finite() || n_cont > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        return Ok(n_cont);
    }
    if ctx.family == PowerTestFamily::LogRankSurvival
        && ctx.fixed_n2.is_none()
        && let ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } = &ctx.effect
    {
        let two_sided = matches!(ctx.tail_mode, TailMode::TwoSided);
        let events = match ctx.survival_method {
            SurvivalPowerMethod::Schoenfeld => schoenfeld_logrank_events(*hr, ctx.alpha, target_power, ctx.allocation_ratio, two_sided)?,
            SurvivalPowerMethod::Freedman => freedman_logrank_events(*hr, ctx.alpha, target_power, ctx.allocation_ratio, two_sided)?,
        };
        let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
        let (n1, _n2, _total) = survival_sample_size_from_events(events, e1, e2, ctx.allocation_ratio)?;
        if !n1.is_finite() || n1 > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        return Ok(n1);
    }

    let guess = asymptotic_n_guess(ctx, target_power).max(n_min + 1.0);
    let mut lo = (0.25 * guess).clamp_or_lo(n_min, MAX_CONTINUOUS_N);
    let mut hi = (2.0 * guess).clamp_or_lo((n_min + 4.0).min(MAX_CONTINUOUS_N), MAX_CONTINUOUS_N);

    let eval = |n: f64| -> f64 { eval_power_at(ctx, n, None).map_or(f64::NAN, |e| e.power - target_power) };

    let mut f_lo = eval(lo);
    if !f_lo.is_finite() {
        return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
    }
    if f_lo > 0.0 {
        if lo > n_min {
            lo = n_min;
            f_lo = eval(lo);
            if !f_lo.is_finite() {
                return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
            }
        }
        if f_lo >= 0.0 {
            return Ok(n_min);
        }
    }

    let mut f_hi = eval(hi);
    for _ in 0..48 {
        if !f_hi.is_finite() {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        if f_hi >= 0.0 {
            let n_cont = if (hi - lo).abs() == 0.0 { hi } else { brent_root(eval, lo, hi, ROOT_TOL)? };
            if !n_cont.is_finite() || n_cont > MAX_CONTINUOUS_N {
                return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
            }
            return Ok(n_cont);
        }
        if hi >= MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_continuous_n" });
        }
        lo = hi;
        hi = (hi * 2.0).min(MAX_CONTINUOUS_N);
        f_hi = eval(hi);
    }
    Err(StatsError::NotConverged { algorithm: "solve_continuous_n" })
}

fn solve_chi2_lambda(chi2_crit: f64, df: f64, target_power: f64) -> Result<f64, StatsError> {
    let eval = |lam: f64| -> f64 { ncchi2_sf(chi2_crit, df, lam).map_or(f64::NAN, |p| p - target_power) };
    let mut lo = 0.0_f64;
    let mut hi = (df + 8.0).max(4.0);
    for _ in 0..48 {
        let f_hi = eval(hi);
        if !f_hi.is_finite() {
            break;
        }
        if f_hi >= 0.0 {
            return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
        }
        lo = hi;
        hi *= 2.5;
    }
    Err(StatsError::NotConverged { algorithm: "solve_chi2_lambda" })
}

fn bracket_and_solve_signed_effect<F: Fn(f64) -> f64>(
    p_zero: f64,
    tail_mode: TailMode,
    target_power: f64,
    algorithm: &'static str,
    eval: F,
) -> Result<f64, StatsError> {
    if (p_zero - target_power).abs() <= 1e-13 && matches!(tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let search_positive = match tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };
    let f_zero = p_zero - target_power;
    if search_positive {
        let mut lo = 0.0_f64;
        let mut f_lo = f_zero;
        let mut hi = 2.0_f64;
        for _ in 0..48 {
            let f_hi = eval(hi);
            if !f_hi.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
            }
            lo = hi;
            f_lo = f_hi;
            hi *= 2.0;
        }
    } else {
        let mut hi = 0.0_f64;
        let mut f_hi = f_zero;
        let mut lo = -2.0_f64;
        for _ in 0..48 {
            let f_lo = eval(lo);
            if !f_lo.is_finite() {
                break;
            }
            if f_lo * f_hi <= 0.0 {
                return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
            }
            hi = lo;
            f_hi = f_lo;
            lo *= 2.0;
        }
    }
    Err(StatsError::NotConverged { algorithm })
}

fn solve_bounded_signed_effect<F: Fn(f64) -> f64>(
    p_zero: f64,
    tail_mode: TailMode,
    target_power: f64,
    max_abs: f64,
    eval: F,
) -> Result<f64, StatsError> {
    if (target_power - p_zero).abs() <= 1e-13 && matches!(tail_mode, TailMode::OneSided(_)) {
        return Ok(0.0);
    }
    if matches!(tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let search_positive = match tail_mode {
        TailMode::TwoSided | TailMode::OneSided(OneSidedDirection::Greater) => target_power >= p_zero,
        TailMode::OneSided(OneSidedDirection::Less) => target_power < p_zero,
    };
    let (lo, hi) = if search_positive { (0.0, max_abs) } else { (-max_abs, 0.0) };
    let f_lo = eval(lo);
    let f_hi = eval(hi);
    if !f_lo.is_finite() || !f_hi.is_finite() || f_lo * f_hi > 0.0 {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    Ok(brent_root(eval, lo, hi, ROOT_TOL)?)
}

fn solve_t_delta(df: f64, alpha: f64, tail_mode: TailMode, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = t_power(df, 0.0, alpha, tail_mode, None)?.power;
    let eval = |delta: f64| -> f64 { t_power(df, delta, alpha, tail_mode, None).map_or(f64::NAN, |e| e.power - target_power) };
    bracket_and_solve_signed_effect(p_zero, tail_mode, target_power, "solve_t_delta", eval)
}

fn solve_welch_mean_diff(n1: f64, n2: f64, sd1: f64, sd2: f64, alpha: f64, tail_mode: TailMode, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = welch_exact_power(n1, n2, 0.0, sd1, sd2, alpha, tail_mode)?.power;
    let se = (sd1 / n1.sqrt()).hypot(sd2 / n2.sqrt());
    let eval = |delta: f64| -> f64 { welch_exact_power(n1, n2, delta * se, sd1, sd2, alpha, tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    Ok(bracket_and_solve_signed_effect(p_zero, tail_mode, target_power, "solve_welch_mean_diff", eval)? * se)
}

fn solve_anova_f(k: usize, n_per_group: f64, alpha: f64, target_power: f64) -> Result<f64, StatsError> {
    let df1 = (k - 1) as f64;
    let df2 = (k as f64) * (n_per_group - 1.0);
    if df2 <= 0.0 {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n_per_group });
    }
    if target_power <= alpha {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let f_crit = f_isf(alpha, df1, df2)?;
    let eval = |f: f64| -> f64 {
        let lam = (k as f64) * n_per_group * f * f;
        ncf_sf(f_crit, df1, df2, lam).map_or(f64::NAN, |p| p - target_power)
    };
    let mut lo = 0.0_f64;
    let mut hi = 1.0_f64;
    for _ in 0..48 {
        let f_hi = eval(hi);
        if !f_hi.is_finite() {
            break;
        }
        if f_hi >= 0.0 {
            return Ok(brent_root(eval, lo, hi, ROOT_TOL)?);
        }
        lo = hi;
        hi *= 2.0;
    }
    Err(StatsError::NotConverged { algorithm: "solve_anova_f" })
}

fn solve_correlation_r(ctx: &ResolvedContext, n: f64, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = correlation_power(ctx.correlation_method, n, 0.0, ctx.alpha, ctx.tail_mode)?.power;
    let eval =
        |r: f64| -> f64 { correlation_power(ctx.correlation_method, n, r, ctx.alpha, ctx.tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    solve_bounded_signed_effect(p_zero, ctx.tail_mode, target_power, 1.0 - 1e-12, eval)
}

fn solve_two_proportions_p2(
    ctx: &ResolvedContext,
    n1: f64,
    n2: f64,
    p1: f64,
    hint_p2: Option<f64>,
    target_power: f64,
) -> Result<(f64, f64), StatsError> {
    let eps = 1e-9;
    let p_zero = two_proportions_p_power(ctx, n1, n2, p1, p1)?.power;
    if (target_power - p_zero).abs() <= 1e-13 && matches!(ctx.tail_mode, TailMode::OneSided(_)) {
        return Ok((p1, 0.0));
    }
    if matches!(ctx.tail_mode, TailMode::TwoSided) && target_power <= p_zero {
        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
    }
    let eval_p2 = |p2: f64| -> f64 { two_proportions_p_power(ctx, n1, n2, p1, p2).map_or(f64::NAN, |e| e.power - target_power) };

    let solve_bracket = |lo: f64, hi: f64| -> Option<f64> {
        let f_lo = eval_p2(lo);
        let f_hi = eval_p2(hi);
        if f_lo.is_finite() && f_hi.is_finite() && f_lo * f_hi <= 0.0 { brent_root(eval_p2, lo, hi, ROOT_TOL).ok() } else { None }
    };
    let solve_lower = || solve_bracket(eps, p1);
    let solve_upper = || solve_bracket(p1, 1.0 - eps);

    let p2 = match ctx.tail_mode {
        TailMode::OneSided(OneSidedDirection::Greater) => {
            if target_power >= p_zero {
                solve_lower()
            } else {
                solve_upper()
            }
        }
        TailMode::OneSided(OneSidedDirection::Less) => {
            if target_power >= p_zero {
                solve_upper()
            } else {
                solve_lower()
            }
        }
        TailMode::TwoSided => match hint_p2 {
            Some(h2) if h2 < p1 => solve_lower().or_else(solve_upper),
            Some(h2) if h2 > p1 => solve_upper().or_else(solve_lower),
            _ if p1 <= 0.5 => solve_upper().or_else(solve_lower),
            _ => solve_lower().or_else(solve_upper),
        },
    };
    let p2_val = p2.ok_or(StatsError::InvalidParameter { name: "target_power", value: target_power })?;
    Ok((p2_val, cohens_h(p1, p2_val)?))
}

/// Solve minimum detectable Cohen's `h` in `[-pi, pi]` (Cohen 1988, ch. 6), returning
/// [`StatsError::InvalidParameter`] when `target_power` cannot be achieved within `|h| <= pi`.
fn solve_two_proportions_h(ctx: &ResolvedContext, n1: f64, n2: f64, target_power: f64) -> Result<f64, StatsError> {
    let p_zero = two_proportions_h_power(n1, n2, 0.0, ctx.alpha, ctx.tail_mode)?.power;
    let eval = |h: f64| -> f64 { two_proportions_h_power(n1, n2, h, ctx.alpha, ctx.tail_mode).map_or(f64::NAN, |e| e.power - target_power) };
    solve_bounded_signed_effect(p_zero, ctx.tail_mode, target_power, std::f64::consts::PI, eval)
}

pub(super) fn solve_detectable_effect(ctx: &mut ResolvedContext, n1: f64, n2_explicit: Option<f64>) -> Result<(), StatsError> {
    let target_power = ctx.target_power.ok_or(StatsError::InvalidParameter { name: "target_power", value: f64::NAN })?;
    let n2 = n2_explicit.unwrap_or(ctx.allocation_ratio * n1);

    if let ResolvedEffect::TwoProportions { p1: Some(p1), p2: hint_p2, .. } = &ctx.effect {
        if n1 < 1.0 || n2 < 1.0 {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
        }
        let (solved_p2, solved_h) = solve_two_proportions_p2(ctx, n1, n2, *p1, *hint_p2, target_power)?;
        if let ResolvedEffect::TwoProportions { p2, h, .. } = &mut ctx.effect {
            *p2 = Some(solved_p2);
            *h = solved_h;
        }
        return Ok(());
    }
    if matches!(&ctx.effect, ResolvedEffect::TwoProportions { p1: None, .. }) {
        if n1 < 1.0 || n2 < 1.0 {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
        }
        let solved_h = solve_two_proportions_h(ctx, n1, n2, target_power)?;
        if let ResolvedEffect::TwoProportions { h, .. } = &mut ctx.effect {
            *h = solved_h;
        }
        return Ok(());
    }
    if matches!(&ctx.effect, ResolvedEffect::Correlation { .. }) {
        let solved_r = solve_correlation_r(ctx, n1, target_power)?;
        if let ResolvedEffect::Correlation { r } = &mut ctx.effect {
            *r = solved_r;
        }
        return Ok(());
    }

    match &mut ctx.effect {
        ResolvedEffect::UnpairedT { d, welch_sds, .. } => {
            if let Some((mean_diff, sd1, sd2)) = welch_sds {
                *mean_diff = solve_welch_mean_diff(n1, n2, *sd1, *sd2, ctx.alpha, ctx.tail_mode, target_power)?;
                let eff_sd = scaled_welch_effective_sd(ctx.allocation_ratio, *sd1, *sd2);
                *d = *mean_diff / eff_sd;
            } else {
                let df = n1 + n2 - 2.0;
                if n1 < 1.0 || n2 < 1.0 || df <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
                *d = delta / ((n1 * n2) / (n1 + n2)).sqrt();
            }
        }
        ResolvedEffect::SingleT { d, .. } => {
            let df = n1 - 1.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
            *d = delta / n1.sqrt();
        }
        ResolvedEffect::Anova { k, f, .. } => {
            *f = solve_anova_f(*k, n1, ctx.alpha, target_power)?;
        }
        ResolvedEffect::TwoProportions { .. } | ResolvedEffect::Correlation { .. } => {}
        ResolvedEffect::ChiSquare { df, w } => {
            if !n1.is_finite() || n1 <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            if target_power <= ctx.alpha {
                return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
            }
            let chi2_crit = chi2_isf(ctx.alpha, *df)?;
            let lambda = solve_chi2_lambda(chi2_crit, *df, target_power)?;
            *w = (lambda / n1).sqrt();
        }
        ResolvedEffect::LinearRegression { f2, sign, .. } => {
            let df = n1 - 2.0;
            if df <= 0.0 {
                return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
            }
            let delta = solve_t_delta(df, ctx.alpha, ctx.tail_mode, target_power)?;
            *f2 = (delta * delta) / n1;
            *sign = if delta < 0.0 { -1.0 } else { 1.0 };
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, hint_hr_gt1 } => {
            if target_power <= ctx.alpha && matches!(ctx.tail_mode, TailMode::TwoSided) {
                return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
            }
            let two_sided = matches!(ctx.tail_mode, TailMode::TwoSided);
            let k_eff = if ctx.target_events.is_some() && n2_explicit.is_none() {
                ctx.allocation_ratio
            } else {
                if !n1.is_finite() || !n2.is_finite() || n1 <= 0.0 || n2 <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
                }
                n2 / n1
            };
            let hr_gt1 = match ctx.tail_mode {
                TailMode::OneSided(OneSidedDirection::Greater) => target_power >= ctx.alpha,
                TailMode::OneSided(OneSidedDirection::Less) => target_power < ctx.alpha,
                TailMode::TwoSided => *hint_hr_gt1,
            };
            let fixed_events = match (ctx.target_events, *p_e1, *p_e2) {
                (Some(d), _, _) => Some(d),
                (None, Some(e1), Some(e2)) => Some(n1 * e1 + n2 * e2),
                (None, None, None) => Some(n1 + n2),
                _ => None,
            };
            if let Some(total_events) = fixed_events {
                if !total_events.is_finite() || total_events <= 0.0 {
                    return Err(StatsError::InvalidParameter { name: "target_events", value: total_events });
                }
                if !two_sided && (target_power - ctx.alpha).abs() <= 1e-13 {
                    *hr = 1.0;
                } else if !two_sided && target_power < ctx.alpha {
                    // One-sided opposite-direction detectable HR solving `Phi(±signed_drift - z_crit) = target_power`.
                    let z_crit = z_critical_value(ctx.alpha, ctx.tail_mode)?;
                    let req_abs_drift = -(z_crit + norm_ppf(target_power)?);
                    let solved_hr = match ctx.survival_method {
                        SurvivalPowerMethod::Schoenfeld => {
                            let mag = req_abs_drift * (1.0 + k_eff) / (total_events * k_eff).sqrt();
                            let ln_hr = if hr_gt1 { mag } else { -mag };
                            ln_hr.exp()
                        }
                        SurvivalPowerMethod::Freedman => {
                            let signed_target = if hr_gt1 { req_abs_drift } else { -req_abs_drift };
                            let r = signed_target / (total_events * k_eff).sqrt();
                            let num = 1.0 + r;
                            let den = 1.0 - r * k_eff;
                            if num <= 0.0 || den <= 0.0 {
                                return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
                            }
                            num / den
                        }
                    };
                    if !solved_hr.is_finite() || solved_hr <= 0.0 {
                        return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
                    }
                    *hr = solved_hr;
                } else {
                    let solved_hr = match ctx.survival_method {
                        SurvivalPowerMethod::Schoenfeld => {
                            schoenfeld_logrank_detectable_hr(total_events, ctx.alpha, target_power, k_eff, two_sided, hr_gt1)?
                        }
                        SurvivalPowerMethod::Freedman => {
                            freedman_logrank_detectable_hr(total_events, ctx.alpha, target_power, k_eff, two_sided, hr_gt1)?
                        }
                    };
                    *hr = solved_hr;
                }
            } else if !two_sided && (target_power - ctx.alpha).abs() <= 1e-13 {
                *hr = 1.0;
            } else {
                // Fixed sample sizes (n1, n2) with only one arm event probability supplied:
                // total expected events D(HR) depends on HR via S_2 = S_1^HR (or S_1 = S_2^(1/HR)).
                let eval_ln_hr = |ln_hr: f64| -> f64 {
                    let cand_hr = ln_hr.exp();
                    let (e1, e2) = survival_arm_event_probs(cand_hr, *p_e1, *p_e2);
                    let d = n1 * e1 + n2 * e2;
                    survival_power_from_events(ctx.survival_method, d, cand_hr, ctx.alpha, k_eff, ctx.tail_mode)
                        .map_or(f64::NAN, |ev| ev.power - target_power)
                };
                let (lo, hi) = if hr_gt1 { (0.0, 20.0) } else { (-20.0, 0.0) };
                let f_lo = eval_ln_hr(lo);
                let f_hi = eval_ln_hr(hi);
                if !f_lo.is_finite() || !f_hi.is_finite() || ((f_lo > 0.0) == (f_hi > 0.0) && f_lo != 0.0 && f_hi != 0.0) {
                    return Err(StatsError::InvalidParameter { name: "target_power", value: target_power });
                }
                let solved_ln_hr = brent_root(eval_ln_hr, lo, hi, ROOT_TOL)?;
                *hr = solved_ln_hr.exp();
            }
        }
    }
    Ok(())
}
