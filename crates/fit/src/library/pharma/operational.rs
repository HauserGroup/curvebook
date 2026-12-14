//! Schild competitive antagonism, EC50-shift, allosteric shift, and Black–Leff operational models.
//!
//! Full references live in the parent [`super`] module header; primary sources include Gaddum
//! (1937), Arunlakshana & Schild (1959), Black & Leff (1983), Black et al. (1985), Ehlert (1988),
//! Lew & Angus (1995), Christopoulos & Kenakin (2002), Motulsky & Christopoulos (2004), and
//! Colquhoun (2007).

use super::binding::split_total_and_ns_datasets;
use super::{estimate_positive_x_midpoint, safe_pow10, shared_global_rule, sigmoid_from_conc, sigmoid_from_log_x};
use crate::library::{ModelMeta, ParametricModel, all_finite_params, data_y_min_max, estimate_x_at_ymid, push_finite_scalar};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};
use curvebook_doc::ParameterRule;
use curvebook_math::SafeClamp;

/// Agonist 4PL whose EC50 is shifted by a competitive antagonist at `AntagConc`:
/// `LogEC50' = LogEC50 + log10(1 + (AntagConc * 10^pA2)^SchildSlope)`.
/// Reference: Schild equation, Arunlakshana & Schild (1959); global nonlinear-regression form
/// per Lew & Angus (1995). `pA2` is `-log10` of the antagonist concentration giving a dose ratio
/// of 2; it equals `pKB` only when `SchildSlope = 1`.
pub(super) struct GaddumSchild;

