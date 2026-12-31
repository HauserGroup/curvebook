//! Top-level power solver orchestration, power curves, sensitivity tables, and `ResultSheet`
//! builders. Delegates exact power/sample-size evaluation to `power::{evaluators,solvers}`
//! (Cohen, 1988; Owen, 1965; Fleiss et al., 2003; Schoenfeld, 1983; Freedman, 1982).

use curvebook_doc::{
    AnalysisSpec, Cell, ChecklistStatus, DataSheet, ResultCell, ResultSheet, ResultTabKind, SheetId, SubcolumnMode, TableArchetype, XColumnMode,
    XyTable,
};
use curvebook_math::{SafeClamp, format_sig_figs_trimmed};

use super::context::{
    PowerEval, ResolvedContext, ResolvedEffect, build_context, f64_to_checked_usize, is_welch_request, survival_arm_event_probs,
    survival_pooled_event_prob, validate_allocation_ratio, validate_prob_open, welch_satterthwaite_df,
};
use super::evaluators::eval_power_at;
use super::solvers::{min_continuous_n_for, min_curve_integer_n, min_integer_n_for_context, solve_continuous_n, solve_detectable_effect};
use super::{
    CorrelationPowerMethod, DEFAULT_RANGE_SWEEP_POINTS, DEFAULT_SENSITIVITY_ALPHAS, DEFAULT_SENSITIVITY_POWERS, DesignAnalysisOutcome,
    DesignAnalysisSummary, DesignCurvePoint, MAX_CONTINUOUS_N, MAX_DISCRETE_VERIFY_STEPS, MAX_POWER_CURVE_POINTS, MIN_WELCH_CONTINUOUS_N,
    OneSidedDirection, PowerAnalysisRequest, PowerAnalysisResult, PowerCurvePoint, PowerEffectSpec, PowerSolveTarget, PowerTestFamily,
    SensitivityCell, SurvivalPowerMethod, TailMode, TwoProportionsMethod, design_analysis_supports_family, retrodesign, retrodesign_range,
};
use curvebook_stats_core::common::{
    build_tab, checklist_item, count_cell, init_result_sheet, num_cell, opt_num_cell, push_scalar, sanitize_result_sheet_floats,
};
use curvebook_stats_core::error::StatsError;

// ============================================================================
// Integer Ceiling, Metadata Extraction & Public API
// ============================================================================

fn extract_input_n(req: &PowerAnalysisRequest, ctx: &ResolvedContext) -> Result<(f64, Option<f64>), StatsError> {
    if req.family == PowerTestFamily::LogRankSurvival
        && req.sample_size.is_none()
        && let Some(events) = ctx.target_events
    {
        let p_bar = match &ctx.effect {
            ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => survival_pooled_event_prob(*hr, *p_e1, *p_e2, ctx.allocation_ratio),
            _ => 1.0,
        };
        let n1 = events / ((1.0 + ctx.allocation_ratio) * p_bar);
        if !n1.is_finite() || n1 <= 0.0 || n1 > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "target_events", value: events });
        }
        return Ok((n1, None));
    }
    let is_welch = matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. });
    let is_two_arm = matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival);
    let n2 = match req.sample_size_group2 {
        Some(v) => {
            if !is_two_arm {
                return Err(StatsError::IncompatibleAnalysisSpec { expected: "sample_size_group2 is only valid for two-sample designs" });
            }
            let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
            if !v.is_finite() || v < min_n2 || v > MAX_CONTINUOUS_N {
                return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: v });
            }
            Some(v)
        }
        None => None,
    };
    let n1 = req.sample_size.ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::NAN })?;
    let n_min = min_continuous_n_for(ctx, n2);
    if !n1.is_finite() || n1 < n_min || n1 > MAX_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "sample_size", value: n1 });
    }
    Ok((n1, n2))
}

fn min_group2_integer_n(ctx: &ResolvedContext) -> usize {
    match &ctx.effect {
        ResolvedEffect::UnpairedT { welch_sds: Some(_), .. } => 2,
        _ if ctx.family == PowerTestFamily::TwoSampleUnpairedT && (ctx.allocation_ratio < 0.05 || ctx.allocation_ratio > 20.0) => 2,
        _ => 1,
    }
}

fn checked_two_sample_or_total_counts(ctx: &ResolvedContext, n1: usize, n2_explicit: Option<f64>) -> Result<(Option<usize>, usize), StatsError> {
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival => {
            let n2_min = min_group2_integer_n(ctx);
            let mut n2 = match n2_explicit.or(ctx.fixed_n2) {
                Some(n2v) => f64_to_checked_usize("sample_size_group2", n2v.ceil())?,
                None => {
                    // CB-1587: Snap near-integer products (e.g. 100 * 1.1 = 110.00000000000001)
                    // before ceiling so binary float representation noise does not add +1 subject.
                    let raw = (n1 as f64) * ctx.allocation_ratio;
                    let rounded = raw.round();
                    let snapped = if (raw - rounded).abs() <= 1e-12 * raw.abs().max(1.0) { rounded } else { raw.ceil() };
                    f64_to_checked_usize("sample_size", snapped)?
                }
            };
            n2 = n2.max(n2_min);
            if matches!(ctx.family, PowerTestFamily::TwoSampleUnpairedT) && n1.saturating_add(n2) <= 2 {
                n2 = n2.max(3usize.saturating_sub(n1));
            }
            let tot = n1.checked_add(n2).ok_or(StatsError::InvalidParameter { name: "total_n", value: f64::INFINITY })?;
            Ok((Some(n2), tot))
        }
        PowerTestFamily::OneWayAnova => {
            let k = match &ctx.effect {
                ResolvedEffect::Anova { k, .. } => *k,
                _ => 2,
            };
            let tot = k.checked_mul(n1).ok_or(StatsError::InvalidParameter { name: "total_n", value: f64::INFINITY })?;
            Ok((None, tot))
        }
        _ => Ok((None, n1)),
    }
}

fn ceiling_counts(ctx: &ResolvedContext, n1_cont: f64, n2_explicit: Option<f64>) -> Result<(usize, Option<usize>, usize), StatsError> {
    let min_int = min_integer_n_for_context(ctx, n2_explicit)?;
    let n1_ceil = f64_to_checked_usize("sample_size", n1_cont.ceil())?.max(min_int);
    let (n_group2, total_n) = checked_two_sample_or_total_counts(ctx, n1_ceil, n2_explicit)?;
    Ok((n1_ceil, n_group2, total_n))
}

struct DerivedEffectSummary {
    canonical: f64,
    raw: Option<f64>,
    implied_p2: Option<f64>,
    cohens_h: Option<f64>,
    implied_r_squared: Option<f64>,
}

