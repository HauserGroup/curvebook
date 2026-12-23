//! Exponential growth, sigmoid/plateau growth, and radiobiology survival built-in curve models.
//!
//! Full references are listed in [`super`].

use super::estimate_ols_from_pairs;
use crate::library::{
    ModelMeta, ParametricModel, all_finite_params, checked_eval_1d, checked_grad_1d, data_x_min_max, data_y_min_max, positive_or_default,
    push_finite_scalar, safe_exp, safe_one_minus_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};
use curvebook_math::SafeClamp;

fn estimate_exp_growth_seed(points: &[DataPoint]) -> Vec<f64> {
    let (xmin, xmax) = data_x_min_max(points);
    let max_abs_x = xmin.abs().max(xmax.abs());
    let k_cap = if max_abs_x > 1e-300 && max_abs_x.is_finite() { 600.0 / max_abs_x } else { 10.0 };
    let pos_pairs: Vec<(f64, f64)> =
        points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite() && p.y > 0.0).map(|p| (p.x0(), p.y.ln())).collect();
    let (sign, pairs) = if pos_pairs.len() >= 2 {
        (1.0_f64, pos_pairs)
    } else {
        let neg_pairs: Vec<(f64, f64)> =
            points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite() && p.y < 0.0).map(|p| (p.x0(), (-p.y).ln())).collect();
        if neg_pairs.len() >= 2 { (-1.0_f64, neg_pairs) } else { (1.0_f64, pos_pairs) }
    };
    if pairs.len() >= 2 {
        let n = pairs.len() as f64;
        let mean_x = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
        let mean_lny = pairs.iter().map(|&(_, lny)| lny).sum::<f64>() / n;
        let (k_ols, _) = estimate_ols_from_pairs(&pairs);
        let mut k = if k_ols.is_finite() { k_ols.clamp_or_lo(-k_cap, k_cap) } else { 0.0 };
        let mut ln_y0 = mean_lny - k * mean_x;
        if !ln_y0.is_finite() || !(-650.0..=650.0).contains(&ln_y0) {
            let target_ln_y0 = if ln_y0.is_finite() { ln_y0.clamp_or_lo(-650.0, 650.0) } else { 0.0 };
            if mean_x.abs() > 1e-12 {
                k = ((mean_lny - target_ln_y0) / mean_x).clamp_or_lo(-k_cap, k_cap);
            }
            ln_y0 = (mean_lny - k * mean_x).clamp_or_lo(-650.0, 650.0);
        }
        let y0 = sign * ln_y0.exp();
        if y0.is_finite() && y0 != 0.0 && k.is_finite() {
            return vec![y0, k];
        }
    }
    let (ymin, ymax) = data_y_min_max(points);
    let dt = (xmax - xmin).max(1e-6);
    let ratio = (ymax.max(1e-6) / ymin.max(1e-6)).max(1.01);
    let k = (ratio.ln() / dt).clamp_or_lo(-k_cap, k_cap);
    let y0 = if ymin > 0.0 && ymin.is_finite() { (ymin.ln() - k * xmin).clamp_or_lo(-650.0, 650.0).exp() } else { 1e-3 };
    vec![y0, k]
}

/// Unbounded exponential (Malthusian) growth `Y = Y0 * exp(k * X)`.
/// Reference: Malthus (1798); see also Seber & Wild (1989) ch. 7.
pub(super) struct ExponentialGrowth {
    pub(super) meta: ModelMeta,
    pub(super) emit_doubling_time: bool,
}

impl ParametricModel for ExponentialGrowth {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, k]) = checked_eval_1d(x, params)?;
        let y = y0 * safe_exp(k * t)?;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some((t, [y0, k])) = checked_grad_1d(x, params, out) else {
            return false;
        };
        let Some(e) = safe_exp(k * t) else {
            return false;
        };
        out[0] = e;
        out[1] = y0 * t * e;
        out[..2].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        estimate_exp_growth_seed(points)
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if self.emit_doubling_time && params.len() >= 2 && params[1].is_finite() && params[1] > 0.0 {
            push_finite_scalar(&mut out, "DoublingTime", core::f64::consts::LN_2 / params[1]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let (p0, p0_tex) = if self.meta.params.first().map(String::as_str) == Some("Start") { ("Start", "\\text{Start}") } else { ("Y0", "Y_0") };
        let (p1, p1_tex) = if self.meta.params.get(1).map(String::as_str) == Some("K") { ("K", "K") } else { ("k", "k") };
        Some(format!("Y = {} \\cdot \\exp({} \\cdot X)", ctx.val(p0, p0_tex), ctx.val(p1, p1_tex)))
    }
}