impl ParametricModel for GaddumSchild {
    impl_static_meta!(
        "ec50_shift_gaddum_schild",
        "Gaddum/Schild EC50 shift",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "LogEC50", "HillSlope", "pA2", "SchildSlope", "AntagConc"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 7) {
            return None;
        }
        let (bottom, top, log_ec50, hill, pa2, schild_slope, antag) = (params[0], params[1], params[2], params[3], params[4], params[5], params[6]);
        if antag < 0.0 {
            return None;
        }
        let log_dr = if antag > 0.0 {
            let dr = 1.0 + (antag * safe_pow10(pa2)?).powf(schild_slope);
            if !dr.is_finite() || dr <= 0.0 {
                return None;
            }
            dr.log10()
        } else {
            0.0
        };
        let (sig, _) = sigmoid_from_log_x(x0, log_ec50 + log_dr, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_x_at_ymid(points), 1.0, 7.0, 1.0, 0.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (None, None), (None, None), (Some(1e-4), None), (Some(0.0), None)]
    }
    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule("LogEC50"),
            shared_global_rule("HillSlope"),
            shared_global_rule("pA2"),
            shared_global_rule("SchildSlope"),
        ]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + 10^{{({} + \\log(1 + ({} \\cdot 10^{{{}}})^{{{}}}) - X) \\cdot {}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("LogEC50", "\\log\\text{EC}_{50}"),
            ctx.val("AntagConc", "\\text{AntagConc}"),
            ctx.val("pA2", "\\text{pA}_2"),
            ctx.val("SchildSlope", "\\text{SchildSlope}"),
            ctx.factor("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Agonist 4PL whose EC50 is shifted by an allosteric modulator parameterized in `LogKB` and
/// `Logalpha`: `LogEC50' = LogEC50 + log10((1 + ModConc / 10^LogKB) / (1 + 10^Logalpha * ModConc / 10^LogKB))`.
/// Reference: allosteric ternary complex model, Ehlert (1988); Christopoulos & Kenakin (2002).
pub(super) struct AllostericEc50Shift;

impl ParametricModel for AllostericEc50Shift {
    impl_static_meta!(
        "allosteric_ec50_shift",
        "Allosteric EC50 shift",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "LogEC50", "HillSlope", "LogKB", "Logalpha", "ModConc"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 7) {
            return None;
        }
        let (bottom, top, log_ec50, hill, log_kb, log_alpha, mod_conc) =
            (params[0], params[1], params[2], params[3], params[4], params[5], params[6]);
        if mod_conc < 0.0 {
            return None;
        }
        let shifted = if mod_conc == 0.0 {
            log_ec50
        } else {
            let kb = safe_pow10(log_kb)?;
            let alpha = safe_pow10(log_alpha)?;
            if kb <= 0.0 || alpha <= 0.0 {
                return None;
            }
            let ratio = (1.0 + mod_conc / kb) / (1.0 + alpha * mod_conc / kb);
            if !ratio.is_finite() || ratio <= 0.0 {
                return None;
            }
            log_ec50 + ratio.log10()
        };
        let (sig, _) = sigmoid_from_log_x(x0, shifted, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_x_at_ymid(points), 1.0, -6.0, -0.5, 0.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (None, None), (None, None), (None, None), (Some(0.0), None)]
    }
    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule("LogEC50"),
            shared_global_rule("HillSlope"),
            shared_global_rule("LogKB"),
            shared_global_rule("Logalpha"),
        ]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 6 {
            if let Some(ec50) = safe_pow10(params[2]) {
                push_finite_scalar(&mut out, "EC50", ec50);
            }
            if let Some(kb) = safe_pow10(params[4]) {
                push_finite_scalar(&mut out, "KB", kb);
            }
            if let Some(alpha) = safe_pow10(params[5]) {
                push_finite_scalar(&mut out, "alpha", alpha);
            }
            if params[0].is_finite() && params[1].is_finite() {
                push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let mod_c = ctx.val("ModConc", "\\text{ModConc}");
        let log_kb = ctx.val("LogKB", "\\log K_B");
        let log_alpha = ctx.val("Logalpha", "\\log\\alpha");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + 10^{{({} + \\log(\\frac{{1 + {mod_c} / 10^{{{log_kb}}}}}{{1 + 10^{{{log_alpha}}} \\cdot {mod_c} / 10^{{{log_kb}}}}}) - X) \\cdot {}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("LogEC50", "\\log\\text{EC}_{50}"),
            ctx.factor("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Black–Leff operational model of partial agonism (`X = log10[A]`):
/// - Dataset 0 (`<A>`, full agonist reference): `Y = Basal + (EffectMax - Basal) / (1 + 10^((LogEC50 - X) * n))`
/// - Datasets `>= 1` (`<~A>`, partial agonists): `Y = Basal + (EffectMax - Basal) / (1 + ((10^LogKA + 10^X) / (10^(LogTau + X)))^n)`.
///
/// Shares `Basal`, `EffectMax`, and transducer slope `n` globally by default while omitting unused
/// `<A>` / `<~A>` local slots via [`ParametricModel::param_used_in_dataset`].
/// Reference: Black & Leff (1983); Black, Leff, Shankley & Wood (1985); Motulsky & Christopoulos (2004).
pub(super) struct OperationalAgonism;

impl ParametricModel for OperationalAgonism {
    impl_static_meta!(
        "operational_model_agonist",
        "Black–Leff operational model, partial agonist",
        EquationCategory::DoseResponseStimulation,
        ["Basal", "EffectMax", "LogEC50", "LogKA", "LogTau", "n"]
    );
    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 6 || !params[..6].iter().all(|p| p.is_finite()) {
            return None;
        }
        let (basal, emax, n) = (params[0], params[1], params[5]);
        if n <= 0.0 {
            return None;
        }
        if dataset_index == 0 {
            let log_ec50 = params[2];
            if !log_ec50.is_finite() {
                return None;
            }
            let (sig, _) = sigmoid_from_log_x(x0, log_ec50, n)?;
            let y = basal + (emax - basal) * sig;
            y.is_finite().then_some(y)
        } else {
            let (log_ka, log_tau) = (params[3], params[4]);
            if !log_ka.is_finite() || !log_tau.is_finite() {
                return None;
            }
            let a = safe_pow10(x0)?;
            let ka = safe_pow10(log_ka)?;
            let tau = safe_pow10(log_tau)?;
            eval_operational_response(a, basal, emax, ka, tau, n)
        }
    }
    fn grad(&self, x: &[f64], params: &[f64], dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 6 || out.len() < 6 || !params[..6].iter().all(|p| p.is_finite()) {
            return false;
        }
        let (basal, emax, n) = (params[0], params[1], params[5]);
        if n <= 0.0 {
            return false;
        }
        if dataset_index == 0 {
            let log_ec50 = params[2];
            if !log_ec50.is_finite() {
                return false;
            }
            let Some((sig, p)) = sigmoid_from_log_x(x0, log_ec50, n) else {
                return false;
            };
            let sig_deriv = if p.is_infinite() {
                0.0
            } else if p <= 1.0 {
                (p / (1.0 + p)) / (1.0 + p)
            } else {
                let inv = 1.0 / p;
                (inv / (1.0 + inv)) / (1.0 + inv)
            };
            let span = emax - basal;
            let common = -span * sig_deriv * core::f64::consts::LN_10;
            out[0] = 1.0 - sig;
            out[1] = sig;
            out[2] = common * n;
            out[3] = 0.0;
            out[4] = 0.0;
            out[5] = common * (log_ec50 - x0);
            out[..6].iter().all(|v| v.is_finite())
        } else {
            let (log_ka, log_tau) = (params[3], params[4]);
            if !log_ka.is_finite() || !log_tau.is_finite() {
                return false;
            }
            let (Some(a), Some(ka), Some(tau)) = (safe_pow10(x0), safe_pow10(log_ka), safe_pow10(log_tau)) else {
                return false;
            };
            let mut g5 = [0.0_f64; 5];
            if !grad_operational_response(a, [basal, emax, ka, tau, n], true, &mut g5) {
                return false;
            }
            out[0] = g5[0];
            out[1] = g5[1];
            out[2] = 0.0;
            out[3] = g5[2];
            out[4] = g5[3];
            out[5] = g5[4];
            out[..6].iter().all(|v| v.is_finite())
        }
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let mid = estimate_x_at_ymid(points);
        vec![ymin, ymax, mid, mid + 1.0, 0.3, 1.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (None, None), (None, None), (Some(1e-4), None)]
    }
    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![shared_global_rule("Basal"), shared_global_rule("EffectMax"), shared_global_rule("n")]
    }
    fn param_used_in_dataset(&self, param_idx: usize, dataset_index: usize) -> bool {
        match param_idx {
            2 => dataset_index == 0,
            3 | 4 => dataset_index > 0,
            _ => true,
        }
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        self.derived_transforms_for_dataset(params, 1)
    }
    fn derived_transforms_for_dataset(&self, params: &[f64], dataset_index: usize) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() < 6 {
            return out;
        }
        if dataset_index == 0 {
            if let Some(ec50) = safe_pow10(params[2]) {
                push_finite_scalar(&mut out, "EC50", ec50);
            }
        } else {
            if let Some(ka) = safe_pow10(params[3]) {
                push_finite_scalar(&mut out, "KA", ka);
            }
            if let Some(tau) = safe_pow10(params[4]) {
                push_finite_scalar(&mut out, "Tau", tau);
            }
        }
        if params[0].is_finite() && params[1].is_finite() {
            push_finite_scalar(&mut out, "Span", params[1] - params[0]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let basal = ctx.val("Basal", "\\text{Basal}");
        let emax = ctx.val("EffectMax", "\\text{Effect}_{\\max}");
        let log_ec50 = ctx.val("LogEC50", "\\log\\text{EC}_{50}");
        let log_ka = ctx.val("LogKA", "\\log K_A");
        let log_tau = ctx.val("LogTau", "\\log\\tau");
        let n = ctx.val("n", "n");
        Some(format!(
            "Y_{{\\text{{full}}}} = {basal} + \\frac{{{emax} - {basal}}}{{1 + 10^{{({log_ec50} - X) \\cdot {n}}}}}, \\quad Y_{{\\text{{partial}}}} = {basal} + \\frac{{{emax} - {basal}}}{{1 + (\\frac{{10^{{{log_ka}}} + 10^{{X}}}}{{10^{{{log_tau} + X}}}})^{{{n}}}}}"
        ))
    }
}

/// Agonist 4PL on linear concentration `X = [C] >= 0` whose EC50 is shifted by a competitive
/// antagonist at `AntagConc`:
/// `EC50' = EC50 * (1 + (AntagConc * 10^pA2)^SchildSlope)`.
///
/// Reference: Arunlakshana & Schild (1959); Lew & Angus (1995).
pub(super) struct GaddumSchildConc;

impl ParametricModel for GaddumSchildConc {
    impl_static_meta!(
        "ec50_shift_gaddum_schild_conc",
        "Gaddum/Schild EC50 shift ([Agonist])",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "EC50", "HillSlope", "pA2", "SchildSlope", "AntagConc"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, ec50, hill, pa2, schild_slope, antag] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        if ec50 <= 0.0 || antag < 0.0 {
            return None;
        }
        let dr = if antag > 0.0 { 1.0 + (antag * safe_pow10(pa2)?).powf(schild_slope) } else { 1.0 };
        if !dr.is_finite() || dr <= 0.0 {
            return None;
        }
        let shifted = ec50 * dr;
        let sig = sigmoid_from_conc(c, shifted, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&c) = x.first() else {
            return false;
        };
        if !c.is_finite() || c < 0.0 || params.len() < 7 || out.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bottom, top, ec50, hill, pa2, schild_slope, antag] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        if ec50 <= 0.0 || antag < 0.0 {
            return false;
        }
        let (dr, p, u) = if antag > 0.0 {
            let Some(p10) = safe_pow10(pa2) else {
                return false;
            };
            let u = antag * p10;
            let p = u.powf(schild_slope);
            (1.0 + p, p, u)
        } else {
            (1.0, 0.0, 0.0)
        };
        if !dr.is_finite() || dr <= 0.0 {
            return false;
        }
        let shifted = ec50 * dr;
        let Some(sig) = sigmoid_from_conc(c, shifted, hill) else {
            return false;
        };
        let dsig = sig * (1.0 - sig);
        let span = top - bottom;
        out[0] = 1.0 - sig;
        out[1] = sig;
        if c == 0.0 {
            out[2..7].fill(0.0);
            return true;
        }
        let d_ln_ceff = -span * dsig * hill;
        out[2] = d_ln_ceff / ec50;
        out[3] = span * dsig * (c.ln() - shifted.ln());
        if antag > 0.0 && u > 0.0 {
            out[4] = d_ln_ceff * (p * schild_slope * core::f64::consts::LN_10 / dr);
            out[5] = d_ln_ceff * (p * u.ln() / dr);
            out[6] = d_ln_ceff * (p * schild_slope / (dr * antag));
        } else if (schild_slope - 1.0).abs() <= 1e-15 {
            let Some(p10) = safe_pow10(pa2) else {
                return false;
            };
            out[4] = 0.0;
            out[5] = 0.0;
            out[6] = d_ln_ceff * p10;
        } else if schild_slope > 1.0 {
            out[4] = 0.0;
            out[5] = 0.0;
            out[6] = 0.0;
        } else {
            return false;
        }
        out[..7].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 1.0, 7.0, 1.0, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (None, None), (None, None), (Some(1e-4), None), (Some(0.0), None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule("EC50"),
            shared_global_rule("HillSlope"),
            shared_global_rule("pA2"),
            shared_global_rule("SchildSlope"),
        ]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50", params[2].log10());
            }
            if params[0].is_finite() && params[1].is_finite() {
                push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + ({} \\cdot (1 + ({} \\cdot 10^{{{}}})^{{{}}}) / X)^{{{}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("EC50", "\\text{EC}_{50}"),
            ctx.val("AntagConc", "\\text{AntagConc}"),
            ctx.val("pA2", "\\text{pA}_2"),
            ctx.val("SchildSlope", "\\text{SchildSlope}"),
            ctx.val("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

/// Competitive Gaddum/Schild EC50 shift with `SchildSlope = 1` so `pA2 = pKB = -log10(KB)`:
/// - `ec50_shift_gaddum_schild_unity_log`: `LogEC50_d = LogEC50 + log10(1 + AntagConc * 10^pKB)`
/// - `ec50_shift_gaddum_schild_unity_conc`: `EC50_d = EC50 * (1 + AntagConc * 10^pKB)`
///
/// Derived `KB = 10^(-pKB)` reverses lower/upper confidence-limit ordering (see [`kb_ci_from_pkb_ci`]).
/// Reference: Gaddum (1937); Arunlakshana & Schild (1959); Colquhoun (2007).
pub(super) struct GaddumSchildUnity {
    pub(super) meta: ModelMeta,
    pub(super) log_x: bool,
}

impl ParametricModel for GaddumSchildUnity {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if params.len() < 6 || !params[..6].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, c50_or_log, hill, pkb, antag] = [params[0], params[1], params[2], params[3], params[4], params[5]];
        if antag < 0.0 {
            return None;
        }
        let dr = if antag > 0.0 { 1.0 + antag * safe_pow10(pkb)? } else { 1.0 };
        if !dr.is_finite() || dr <= 0.0 {
            return None;
        }
        let sig = if self.log_x {
            let shifted = c50_or_log + dr.log10();
            let (s, _) = sigmoid_from_log_x(x0, shifted, hill)?;
            s
        } else {
            if c50_or_log <= 0.0 {
                return None;
            }
            sigmoid_from_conc(x0, c50_or_log * dr, hill)?
        };
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 6 || out.len() < 6 || !params[..6].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bottom, top, c50_or_log, hill, pkb, antag] = [params[0], params[1], params[2], params[3], params[4], params[5]];
        if antag < 0.0 {
            return false;
        }
        let Some(p10) = safe_pow10(pkb) else {
            return false;
        };
        let p = antag * p10;
        let dr = 1.0 + p;
        if !dr.is_finite() || dr <= 0.0 {
            return false;
        }
        let span = top - bottom;
        if self.log_x {
            let shifted = c50_or_log + dr.log10();
            let Some((sig, _)) = sigmoid_from_log_x(x0, shifted, hill) else {
                return false;
            };
            let dsig = sig * (1.0 - sig);
            let d_log_ceff = -span * dsig * hill * core::f64::consts::LN_10;
            out[0] = 1.0 - sig;
            out[1] = sig;
            out[2] = d_log_ceff;
            out[3] = span * dsig * core::f64::consts::LN_10 * (x0 - shifted);
            out[4] = d_log_ceff * (p / dr);
            out[5] = d_log_ceff * (p10 / (dr * core::f64::consts::LN_10));
        } else {
            if x0 < 0.0 || c50_or_log <= 0.0 {
                return false;
            }
            let shifted = c50_or_log * dr;
            let Some(sig) = sigmoid_from_conc(x0, shifted, hill) else {
                return false;
            };
            let dsig = sig * (1.0 - sig);
            out[0] = 1.0 - sig;
            out[1] = sig;
            if x0 == 0.0 {
                out[2..6].fill(0.0);
                return true;
            }
            let d_ln_ceff = -span * dsig * hill;
            out[2] = d_ln_ceff / c50_or_log;
            out[3] = span * dsig * (x0.ln() - shifted.ln());
            out[4] = d_ln_ceff * (p * core::f64::consts::LN_10 / dr);
            out[5] = d_ln_ceff * (p10 / dr);
        }
        out[..6].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let mid = if self.log_x { estimate_x_at_ymid(points) } else { estimate_positive_x_midpoint(points, 1e-30) };
        vec![ymin, ymax, mid, 1.0, 7.0, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        let c50_bound = if self.log_x { (None, None) } else { (Some(1e-30), None) };
        vec![(None, None), (None, None), c50_bound, (None, None), (None, None), (Some(0.0), None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        let mid_name = if self.log_x { "LogEC50" } else { "EC50" };
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule(mid_name),
            shared_global_rule("HillSlope"),
            shared_global_rule("pKB"),
        ]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let [bottom, top, c50_or_log, _, pkb] = [params[0], params[1], params[2], params[3], params[4]];
            if self.log_x {
                if let Some(ec50) = safe_pow10(c50_or_log) {
                    push_finite_scalar(&mut out, "EC50", ec50);
                }
            } else if c50_or_log.is_finite() && c50_or_log > 0.0 {
                push_finite_scalar(&mut out, "LogEC50", c50_or_log.log10());
            }
            if let Some(kb) = safe_pow10(-pkb) {
                push_finite_scalar(&mut out, "KB", kb);
            }
            if bottom.is_finite() && top.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        if self.log_x {
            Some(format!(
                "Y = {} + \\frac{{{} - {}}}{{1 + 10^{{({} + \\log(1 + {} \\cdot 10^{{{}}}) - X) \\cdot {}}}}}",
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("Top", "\\text{Top}"),
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("LogEC50", "\\log\\text{EC}_{50}"),
                ctx.val("AntagConc", "\\text{AntagConc}"),
                ctx.val("pKB", "\\text{pK}_B"),
                ctx.factor("HillSlope", "\\text{HillSlope}"),
            ))
        } else {
            Some(format!(
                "Y = {} + \\frac{{{} - {}}}{{1 + ({} \\cdot (1 + {} \\cdot 10^{{{}}}) / X)^{{{}}}}}",
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("Top", "\\text{Top}"),
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("EC50", "\\text{EC}_{50}"),
                ctx.val("AntagConc", "\\text{AntagConc}"),
                ctx.val("pKB", "\\text{pK}_B"),
                ctx.val("HillSlope", "\\text{HillSlope}"),
            ))
        }
    }
}

/// Parallel dose–response potency fold-shift (`dataset 0` = Control, `dataset >= 1` = Shifted):
/// - `ec50_shift_ratio_log`: `LogEC50' = LogEC50Control + log10(EC50Ratio)` for `dataset >= 1`
/// - `ec50_shift_ratio_conc`: `EC50' = EC50Control * EC50Ratio` for `dataset >= 1`
///
/// Shares `Bottom`, `Top`, `HillSlope`, `LogEC50Control`/`EC50Control`, and `EC50Ratio` globally
/// by default, enabling a direct 1-df test against `EC50Ratio = 1`.
/// Reference: Hill (1910); parallel potency-ratio global regression per Motulsky & Christopoulos (2004).
pub(super) struct Ec50ShiftRatio {
    pub(super) meta: ModelMeta,
    pub(super) log_x: bool,
}

impl ParametricModel for Ec50ShiftRatio {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, ctrl, hill, ratio] = [params[0], params[1], params[2], params[3], params[4]];
        if ratio <= 0.0 {
            return None;
        }
        let sig = if self.log_x {
            let log_c50 = if dataset_index == 0 { ctrl } else { ctrl + ratio.log10() };
            let (s, _) = sigmoid_from_log_x(x0, log_c50, hill)?;
            s
        } else {
            if ctrl <= 0.0 {
                return None;
            }
            let c50 = if dataset_index == 0 { ctrl } else { ctrl * ratio };
            sigmoid_from_conc(x0, c50, hill)?
        };
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 5 || out.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bottom, top, ctrl, hill, ratio] = [params[0], params[1], params[2], params[3], params[4]];
        if ratio <= 0.0 {
            return false;
        }
        let span = top - bottom;
        if self.log_x {
            let log_c50 = if dataset_index == 0 { ctrl } else { ctrl + ratio.log10() };
            let Some((sig, _)) = sigmoid_from_log_x(x0, log_c50, hill) else {
                return false;
            };
            let dsig = sig * (1.0 - sig);
            let d_log_c50 = -span * dsig * hill * core::f64::consts::LN_10;
            out[0] = 1.0 - sig;
            out[1] = sig;
            out[2] = d_log_c50;
            out[3] = span * dsig * core::f64::consts::LN_10 * (x0 - log_c50);
            out[4] = if dataset_index == 0 { 0.0 } else { -span * dsig * hill / ratio };
        } else {
            if x0 < 0.0 || ctrl <= 0.0 {
                return false;
            }
            let c50 = if dataset_index == 0 { ctrl } else { ctrl * ratio };
            let Some(sig) = sigmoid_from_conc(x0, c50, hill) else {
                return false;
            };
            let dsig = sig * (1.0 - sig);
            out[0] = 1.0 - sig;
            out[1] = sig;
            if x0 == 0.0 {
                out[2..5].fill(0.0);
                return true;
            }
            let d_ln_c50 = -span * dsig * hill;
            out[2] = d_ln_c50 / ctrl;
            out[3] = span * dsig * (x0.ln() - c50.ln());
            out[4] = if dataset_index == 0 { 0.0 } else { d_ln_c50 / ratio };
        }
        out[..5].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ds0, ds1) = split_total_and_ns_datasets(points);
        let primary = if ds0.is_empty() { points } else { &ds0 };
        let (ymin, ymax) = data_y_min_max(points);
        if self.log_x {
            let ctrl = estimate_x_at_ymid(primary);
            let ratio = if ds1.is_empty() {
                1.0
            } else {
                let shifted = estimate_x_at_ymid(&ds1);
                safe_pow10((shifted - ctrl).clamp_or_lo(-6.0, 6.0)).unwrap_or(1.0)
            };
            vec![ymin, ymax, ctrl, 1.0, ratio]
        } else {
            let ctrl = estimate_positive_x_midpoint(primary, 1e-30);
            let ratio = if ds1.is_empty() {
                1.0
            } else {
                let shifted = estimate_positive_x_midpoint(&ds1, 1e-30);
                (shifted / ctrl).clamp_or_lo(1e-6, 1e6)
            };
            vec![ymin, ymax, ctrl, 1.0, ratio]
        }
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        let ctrl_bound = if self.log_x { (None, None) } else { (Some(1e-30), None) };
        vec![(None, None), (None, None), ctrl_bound, (None, None), (Some(1e-12), None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        let ctrl_name = if self.log_x { "LogEC50Control" } else { "EC50Control" };
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule(ctrl_name),
            shared_global_rule("HillSlope"),
            shared_global_rule("EC50Ratio"),
        ]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            let [bottom, top, ctrl, _, ratio] = [params[0], params[1], params[2], params[3], params[4]];
            if self.log_x {
                if let Some(ec50) = safe_pow10(ctrl) {
                    push_finite_scalar(&mut out, "EC50Control", ec50);
                }
            } else if ctrl.is_finite() && ctrl > 0.0 {
                push_finite_scalar(&mut out, "LogEC50Control", ctrl.log10());
            }
            if ratio.is_finite() && ratio > 0.0 {
                push_finite_scalar(&mut out, "LogEC50Ratio", ratio.log10());
            }
            if bottom.is_finite() && top.is_finite() {
                push_finite_scalar(&mut out, "Span", top - bottom);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        if self.log_x {
            Some(format!(
                "Y = {} + \\frac{{{} - {}}}{{1 + 10^{{({} + \\log({}) - X) \\cdot {}}}}}",
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("Top", "\\text{Top}"),
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("LogEC50Control", "\\log\\text{EC}_{50,\\text{ctrl}}"),
                ctx.val("EC50Ratio", "\\text{EC}_{50\\text{Ratio}}"),
                ctx.factor("HillSlope", "\\text{HillSlope}"),
            ))
        } else {
            Some(format!(
                "Y = {} + \\frac{{{} - {}}}{{1 + ({} \\cdot {} / X)^{{{}}}}}",
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("Top", "\\text{Top}"),
                ctx.val("Bottom", "\\text{Bottom}"),
                ctx.val("EC50Control", "\\text{EC}_{50,\\text{ctrl}}"),
                ctx.factor("EC50Ratio", "\\text{EC}_{50\\text{Ratio}}"),
                ctx.val("HillSlope", "\\text{HillSlope}"),
            ))
        }
    }
}

/// Agonist 4PL on linear concentration `X = [C] >= 0` whose EC50 is shifted by an allosteric
/// modulator (affinity cooperativity `alpha`, modulator dissociation constant `Kb`):
/// `EC50' = EC50 * (1 + ModConc / Kb) / (1 + alpha * ModConc / Kb)`.
///
/// Reference: Ehlert (1988); Christopoulos & Kenakin (2002).
pub(super) struct AllostericEc50ShiftConc;

impl ParametricModel for AllostericEc50ShiftConc {
    impl_static_meta!(
        "allosteric_ec50_shift_conc",
        "Allosteric EC50 shift ([Agonist])",
        EquationCategory::DoseResponseStimulation,
        ["Bottom", "Top", "EC50", "HillSlope", "Kb", "alpha", "ModConc"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let c = x.first().copied()?;
        if params.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [bottom, top, ec50, hill, kb, alpha, mod_conc] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        if ec50 <= 0.0 || kb <= 0.0 || alpha <= 0.0 || mod_conc < 0.0 {
            return None;
        }
        let ratio = (1.0 + mod_conc / kb) / (1.0 + alpha * mod_conc / kb);
        let shifted = ec50 * ratio;
        let sig = sigmoid_from_conc(c, shifted, hill)?;
        let y = bottom + (top - bottom) * sig;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&c) = x.first() else {
            return false;
        };
        if !c.is_finite() || c < 0.0 || params.len() < 7 || out.len() < 7 || !params[..7].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [bottom, top, ec50, hill, kb, alpha, mod_conc] = [params[0], params[1], params[2], params[3], params[4], params[5], params[6]];
        if ec50 <= 0.0 || kb <= 0.0 || alpha <= 0.0 || mod_conc < 0.0 {
            return false;
        }
        let u = mod_conc / kb;
        let n = 1.0 + u;
        let d = 1.0 + alpha * u;
        let shifted = ec50 * (n / d);
        let Some(sig) = sigmoid_from_conc(c, shifted, hill) else {
            return false;
        };
        let dsig = sig * (1.0 - sig);
        let span = top - bottom;
        out[0] = 1.0 - sig;
        out[1] = sig;
        if c == 0.0 {
            out[2..7].fill(0.0);
            return true;
        }
        let d_ln_ceff = -span * dsig * hill;
        out[2] = d_ln_ceff / ec50;
        out[3] = span * dsig * (c.ln() - shifted.ln());
        out[4] = d_ln_ceff * (u * (alpha - 1.0) / (n * d * kb));
        out[5] = d_ln_ceff * (-u / d);
        out[6] = d_ln_ceff * ((1.0 - alpha) / (n * d * kb));
        out[..7].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 1.0, 1e-6, 0.5, 0.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (None, None), (Some(1e-30), None), (Some(1e-30), None), (Some(0.0), None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            shared_global_rule("Bottom"),
            shared_global_rule("Top"),
            shared_global_rule("EC50"),
            shared_global_rule("HillSlope"),
            shared_global_rule("Kb"),
            shared_global_rule("alpha"),
        ]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50", params[2].log10());
            }
            if params[0].is_finite() && params[1].is_finite() {
                push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let mod_c = ctx.val("ModConc", "\\text{ModConc}");
        let kb = ctx.denom("Kb", "K_b");
        let alpha = ctx.val("alpha", "\\alpha");
        Some(format!(
            "Y = {} + \\frac{{{} - {}}}{{1 + ({} \\cdot \\frac{{1 + {mod_c} / {kb}}}{{1 + {alpha} \\cdot {mod_c} / {kb}}} / X)^{{{}}}}}",
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Bottom", "\\text{Bottom}"),
            ctx.val("EC50", "\\text{EC}_{50}"),
            ctx.val("HillSlope", "\\text{HillSlope}"),
        ))
    }
}

#[inline]
fn eval_operational_response(a: f64, basal: f64, emax: f64, ka: f64, tau: f64, n: f64) -> Option<f64> {
    if !a.is_finite()
        || a < 0.0
        || !basal.is_finite()
        || !emax.is_finite()
        || !ka.is_finite()
        || ka <= 0.0
        || !tau.is_finite()
        || tau <= 0.0
        || !n.is_finite()
        || n <= 0.0
    {
        return None;
    }
    if a == 0.0 {
        return Some(basal);
    }
    let occ = if a >= ka {
        1.0 / (1.0 + ka / a)
    } else {
        let r = a / ka;
        r / (1.0 + r)
    };
    if !occ.is_finite() || occ <= 0.0 {
        return None;
    }
    let log_op = n * (tau.ln() + occ.ln());
    if !log_op.is_finite() {
        return None;
    }
    let frac = if log_op > 700.0 {
        1.0
    } else if log_op < -700.0 {
        0.0
    } else {
        let op = log_op.exp();
        op / (1.0 + op)
    };
    let y = basal + (emax - basal) * frac;
    y.is_finite().then_some(y)
}

fn grad_operational_response(a: f64, params: [f64; 5], log_ka_tau: bool, out: &mut [f64]) -> bool {
    let [basal, emax, ka, tau, n] = params;
    if !a.is_finite()
        || a < 0.0
        || !basal.is_finite()
        || !emax.is_finite()
        || !ka.is_finite()
        || ka <= 0.0
        || !tau.is_finite()
        || tau <= 0.0
        || !n.is_finite()
        || n <= 0.0
        || out.len() < 5
    {
        return false;
    }
    if a == 0.0 {
        out[0] = 1.0;
        out[1..5].fill(0.0);
        return true;
    }
    let occ = if a >= ka {
        1.0 / (1.0 + ka / a)
    } else {
        let r = a / ka;
        r / (1.0 + r)
    };
    if !occ.is_finite() || occ <= 0.0 {
        return false;
    }
    let ln_ratio = tau.ln() + occ.ln();
    let log_op = n * ln_ratio;
    if !log_op.is_finite() {
        return false;
    }
    let frac = if log_op > 700.0 {
        1.0
    } else if log_op < -700.0 {
        0.0
    } else {
        let op = log_op.exp();
        op / (1.0 + op)
    };
    let dfrac = frac * (1.0 - frac);
    let span = emax - basal;
    out[0] = 1.0 - frac;
    out[1] = frac;
    if log_ka_tau {
        let ln10 = core::f64::consts::LN_10;
        let ka_frac = if ka >= a { 1.0 / (1.0 + a / ka) } else { (ka / a) / (1.0 + ka / a) };
        out[2] = -span * dfrac * (n * ka_frac * ln10);
        out[3] = span * dfrac * (n * ln10);
    } else {
        out[2] = -span * dfrac * (n / (a + ka));
        out[3] = span * dfrac * (n / tau);
    }
    out[4] = span * dfrac * ln_ratio;
    out[..5].iter().all(|v| v.is_finite())
}

/// Black–Leff operational model of partial agonism on linear concentration `X = [A] >= 0`:
/// - Dataset 0 (`<A>`, full agonist reference): `Y = Basal + (EffectMax - Basal) / (1 + (EC50 / X)^n)`
/// - Datasets `>= 1` (`<~A>`, partial agonists): `Y = Basal + (EffectMax - Basal) / (1 + ((KA + X) / (Tau * X))^n)`.
///
/// Shares `Basal`, `EffectMax`, and `n` globally by default while omitting unused `<A>`/`<~A>`
/// local slots via [`ParametricModel::param_used_in_dataset`].
///
/// Reference: Black & Leff (1983); Black, Leff, Shankley & Wood (1985); Motulsky & Christopoulos (2004).
pub(super) struct OperationalAgonismConc;

impl ParametricModel for OperationalAgonismConc {
    impl_static_meta!(
        "operational_model_agonist_conc",
        "Black\u{2013}Leff operational model, partial agonist ([A])",
        EquationCategory::DoseResponseStimulation,
        ["Basal", "EffectMax", "EC50", "KA", "Tau", "n"]
    );

    fn eval(&self, x: &[f64], params: &[f64], dataset_index: usize) -> Option<f64> {
        let a = x.first().copied()?;
        if !a.is_finite() || a < 0.0 || params.len() < 6 || !params[..6].iter().all(|p| p.is_finite()) {
            return None;
        }
        let (basal, emax, n) = (params[0], params[1], params[5]);
        if n <= 0.0 {
            return None;
        }
        if dataset_index == 0 {
            let ec50 = params[2];
            if !ec50.is_finite() || ec50 <= 0.0 {
                return None;
            }
            let sig = sigmoid_from_conc(a, ec50, n)?;
            let y = basal + (emax - basal) * sig;
            y.is_finite().then_some(y)
        } else {
            let (ka, tau) = (params[3], params[4]);
            if !ka.is_finite() || !tau.is_finite() {
                return None;
            }
            eval_operational_response(a, basal, emax, ka, tau, n)
        }
    }

    fn grad(&self, x: &[f64], params: &[f64], dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&a) = x.first() else {
            return false;
        };
        if !a.is_finite() || a < 0.0 || params.len() < 6 || out.len() < 6 || !params[..6].iter().all(|p| p.is_finite()) {
            return false;
        }
        let (basal, emax, n) = (params[0], params[1], params[5]);
        if n <= 0.0 {
            return false;
        }
        if dataset_index == 0 {
            let ec50 = params[2];
            if !ec50.is_finite() || ec50 <= 0.0 {
                return false;
            }
            let Some(sig) = sigmoid_from_conc(a, ec50, n) else {
                return false;
            };
            out[0] = 1.0 - sig;
            out[1] = sig;
            out[3] = 0.0;
            out[4] = 0.0;
            if a == 0.0 {
                out[2] = 0.0;
                out[5] = 0.0;
                return true;
            }
            let dsig = sig * (1.0 - sig);
            let span = emax - basal;
            out[2] = -span * dsig * n / ec50;
            out[5] = span * dsig * (a.ln() - ec50.ln());
            out[..6].iter().all(|v| v.is_finite())
        } else {
            let (ka, tau) = (params[3], params[4]);
            if !ka.is_finite() || !tau.is_finite() {
                return false;
            }
            let mut g5 = [0.0_f64; 5];
            if !grad_operational_response(a, [basal, emax, ka, tau, n], false, &mut g5) {
                return false;
            }
            out[0] = g5[0];
            out[1] = g5[1];
            out[2] = 0.0;
            out[3] = g5[2];
            out[4] = g5[3];
            out[5] = g5[4];
            out[..6].iter().all(|v| v.is_finite())
        }
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let mid = estimate_positive_x_midpoint(points, 1e-30);
        vec![ymin, ymax, mid, 10.0 * mid, 2.0, 1.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-30), None), (Some(1e-30), None), (Some(1e-30), None), (Some(1e-4), None)]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![shared_global_rule("Basal"), shared_global_rule("EffectMax"), shared_global_rule("n")]
    }

    fn param_used_in_dataset(&self, param_idx: usize, dataset_index: usize) -> bool {
        match param_idx {
            2 => dataset_index == 0,
            3 | 4 => dataset_index > 0,
            _ => true,
        }
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        self.derived_transforms_for_dataset(params, 1)
    }

    fn derived_transforms_for_dataset(&self, params: &[f64], dataset_index: usize) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() < 6 {
            return out;
        }
        if dataset_index == 0 {
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "LogEC50", params[2].log10());
            }
        } else {
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "LogKA", params[3].log10());
            }
            if params[4].is_finite() && params[4] > 0.0 {
                push_finite_scalar(&mut out, "LogTau", params[4].log10());
            }
        }
        if params[0].is_finite() && params[1].is_finite() {
            push_finite_scalar(&mut out, "Span", params[1] - params[0]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let basal = ctx.val("Basal", "\\text{Basal}");
        let emax = ctx.val("EffectMax", "\\text{Effect}_{\\max}");
        let ec50 = ctx.val("EC50", "\\text{EC}_{50}");
        let ka = ctx.val("KA", "K_A");
        let tau = ctx.val("Tau", "\\tau");
        let n = ctx.val("n", "n");
        Some(format!(
            "Y_{{\\text{{full}}}} = {basal} + \\frac{{{emax} - {basal}}}{{1 + ({ec50} / X)^{{{n}}}}}, \\quad Y_{{\\text{{partial}}}} = {basal} + \\frac{{{emax} - {basal}}}{{1 + (\\frac{{{ka} + X}}{{{tau} \\cdot X}})^{{{n}}}}}"
        ))
    }
}