fn summarize_effect(effect: &ResolvedEffect) -> DerivedEffectSummary {
    match effect {
        ResolvedEffect::UnpairedT { d, raw_scale_sd, .. } | ResolvedEffect::SingleT { d, raw_scale_sd } => {
            DerivedEffectSummary { canonical: *d, raw: raw_scale_sd.map(|sd| d * sd), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::Anova { f, within_sd, .. } => {
            DerivedEffectSummary { canonical: *f, raw: within_sd.map(|sd| f * sd), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::TwoProportions { p1, p2, h } => DerivedEffectSummary {
            canonical: *h,
            raw: match (p1, p2) {
                (Some(a), Some(b)) => Some(a - b),
                _ => None,
            },
            implied_p2: *p2,
            cohens_h: Some(*h),
            implied_r_squared: None,
        },
        ResolvedEffect::Correlation { r } => {
            DerivedEffectSummary { canonical: *r, raw: Some(*r), implied_p2: None, cohens_h: None, implied_r_squared: Some(r * r) }
        }
        ResolvedEffect::ChiSquare { w, .. } => {
            DerivedEffectSummary { canonical: *w, raw: None, implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
        ResolvedEffect::LinearRegression { f2, sign, slope_scale } => DerivedEffectSummary {
            canonical: *f2,
            raw: slope_scale.map(|sc| *sign * f2.sqrt() * sc),
            implied_p2: None,
            cohens_h: None,
            implied_r_squared: Some(*f2 / (1.0 + *f2)),
        },
        ResolvedEffect::LogRankSurvival { hr, .. } => {
            DerivedEffectSummary { canonical: *hr, raw: Some(hr.ln()), implied_p2: None, cohens_h: None, implied_r_squared: None }
        }
    }
}

fn build_convention_notes(ctx: &ResolvedContext) -> Vec<String> {
    let mut notes = Vec::new();
    match ctx.family {
        PowerTestFamily::TwoSampleUnpairedT => {
            let alloc_desc = match ctx.fixed_n2 {
                Some(n2_fix) => format!("fixed n2 = {n2_fix:.1}"),
                None => format!("n2/n1 = {}", format_sig_figs_trimmed(ctx.allocation_ratio, 4)),
            };
            if matches!(&ctx.effect, ResolvedEffect::UnpairedT { welch_sds: Some(_), .. }) {
                notes.push(format!("Unpaired Welch t-test using exact unconditional power (Jan & Shieh 2011; {alloc_desc})."));
            } else {
                notes.push(format!("Unpaired Student t-test using exact noncentral-t distribution ({alloc_desc})."));
            }
        }
        PowerTestFamily::TwoSamplePairedT => {
            notes.push(String::from("Paired t-test using exact noncentral-t on paired differences (sigma_d = sigma * sqrt(2*(1 - r)))."));
        }
        PowerTestFamily::OneSampleT => {
            notes.push(String::from("One-sample t-test using exact noncentral-t distribution (df = n - 1)."));
        }
        PowerTestFamily::OneWayAnova => {
            notes.push(String::from("Balanced one-way ANOVA using exact noncentral-F distribution (lambda = k * n * f^2)."));
        }
        PowerTestFamily::TwoProportions => {
            let uses_cohens_h = ctx.two_proportions_mode == TwoProportionsMethod::CohensH
                || !matches!(&ctx.effect, ResolvedEffect::TwoProportions { p1: Some(_), p2: Some(_), .. });
            if uses_cohens_h {
                notes.push(String::from("Two-proportions normal approximation (uncorrected arcsine Cohen's h approximation)."));
            } else {
                let mode_str = match ctx.two_proportions_mode {
                    TwoProportionsMethod::PooledNullUnpooledAlt => "pooled null SE / unpooled alternative SE",
                    TwoProportionsMethod::Unpooled => "unpooled Wald SE",
                    TwoProportionsMethod::CohensH => "arcsine Cohen's h approximation",
                };
                let cc = if ctx.continuity_correction { " with Yates/Fleiss continuity correction" } else { "" };
                notes.push(format!("Two-proportions normal approximation ({mode_str}{cc})."));
            }
        }
        PowerTestFamily::Correlation => {
            let conv = match ctx.correlation_method {
                CorrelationPowerMethod::FisherZ => "Fisher z-transformation (z = atanh(r), SE = 1/sqrt(n - 3)) vs H0: r0 = 0",
                CorrelationPowerMethod::FisherZWithTCrit => "R pwr.r.test convention (exact t-transform r_c + bias-corrected Fisher z)",
                CorrelationPowerMethod::ExactTTransform => {
                    "Exact unconditional bivariate-normal r distribution (Fisher 1915 / Hotelling 1953 / Anderson Ch. 4, df = n - 2)"
                }
                CorrelationPowerMethod::ConditionalSlopeT => {
                    "Conditional fixed-x slope t-test (df = n - 2, lambda = n * f^2, aligned with SimpleLinearRegression)"
                }
            };
            notes.push(format!("Pearson correlation power via {conv}."));
        }
        PowerTestFamily::ChiSquare => {
            notes.push(String::from("Chi-square goodness-of-fit/contingency power via exact noncentral chi-square (lambda = N * w^2)."));
        }
        PowerTestFamily::SimpleLinearRegression => {
            notes.push(String::from("Simple linear regression slope test (u = 1, df = n - 2, lambda = n * f^2)."));
        }
        PowerTestFamily::LogRankSurvival => {
            let method_str = match ctx.survival_method {
                SurvivalPowerMethod::Schoenfeld => "Schoenfeld (1983)",
                SurvivalPowerMethod::Freedman => "Freedman (1982)",
            };
            let alloc_desc = match ctx.fixed_n2 {
                Some(n2_fix) => format!("fixed n2 = {n2_fix:.1}"),
                None => format!("n2/n1 = {}", format_sig_figs_trimmed(ctx.allocation_ratio, 4)),
            };
            notes.push(format!("Two-arm log-rank survival test via {method_str} formula ({alloc_desc})."));
        }
    }
    notes.push(String::from(super::POWER_PLANNING_ONLY_NOTE));
    notes
}

fn verify_discrete_ceiling(
    ctx: &ResolvedContext,
    mut n_per_group: usize,
    mut n_group2: Option<usize>,
    mut total_n: usize,
    mut ceil_eval: PowerEval,
) -> Result<(usize, Option<usize>, usize, PowerEval), StatsError> {
    if ctx.solve_target != PowerSolveTarget::SampleSize {
        return Ok((n_per_group, n_group2, total_n, ceil_eval));
    }
    let Some(tp) = ctx.target_power else {
        return Ok((n_per_group, n_group2, total_n, ceil_eval));
    };
    let mut steps = 0usize;
    while ceil_eval.power + 1e-11 < tp {
        if steps >= MAX_DISCRETE_VERIFY_STEPS {
            return Err(StatsError::NotConverged { algorithm: "solve_power discrete ceiling verification" });
        }
        steps += 1;
        n_per_group = n_per_group.checked_add(1).ok_or(StatsError::InvalidParameter { name: "sample_size", value: f64::INFINITY })?;
        if (n_per_group as f64) > MAX_CONTINUOUS_N {
            return Err(StatsError::NotConverged { algorithm: "solve_power discrete ceiling verification" });
        }
        let (next_n2, next_total) = checked_two_sample_or_total_counts(ctx, n_per_group, None)?;
        n_group2 = next_n2;
        total_n = next_total;
        ceil_eval = eval_power_at(ctx, n_per_group as f64, n_group2.map(|v| v as f64))?;
    }
    Ok((n_per_group, n_group2, total_n, ceil_eval))
}

fn solve_power_core_with_ctx(req: &PowerAnalysisRequest) -> Result<(PowerAnalysisResult, ResolvedContext), StatsError> {
    let mut ctx = build_context(req)?;
    let (continuous_n, n2_explicit, power_at_continuous_n) = match ctx.solve_target {
        PowerSolveTarget::SampleSize => {
            let n_cont = solve_continuous_n(&ctx)?;
            let ev_cont = eval_power_at(&ctx, n_cont, None)?;
            (n_cont, None, ev_cont.power)
        }
        PowerSolveTarget::Power => {
            let (n1, n2) = extract_input_n(req, &ctx)?;
            let ev_cont = eval_power_at(&ctx, n1, n2)?;
            (n1, n2, ev_cont.power)
        }
        PowerSolveTarget::DetectableEffect => {
            let (n1, n2) = extract_input_n(req, &ctx)?;
            solve_detectable_effect(&mut ctx, n1, n2)?;
            // If LogRankSurvival solved DetectableEffect from target_events with single-arm event prob,
            // refresh continuous n1 using the solved HR's pooled event probability.
            let final_n1 = if req.family == PowerTestFamily::LogRankSurvival
                && req.sample_size.is_none()
                && let Some(events) = ctx.target_events
                && let ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } = &ctx.effect
            {
                let p_bar = survival_pooled_event_prob(*hr, *p_e1, *p_e2, ctx.allocation_ratio);
                events / ((1.0 + ctx.allocation_ratio) * p_bar)
            } else {
                n1
            };
            let ev_cont = eval_power_at(&ctx, final_n1, n2)?;
            (final_n1, n2, ev_cont.power)
        }
    };

    let (n1_ceil, n2_ceil, total_ceil) = ceiling_counts(&ctx, continuous_n, n2_explicit)?;
    let ceil_eval_init = eval_power_at(&ctx, n1_ceil as f64, n2_ceil.map(|v| v as f64))?;
    let (n_per_group, n_group2, total_n, ceil_eval) = verify_discrete_ceiling(&ctx, n1_ceil, n2_ceil, total_ceil, ceil_eval_init)?;
    let eff = summarize_effect(&ctx.effect);

    let (required_events, pooled_event_prob) = match &ctx.effect {
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            let n2_cont = n2_explicit.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * continuous_n);
            let k_eff = n2_cont / continuous_n;
            let (e1, e2) = survival_arm_event_probs(*hr, *p_e1, *p_e2);
            let p_bar = (e1 + k_eff * e2) / (1.0 + k_eff);
            let events = match (ctx.solve_target, ctx.target_events) {
                (PowerSolveTarget::Power | PowerSolveTarget::DetectableEffect, Some(d)) if req.sample_size.is_none() => d,
                _ => continuous_n * e1 + n2_cont * e2,
            };
            (Some(events), Some(p_bar))
        }
        _ => (None, None),
    };

    let result = PowerAnalysisResult {
        family: ctx.family,
        solve_target: ctx.solve_target,
        tail_mode: ctx.tail_mode,
        alpha: ctx.alpha,
        target_power: ctx.target_power,
        continuous_n,
        n_per_group,
        n_group2,
        total_n,
        power_at_continuous_n,
        achieved_power: ceil_eval.power,
        effect_size: eff.canonical,
        raw_effect_size: eff.raw,
        implied_p2: eff.implied_p2,
        cohens_h: eff.cohens_h,
        implied_r_squared: eff.implied_r_squared,
        required_events,
        pooled_event_prob,
        actual_df: ceil_eval.actual_df,
        numerator_df: ceil_eval.numerator_df,
        noncentrality_param: ceil_eval.noncentrality_param,
        critical_value: ceil_eval.critical_value,
        power_curve: Vec::new(),
        sensitivity_table: Vec::new(),
        notes: build_convention_notes(&ctx),
        design_analysis: None,
    };
    Ok((result, ctx))
}

fn solve_power_core(req: &PowerAnalysisRequest) -> Result<PowerAnalysisResult, StatsError> {
    solve_power_core_with_ctx(req).map(|(res, _)| res)
}

/// Solve a power, sample-size, or minimum-detectable-effect request across any of the 9 test
/// families, populating Stage 4 power curves and sensitivity tables.
///
/// # Errors
/// Returns [`StatsError`] if `alpha`, `target_power`, `sample_size`, `tail_mode`, or effect-size
/// parameters are invalid, incompatible, or cannot achieve the requested power.
pub fn solve_power(req: &PowerAnalysisRequest) -> Result<PowerAnalysisResult, StatsError> {
    let (mut res, ctx) = solve_power_core_with_ctx(req)?;

    let mut curve_req = req.clone();
    if req.solve_target == PowerSolveTarget::DetectableEffect {
        curve_req.effect = resolved_effect_to_spec(&res, &ctx.effect);
    }
    if let ResolvedEffect::Anova { k, .. } = &ctx.effect {
        curve_req.num_groups = Some(*k);
    }
    if req.sample_size.is_some() && req.sample_size_group2.is_some() {
        curve_req.allocation_ratio = ctx.allocation_ratio;
        if req.solve_target == PowerSolveTarget::SampleSize {
            curve_req.sample_size = None;
            curve_req.sample_size_group2 = None;
        }
    }
    let sens_req = curve_req.clone();
    if req.family == PowerTestFamily::LogRankSurvival {
        curve_req.target_events = None;
    }

    let min_curve_n = min_curve_integer_n(&ctx)?;
    let center_n = res.n_per_group.max(min_curve_n);
    let max_n = center_n.saturating_mul(2).max(min_curve_n.saturating_add(20)).min(1_000_000).max(center_n);
    let mut curve = compute_power_curve(&curve_req, min_curve_n, max_n, 41)?;
    if !curve.iter().any(|pt| (pt.n - (center_n as f64)).abs() < 0.5) {
        let mut center_ctx = build_context(&curve_req)?;
        center_ctx.solve_target = PowerSolveTarget::Power;
        if let Ok(ev) = eval_power_at(&center_ctx, center_n as f64, res.n_group2.map(|v| v as f64)) {
            curve.push(PowerCurvePoint { n: center_n as f64, power: ev.power, effect_size: res.effect_size, total_n: res.total_n as f64 });
            curve.sort_by(|a, b| a.n.total_cmp(&b.n));
        }
    }
    res.power_curve = curve;

    let can_build_sensitivity = match req.solve_target {
        PowerSolveTarget::DetectableEffect => true,
        _ => match &ctx.effect {
            ResolvedEffect::LogRankSurvival { hr, .. } => (*hr - 1.0).abs() > 0.0,
            _ => res.effect_size != 0.0,
        },
    };
    if can_build_sensitivity {
        let valid_alphas: Vec<f64> = DEFAULT_SENSITIVITY_ALPHAS.iter().copied().filter(|&a| a < 0.70).collect();
        if let Ok((table, omitted)) = compute_sensitivity_table_best_effort(&sens_req, &valid_alphas, DEFAULT_SENSITIVITY_POWERS) {
            res.sensitivity_table = table;
            if omitted > 0 {
                let total_cells = valid_alphas.len() * DEFAULT_SENSITIVITY_POWERS.len();
                res.notes.push(format!(
                    "Sensitivity table omitted {omitted} of {total_cells} (alpha, target power) cell(s) that are unachievable under the design constraints."
                ));
            }
        }
    }

    res.design_analysis = compute_design_analysis(req, &ctx, &res)?;
    Ok(res)
}

fn design_se_and_df(ctx: &ResolvedContext, n1: f64, n2_opt: Option<f64>) -> Result<(f64, f64), StatsError> {
    match (ctx.family, &ctx.effect) {
        (PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { welch_sds: Some((_, sd1, sd2)), .. }) => {
            let n2 = n2_opt.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * n1);
            let se = (*sd1 / n1.sqrt()).hypot(*sd2 / n2.sqrt());
            let df = welch_satterthwaite_df(n1, n2, *sd1, *sd2)?;
            Ok((se, df))
        }
        (PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { raw_scale_sd, .. }) => {
            let n2 = n2_opt.or(ctx.fixed_n2).unwrap_or(ctx.allocation_ratio * n1);
            let sd = raw_scale_sd.unwrap_or(1.0);
            let se = sd * (1.0 / n1 + 1.0 / n2).sqrt();
            let df = n1 + n2 - 2.0;
            Ok((se, df))
        }
        (PowerTestFamily::TwoSamplePairedT | PowerTestFamily::OneSampleT, ResolvedEffect::SingleT { raw_scale_sd, .. }) => {
            let sd = raw_scale_sd.unwrap_or(1.0);
            let se = sd / n1.sqrt();
            let df = n1 - 1.0;
            Ok((se, df))
        }
        (PowerTestFamily::SimpleLinearRegression, ResolvedEffect::LinearRegression { slope_scale, .. }) => {
            let scale = slope_scale.unwrap_or(1.0);
            let se = scale / n1.sqrt();
            let df = n1 - 2.0;
            Ok((se, df))
        }
        _ => Err(StatsError::IncompatibleAnalysisSpec { expected: "t-test or simple linear regression family for design analysis" }),
    }
}

fn compute_design_analysis(
    req: &PowerAnalysisRequest,
    ctx: &ResolvedContext,
    res: &PowerAnalysisResult,
) -> Result<Option<DesignAnalysisOutcome>, StatsError> {
    if req.assumed_true_effect.is_none() && req.assumed_true_effect_range.is_none() {
        return Ok(None);
    }
    if !design_analysis_supports_family(ctx.family) {
        return Ok(Some(DesignAnalysisOutcome::NotApplicable { family: ctx.family }));
    }

    let (se_planned, df_planned) = design_se_and_df(ctx, res.n_per_group as f64, res.n_group2.map(|v| v as f64))?;
    let single = match req.assumed_true_effect {
        Some(d) => Some(retrodesign(d, se_planned, ctx.alpha, df_planned)?),
        None => None,
    };
    let range_points = match req.assumed_true_effect_range {
        Some([lo, hi]) => retrodesign_range(lo, hi, DEFAULT_RANGE_SWEEP_POINTS, se_planned, ctx.alpha, df_planned)?,
        None => Vec::new(),
    };
    let curve_assumed_effect = req.assumed_true_effect.unwrap_or_else(|| req.assumed_true_effect_range.map_or(0.0, |[lo, hi]| 0.5 * (lo + hi)));

    let mut curve_sweep = Vec::with_capacity(res.power_curve.len());
    for pt in &res.power_curve {
        let n2_pt = if ctx.family == PowerTestFamily::TwoSampleUnpairedT { Some((pt.total_n - pt.n).max(1.0)) } else { None };
        if let Ok((se_pt, df_pt)) = design_se_and_df(ctx, pt.n, n2_pt)
            && df_pt > 0.0
            && let Ok(rd) = retrodesign(curve_assumed_effect, se_pt, ctx.alpha, df_pt)
        {
            curve_sweep.push(DesignCurvePoint {
                n: pt.n,
                total_n: pt.total_n,
                df: df_pt,
                standard_error: se_pt,
                power: rd.power,
                type_s: rd.type_s,
                exaggeration: rd.exaggeration,
            });
        }
    }

    Ok(Some(DesignAnalysisOutcome::Computed(DesignAnalysisSummary {
        assumed_effect_source: req.assumed_effect_source.clone(),
        single,
        range_points,
        curve_sweep,
        curve_assumed_effect,
    })))
}

fn resolved_effect_to_spec(res: &PowerAnalysisResult, effect: &ResolvedEffect) -> PowerEffectSpec {
    match effect {
        ResolvedEffect::UnpairedT { welch_sds: Some((mean_diff, sd1, sd2)), .. } => {
            PowerEffectSpec::MeanDiffAndSd { mean_diff: *mean_diff, sd: *sd1, sd_group2: Some(*sd2), within_pair_correlation: None }
        }
        ResolvedEffect::TwoProportions { p1, .. } => match res.implied_p2 {
            Some(p2) => PowerEffectSpec::TwoProportions { p1: p1.unwrap_or_else(|| derive_p1_from_p2_and_h(p2, res.effect_size)), p2 },
            None => PowerEffectSpec::Standardized(res.effect_size),
        },
        ResolvedEffect::LinearRegression { f2, sign, slope_scale } => {
            let sigma_eps = slope_scale.unwrap_or(1.0);
            PowerEffectSpec::RegressionSlope { beta1: *sign * f2.sqrt() * sigma_eps, sigma_x: 1.0, sigma_eps }
        }
        ResolvedEffect::LogRankSurvival { hr, p_e1, p_e2, .. } => {
            PowerEffectSpec::HazardRatio { hazard_ratio: *hr, event_prob_group1: *p_e1, event_prob_group2: *p_e2 }
        }
        _ => PowerEffectSpec::Standardized(res.effect_size),
    }
}

fn derive_p1_from_p2_and_h(p2: f64, h: f64) -> f64 {
    let angle = p2.sqrt().asin() + 0.5 * h;
    let s = angle.clamp_or_lo(0.0, std::f64::consts::FRAC_PI_2).sin();
    (s * s).clamp_or_lo(0.0, 1.0)
}

/// Evaluate the power-vs-sample-size curve across `[n_min, n_max]` using up to `num_points`
/// deduplicated integer sample sizes.
///
/// # Errors
/// Returns [`StatsError::InvalidParameter`] if `num_points > MAX_POWER_CURVE_POINTS`, `n_max` is
/// below the design minimum or exceeds the supported sample-size domain (`1e12`), or any request
/// parameter is invalid.
pub fn compute_power_curve(req: &PowerAnalysisRequest, n_min: usize, n_max: usize, num_points: usize) -> Result<Vec<PowerCurvePoint>, StatsError> {
    if num_points > MAX_POWER_CURVE_POINTS {
        return Err(StatsError::InvalidParameter { name: "num_points", value: num_points as f64 });
    }
    let mut curve_req = req.clone();
    curve_req.solve_target = PowerSolveTarget::Power;
    let ctx = build_context(&curve_req)?;
    let eff = summarize_effect(&ctx.effect);

    let min_allowed = min_curve_integer_n(&ctx)?;
    let lo = n_min.max(min_allowed);
    if n_max < lo || (n_max as f64) > MAX_CONTINUOUS_N {
        return Err(StatsError::InvalidParameter { name: "n_max", value: n_max as f64 });
    }
    if num_points == 0 {
        return Ok(Vec::new());
    }

    let design_pair =
        if matches!(ctx.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
            && let (Some(n1_raw), Some(n2_raw)) = (req.sample_size, req.sample_size_group2)
        {
            Some((f64_to_checked_usize("sample_size", n1_raw.ceil())?, n2_raw))
        } else {
            None
        };

    let n_values = sample_integer_grid(lo, n_max, num_points)?;
    let mut points = Vec::new();
    points.try_reserve_exact(n_values.len()).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: n_values.len() as f64 })?;
    for n in n_values {
        let nf = n as f64;
        let explicit_n2 = match design_pair {
            Some((n1_ceil, n2_raw)) if n == n1_ceil => Some(n2_raw),
            _ => ctx.fixed_n2,
        };
        let (n2_int, total_int) = checked_two_sample_or_total_counts(&ctx, n, explicit_n2)?;
        let ev = eval_power_at(&ctx, nf, n2_int.map(|v| v as f64))?;
        points.push(PowerCurvePoint { n: nf, power: ev.power, effect_size: eff.canonical, total_n: total_int as f64 });
    }
    Ok(points)
}

fn sample_integer_grid(lo: usize, hi: usize, num_points: usize) -> Result<Vec<usize>, StatsError> {
    if num_points == 0 {
        return Ok(Vec::new());
    }
    if num_points > MAX_POWER_CURVE_POINTS {
        return Err(StatsError::InvalidParameter { name: "num_points", value: num_points as f64 });
    }
    if lo >= hi || num_points <= 1 {
        return Ok(vec![lo]);
    }
    let span = hi - lo;
    if span < num_points {
        let count = span.checked_add(1).ok_or(StatsError::InvalidParameter { name: "n_max", value: hi as f64 })?;
        let mut out = Vec::new();
        out.try_reserve_exact(count).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: count as f64 })?;
        out.extend(lo..=hi);
        return Ok(out);
    }
    let mut out = Vec::new();
    out.try_reserve_exact(num_points).map_err(|_| StatsError::InvalidParameter { name: "num_points", value: num_points as f64 })?;
    let denom = (num_points - 1) as f64;
    for i in 0..num_points {
        let frac = (i as f64) / denom;
        let delta = (frac * (span as f64)).round() as usize;
        let val = lo.saturating_add(delta).min(hi);
        if out.last().copied() != Some(val) {
            out.push(val);
        }
    }
    if out.last().copied() != Some(hi) {
        out.push(hi);
    }
    Ok(out)
}

