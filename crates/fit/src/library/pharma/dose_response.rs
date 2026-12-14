//! Dose–response built-in equations (log-concentration and linear-concentration forms).
//!
//! Full references live in the parent [`super`] module header; primary sources include Hill (1910),
//! Richards (1959), Motulsky & Christopoulos (2004), Gottschalk & Dunn (2005), Liao & Liu (2009),
//! and Sebaugh (2011).

use super::{
    constant_rule, estimate_curve_is_falling, estimate_positive_x_midpoint, positive_x_range, safe_pow10, sigmoid_from_conc, sigmoid_from_log_x,
};
use crate::library::{
    ModelMeta, ParametricModel, all_finite_params, data_x_min_max, data_y_min_max, estimate_x_at_ymid, push_finite_scalar, safe_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};
use curvebook_doc::ParameterRule;

/// Three/four-parameter logistic on log10 concentration:
/// `Y = Bottom + (Top - Bottom) / (1 + 10^((LogEC50 - X) * HillSlope))` (agonist; the inhibitor
/// form uses `(X - LogIC50) * HillSlope`). The normalized variants fix `Bottom = 0`, `Top = 100`.
/// Reference: Hill (1910) equation; this log-X `Bottom` / `Top` / `LogEC50` / `HillSlope`
/// parameterisation follows Motulsky & Christopoulos (2004).
pub(super) struct LogDoseResponse {
    pub(super) meta: ModelMeta,
    pub(super) variable_slope: bool,
    pub(super) is_inhibition: bool,
    pub(super) normalized: bool,
}