/// Black–Leff operational model for receptor depletion (partial receptor alkylation),
/// sharing `Basal`, `EffectMax`, `LogKA`/`KA`, and transducer slope `n` globally while fitting
/// local efficacy ratio `LogTau`/`Tau` per dataset:
/// `Y = Basal + (EffectMax - Basal) / (1 + ((KA + [A]) / (Tau_d * [A]))^n)`.
///
/// Reference: Black & Leff (1983); Black, Leff, Shankley & Wood (1985).
pub(super) struct OperationalDepletion {
    pub(super) meta: ModelMeta,
    pub(super) log_x: bool,
}

impl ParametricModel for OperationalDepletion {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [basal, effect_max, ka_param, tau_param, n] = [params[0], params[1], params[2], params[3], params[4]];
        if self.log_x {
            let a = safe_pow10(x0)?;
            let ka = safe_pow10(ka_param)?;
            let tau = safe_pow10(tau_param)?;
            eval_operational_response(a, basal, effect_max, ka, tau, n)
        } else {
            eval_operational_response(x0, basal, effect_max, ka_param, tau_param, n)
        }
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [basal, effect_max, ka_param, tau_param, n] = [params[0], params[1], params[2], params[3], params[4]];
        if self.log_x {
            let (Some(a), Some(ka), Some(tau)) = (safe_pow10(x0), safe_pow10(ka_param), safe_pow10(tau_param)) else {
                return false;
            };
            grad_operational_response(a, [basal, effect_max, ka, tau, n], true, out)
        } else {
            grad_operational_response(x0, [basal, effect_max, ka_param, tau_param, n], false, out)
        }
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        if self.log_x {
            vec![ymin, ymax, estimate_x_at_ymid(points), 0.5, 1.0]
        } else {
            vec![ymin, ymax, estimate_positive_x_midpoint(points, 1e-30), 3.0, 1.0]
        }
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if self.log_x {
            vec![(None, None), (None, None), (None, None), (None, None), (Some(1e-4), None)]
        } else {
            vec![(None, None), (None, None), (Some(1e-30), None), (Some(1e-30), None), (Some(1e-4), None)]
        }
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        let ka_name = if self.log_x { "LogKA" } else { "KA" };
        vec![shared_global_rule("Basal"), shared_global_rule("EffectMax"), shared_global_rule(ka_name), shared_global_rule("n")]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 4 {
            if self.log_x {
                if let Some(ka) = safe_pow10(params[2]) {
                    push_finite_scalar(&mut out, "KA", ka);
                }
                if let Some(tau) = safe_pow10(params[3]) {
                    push_finite_scalar(&mut out, "Tau", tau);
                }
            } else {
                if params[2].is_finite() && params[2] > 0.0 {
                    push_finite_scalar(&mut out, "LogKA", params[2].log10());
                }
                if params[3].is_finite() && params[3] > 0.0 {
                    push_finite_scalar(&mut out, "LogTau", params[3].log10());
                }
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let basal = ctx.val("Basal", "\\text{Basal}");
        let emax = ctx.val("EffectMax", "\\text{Effect}_{\\max}");
        let n = ctx.val("n", "n");
        if self.log_x {
            let log_ka = ctx.val("LogKA", "\\log K_A");
            let log_tau = ctx.val("LogTau", "\\log\\tau");
            Some(format!(
                "Y = {basal} + \\frac{{({emax} - {basal}) \\cdot (10^{{{log_tau} + X}})^{{{n}}}}}{{(10^{{{log_tau} + X}})^{{{n}}} + (10^{{X}} + 10^{{{log_ka}}})^{{{n}}}}}"
            ))
        } else {
            let ka = ctx.val("KA", "K_A");
            let tau = ctx.val("Tau", "\\tau");
            Some(format!("Y = {basal} + \\frac{{{emax} - {basal}}}{{1 + (\\frac{{{ka} + X}}{{{tau} \\cdot X}})^{{{n}}}}}"))
        }
    }
}