fn prepare_sensitivity_base(req: &PowerAnalysisRequest) -> Result<(PowerAnalysisRequest, PowerSolveTarget), StatsError> {
    let mode = if req.solve_target == PowerSolveTarget::DetectableEffect { PowerSolveTarget::DetectableEffect } else { PowerSolveTarget::SampleSize };
    let mut base_req = req.clone();
    if mode == PowerSolveTarget::SampleSize {
        base_req.target_events = None;
    }
    if matches!(req.family, PowerTestFamily::TwoSampleUnpairedT | PowerTestFamily::TwoProportions | PowerTestFamily::LogRankSurvival)
        && let (Some(n1_raw), Some(n2_raw)) = (req.sample_size, req.sample_size_group2)
    {
        let is_welch = is_welch_request(req);
        let min_n1 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        let min_n2 = if is_welch { MIN_WELCH_CONTINUOUS_N } else { 1.0 };
        if !n1_raw.is_finite() || n1_raw < min_n1 || n1_raw > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "sample_size", value: n1_raw });
        }
        if !n2_raw.is_finite() || n2_raw < min_n2 || n2_raw > MAX_CONTINUOUS_N {
            return Err(StatsError::InvalidParameter { name: "sample_size_group2", value: n2_raw });
        }
        base_req.allocation_ratio = validate_allocation_ratio(n2_raw / n1_raw)?;
        if mode == PowerSolveTarget::SampleSize {
            base_req.sample_size = None;
            base_req.sample_size_group2 = None;
        }
    }
    Ok((base_req, mode))
}