impl ParametricModel for LogDoseResponse {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        let p_len = self.meta.params.len();
        if !x0.is_finite() || !all_finite_params(params, p_len) {
            return None;
        }
        let (bottom, top, log_c50, hill) = match (self.normalized, self.variable_slope) {
            (true, false) => (0.0, 100.0, params[0], 1.0),
            (true, true) => (0.0, 100.0, params[0], params[1]),
            (false, false) => (params[0], params[1], params[2], 1.0),
            (false, true) => (params[0], params[1], params[2], params[3]),
        };
        let eff_slope = if self.is_inhibition { -hill } else { hill };
        let (sig, _) = sigmoid_from_log_x(x0, log_c50, eff_slope)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !x0.is_finite() || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        let (bottom, top, log_c50, hill) = match (self.normalized, self.variable_slope) {
            (true, false) => (0.0, 100.0, params[0], 1.0),
            (true, true) => (0.0, 100.0, params[0], params[1]),
            (false, false) => (params[0], params[1], params[2], 1.0),
            (false, true) => (params[0], params[1], params[2], params[3]),
        };
        let eff_slope = if self.is_inhibition { -hill } else { hill };
        let Some((sig, p)) = sigmoid_from_log_x(x0, log_c50, eff_slope) else {
            return false;
        };
        let sig_deriv = if !p.is_finite() {
            0.0
        } else if p <= 1.0 {
            p * sig * sig
        } else {
            let inv = 1.0 / p;
            (inv / (1.0 + inv)) / (1.0 + inv)
        };
        let span = top - bottom;
        let common = -span * sig_deriv * core::f64::consts::LN_10;
        let d_log_c50 = common * eff_slope;
        let d_hill = common * (log_c50 - x0) * if self.is_inhibition { -1.0 } else { 1.0 };
        match (self.normalized, self.variable_slope) {
            (true, false) => {
                out[0] = d_log_c50;
            }
            (true, true) => {
                out[0] = d_log_c50;
                out[1] = d_hill;
            }
            (false, false) => {
                out[0] = 1.0 - sig;
                out[1] = sig;
                out[2] = d_log_c50;
            }
            (false, true) => {
                out[0] = 1.0 - sig;
                out[1] = sig;
                out[2] = d_log_c50;
                out[3] = d_hill;
            }
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let log_mid = estimate_x_at_ymid(points);
        let falling = estimate_curve_is_falling(points);
        // Match the initial HillSlope sign to the observed monotonic trend so that
        // `Bottom` stays the lower asymptote and `Top` stays the upper asymptote (`Span >= 0`)
        // regardless of whether an agonist or inhibitor equation is fitted to rising or falling data.
        let hill_seed = if self.is_inhibition == falling { 1.0 } else { -1.0 };
        match (self.normalized, self.variable_slope) {
            (true, false) => vec![log_mid],
            (true, true) => vec![log_mid, hill_seed],
            (false, false) => vec![ymin, ymax, log_mid],
            (false, true) => vec![ymin, ymax, log_mid, hill_seed],
        }
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        let req = if self.normalized { 1 } else { 3 };
        if params.len() < req {
            return out;
        }
        let (span, log_c50) = if self.normalized { (100.0, params[0]) } else { (params[1] - params[0], params[2]) };
        let label = if self.is_inhibition { "IC50" } else { "EC50" };
        if let Some(c50) = safe_pow10(log_c50) {
            push_finite_scalar(&mut out, label, c50);
        }
        if !self.normalized {
            push_finite_scalar(&mut out, "Span", span);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let (c50_key, c50_sym) =
            if self.meta.params.iter().any(|p| p == "LogIC50") { ("LogIC50", "\\log\\text{IC}_{50}") } else { ("LogEC50", "\\log\\text{EC}_{50}") };
        let c50 = ctx.val(c50_key, c50_sym);
        let diff = if self.is_inhibition { format!("X - {c50}") } else { format!("{c50} - X") };
        let exp = if self.variable_slope { format!("({diff}) \\cdot {}", ctx.factor("HillSlope", "\\text{HillSlope}")) } else { diff };
        if self.normalized {
            Some(format!("Y = \\frac{{100}}{{1 + 10^{{{exp}}}}}"))
        } else {
            let bot = ctx.val("Bottom", "\\text{Bottom}");
            let top = ctx.val("Top", "\\text{Top}");
            Some(format!("Y = {bot} + \\frac{{{top} - {bot}}}{{1 + 10^{{{exp}}}}}"))
        }
    }
}

/// Hill equation on linear concentration:
/// `Y = Bottom + (Top - Bottom) * X^h / (EC50^h + X^h)` (inhibitor form uses `EC50^h / (EC50^h + X^h)`).
/// Reference: Hill (1910); parameterisation per Motulsky & Christopoulos (2004).
pub(super) struct LinearDoseResponse {
    pub(super) meta: ModelMeta,
    pub(super) variable_slope: bool,
    pub(super) is_inhibition: bool,
}

impl ParametricModel for LinearDoseResponse {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        let p_len = self.meta.params.len();
        if !c.is_finite() || c < 0.0 || !all_finite_params(params, p_len) {
            return None;
        }
        let bottom = params[0];
        let top = params[1];
        let c50 = params[2];
        let hill = if self.variable_slope { params[3] } else { 1.0 };
        if c50 <= 0.0 {
            return None;
        }
        if c == 0.0 {
            return Some(if self.is_inhibition { top } else { bottom });
        }
        let ratio = (c / c50).powf(hill);
        if ratio.is_nan() {
            return None;
        }
        if ratio.is_infinite() {
            return Some(if self.is_inhibition { bottom } else { top });
        }
        let frac = if self.is_inhibition { 1.0 / (1.0 + ratio) } else { ratio / (1.0 + ratio) };
        let y = bottom + (top - bottom) * frac;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&c) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !c.is_finite() || c < 0.0 || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        let bottom = params[0];
        let top = params[1];
        let c50 = params[2];
        let hill = if self.variable_slope { params[3] } else { 1.0 };
        if c50 <= 0.0 {
            return false;
        }
        if c == 0.0 {
            out[0] = if self.is_inhibition { 0.0 } else { 1.0 };
            out[1] = if self.is_inhibition { 1.0 } else { 0.0 };
            out[2] = 0.0;
            if self.variable_slope {
                out[3] = 0.0;
            }
            return true;
        }
        let ratio = (c / c50).powf(hill);
        if ratio.is_nan() {
            return false;
        }
        if ratio.is_infinite() {
            out[0] = if self.is_inhibition { 1.0 } else { 0.0 };
            out[1] = if self.is_inhibition { 0.0 } else { 1.0 };
            out[2] = 0.0;
            if self.variable_slope {
                out[3] = 0.0;
            }
            return true;
        }
        let frac = if self.is_inhibition { 1.0 / (1.0 + ratio) } else { ratio / (1.0 + ratio) };
        let du_d_ln = if ratio <= 1.0 {
            (ratio / (1.0 + ratio)) / (1.0 + ratio)
        } else {
            let inv = 1.0 / ratio;
            (inv / (1.0 + inv)) / (1.0 + inv)
        };
        let span = top - bottom;
        let sign = if self.is_inhibition { -1.0 } else { 1.0 };
        out[0] = 1.0 - frac;
        out[1] = frac;
        out[2] = span * sign * du_d_ln * (-hill / c50);
        if self.variable_slope {
            out[3] = span * sign * du_d_ln * (c / c50).ln();
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let c50 = estimate_positive_x_midpoint(points, 1e-30);
        if self.variable_slope { vec![ymin, ymax, c50, 1.0] } else { vec![ymin, ymax, c50] }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if self.variable_slope {
            vec![(None, None), (None, None), (Some(1e-30), None), (Some(0.05), Some(20.0))]
        } else {
            vec![(None, None), (None, None), (Some(1e-30), None)]
        }
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() < 3 {
            return out;
        }
        let (bottom, top, c50) = (params[0], params[1], params[2]);
        if c50.is_finite() && c50 > 0.0 {
            let label = if self.is_inhibition { "LogIC50" } else { "LogEC50" };
            push_finite_scalar(&mut out, label, c50.log10());
        }
        if bottom.is_finite() && top.is_finite() {
            push_finite_scalar(&mut out, "Span", top - bottom);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let s = match (self.is_inhibition, self.variable_slope) {
            (false, false) => format!("Y = {bot} + \\frac{{({top} - {bot}) \\cdot X}}{{{} + X}}", ctx.val("EC50", "\\text{EC}_{50}")),
            (false, true) => {
                let h = ctx.val("HillSlope", "\\text{HillSlope}");
                format!("Y = {bot} + \\frac{{({top} - {bot}) \\cdot X^{{{h}}}}}{{{}^{{{h}}} + X^{{{h}}}}}", ctx.pow_base("EC50", "\\text{EC}_{50}"))
            }
            (true, false) => format!("Y = {bot} + \\frac{{{top} - {bot}}}{{1 + X / {}}}", ctx.denom("IC50", "\\text{IC}_{50}")),
            (true, true) => format!(
                "Y = {bot} + \\frac{{{top} - {bot}}}{{1 + (X / {})^{{{}}}}}",
                ctx.denom("IC50", "\\text{IC}_{50}"),
                ctx.val("HillSlope", "\\text{HillSlope}"),
            ),
        };
        Some(s)
    }
}

/// Compute `log10(2^(1/s) - 1)` stably across extreme positive asymmetry exponents `s > 0`.
#[inline]
fn five_pl_log10_asym_term(s: f64) -> Option<f64> {
    if !s.is_finite() || s <= 0.0 {
        return None;
    }
    let val = if (s - 1.0).abs() <= 1e-15 {
        0.0
    } else if s < 0.01 {
        let ln_term = (-core::f64::consts::LN_2 / s).exp();
        core::f64::consts::LOG10_2 / s + (-ln_term).ln_1p() / core::f64::consts::LN_10
    } else if s > 1e100 {
        core::f64::consts::LN_2.log10() - s.log10()
    } else {
        (core::f64::consts::LN_2 / s).exp_m1().log10()
    };
    val.is_finite().then_some(val)
}

/// Five-parameter (asymmetric) logistic parameterized directly in `LogEC50`:
/// `LogXb = LogEC50 + (1 / HillSlope) * log10(2^(1/S) - 1)`,
/// `Y = Bottom + (Top - Bottom) / (1 + 10^((LogXb - X) * HillSlope))^S`; `S = 1` gives the 4PL.
/// Reference: Richards (1959); Gottschalk & Dunn (2005); Liao & Liu (2009).
pub(super) struct RichardsFivePl;

impl ParametricModel for RichardsFivePl {
    impl_static_meta!(
        "log_agonist_vs_response_5pl",
        "Asymmetric (five parameters) log(agonist) vs. response",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "LogEC50", "HillSlope", "S"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 5) {
            return None;
        }
        let (bottom, top, log_ec50, hill, s) = (params[0], params[1], params[2], params[3], params[4]);
        if s <= 0.0 || hill.abs() < 1e-12 {
            return None;
        }
        let log10_term = five_pl_log10_asym_term(s)?;
        let log_xb = log_ec50 + log10_term / hill;
        let u = (log_xb - x0) * hill * core::f64::consts::LN_10;
        if !u.is_finite() {
            return None;
        }
        let ln_denom = if u > 40.0 {
            u
        } else if u < -40.0 {
            u.exp()
        } else {
            u.exp().ln_1p()
        };
        let neg = -s * ln_denom;
        let asym = if neg < -745.0 { 0.0 } else { safe_exp(neg)? };
        let y = bottom + (top - bottom) * asym;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_x_at_ymid(points), 1.0, 1.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (None, None), (Some(1e-4), Some(100.0))]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() < 5 {
            return out;
        }
        let (bottom, top, log_ec50, hill, s) = (params[0], params[1], params[2], params[3], params[4]);
        if let Some(ec50) = safe_pow10(log_ec50) {
            push_finite_scalar(&mut out, "EC50", ec50);
        }
        if log_ec50.is_finite()
            && hill.is_finite()
            && hill.abs() > 1e-12
            && let Some(log10_term) = five_pl_log10_asym_term(s)
        {
            push_finite_scalar(&mut out, "LogXb", log_ec50 + log10_term / hill);
        }
        if bottom.is_finite() && top.is_finite() {
            push_finite_scalar(&mut out, "Span", top - bottom);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let s_val = ctx.val("S", "S");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{(1 + (2^{{1 / {s_val}}} - 1) \\cdot 10^{{({} - X) \\cdot {}}})^{{{s_val}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("LogEC50", "\\log\\text{EC}_{50}"),
            ctx.factor("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Bell-shaped dose-response: a rising and a falling Hill term sharing a `Dip` level,
/// `Y = Dip + (Plateau1 - Dip) * s1 + (Plateau2 - Dip) * (1 - s2)`, `si = 1 / (1 + 10^((X - LogEC50_i) * nHi))`.
/// Reference: built from two Hill (1910) log-logistic terms; no single primary source for this
/// composite.
pub(super) struct BellShapedDoseResponse;

impl ParametricModel for BellShapedDoseResponse {
    impl_static_meta!(
        "bell_shaped_dose_response",
        "Bell-shaped dose-response",
        EquationCategory::DoseResponseStimulation,
        ["Plateau1", "Plateau2", "Dip", "LogEC50_1", "LogEC50_2", "nH1", "nH2"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 7) {
            return None;
        }
        let (p1, p2, dip, l1, l2, n1, n2) = (params[0], params[1], params[2], params[3], params[4], params[5], params[6]);
        let (s1, _) = sigmoid_from_log_x(x0, l1, -n1)?;
        let (s2, _) = sigmoid_from_log_x(x0, l2, -n2)?;
        let y = dip + (p1 - dip) * s1 + (p2 - dip) * (1.0 - s2);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span = (xmax - xmin).max(1.0);
        vec![ymin, ymin, ymax, xmin + 0.3 * span, xmin + 0.7 * span, 1.0, 1.0]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let dip = ctx.val("Dip", "\\text{Dip}");
        Some(format!(
            "Y = {dip} + \\frac{{{} - {dip}}}{{1 + 10^{{(X - {}) \\cdot {}}}}} + \\frac{{{} - {dip}}}{{1 + 10^{{({} - X) \\cdot {}}}}}",
            ctx.val("Plateau1", "\\text{Plateau}_1"),
            ctx.val("LogEC50_1", "\\log\\text{EC}_{50,1}"),
            ctx.factor("nH1", "n_{H1}"),
            ctx.val("Plateau2", "\\text{Plateau}_2"),
            ctx.val("LogEC50_2", "\\log\\text{EC}_{50,2}"),
            ctx.factor("nH2", "n_{H2}"),
        ))
    }
}

/// Biphasic dose-response: weighted sum (`Frac`, `1 - Frac`) of two log-logistic Hill terms with
/// separate `LogEC50` and Hill slopes, each term `1 / (1 + 10^((LogEC50_i - X) * nHi))`,
/// matching the library agonist slope convention (Motulsky & Christopoulos 2004; Hill 1910):
/// positive `nHi` gives a rising curve with `X`, negative `nHi` a falling curve.
/// Reference: built from two Hill (1910) log-logistic terms (two-site analogue); no single
/// primary source for this composite.
pub(super) struct BiphasicDoseResponse;

impl ParametricModel for BiphasicDoseResponse {
    impl_static_meta!(
        "biphasic_dose_response",
        "Biphasic dose-response",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "Frac", "LogEC50_1", "LogEC50_2", "nH1", "nH2"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 7) {
            return None;
        }
        let (bottom, top, frac, l1, l2, n1, n2) = (params[0], params[1], params[2], params[3], params[4], params[5], params[6]);
        let (s1, _) = sigmoid_from_log_x(x0, l1, n1)?;
        let (s2, _) = sigmoid_from_log_x(x0, l2, n2)?;
        let y = bottom + (top - bottom) * (frac * s1 + (1.0 - frac) * s2);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span = (xmax - xmin).max(1.0);
        let slope = if estimate_curve_is_falling(points) { -1.0 } else { 1.0 };
        vec![ymin, ymax, 0.5, xmin + 0.3 * span, xmin + 0.7 * span, slope, slope]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(1.0)), (None, None), (None, None), (None, None), (None, None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let frac = ctx.val("Frac", "\\text{Frac}");
        Some(format!(
            "Y = {bot} + ({top} - {bot}) \\cdot (\\frac{{{frac}}}{{1 + 10^{{({} - X) \\cdot {}}}}} + \\frac{{1 - {frac}}}{{1 + 10^{{({} - X) \\cdot {}}}}})",
            ctx.val("LogEC50_1", "\\log\\text{EC}_{50,1}"),
            ctx.factor("nH1", "n_{H1}"),
            ctx.val("LogEC50_2", "\\log\\text{EC}_{50,2}"),
            ctx.factor("nH2", "n_{H2}"),
        ))
    }
}

/// 4PL reparameterised to fit `LogECF` (the concentration giving `F` % of the span) directly:
/// `LogEC50 = LogECF + log10((100 - F) / F) / HillSlope`.
/// Reference: algebraic reparameterisation of the Hill (1910) log-logistic in the
/// Motulsky & Christopoulos (2004) parameterisation.
pub(super) struct DoseResponseEcF;

impl ParametricModel for DoseResponseEcF {
    impl_static_meta!(
        "log_agonist_vs_response_ecf",
        "ECanything (log(agonist) vs. response)",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "LogECF", "HillSlope", "F"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 5) {
            return None;
        }
        let (bottom, top, log_ecf, hill, f_pct) = (params[0], params[1], params[2], params[3], params[4]);
        if f_pct <= 0.0 || f_pct >= 100.0 || hill.abs() < 1e-12 {
            return None;
        }
        let log_ec50 = log_ecf + ((100.0 - f_pct) / f_pct).log10() / hill;
        let (sig, _) = sigmoid_from_log_x(x0, log_ec50, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_x_at_ymid(points), 1.0, 50.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (None, None), (Some(1e-6), Some(100.0 - 1e-6))]
    }
    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![constant_rule("F", 50.0)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let f = ctx.val("F", "F");
        let f_den = ctx.denom("F", "F");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + \\frac{{100 - {f}}}{{{f_den}}} \\cdot 10^{{({} - X) \\cdot {}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("LogECF", "\\log\\text{EC}_F"),
            ctx.factor("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// 4PL inhibitor curve fitted for the absolute IC50 (concentration at which `Y` equals
/// `(Control0 + Control100) / 2`, i.e. 50 % of the response window defined by the 0 % and 100 %
/// assay controls):
/// `LogIC50 = LogAbsIC50 - log10((Top - Y50) / (Y50 - Bottom)) / HillSlope`,
/// where `Y50 = (Control0 + Control100) / 2`.
/// Reference: absolute vs relative IC50, Sebaugh (2011); curve form per Hill (1910).
pub(super) struct AbsoluteIc50;

impl ParametricModel for AbsoluteIc50 {
    impl_static_meta!(
        "absolute_ic50_4pl",
        "Absolute IC50, four parameter",
        EquationCategory::DoseResponseInhibition,
        ["Bottom", "Top", "LogIC50", "HillSlope", "Control0", "Control100"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 6) {
            return None;
        }
        let (bottom, top, log_abs_ic50, hill, control0, control100) = (params[0], params[1], params[2], params[3], params[4], params[5]);
        let fifty = 0.5 * (control0 + control100);
        if !fifty.is_finite() || top <= fifty || bottom >= fifty || (top - bottom).abs() < 1e-15 || hill.abs() < 1e-12 {
            return None;
        }
        let log_ic50 = log_abs_ic50 - ((top - fifty) / (fifty - bottom)).log10() / hill;
        let (sig, _) = sigmoid_from_log_x(x0, log_ic50, -hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_x_at_ymid(points), 1.0, ymin, ymax]
    }
    fn default_parameter_rules(&self, points: &[DataPoint]) -> Vec<ParameterRule> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![constant_rule("Control0", ymin), constant_rule("Control100", ymax)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let c0 = ctx.val("Control0", "\\text{Control}_0");
        let c100 = ctx.val("Control100", "\\text{Control}_{100}");
        let midpoint = format!("0.5 \\cdot ({c0} + {c100})");
        Some(format!(
            "Y = {bot} + \\frac{{{top} - {bot}}}{{1 + \\frac{{{top} - {midpoint}}}{{{midpoint} - {bot}}} \\cdot 10^{{(X - {}) \\cdot {}}}}}",
            ctx.val("LogIC50", "\\log\\text{IC}_{50}"),
            ctx.factor("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Normalized Hill dose–response on linear concentration `X = [C] >= 0`:
/// - `agonist_vs_response_normalized`: `Y = 100 * X / (EC50 + X)`
/// - `agonist_vs_response_normalized_var`: `Y = 100 / (1 + (EC50 / X)^HillSlope)`
/// - `inhibitor_vs_response_normalized`: `Y = 100 / (1 + X / IC50)`
/// - `inhibitor_vs_response_normalized_var`: `Y = 100 / (1 + (IC50 / X)^HillSlope)` (negative
///   `HillSlope` for descending inhibition).
///
/// Reference: Hill (1910); normalized linear-concentration forms per Motulsky & Christopoulos (2004).
pub(super) struct LinearNormalizedDoseResponse {
    pub(super) meta: ModelMeta,
    pub(super) variable_slope: bool,
    pub(super) is_inhibition: bool,
}

impl ParametricModel for LinearNormalizedDoseResponse {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if !c.is_finite() || c < 0.0 {
            return None;
        }
        let c50 = *params.first()?;
        if !c50.is_finite() || c50 <= 0.0 {
            return None;
        }
        if !self.variable_slope {
            let frac = if c == 0.0 {
                if self.is_inhibition { 1.0 } else { 0.0 }
            } else {
                let r = c / c50;
                if !r.is_finite() {
                    if self.is_inhibition { 0.0 } else { 1.0 }
                } else if self.is_inhibition {
                    1.0 / (1.0 + r)
                } else {
                    r / (1.0 + r)
                }
            };
            let y = 100.0 * frac;
            return y.is_finite().then_some(y);
        }
        let hill = *params.get(1)?;
        let sig = sigmoid_from_conc(c, c50, hill)?;
        let y = 100.0 * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&c) = x.first() else {
            return false;
        };
        if !c.is_finite() || c < 0.0 || params.len() < self.meta.params.len() || out.len() < self.meta.params.len() {
            return false;
        }
        let c50 = params[0];
        if !c50.is_finite() || c50 <= 0.0 {
            return false;
        }
        if !self.variable_slope {
            let denom = c50 + c;
            if denom <= 0.0 || !denom.is_finite() {
                return false;
            }
            let sign = if self.is_inhibition { 1.0 } else { -1.0 };
            out[0] = sign * (100.0 * c) / (denom * denom);
            return out[0].is_finite();
        }
        let hill = params[1];
        if !hill.is_finite() {
            return false;
        }
        if c == 0.0 {
            out[0] = 0.0;
            out[1] = 0.0;
            return true;
        }
        let Some(sig) = sigmoid_from_conc(c, c50, hill) else {
            return false;
        };
        let dsig = sig * (1.0 - sig);
        out[0] = -100.0 * dsig * (hill / c50);
        out[1] = 100.0 * dsig * (c.ln() - c50.ln());
        out[0].is_finite() && out[1].is_finite()
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let c50 = estimate_positive_x_midpoint(points, 1e-30);
        match (self.variable_slope, self.is_inhibition) {
            (false, _) => vec![c50],
            (true, false) => vec![c50, 1.0],
            (true, true) => vec![c50, -1.0],
        }
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if self.variable_slope {
            if self.is_inhibition { vec![(Some(1e-30), None), (None, None)] } else { vec![(Some(1e-30), None), (Some(0.05), Some(20.0))] }
        } else {
            vec![(Some(1e-30), None)]
        }
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if let Some(&c50) = params.first()
            && c50.is_finite()
            && c50 > 0.0
        {
            let label = if self.is_inhibition { "LogIC50" } else { "LogEC50" };
            push_finite_scalar(&mut out, label, c50.log10());
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let s = match (self.is_inhibition, self.variable_slope) {
            (false, false) => format!("Y = \\frac{{100 \\cdot X}}{{{} + X}}", ctx.val("EC50", "\\text{EC}_{50}")),
            (false, true) => {
                format!("Y = \\frac{{100}}{{1 + ({} / X)^{{{}}}}}", ctx.val("EC50", "\\text{EC}_{50}"), ctx.val("HillSlope", "\\text{HillSlope}"))
            }
            (true, false) => format!("Y = \\frac{{100}}{{1 + X / {}}}", ctx.denom("IC50", "\\text{IC}_{50}")),
            (true, true) => {
                format!("Y = \\frac{{100}}{{1 + ({} / X)^{{{}}}}}", ctx.val("IC50", "\\text{IC}_{50}"), ctx.val("HillSlope", "\\text{HillSlope}"))
            }
        };
        Some(s)
    }
}

/// Five-parameter (asymmetric) logistic on linear concentration `X = [C] >= 0`:
/// `Y = Bottom + (Top - Bottom) / [1 + (2^(1/S) - 1) * (EC50 / X)^HillSlope]^S`.
///
/// Reference: Gottschalk & Dunn (2005); Liao & Liu (2009).
pub(super) struct RichardsFivePlConc;

impl ParametricModel for RichardsFivePlConc {
    impl_static_meta!(
        "agonist_vs_response_5pl",
        "Asymmetric (five parameters) [Agonist] vs. response",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "EC50", "HillSlope", "S"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if !c.is_finite() || c < 0.0 || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, ec50, hill, s] = [params[0], params[1], params[2], params[3], params[4]];
        if ec50 <= 0.0 || s <= 0.0 {
            return None;
        }
        if c == 0.0 {
            return Some(if hill > 0.0 {
                bottom
            } else if hill < 0.0 {
                top
            } else {
                0.5 * (bottom + top)
            });
        }
        let ln_factor = if (s - 1.0).abs() <= 1e-15 {
            0.0
        } else if s < 0.01 {
            let ln2_over_s = core::f64::consts::LN_2 / s;
            ln2_over_s + (-(-ln2_over_s).exp()).ln_1p()
        } else {
            (core::f64::consts::LN_2 / s).exp_m1().ln()
        };
        let log_term = ln_factor + hill * (ec50.ln() - c.ln());
        if !log_term.is_finite() {
            return None;
        }
        let ln_denom = if log_term > 40.0 {
            log_term
        } else if log_term < -40.0 {
            log_term.exp()
        } else {
            log_term.exp().ln_1p()
        };
        let neg_s_ln_denom = -s * ln_denom;
        let asym = if neg_s_ln_denom < -745.0 { 0.0 } else { safe_exp(neg_s_ln_denom)? };
        let y = bottom + (top - bottom) * asym;
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 1.0, 1.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (None, None), (Some(1e-4), Some(100.0))]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let (bottom, top, ec50) = (params[0], params[1], params[2]);
            if ec50.is_finite() && ec50 > 0.0 {
                push_finite_scalar(&mut out, "LogEC50", ec50.log10());
            }
            if bottom.is_finite() && top.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let s_val = ctx.val("S", "S");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{(1 + (2^{{1 / {s_val}}} - 1) \\cdot ({} / X)^{{{}}})^{{{s_val}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("EC50", "\\text{EC}_{50}"),
            ctx.val("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Bell-shaped dose–response on linear concentration `X = [C] >= 0`:
/// `Y = Dip + (Plateau1 - Dip) * s1 + (Plateau2 - Dip) * (1 - s2)`,
/// `s_i = 1 / (1 + (X / EC50_i)^nHi)`.
///
/// Reference: two Hill (1910) concentration–response terms per Motulsky & Christopoulos (2004).
pub(super) struct BellShapedDoseResponseConc;

impl ParametricModel for BellShapedDoseResponseConc {
    impl_static_meta!(
        "bell_shaped_dose_response_conc",
        "Bell-shaped dose-response ([Agonist])",
        EquationCategory::DoseResponseStimulation,
        ["Plateau1", "Plateau2", "Dip", "EC50_1", "EC50_2", "nH1", "nH2"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [p1, p2, dip, c1, c2, n1, n2] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        let s1 = sigmoid_from_conc(c, c1, -n1)?;
        let s2 = sigmoid_from_conc(c, c2, -n2)?;
        let y = dip + (p1 - dip) * s1 + (p2 - dip) * (1.0 - s2);
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (x_lo, x_hi) = positive_x_range(points);
        let ln_lo = x_lo.ln();
        let ln_hi = x_hi.ln();
        let c1 = (0.7 * ln_lo + 0.3 * ln_hi).exp().max(1e-30);
        let c2 = (0.3 * ln_lo + 0.7 * ln_hi).exp().max(c1 * 2.0);
        vec![ymin, ymin, ymax, c1, c2, 1.0, 1.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (Some(1e-30), None), (Some(1e-30), None), (None, None), (None, None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50_1", params[3].log10());
            }
            if params[4].is_finite() && params[4] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50_2", params[4].log10());
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let dip = ctx.val("Dip", "\\text{Dip}");
        Some(format!(
            "Y = {dip} + \\frac{{{} - {dip}}}{{1 + (X / {})^{{{}}}}} + \\frac{{{} - {dip}}}{{1 + ({} / X)^{{{}}}}}",
            ctx.val("Plateau1", "\\text{Plateau}_1"),
            ctx.denom("EC50_1", "\\text{EC}_{50,1}"),
            ctx.val("nH1", "n_{H1}"),
            ctx.val("Plateau2", "\\text{Plateau}_2"),
            ctx.val("EC50_2", "\\text{EC}_{50,2}"),
            ctx.val("nH2", "n_{H2}"),
        ))
    }
}

/// Biphasic dose–response on linear concentration `X = [C] >= 0`:
/// `Y = Bottom + (Top - Bottom) * [Frac / (1 + (EC50_1 / X)^nH1) + (1 - Frac) / (1 + (EC50_2 / X)^nH2)]`.
///
/// Reference: two-component Hill (1910) concentration–response per Motulsky & Christopoulos (2004).
pub(super) struct BiphasicDoseResponseConc;

impl ParametricModel for BiphasicDoseResponseConc {
    impl_static_meta!(
        "biphasic_dose_response_conc",
        "Biphasic dose-response ([Agonist])",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "Frac", "EC50_1", "EC50_2", "nH1", "nH2"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, frac, c1, c2, n1, n2] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        let s1 = sigmoid_from_conc(c, c1, n1)?;
        let s2 = sigmoid_from_conc(c, c2, n2)?;
        let y = bottom + (top - bottom) * (frac * s1 + (1.0 - frac) * s2);
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (x_lo, x_hi) = positive_x_range(points);
        let ln_lo = x_lo.ln();
        let ln_hi = x_hi.ln();
        let c1 = (0.7 * ln_lo + 0.3 * ln_hi).exp().max(1e-30);
        let c2 = (0.3 * ln_lo + 0.7 * ln_hi).exp().max(c1 * 2.0);
        let slope = if estimate_curve_is_falling(points) { -1.0 } else { 1.0 };
        vec![ymin, ymax, 0.5, c1, c2, slope, slope]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(1.0)), (Some(1e-30), None), (Some(1e-30), None), (None, None), (None, None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50_1", params[3].log10());
            }
            if params[4].is_finite() && params[4] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50_2", params[4].log10());
            }
            if params[0].is_finite() && params[1].is_finite() {
                push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let frac = ctx.val("Frac", "\\text{Frac}");
        Some(format!(
            "Y = {bot} + ({top} - {bot}) \\cdot (\\frac{{{frac}}}{{1 + ({} / X)^{{{}}}}} + \\frac{{1 - {frac}}}{{1 + ({} / X)^{{{}}}}})",
            ctx.val("EC50_1", "\\text{EC}_{50,1}"),
            ctx.val("nH1", "n_{H1}"),
            ctx.val("EC50_2", "\\text{EC}_{50,2}"),
            ctx.val("nH2", "n_{H2}"),
        ))
    }
}

/// 4PL reparameterised to fit `ECF` on linear concentration `X = [C] >= 0`:
/// `EC50 = ECF * ((100 - F) / F)^(1 / HillSlope)`,
/// `Y = Bottom + (Top - Bottom) / (1 + (EC50 / X)^HillSlope)`.
///
/// Reference: algebraic reparameterisation of Hill (1910) per Motulsky & Christopoulos (2004).
pub(super) struct DoseResponseEcFConc;

impl ParametricModel for DoseResponseEcFConc {
    impl_static_meta!(
        "agonist_vs_response_ecf",
        "ECanything ([Agonist] vs. response)",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "ECF", "HillSlope", "F"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, ecf, hill, f_pct] = [params[0], params[1], params[2], params[3], params[4]];
        if ecf <= 0.0 || f_pct <= 0.0 || f_pct >= 100.0 || hill.abs() < 1e-12 {
            return None;
        }
        let ec50 = ecf * ((100.0 - f_pct) / f_pct).powf(1.0 / hill);
        if !ec50.is_finite() || ec50 <= 0.0 {
            return None;
        }
        let sig = sigmoid_from_conc(c, ec50, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 1.0, 50.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (None, None), (Some(1e-6), Some(100.0 - 1e-6))]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![constant_rule("F", 50.0)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let [bottom, top, ecf, hill, f_pct] = [params[0], params[1], params[2], params[3], params[4]];
            if ecf.is_finite() && ecf > 0.0 {
                push_finite_scalar(&mut out, "LogECF", ecf.log10());
                if f_pct > 0.0 && f_pct < 100.0 && hill.abs() > 1e-12 {
                    let ec50 = ecf * ((100.0 - f_pct) / f_pct).powf(1.0 / hill);
                    if ec50 > 0.0 {
                        push_finite_scalar(&mut out, "EC50", ec50);
                    }
                }
            }
            if bottom.is_finite() && top.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let f = ctx.val("F", "F");
        let f_den = ctx.denom("F", "F");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + \\frac{{100 - {f}}}{{{f_den}}} \\cdot ({} / X)^{{{}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("ECF", "\\text{EC}_F"),
            ctx.val("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// 4PL inhibitor curve on linear concentration `X = [C] >= 0` fitted for the absolute IC50
/// (concentration where `Y = (Control0 + Control100) / 2`):
/// `IC50_rel = IC50 * ((Y50 - Bottom) / (Top - Y50))^(1 / HillSlope)`,
/// `Y = Bottom + (Top - Bottom) / (1 + (X / IC50_rel)^HillSlope)`.
///
/// Reference: Sebaugh (2011); Hill (1910).
pub(super) struct AbsoluteIc50Conc;

impl ParametricModel for AbsoluteIc50Conc {
    impl_static_meta!(
        "absolute_ic50_4pl_conc",
        "Absolute IC50, four parameter ([Inhibitor])",
        EquationCategory::DoseResponseInhibition,
        ["Bottom", "Top", "IC50", "HillSlope", "Control0", "Control100"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 6 || !params[..6].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, abs_ic50, hill, control0, control100] = [params[0], params[1], params[2], params[3], params[4], params[5]];
        let fifty = 0.5 * (control0 + control100);
        if abs_ic50 <= 0.0 || !fifty.is_finite() || top <= fifty || bottom >= fifty || (top - bottom).abs() < 1e-15 || hill.abs() < 1e-12 {
            return None;
        }
        let rel_ic50 = abs_ic50 * ((fifty - bottom) / (top - fifty)).powf(1.0 / hill);
        if !rel_ic50.is_finite() || rel_ic50 <= 0.0 {
            return None;
        }
        let sig = sigmoid_from_conc(c, rel_ic50, -hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 1.0, ymin, ymax]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (Some(0.05), Some(20.0)), (None, None), (None, None)]
    }

    fn default_parameter_rules(&self, points: &[DataPoint]) -> Vec<ParameterRule> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![constant_rule("Control0", ymin), constant_rule("Control100", ymax)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 6 {
            let [bottom, top, abs_ic50, hill, control0, control100] = [params[0], params[1], params[2], params[3], params[4], params[5]];
            if abs_ic50.is_finite() && abs_ic50 > 0.0 {
                push_finite_scalar(&mut out, "LogIC50", abs_ic50.log10());
                let fifty = 0.5 * (control0 + control100);
                if fifty.is_finite() && top > fifty && bottom < fifty && hill.abs() > 1e-12 {
                    let rel = abs_ic50 * ((fifty - bottom) / (top - fifty)).powf(1.0 / hill);
                    if rel > 0.0 {
                        push_finite_scalar(&mut out, "RelativeIC50", rel);
                    }
                }
            }
            if bottom.is_finite() && top.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        let top = ctx.val("Top", "\\text{Top}");
        let c0 = ctx.val("Control0", "\\text{Control}_0");
        let c100 = ctx.val("Control100", "\\text{Control}_{100}");
        let midpoint = format!("0.5 \\cdot ({c0} + {c100})");
        Some(format!(
            "Y = {bot} + \\frac{{{top} - {bot}}}{{1 + \\frac{{{top} - {midpoint}}}{{{midpoint} - {bot}}} \\cdot (X / {})^{{{}}}}}",
            ctx.denom("IC50", "\\text{IC}_{50}"),
            ctx.val("HillSlope", "\\text{HillSlope}"),
        ))
    }
}