/// Natural log of exponential growth: `Y = LnY0 + k * X`, appropriate for natural-log-transformed
/// population counts with homoscedastic log-space scatter.
///
/// Reference: Malthus (1798); log-linear growth regression per Draper & Smith (1998).
pub(super) struct LogExponentialGrowth;

impl ParametricModel for LogExponentialGrowth {
    impl_static_meta!("log_exponential_growth", "Log of exponential growth", EquationCategory::Exponential, ["LnY0", "k"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || params.len() < 2 || !params[0].is_finite() || !params[1].is_finite() {
            return None;
        }
        let y = params[0] + params[1] * t;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some((t, _)) = checked_grad_1d::<2>(x, params, out) else {
            return false;
        };
        out[0] = 1.0;
        out[1] = t;
        true
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
        let (slope, intercept) = estimate_ols_from_pairs(&pairs);
        vec![intercept, slope]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 {
            if let Some(y0) = safe_exp(params[0]) {
                push_finite_scalar(&mut out, "Y0", y0);
            }
            if params[1].is_finite() && params[1] > 0.0 {
                push_finite_scalar(&mut out, "DoublingTime", core::f64::consts::LN_2 / params[1]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} + {} \\cdot X", ctx.val("LnY0", "\\ln Y_0"), ctx.val("k", "k")))
    }
}

/// Exponential plateau (monomolecular / Mitscherlich) growth `Y = YM - (YM - Y0) * exp(-k * X)`.
/// Categorised under `Growth` with the ceiling parameterisation `(YM, Y0, k)` matching
/// `logistic_growth` and `gompertz_growth` (Seber & Wild 1989 ch. 7), distinct from
/// `one_phase_association` (`Exponential` kinetics parameterisation `(Y0, Plateau, K)`).
/// Reference: Seber & Wild (1989) ch. 7.
pub(super) struct ExponentialPlateau;

impl ParametricModel for ExponentialPlateau {
    impl_static_meta!("exponential_plateau", "Exponential plateau", EquationCategory::Growth, ["YM", "Y0", "k"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [ym, y0, k]) = checked_eval_1d(x, params)?;
        let y = ym - (ym - y0) * safe_exp(-k * t)?;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some((t, [ym, y0, k])) = checked_grad_1d(x, params, out) else {
            return false;
        };
        let (Some(e), Some(one_minus_e)) = (safe_exp(-k * t), safe_one_minus_exp(-k * t)) else {
            return false;
        };
        out[0] = one_minus_e;
        out[1] = e;
        out[2] = (ym - y0) * t * e;
        out[..3].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymax, ymin, 2.0 / positive_or_default(xmax - xmin, 1.0)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            push_finite_scalar(&mut out, "Span", params[0] - params[1]);
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "HalfTime", core::f64::consts::LN_2 / params[2]);
                push_finite_scalar(&mut out, "Tau", 1.0 / params[2]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ym = ctx.val("YM", "Y_M");
        Some(format!("Y = {ym} - ({ym} - {}) \\cdot \\exp(-{} \\cdot X)", ctx.val("Y0", "Y_0"), ctx.val("K", "K")))
    }
}

/// Logistic growth `Y = YM * Y0 / (Y0 + (YM - Y0) * exp(-k * X))` (so `Y(0) = Y0`).
/// Reference: Verhulst (1838); the `YM` / `Y0` / `k` parameterisation is the logistic of
/// Seber & Wild (1989) ch. 7 written in terms of the initial value.
pub(super) struct LogisticGrowth;

impl ParametricModel for LogisticGrowth {
    impl_static_meta!("logistic_growth", "Logistic growth", EquationCategory::Growth, ["YM", "Y0", "k"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [ym, y0, k]) = checked_eval_1d(x, params)?;
        if y0 == 0.0 {
            return None;
        }
        let e = safe_exp(-k * t)?;
        let denom = y0 + (ym - y0) * e;
        if denom == 0.0 || !denom.is_finite() {
            return None;
        }
        let y = ym * (y0 / denom);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let ((ymin, ymax), (xmin, xmax)) = (data_y_min_max(points), data_x_min_max(points));
        let ym = positive_or_default(ymax, 1.0);
        vec![ym, positive_or_default(ymin, 1e-3 * ym), 3.0 / positive_or_default(xmax - xmin, 1.0)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 && all_finite_params(params, 3) {
            let (ym, y0, k) = (params[0], params[1], params[2]);
            if y0 > 0.0 && ym > y0 && k.abs() > 1e-15 {
                let x_inflect = ((ym - y0) / y0).ln() / k;
                push_finite_scalar(&mut out, "InflectionPoint", x_inflect);
            }
            push_finite_scalar(&mut out, "YInflection", 0.5 * ym);
            if k.abs() > 1e-15 {
                push_finite_scalar(&mut out, "1/k", 1.0 / k);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ym = ctx.val("YM", "Y_M");
        let y0 = ctx.val("Y0", "Y_0");
        Some(format!("Y = \\frac{{{ym} \\cdot {y0}}}{{({ym} - {y0}) \\cdot \\exp(-{} \\cdot X) + {y0}}}", ctx.val("K", "K")))
    }
}

/// Boltzmann voltage-gated conductance sigmoid:
/// `Y = Bottom + (Top - Bottom) / (1 + exp((V50 - X) / Slope))`,
/// where `V50` is the half-activation membrane potential and `Slope` is the slope factor (`RT / (z F)`).
///
/// Reference: Hodgkin & Huxley (1952).
pub(super) struct BoltzmannSigmoid;

impl ParametricModel for BoltzmannSigmoid {
    impl_static_meta!("boltzmann_sigmoid", "Boltzmann sigmoidal", EquationCategory::Growth, ["Bottom", "Top", "V50", "Slope"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let v = x.first().copied()?;
        if !v.is_finite() || params.len() < 4 || !params[..4].iter().all(|p| p.is_finite()) {
            return None;
        }
        let [bottom, top, v50, slope] = [params[0], params[1], params[2], params[3]];
        if slope == 0.0 {
            return None;
        }
        let arg = (v50 - v) / slope;
        if !arg.is_finite() {
            return None;
        }
        let sig = if arg > 700.0 {
            0.0
        } else if arg < -700.0 {
            1.0
        } else {
            1.0 / (1.0 + arg.exp())
        };
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&v) = x.first() else {
            return false;
        };
        if !v.is_finite() || params.len() < 4 || out.len() < 4 || !params[..4].iter().all(|p| p.is_finite()) {
            return false;
        }
        let [bottom, top, v50, slope] = [params[0], params[1], params[2], params[3]];
        if slope == 0.0 {
            return false;
        }
        let arg = (v50 - v) / slope;
        if !arg.is_finite() {
            return false;
        }
        let (sig, dsig) = if arg > 700.0 {
            (0.0, 0.0)
        } else if arg < -700.0 {
            (1.0, 0.0)
        } else {
            let e = arg.exp();
            let s = 1.0 / (1.0 + e);
            let ds = if e <= 1.0 {
                e * s * s
            } else {
                let inv = 1.0 / e;
                (inv / (1.0 + inv)) / (1.0 + inv)
            };
            (s, ds)
        };
        let span = top - bottom;
        out[0] = 1.0 - sig;
        out[1] = sig;
        out[2] = -span * dsig / slope;
        out[3] = span * dsig * arg / slope;
        out[..4].iter().all(|g| g.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let v50 = crate::library::estimate_x_at_ymid(points);
        let slope = positive_or_default((xmax - xmin) / 8.0, 1e-3);
        vec![ymin, ymax, v50, slope]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 && params[0].is_finite() && params[1].is_finite() {
            push_finite_scalar(&mut out, "Span", params[1] - params[0]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        Some(format!(
            "Y = {bot} + \\frac{{{} - {bot}}}{{1 + \\exp(\\frac{{{} - X}}{{{}}})}}",
            ctx.val("Top", "\\text{Top}"),
            ctx.val("V50", "V_{50}"),
            ctx.val("Slope", "\\text{Slope}"),
        ))
    }
}

/// Gompertz growth `Y = YM * exp(-ln(YM / Y0) * exp(-k * X))` (so `Y(0) = Y0`).
/// Reference: Gompertz (1825); the initial-value parameterisation is one of the equivalent
/// Gompertz forms in Seber & Wild (1989) ch. 7.
pub(super) struct GompertzGrowth;

impl ParametricModel for GompertzGrowth {
    impl_static_meta!("gompertz_growth", "Gompertz growth", EquationCategory::Growth, ["YM", "Y0", "k"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [ym, y0, k]) = checked_eval_1d(x, params)?;
        if ym <= 0.0 || y0 <= 0.0 {
            return None;
        }
        let e = safe_exp(-k * t)?;
        let inner = (ym / y0).ln() * e;
        let outer = safe_exp(-inner)?;
        let y = ym * outer;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let ((ymin, ymax), (xmin, xmax)) = (data_y_min_max(points), data_x_min_max(points));
        let ym = positive_or_default(ymax, 1.0);
        vec![ym, positive_or_default(ymin, 1e-3 * ym), 2.0 / positive_or_default(xmax - xmin, 1.0)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(1e-30), None), (Some(1e-30), None), (None, None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 && all_finite_params(params, 3) {
            let (ym, y0, k) = (params[0], params[1], params[2]);
            if ym > 0.0 && y0 > 0.0 && ym > y0 && k.abs() > 1e-15 {
                let ln_ratio = (ym / y0).ln();
                if ln_ratio > 0.0 {
                    let x_inflect = ln_ratio.ln() / k;
                    push_finite_scalar(&mut out, "InflectionPoint", x_inflect);
                }
            }
            push_finite_scalar(&mut out, "YInflection", ym / core::f64::consts::E);
            if k.abs() > 1e-15 {
                push_finite_scalar(&mut out, "1/k", 1.0 / k);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ym = ctx.val("YM", "Y_M");
        let y0 = ctx.val("Y0", "Y_0");
        Some(format!("Y = {ym} \\cdot (\\frac{{{y0}}}{{{ym}}})^{{\\exp(-{} \\cdot X)}}", ctx.val("K", "K")))
    }
}

/// Beta growth function `Y = Ym * (1 + (te - X) / (te - tm)) * (X / te)^(te / (te - tm))`
/// for `0 <= X <= te` (with `0 <= tm < te`), holding `Y = Ym` for `X > te` (determinate
/// growth ceiling) and `Y = 0` for `X <= 0`.
/// Reference: Yin, Goudriaan, Lantinga, Vos & Spiertz (2003), Eqs. (5)-(6) (`tb = 0`, `wb = 0`).
pub(super) struct BetaGrowthDecay;

impl ParametricModel for BetaGrowthDecay {
    impl_static_meta!("beta_growth_then_decay", "Beta growth then plateau", EquationCategory::Growth, ["Ym", "te", "tm"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [ym, te, tm]) = checked_eval_1d(x, params)?;
        if te <= 0.0 || tm < 0.0 || te <= tm {
            return None;
        }
        if t <= 0.0 {
            return Some(0.0);
        }
        if t >= te {
            return Some(ym);
        }
        let denom = te - tm;
        let base = t / te;
        let exp = te / denom;
        let factor = 1.0 + (te - t) / denom;
        let val = ym * factor * base.powf(exp);
        val.is_finite().then_some(val)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let te = positive_or_default(xmax, 1.0);
        let x0 = if xmin.is_finite() { xmin.clamp_or_lo(0.0, 0.8 * te) } else { 0.0 };
        let tm = (0.5 * (x0 + te)).clamp_or_lo(0.0, 0.9 * te);
        vec![ymax, te, tm]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-12), None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let ym = ctx.val("Ym", "Y_m");
        let te = ctx.val("te", "t_e");
        let tm = ctx.val("tm", "t_m");
        Some(format!(
            "Y = {ym} \\cdot (1 + \\frac{{{te} - X}}{{{te} - {tm}}}) \\cdot (\\frac{{X}}{{{te}}})^{{\\frac{{{te}}}{{{te} - {tm}}}}} \\quad (0 \\le X \\le {te}); \\quad {ym} \\quad (X > {te})"
        ))
    }
}

#[derive(Clone, Copy)]
pub(super) enum LinearQuadraticMode {
    FractionSurviving,
    PercentSurviving,
    NumberSurviving,
    FractionDead,
    PercentDead,
    NumberDead,
}

/// Linear–quadratic radiation cell-survival and cell-death response family with
/// `S(D) = exp(-(Alpha * D + Beta * D^2))`:
/// - `linear_quadratic_survival`: `S(D)`
/// - `linear_quadratic_percent_surviving`: `100 * S(D)`
/// - `linear_quadratic_number_surviving`: `Y0 * S(D)`
/// - `linear_quadratic_fraction_dead`: `1 - S(D)`
/// - `linear_quadratic_percent_dead`: `100 * (1 - S(D))`
/// - `linear_quadratic_number_dead`: `Y0 * (1 - S(D))`
///
/// Reference: Chadwick & Leenhouts (1973); Fowler (1989); Brenner (2008).
pub(super) struct LinearQuadraticVariant {
    pub(super) meta: ModelMeta,
    pub(super) mode: LinearQuadraticMode,
}

impl ParametricModel for LinearQuadraticVariant {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let d = x.first().copied()?;
        if !d.is_finite() || params.len() < self.meta.params.len() || !params[..self.meta.params.len()].iter().all(|v| v.is_finite()) {
            return None;
        }
        let (scale, alpha, beta, is_dead) = match self.mode {
            LinearQuadraticMode::FractionSurviving => (1.0, params[0], params[1], false),
            LinearQuadraticMode::PercentSurviving => (100.0, params[0], params[1], false),
            LinearQuadraticMode::NumberSurviving => (params[0], params[1], params[2], false),
            LinearQuadraticMode::FractionDead => (1.0, params[0], params[1], true),
            LinearQuadraticMode::PercentDead => (100.0, params[0], params[1], true),
            LinearQuadraticMode::NumberDead => (params[0], params[1], params[2], true),
        };
        let exponent = -(alpha * d + beta * d * d);
        if !exponent.is_finite() || exponent > 700.0 {
            return None;
        }
        let y = if is_dead { scale * (-exponent.exp_m1()) } else { scale * safe_exp(exponent)? };
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&d) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !d.is_finite() || params.len() < p_len || out.len() < p_len || !params[..p_len].iter().all(|v| v.is_finite()) {
            return false;
        }
        let (scale, alpha, beta, has_y0, is_dead) = match self.mode {
            LinearQuadraticMode::FractionSurviving => (1.0, params[0], params[1], false, false),
            LinearQuadraticMode::PercentSurviving => (100.0, params[0], params[1], false, false),
            LinearQuadraticMode::NumberSurviving => (params[0], params[1], params[2], true, false),
            LinearQuadraticMode::FractionDead => (1.0, params[0], params[1], false, true),
            LinearQuadraticMode::PercentDead => (100.0, params[0], params[1], false, true),
            LinearQuadraticMode::NumberDead => (params[0], params[1], params[2], true, true),
        };
        let exponent = -(alpha * d + beta * d * d);
        let Some(s) = safe_exp(exponent) else {
            return false;
        };
        let sign = if is_dead { 1.0 } else { -1.0 };
        if has_y0 {
            out[0] = if is_dead { -exponent.exp_m1() } else { s };
            out[1] = sign * scale * d * s;
            out[2] = sign * scale * d * d * s;
        } else {
            out[0] = sign * scale * d * s;
            out[1] = sign * scale * d * d * s;
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        match self.mode {
            LinearQuadraticMode::NumberSurviving | LinearQuadraticMode::NumberDead => vec![positive_or_default(ymax, 1.0), 0.2, 0.02],
            _ => vec![0.2, 0.02],
        }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        match self.mode {
            LinearQuadraticMode::NumberSurviving | LinearQuadraticMode::NumberDead => vec![(Some(0.0), None), (None, None), (None, None)],
            _ => vec![(None, None), (None, None)],
        }
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let (alpha, beta) = match self.mode {
            LinearQuadraticMode::NumberSurviving | LinearQuadraticMode::NumberDead => {
                if params.len() < 3 {
                    return Vec::new();
                }
                (params[1], params[2])
            }
            _ => {
                if params.len() < 2 {
                    return Vec::new();
                }
                (params[0], params[1])
            }
        };
        let mut out = Vec::new();
        if alpha.is_finite() && beta.is_finite() && beta.abs() > 1e-15 {
            push_finite_scalar(&mut out, "AlphaBetaRatio", alpha / beta);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let a = ctx.val("alpha", "\\alpha");
        let b = ctx.val("beta", "\\beta");
        let s = match self.mode {
            LinearQuadraticMode::FractionSurviving => format!("Y = \\exp(-({a} \\cdot D + {b} \\cdot D^2))"),
            LinearQuadraticMode::PercentSurviving => format!("Y = 100 \\cdot \\exp(-({a} \\cdot D + {b} \\cdot D^2))"),
            LinearQuadraticMode::NumberSurviving => format!("Y = {} \\cdot \\exp(-({a} \\cdot D + {b} \\cdot D^2))", ctx.val("Y0", "Y_0")),
            LinearQuadraticMode::FractionDead => format!("Y = 1 - \\exp(-({a} \\cdot D + {b} \\cdot D^2))"),
            LinearQuadraticMode::PercentDead => format!("Y = 100 \\cdot (1 - \\exp(-({a} \\cdot D + {b} \\cdot D^2)))"),
            LinearQuadraticMode::NumberDead => format!("Y = {} \\cdot (1 - \\exp(-({a} \\cdot D + {b} \\cdot D^2)))", ctx.val("Y0", "Y_0")),
        };
        Some(s)
    }
}