fn compute_sensitivity_table_best_effort(
    req: &PowerAnalysisRequest,
    alphas: &[f64],
    target_powers: &[f64],
) -> Result<(Vec<SensitivityCell>, usize), StatsError> {
    let (base_req, mode) = prepare_sensitivity_base(req)?;
    for &alpha in alphas {
        let _ = validate_prob_open("alpha", alpha)?;
    }
    for &tp in target_powers {
        let _ = validate_prob_open("target_power", tp)?;
    }
    let mut out = Vec::with_capacity(alphas.len().saturating_mul(target_powers.len()));
    let mut omitted = 0_usize;
    let mut first_err: Option<StatsError> = None;

    for &alpha in alphas {
        for &tp in target_powers {
            let mut cell_req = base_req.clone();
            cell_req.solve_target = mode;
            cell_req.alpha = alpha;
            cell_req.target_power = Some(tp);
            match solve_power_core(&cell_req) {
                Ok(solved) => out.push(SensitivityCell {
                    alpha,
                    target_power: tp,
                    sample_size: solved.n_per_group,
                    effect_size: solved.effect_size,
                    total_n: solved.total_n,
                    continuous_n: solved.continuous_n,
                }),
                Err(err) => {
                    omitted += 1;
                    if first_err.is_none() {
                        first_err = Some(err);
                    }
                }
            }
        }
    }
    if out.is_empty()
        && let Some(err) = first_err
    {
        return Err(err);
    }
    Ok((out, omitted))
}

/// Compute a Stage 4 sensitivity matrix across every achievable `(alpha, target_power)` combination.
///
/// When `req.solve_target == PowerSolveTarget::DetectableEffect`, each cell reports the
/// minimum detectable effect size at `req.sample_size`; otherwise each cell reports the required
/// sample size (`sample_size`, `total_n`, `continuous_n`) at the configured effect size.
/// Individual cells that are mathematically unachievable under design constraints (for example,
/// a fixed second-group sample size power ceiling) are omitted while retaining all achievable
/// cells; an error is returned if inputs are invalid or no cell in a non-empty grid succeeds.
pub fn compute_sensitivity_table(req: &PowerAnalysisRequest, alphas: &[f64], target_powers: &[f64]) -> Result<Vec<SensitivityCell>, StatsError> {
    compute_sensitivity_table_best_effort(req, alphas, target_powers).map(|(cells, _)| cells)
}

/// Convert a serialized document [`curvebook_doc::PowerAnalysisSpec`] into a solver
/// [`PowerAnalysisRequest`].
#[must_use]
pub fn power_request_from_doc_spec(spec: &curvebook_doc::PowerAnalysisSpec) -> PowerAnalysisRequest {
    PowerAnalysisRequest {
        family: spec.family,
        solve_target: spec.solve_target,
        tail_mode: spec.tail_mode,
        alpha: spec.alpha,
        target_power: spec.target_power,
        sample_size: spec.sample_size,
        sample_size_group2: spec.sample_size_group2,
        allocation_ratio: spec.allocation_ratio,
        effect: spec.effect.clone(),
        num_groups: spec.num_groups,
        chi_square_df: spec.chi_square_df,
        two_proportions_mode: spec.two_proportions_mode,
        continuity_correction: spec.continuity_correction,
        correlation_method: spec.correlation_method,
        survival_method: spec.survival_method,
        target_events: spec.target_events,
        event_prob_group1: spec.event_prob_group1,
        event_prob_group2: spec.event_prob_group2,
        assumed_true_effect: spec.assumed_true_effect,
        assumed_true_effect_range: spec.assumed_true_effect_range,
        assumed_effect_source: spec.assumed_effect_source.clone(),
    }
}

/// Execute [`curvebook_doc::PowerAnalysisSpec`] and emit a complete [`ResultSheet`] containing
/// summary metrics, sensitivity table, power-curve tab, scalars, checklist, and `analyzable_data`.
pub fn run_power_analysis(_sheet: &DataSheet, spec: &AnalysisSpec, doc_power: &curvebook_doc::PowerAnalysisSpec) -> Result<ResultSheet, StatsError> {
    let req = power_request_from_doc_spec(doc_power);
    let solved = solve_power(&req)?;
    let mut res = init_result_sheet(spec)?;

    let solve_label = match solved.solve_target {
        PowerSolveTarget::SampleSize => "Required sample size",
        PowerSolveTarget::Power => "Planned power (1 - beta)",
        PowerSolveTarget::DetectableEffect => "Minimum detectable effect",
    };
    let tail_label = match solved.tail_mode {
        TailMode::TwoSided => "Two-sided",
        TailMode::OneSided(OneSidedDirection::Greater) => "One-sided (greater)",
        TailMode::OneSided(OneSidedDirection::Less) => "One-sided (less)",
    };

    let sum_headers = vec![String::from("Estimate")];
    let mut sum_row_labels = vec![
        String::from("Test family"),
        String::from("Solve target"),
        String::from("Tail mode"),
        String::from("Significance level (alpha)"),
        String::from("Target power (1 - beta)"),
        String::from("Standardized effect size"),
        String::from("Raw effect size"),
        String::from("Sample size (n1 / per group)"),
        String::from("Sample size (group 2)"),
        String::from("Total N"),
        solved.planned_power_label(),
        String::from("Power at continuous N"),
        String::from("Continuous N"),
        String::from("Denominator df"),
        String::from("Critical threshold"),
        String::from("Noncentrality parameter"),
        String::from("Implied proportion p2"),
        String::from("Cohen's h"),
        String::from("Implied R^2"),
    ];
    let mut sum_rows = vec![
        vec![ResultCell::Text(String::from(solved.family.label()))],
        vec![ResultCell::Text(String::from(solve_label))],
        vec![ResultCell::Text(String::from(tail_label))],
        vec![num_cell(solved.alpha)],
        vec![opt_num_cell(solved.target_power)],
        vec![num_cell(solved.effect_size)],
        vec![opt_num_cell(solved.raw_effect_size)],
        vec![count_cell(solved.n_per_group)],
        vec![solved.n_group2.map_or(ResultCell::Empty, count_cell)],
        vec![count_cell(solved.total_n)],
        vec![num_cell(solved.achieved_power)],
        vec![num_cell(solved.power_at_continuous_n)],
        vec![num_cell(solved.continuous_n)],
        vec![opt_num_cell(solved.actual_df)],
        vec![num_cell(solved.critical_value)],
        vec![num_cell(solved.noncentrality_param)],
        vec![opt_num_cell(solved.implied_p2)],
        vec![opt_num_cell(solved.cohens_h)],
        vec![opt_num_cell(solved.implied_r_squared)],
    ];
    if solved.family == PowerTestFamily::LogRankSurvival {
        let method_label = match doc_power.survival_method {
            SurvivalPowerMethod::Schoenfeld => "Schoenfeld (1983)",
            SurvivalPowerMethod::Freedman => "Freedman (1982)",
        };
        sum_row_labels.push(String::from("Survival power method"));
        sum_rows.push(vec![ResultCell::Text(String::from(method_label))]);
        sum_row_labels.push(String::from("Required events (D)"));
        sum_rows.push(vec![opt_num_cell(solved.required_events)]);
        sum_row_labels.push(String::from("Pooled event probability"));
        sum_rows.push(vec![opt_num_cell(solved.pooled_event_prob)]);
    }
    if let Some(ref da) = solved.design_analysis {
        append_design_analysis_summary_rows(&mut sum_row_labels, &mut sum_rows, da);
    }
    res.tabs.push(build_tab("power-summary", "Power & Sample Size — Summary", ResultTabKind::MainSummary, sum_headers, sum_row_labels, sum_rows));

    if !solved.sensitivity_table.is_empty() {
        let sens_headers = vec![
            String::from("Alpha"),
            String::from("Target power"),
            String::from("Effect size"),
            String::from("Sample size (n1)"),
            String::from("Total N"),
        ];
        let mut sens_labels = Vec::with_capacity(solved.sensitivity_table.len());
        let mut sens_rows = Vec::with_capacity(solved.sensitivity_table.len());
        for (idx, cell) in solved.sensitivity_table.iter().enumerate() {
            sens_labels.push(format!("Scenario {}", idx + 1));
            sens_rows.push(vec![
                num_cell(cell.alpha),
                num_cell(cell.target_power),
                num_cell(cell.effect_size),
                count_cell(cell.sample_size),
                count_cell(cell.total_n),
            ]);
        }
        res.tabs.push(build_tab("power-sensitivity", "Sensitivity Matrix", ResultTabKind::MultipleComparisons, sens_headers, sens_labels, sens_rows));
    }

    if !solved.power_curve.is_empty() {
        let curve_headers =
            vec![String::from("Sample size (N)"), String::from("Power (1 - beta)"), String::from("Effect size"), String::from("Total N")];
        let mut curve_labels = Vec::with_capacity(solved.power_curve.len());
        let mut curve_rows = Vec::with_capacity(solved.power_curve.len());
        let mut xy = XyTable::new_with_x_mode(
            XColumnMode::Numbers { subcolumn_mode: SubcolumnMode::Single },
            SubcolumnMode::Single,
            1,
            solved.power_curve.len(),
        )?;
        xy.x_title = String::from("Sample Size (N)");
        xy.data_sets[0].title = String::from("Power (1 - beta)");
        for (r, pt) in solved.power_curve.iter().enumerate() {
            curve_labels.push(format!("Point {}", r + 1));
            curve_rows.push(vec![num_cell(pt.n), num_cell(pt.power), num_cell(pt.effect_size), num_cell(pt.total_n)]);
            if r < xy.x_cells.len() {
                xy.x_cells[r][0] = Cell::number(pt.n);
            }
            if r < xy.data_sets[0].cells.len() {
                xy.data_sets[0].cells[r][0] = Cell::number(pt.power);
            }
        }
        res.tabs.push(build_tab("power-curve", "Power Curve", ResultTabKind::CurveCoordinates, curve_headers, curve_labels, curve_rows));
        let data_id = SheetId::try_new(format!("{}-curve-data", spec.id.as_str())).unwrap_or_else(|_| SheetId::new("power-curve-data"));
        let analyzable = DataSheet::new(data_id, "Power Curve Data", TableArchetype::Xy(xy))?;
        res.analyzable_data = Some(analyzable);
    }

    if let Some(DesignAnalysisOutcome::Computed(ref summary)) = solved.design_analysis {
        append_design_analysis_tabs(&mut res, summary);
    }

    push_scalar(&mut res, "Alpha", None, solved.alpha);
    if let Some(tp) = solved.target_power {
        push_scalar(&mut res, "TargetPower", None, tp);
    }
    push_scalar(&mut res, "EffectSize", None, solved.effect_size);
    if let Some(raw_eff) = solved.raw_effect_size {
        push_scalar(&mut res, "RawEffectSize", None, raw_eff);
    }
    push_scalar(&mut res, "NPerGroup", None, solved.n_per_group as f64);
    if let Some(n2) = solved.n_group2 {
        push_scalar(&mut res, "NGroup2", None, n2 as f64);
    }
    push_scalar(&mut res, "TotalN", None, solved.total_n as f64);
    push_scalar(&mut res, "AchievedPower", None, solved.achieved_power);
    push_scalar(&mut res, "PowerAtContinuousN", None, solved.power_at_continuous_n);
    push_scalar(&mut res, "ContinuousN", None, solved.continuous_n);
    push_scalar(&mut res, "CriticalValue", None, solved.critical_value);
    push_scalar(&mut res, "NoncentralityParam", None, solved.noncentrality_param);
    if let Some(df) = solved.actual_df {
        push_scalar(&mut res, "ActualDf", None, df);
    }
    if let Some(p2) = solved.implied_p2 {
        push_scalar(&mut res, "ImpliedP2", None, p2);
    }
    if let Some(h) = solved.cohens_h {
        push_scalar(&mut res, "CohensH", None, h);
    }
    if let Some(r2) = solved.implied_r_squared {
        push_scalar(&mut res, "ImpliedRSquared", None, r2);
    }
    if let Some(events) = solved.required_events {
        push_scalar(&mut res, "RequiredEvents", None, events);
    }
    if let Some(p_bar) = solved.pooled_event_prob {
        push_scalar(&mut res, "PooledEventProb", None, p_bar);
    }
    if let Some(DesignAnalysisOutcome::Computed(ref summary)) = solved.design_analysis
        && let Some(pt) = summary.single
    {
        push_scalar(&mut res, "AssumedTrueEffect", None, pt.assumed_true_effect);
        push_scalar(&mut res, "DesignStandardError", None, pt.standard_error);
        push_scalar(&mut res, "DesignPower", None, pt.power);
        if let Some(ts) = pt.type_s {
            push_scalar(&mut res, "TypeSErrorRate", None, ts);
        }
        if let Some(ex) = pt.exaggeration {
            push_scalar(&mut res, "ExaggerationRatio", None, ex);
        }
    }

    let power_str = if !solved.achieved_power.is_finite() {
        String::from("power = unavailable")
    } else if solved.achieved_power < 1e-4 {
        String::from("power < 0.0001")
    } else if solved.achieved_power > 0.9999 {
        String::from("power > 0.9999")
    } else {
        format!("power = {:.4}", solved.achieved_power)
    };
    res.checklist.push(checklist_item(
        "Power & sample-size calculation",
        ChecklistStatus::Info,
        Some(format!("n1 = {}, total N = {}, {power_str}", solved.n_per_group, solved.total_n)),
        solved.notes.join(" "),
    ));
    sanitize_result_sheet_floats(&mut res)?;
    Ok(res)
}

fn append_design_analysis_summary_rows(sum_row_labels: &mut Vec<String>, sum_rows: &mut Vec<Vec<ResultCell>>, da: &DesignAnalysisOutcome) {
    match da {
        DesignAnalysisOutcome::NotApplicable { family } => {
            sum_row_labels.push(String::from("Design analysis (Type S / exaggeration)"));
            sum_rows.push(vec![ResultCell::Text(format!("Not applicable for {}", family.label()))]);
        }
        DesignAnalysisOutcome::Computed(summary) => {
            if let Some(ref src) = summary.assumed_effect_source {
                sum_row_labels.push(String::from("Assumed effect source"));
                sum_rows.push(vec![ResultCell::Text(src.clone())]);
            }
            if let Some(pt) = summary.single {
                sum_row_labels.push(String::from("Assumed true effect (from outside this study)"));
                sum_rows.push(vec![num_cell(pt.assumed_true_effect)]);
                sum_row_labels.push(String::from("Design standard error (s)"));
                sum_rows.push(vec![num_cell(pt.standard_error)]);
                sum_row_labels.push(String::from("Design-analysis power (two-sided, at assumed D)"));
                sum_rows.push(vec![num_cell(pt.power)]);
                sum_row_labels.push(String::from("Type S error rate (two-sided)"));
                sum_rows.push(vec![pt.type_s.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell)]);
                sum_row_labels.push(String::from("Exaggeration ratio (Type M, two-sided)"));
                sum_rows.push(vec![pt.exaggeration.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell)]);
            }
        }
    }
}

fn append_design_analysis_tabs(res: &mut ResultSheet, summary: &DesignAnalysisSummary) {
    if !summary.range_points.is_empty() {
        let range_headers = vec![
            String::from("Assumed true effect (D)"),
            String::from("Design SE (s)"),
            String::from("Power (two-sided)"),
            String::from("Type S error rate"),
            String::from("Exaggeration ratio (Type M)"),
        ];
        let mut range_labels = Vec::with_capacity(summary.range_points.len());
        let mut range_rows = Vec::with_capacity(summary.range_points.len());
        for (idx, pt) in summary.range_points.iter().enumerate() {
            range_labels.push(format!("Assumed D {}", idx + 1));
            range_rows.push(vec![
                num_cell(pt.assumed_true_effect),
                num_cell(pt.standard_error),
                num_cell(pt.power),
                pt.type_s.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell),
                pt.exaggeration.map_or_else(|| ResultCell::Text(String::from("Undefined")), num_cell),
            ]);
        }
        let mut range_tab = build_tab(
            "design-analysis-range",
            "Design Analysis — Assumed Effect Range (two-sided)",
            ResultTabKind::MultipleComparisons,
            range_headers,
            range_labels,
            range_rows,
        );
        range_tab.footnotes.push(String::from(
            "Gelman & Carlin (2014) design analysis evaluates power, Type S error, and exaggeration ratio under a two-sided rejection threshold (|t| > t_{1 - alpha/2, df}), even when the primary power analysis is one-sided.",
        ));
        res.tabs.push(range_tab);
    }
    if !summary.curve_sweep.is_empty() {
        let sweep_headers = vec![
            String::from("Sample size (N)"),
            String::from("Total N"),
            String::from("Power (two-sided)"),
            String::from("Type S error rate"),
            String::from("Exaggeration ratio (Type M)"),
            String::from("Design SE (s)"),
        ];
        let mut sweep_labels = Vec::with_capacity(summary.curve_sweep.len());
        let mut sweep_rows = Vec::with_capacity(summary.curve_sweep.len());
        for (idx, pt) in summary.curve_sweep.iter().enumerate() {
            sweep_labels.push(format!("Point {}", idx + 1));
            sweep_rows.push(vec![
                num_cell(pt.n),
                num_cell(pt.total_n),
                num_cell(pt.power),
                opt_num_cell(pt.type_s),
                opt_num_cell(pt.exaggeration),
                num_cell(pt.standard_error),
            ]);
        }
        let mut sweep_tab = build_tab(
            "design-analysis-curve",
            "Design Analysis — Type S & Exaggeration Curve (two-sided)",
            ResultTabKind::CurveCoordinates,
            sweep_headers,
            sweep_labels,
            sweep_rows,
        );
        sweep_tab.footnotes.push(String::from(
            "Gelman & Carlin (2014) design analysis uses the two-sided rejection threshold (|t| > t_{1 - alpha/2, df}) required to define Type S error, regardless of one-sided primary power settings.",
        ));
        res.tabs.push(sweep_tab);
    }
}

#[cfg(test)]
mod tests {
    use std::f64::consts::FRAC_PI_3;

    use super::{
        CorrelationPowerMethod, PowerSolveTarget, PowerTestFamily, ResolvedContext, ResolvedEffect, SurvivalPowerMethod, TailMode,
        TwoProportionsMethod, derive_p1_from_p2_and_h, min_group2_integer_n,
    };

    fn dummy_ctx(family: PowerTestFamily, effect: ResolvedEffect) -> ResolvedContext {
        ResolvedContext {
            family,
            solve_target: PowerSolveTarget::SampleSize,
            tail_mode: TailMode::TwoSided,
            alpha: 0.05,
            target_power: Some(0.8),
            allocation_ratio: 1.0,
            fixed_n2: None,
            two_proportions_mode: TwoProportionsMethod::default(),
            continuity_correction: false,
            correlation_method: CorrelationPowerMethod::FisherZ,
            survival_method: SurvivalPowerMethod::Schoenfeld,
            target_events: None,
            effect,
        }
    }

    #[test]
    fn min_group2_integer_n_requires_two_for_welch_and_one_otherwise() {
        let welch = dummy_ctx(
            PowerTestFamily::TwoSampleUnpairedT,
            ResolvedEffect::UnpairedT { d: 0.5, raw_scale_sd: Some(1.0), welch_sds: Some((0.5, 1.0, 2.0)) },
        );
        assert_eq!(min_group2_integer_n(&welch), 2);

        let pooled = dummy_ctx(PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { d: 0.5, raw_scale_sd: None, welch_sds: None });
        assert_eq!(min_group2_integer_n(&pooled), 1);

        let props =
            dummy_ctx(PowerTestFamily::TwoProportions, ResolvedEffect::TwoProportions { p1: Some(0.6), p2: Some(0.4), h: 0.402_715_841_580_661_54 });
        assert_eq!(min_group2_integer_n(&props), 1);
    }

    #[test]
    fn derive_p1_from_p2_and_h_inverts_cohens_h_exactly_and_clamps_extremes() {
        // Exact analytical pair: p2 = 0.25 -> arcsin(0.5) = pi/6; p1 = 0.75 -> arcsin(sqrt(3)/2) = pi/3;
        // Cohen's h = 2*(pi/3 - pi/6) = pi/3.
        assert!((derive_p1_from_p2_and_h(0.25, FRAC_PI_3) - 0.75).abs() < 1e-12);
        assert!((derive_p1_from_p2_and_h(0.75, -FRAC_PI_3) - 0.25).abs() < 1e-12);

        // Zero effect size is the identity p1 == p2.
        for p2 in [0.05, 0.3, 0.5, 0.85] {
            assert!((derive_p1_from_p2_and_h(p2, 0.0) - p2).abs() < 1e-12, "p2={p2}");
        }

        // Round-trip consistency with Cohen's h = 2*(asin(sqrt(p1)) - asin(sqrt(p2))).
        for &(p1, p2) in &[(0.15_f64, 0.45_f64), (0.62, 0.28), (0.91, 0.12)] {
            let h = 2.0 * (p1.sqrt().asin() - p2.sqrt().asin());
            let recovered = derive_p1_from_p2_and_h(p2, h);
            assert!((recovered - p1).abs() < 1e-12, "p1={p1}, p2={p2}, recovered={recovered}");
        }

        // Extreme positive/negative h saturate cleanly to [0, 1].
        assert_eq!(derive_p1_from_p2_and_h(0.5, 10.0), 1.0);
        assert_eq!(derive_p1_from_p2_and_h(0.5, -10.0), 0.0);
    }

    #[test]
    fn resolved_effect_to_spec_preserves_stored_p1_without_arcsine_roundtrip_drift() {
        let p1_exact = 0.3_f64;
        let p2_exact = 0.7_f64;
        let h = 2.0 * (p1_exact.sqrt().asin() - p2_exact.sqrt().asin());
        let effect = ResolvedEffect::TwoProportions { p1: Some(p1_exact), p2: Some(p2_exact), h };
        let req = super::super::PowerAnalysisRequest::new(PowerTestFamily::TwoProportions)
            .with_effect(super::super::PowerEffectSpec::TwoProportions { p1: p1_exact, p2: p2_exact });
        let res = super::solve_power(&req).unwrap();
        match super::resolved_effect_to_spec(&res, &effect) {
            super::super::PowerEffectSpec::TwoProportions { p1, p2 } => {
                assert_eq!(p1.to_bits(), p1_exact.to_bits(), "stored p1 must be preserved bit-for-bit");
                assert_eq!(p2.to_bits(), p2_exact.to_bits());
            }
            other => panic!("expected TwoProportions spec, got {other:?}"),
        }
    }

    #[test]
    fn allocation_ratio_snaps_near_integers_and_one_sided_design_analysis_labels_two_sided() {
        // CB-1587: 100 * 1.1 = 110.00000000000001 and 100 * 0.07 = 7.000000000000001 must not ceil to 111 / 8.
        let mut ctx = dummy_ctx(PowerTestFamily::TwoSampleUnpairedT, ResolvedEffect::UnpairedT { d: 0.5, raw_scale_sd: None, welch_sds: None });
        ctx.allocation_ratio = 1.1;
        assert_eq!(super::checked_two_sample_or_total_counts(&ctx, 100, None).unwrap(), (Some(110), 210));
        ctx.allocation_ratio = 0.07;
        assert_eq!(super::checked_two_sample_or_total_counts(&ctx, 100, None).unwrap(), (Some(7), 107));
        ctx.allocation_ratio = 1.155;
        assert_eq!(super::checked_two_sample_or_total_counts(&ctx, 100, None).unwrap(), (Some(116), 216));

        // CB-1588: One-sided power analysis with design analysis explicitly labels design-analysis power as two-sided.
        let doc_power = curvebook_doc::PowerAnalysisSpec {
            family: curvebook_doc::PowerTestFamily::TwoSampleUnpairedT,
            solve_target: curvebook_doc::PowerSolveTarget::Power,
            tail_mode: curvebook_doc::PowerTailMode::OneSided(super::OneSidedDirection::Greater),
            sample_size: Some(30.0),
            effect: curvebook_doc::PowerEffectSpec::Standardized(0.5),
            assumed_true_effect: Some(0.5),
            assumed_true_effect_range: Some([0.3, 0.7]),
            ..curvebook_doc::PowerAnalysisSpec::default()
        };
        let spec = curvebook_doc::AnalysisSpec::new(
            curvebook_doc::SheetId::new("pw-1s-da"),
            curvebook_doc::SheetId::new("ds-1"),
            curvebook_doc::AnalysisKind::PowerAnalysis(doc_power.clone()),
        )
        .unwrap();
        let col = curvebook_doc::ColumnTable::new(curvebook_doc::ColumnDesignHint::default(), 1, 2).unwrap();
        let ds = curvebook_doc::DataSheet::new("ds-1", "D", curvebook_doc::TableArchetype::Column(col)).unwrap();
        let rs = super::run_power_analysis(&ds, &spec, &doc_power).unwrap();
        let sum_tab = rs.tabs.iter().find(|t| t.id == "power-summary").expect("power-summary");
        assert!(sum_tab.row_labels.iter().any(|l| l == "Design-analysis power (two-sided, at assumed D)"), "labels={:?}", sum_tab.row_labels);
        let range_tab = rs.tabs.iter().find(|t| t.id == "design-analysis-range").expect("design-analysis-range");
        assert!(range_tab.column_headers.iter().any(|h| h == "Power (two-sided)"));
        assert!(range_tab.footnotes.iter().any(|f| f.contains("two-sided rejection threshold")));
    }
}
