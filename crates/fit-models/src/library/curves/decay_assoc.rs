//! Exponential decay and association built-in curve models (including classic legacy parameterizations).
//!
//! Full references are listed in [`super`].

use crate::library::{
    ParametricModel, all_finite_params, checked_eval_1d, checked_grad_1d, data_x_min_max, data_y_min_max, positive_or_default, push_finite_scalar,
    safe_exp, safe_one_minus_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};

/// One-phase exponential decay `Y = (Y0 - Plateau) * exp(-K * X) + Plateau`.
/// `HalfLife = ln 2 / K`, `Tau = 1 / K`.
/// Reference: first-order (single-compartment) kinetics, Seber & Wild (1989) ch. 8; this
/// `Y0` / `Plateau` / `K` parameterisation follows Motulsky & Christopoulos (2004).
pub(super) struct OnePhaseDecay;

impl ParametricModel for OnePhaseDecay {
    impl_static_meta!("one_phase_decay", "One phase decay", EquationCategory::Exponential, ["Y0", "Plateau", "K"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, plateau, k]) = checked_eval_1d(x, params)?;
        let e = safe_exp(-k * t)?;
        let y = (y0 - plateau) * e + plateau;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some((t, [y0, plateau, k])) = checked_grad_1d(x, params, out) else {
            return false;
        };
        let (Some(e), Some(one_minus_e)) = (safe_exp(-k * t), safe_one_minus_exp(-k * t)) else {
            return false;
        };
        out[0] = e;
        out[1] = one_minus_e;
        out[2] = -(y0 - plateau) * t * e;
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
                push_finite_scalar(&mut out, "HalfLife", core::f64::consts::LN_2 / params[2]);
                push_finite_scalar(&mut out, "Tau", 1.0 / params[2]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let p = ctx.val("Plateau", "\\text{Plateau}");
        Some(format!("Y = ({} - {p}) \\cdot \\exp(-{} \\cdot X) + {p}", ctx.val("Y0", "Y_0"), ctx.val("K", "K")))
    }
}

/// Two-phase (bi-exponential) decay with `PercentFast` of the span decaying at `KFast`.
/// Reference: sum-of-exponentials (two-compartment) model, Seber & Wild (1989) ch. 8; the
/// `Plateau` / `PercentFast` parameterisation follows Motulsky & Christopoulos (2004).
pub(super) struct TwoPhaseDecay;

impl ParametricModel for TwoPhaseDecay {
    impl_static_meta!("two_phase_decay", "Two phase decay", EquationCategory::Exponential, ["Y0", "Plateau", "PercentFast", "KFast", "KSlow"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, plateau, pct_fast, k_fast, k_slow]) = checked_eval_1d(x, params)?;
        let span = y0 - plateau;
        let f = pct_fast * 0.01;
        let e1 = safe_exp(-k_fast * t)?;
        let e2 = safe_exp(-k_slow * t)?;
        let y = plateau + span * (f * e1 + (1.0 - f) * e2);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span_x = positive_or_default(xmax - xmin, 1.0);
        vec![ymax, ymin, 50.0, 4.0 / span_x, 0.5 / span_x]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(100.0)), (Some(0.0), None), (Some(0.0), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            push_finite_scalar(&mut out, "Span", params[0] - params[1]);
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "HalfLifeFast", core::f64::consts::LN_2 / params[3]);
            }
            if params[4].is_finite() && params[4] > 0.0 {
                push_finite_scalar(&mut out, "HalfLifeSlow", core::f64::consts::LN_2 / params[4]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        let p = ctx.val("Plateau", "\\text{Plateau}");
        let pf = ctx.val("PercentFast", "\\text{PercentFast}");
        Some(format!(
            "Y = {p} + ({y0} - {p}) \\cdot \\frac{{{pf}}}{{100}} \\cdot \\exp(-{} \\cdot X) + ({y0} - {p}) \\cdot (1 - \\frac{{{pf}}}{{100}}) \\cdot \\exp(-{} \\cdot X)",
            ctx.val("KFast", "K_{\\text{Fast}}"),
            ctx.val("KSlow", "K_{\\text{Slow}}"),
        ))
    }
}

/// Three-phase (tri-exponential) decay; the very-slow fraction is `1 - PercentFast - PercentSlow`.
/// Reference: sum-of-exponentials (compartmental) model, Seber & Wild (1989) ch. 8.
pub(super) struct ThreePhaseDecay;

impl ParametricModel for ThreePhaseDecay {
    impl_static_meta!(
        "three_phase_decay",
        "Three phase decay",
        EquationCategory::Exponential,
        ["Y0", "Plateau", "PercentFast", "PercentSlow", "KFast", "KSlow", "KVerySlow"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, plateau, pf, ps, kf, ks, kvs]) = checked_eval_1d(x, params)?;
        let span = y0 - plateau;
        let ff = pf * 0.01;
        let fs = ps * 0.01;
        let fv = 1.0 - ff - fs;
        let e1 = safe_exp(-kf * t)?;
        let e2 = safe_exp(-ks * t)?;
        let e3 = safe_exp(-kvs * t)?;
        let y = plateau + span * (ff * e1 + fs * e2 + fv * e3);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span_x = positive_or_default(xmax - xmin, 1.0);
        vec![ymax, ymin, 33.0, 33.0, 5.0 / span_x, 1.0 / span_x, 0.2 / span_x]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(100.0)), (Some(0.0), Some(100.0)), (Some(0.0), None), (Some(0.0), None), (Some(0.0), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        let p = ctx.val("Plateau", "\\text{Plateau}");
        let pf = ctx.val("PercentFast", "\\text{PercentFast}");
        let ps = ctx.val("PercentSlow", "\\text{PercentSlow}");
        Some(format!(
            "Y = {p} + ({y0} - {p}) \\cdot (\\frac{{{pf}}}{{100}} \\cdot \\exp(-{} \\cdot X) + \\frac{{{ps}}}{{100}} \\cdot \\exp(-{} \\cdot X) + (1 - \\frac{{{pf} + {ps}}}{{100}}) \\cdot \\exp(-{} \\cdot X))",
            ctx.val("KFast", "K_{\\text{Fast}}"),
            ctx.val("KSlow", "K_{\\text{Slow}}"),
            ctx.val("KVerySlow", "K_{\\text{VerySlow}}"),
        ))
    }
}

/// Constant `Y0` until `X0`, then one-phase decay toward `Plateau` (piecewise composite).
/// Reference: the decay segment is the first-order form of Seber & Wild (1989) ch. 8; the hold
/// segment is a piecewise join (Seber & Wild 1989, ch. 9). No single primary source for the composite.
pub(super) struct PlateauThenDecay;

impl ParametricModel for PlateauThenDecay {
    impl_static_meta!(
        "plateau_followed_by_one_phase_decay",
        "Plateau followed by one phase decay",
        EquationCategory::Exponential,
        ["Y0", "X0", "Plateau", "K"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, x0, plateau, k]) = checked_eval_1d(x, params)?;
        if t < x0 {
            Some(y0)
        } else {
            let e = safe_exp(-k * (t - x0))?;
            let y = plateau + (y0 - plateau) * e;
            y.is_finite().then_some(y)
        }
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let raw_span = (xmax - xmin).max(0.0);
        vec![ymax, xmin + 0.2 * raw_span, ymin, 2.0 / positive_or_default(raw_span, 1.0)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let p = ctx.val("Plateau", "\\text{Plateau}");
        Some(format!("Y = ({} - {p}) \\cdot \\exp(-{} \\cdot \\max(0, X - {})) + {p}", ctx.val("Y0", "Y_0"), ctx.val("K", "K"), ctx.val("X0", "X_0")))
    }
}

/// One-phase exponential association `Y = Y0 + (Plateau - Y0) * (1 - exp(-K * X))`.
/// Reference: monomolecular (first-order approach to an asymptote) form, Seber & Wild (1989)
/// ch. 7; this kinetics parameterisation `(Y0, Plateau, K)` follows Motulsky & Christopoulos
/// (2004). See [`ExponentialPlateau`] for the `Growth`-category `(YM, Y0, k)` parameterisation.
pub(super) struct OnePhaseAssociation;

impl ParametricModel for OnePhaseAssociation {
    impl_static_meta!("one_phase_association", "One phase association", EquationCategory::Exponential, ["Y0", "Plateau", "K"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, plateau, k]) = checked_eval_1d(x, params)?;
        let one_minus_e = safe_one_minus_exp(-k * t)?;
        let y = y0 + (plateau - y0) * one_minus_e;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some((t, [y0, plateau, k])) = checked_grad_1d(x, params, out) else {
            return false;
        };
        let (Some(e), Some(one_minus_e)) = (safe_exp(-k * t), safe_one_minus_exp(-k * t)) else {
            return false;
        };
        out[0] = e;
        out[1] = one_minus_e;
        out[2] = (plateau - y0) * t * e;
        out[..3].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymin, ymax, 2.0 / positive_or_default(xmax - xmin, 1.0)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "HalfTime", core::f64::consts::LN_2 / params[2]);
                push_finite_scalar(&mut out, "Tau", 1.0 / params[2]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        Some(format!("Y = {y0} + ({} - {y0}) \\cdot (1 - \\exp(-{} \\cdot X))", ctx.val("Plateau", "\\text{Plateau}"), ctx.val("K", "K")))
    }
}

/// Two-phase (bi-exponential) association:
/// `Y = Y0 + (Plateau - Y0) * [p_fast * (1 - exp(-KFast * X)) + (1 - p_fast) * (1 - exp(-KSlow * X))]`,
/// where `p_fast = 0.01 * PercentFast`.
///
/// Reference: two-compartment sum-of-exponentials model, Seber & Wild (1989) ch. 8;
/// `PercentFast` parameterisation per Motulsky & Christopoulos (2004).
pub(super) struct TwoPhaseAssociation;

impl ParametricModel for TwoPhaseAssociation {
    impl_static_meta!(
        "two_phase_association",
        "Two phase association",
        EquationCategory::Exponential,
        ["Y0", "Plateau", "PercentFast", "KFast", "KSlow"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || params.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [y0, plateau, pct_fast, k_fast, k_slow] = [params[0], params[1], params[2], params[3], params[4]];
        let span = plateau - y0;
        let f = pct_fast * 0.01;
        let om1 = safe_one_minus_exp(-k_fast * t)?;
        let om2 = safe_one_minus_exp(-k_slow * t)?;
        let y = y0 + span * (f * om1 + (1.0 - f) * om2);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || params.len() < 5 || out.len() < 5 || !params[..5].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [y0, plateau, pct_fast, k_fast, k_slow] = [params[0], params[1], params[2], params[3], params[4]];
        let (Some(e1), Some(e2), Some(om1), Some(om2)) =
            (safe_exp(-k_fast * t), safe_exp(-k_slow * t), safe_one_minus_exp(-k_fast * t), safe_one_minus_exp(-k_slow * t))
        else {
            return false;
        };
        let span = plateau - y0;
        let f = pct_fast * 0.01;
        let assoc = f * om1 + (1.0 - f) * om2;
        let dk_t = (k_fast - k_slow) * t;
        let e2_minus_e1 = if !dk_t.is_finite() {
            e2 - e1
        } else if dk_t >= 0.0 {
            e2 * (-(-dk_t).exp_m1())
        } else {
            -e1 * (-dk_t.exp_m1())
        };
        out[0] = f * e1 + (1.0 - f) * e2;
        out[1] = assoc;
        out[2] = span * 0.01 * e2_minus_e1;
        out[3] = span * f * t * e1;
        out[4] = span * (1.0 - f) * t * e2;
        out[..5].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span_x = positive_or_default(xmax - xmin, 1.0);
        vec![ymin, ymax, 50.0, 4.0 / span_x, 0.5 / span_x]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(0.0), Some(100.0)), (Some(0.0), None), (Some(0.0), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            push_finite_scalar(&mut out, "Span", params[1] - params[0]);
            if params[3] > 0.0 && params[3].is_finite() {
                push_finite_scalar(&mut out, "TauFast", 1.0 / params[3]);
                push_finite_scalar(&mut out, "HalfTimeFast", core::f64::consts::LN_2 / params[3]);
            }
            if params[4] > 0.0 && params[4].is_finite() {
                push_finite_scalar(&mut out, "TauSlow", 1.0 / params[4]);
                push_finite_scalar(&mut out, "HalfTimeSlow", core::f64::consts::LN_2 / params[4]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        let p = ctx.val("Plateau", "\\text{Plateau}");
        let pf = ctx.val("PercentFast", "\\text{PercentFast}");
        Some(format!(
            "Y = {y0} + ({p} - {y0}) \\cdot (\\frac{{{pf}}}{{100}} \\cdot (1 - \\exp(-{} \\cdot X)) + (1 - \\frac{{{pf}}}{{100}}) \\cdot (1 - \\exp(-{} \\cdot X)))",
            ctx.val("KFast", "K_{\\text{Fast}}"),
            ctx.val("KSlow", "K_{\\text{Slow}}"),
        ))
    }
}

/// Constant `Y0` until `X0`, then one-phase association toward `Plateau` (piecewise composite).
/// Reference: monomolecular segment per Seber & Wild (1989) ch. 7, joined piecewise (ch. 9).
/// No single primary source for the composite.
pub(super) struct PlateauThenAssoc;

impl ParametricModel for PlateauThenAssoc {
    impl_static_meta!(
        "plateau_followed_by_one_phase_association",
        "Plateau followed by one phase association",
        EquationCategory::Exponential,
        ["Y0", "X0", "Plateau", "K"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (t, [y0, x0, plateau, k]) = checked_eval_1d(x, params)?;
        if t < x0 {
            Some(y0)
        } else {
            let one_minus_e = safe_one_minus_exp(-k * (t - x0))?;
            let y = y0 + (plateau - y0) * one_minus_e;
            y.is_finite().then_some(y)
        }
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let raw_span = (xmax - xmin).max(0.0);
        vec![ymin, xmin + 0.2 * raw_span, ymax, 2.0 / positive_or_default(raw_span, 1.0)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let y0 = ctx.val("Y0", "Y_0");
        Some(format!(
            "Y = {y0} + ({} - {y0}) \\cdot (1 - \\exp(-{} \\cdot \\max(0, X - {})))",
            ctx.val("Plateau", "\\text{Plateau}"),
            ctx.val("K", "K"),
            ctx.val("X0", "X_0"),
        ))
    }
}

/// Classic one-phase exponential decay `Y = Span * exp(-K * X) + Plateau`.
/// Reference: Seber & Wild (1989) ch. 8; Motulsky & Christopoulos (2004).
pub(super) struct ClassicOnePhaseDecay;

impl ParametricModel for ClassicOnePhaseDecay {
    impl_static_meta!("classic_one_phase_decay", "One-phase exponential decay (classic)", EquationCategory::Exponential, ["Span", "K", "Plateau"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 3) {
            return None;
        }
        let (span, k, plateau) = (params[0], params[1], params[2]);
        let y = span * safe_exp(-k * t)? + plateau;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 3) || out.len() < 3 {
            return false;
        }
        let (span, k) = (params[0], params[1]);
        let Some(e) = safe_exp(-k * t) else {
            return false;
        };
        out[0] = e;
        out[1] = -span * t * e;
        out[2] = 1.0;
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymax - ymin, 2.0 / positive_or_default(xmax - xmin, 1.0), ymin]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(0.0), None), (None, None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            push_finite_scalar(&mut out, "Y0", params[0] + params[2]);
            if params[1].is_finite() && params[1] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife", core::f64::consts::LN_2 / params[1]);
                push_finite_scalar(&mut out, "Tau", 1.0 / params[1]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot \\exp(-{} \\cdot X) + {}",
            ctx.val("Span", "\\text{Span}"),
            ctx.val("K", "K"),
            ctx.val("Plateau", "\\text{Plateau}")
        ))
    }
}

/// Classic two-phase exponential decay `Y = Span1 * exp(-K1 * X) + Span2 * exp(-K2 * X) + Plateau`.
/// Reference: Seber & Wild (1989) ch. 8; Motulsky & Christopoulos (2004).
pub(super) struct ClassicTwoPhaseDecay;

impl ParametricModel for ClassicTwoPhaseDecay {
    impl_static_meta!(
        "classic_two_phase_decay",
        "Two-phase exponential decay (classic)",
        EquationCategory::Exponential,
        ["Span1", "K1", "Span2", "K2", "Plateau"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 5) {
            return None;
        }
        let (s1, k1, s2, k2, plateau) = (params[0], params[1], params[2], params[3], params[4]);
        let y = s1 * safe_exp(-k1 * t)? + s2 * safe_exp(-k2 * t)? + plateau;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 5) || out.len() < 5 {
            return false;
        }
        let (s1, k1, s2, k2) = (params[0], params[1], params[2], params[3]);
        let (Some(e1), Some(e2)) = (safe_exp(-k1 * t), safe_exp(-k2 * t)) else {
            return false;
        };
        out[0] = e1;
        out[1] = -s1 * t * e1;
        out[2] = e2;
        out[3] = -s2 * t * e2;
        out[4] = 1.0;
        out[..5].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span_x = positive_or_default(xmax - xmin, 1.0);
        let half_y = 0.5 * (ymax - ymin);
        vec![half_y, 4.0 / span_x, half_y, 0.5 / span_x, ymin]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(0.0), None), (None, None), (Some(0.0), None), (None, None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 5 {
            if params[1].is_finite() && params[1] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife1", core::f64::consts::LN_2 / params[1]);
            }
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife2", core::f64::consts::LN_2 / params[3]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot \\exp(-{} \\cdot X) + {} \\cdot \\exp(-{} \\cdot X) + {}",
            ctx.val("Span1", "\\text{Span}_1"),
            ctx.val("K1", "K_1"),
            ctx.val("Span2", "\\text{Span}_2"),
            ctx.val("K2", "K_2"),
            ctx.val("Plateau", "\\text{Plateau}"),
        ))
    }
}

/// Classic one-phase exponential association `Y = Ymax * (1 - exp(-K * X))`.
/// Reference: Seber & Wild (1989) ch. 8; Motulsky & Christopoulos (2004).
pub(super) struct ClassicOnePhaseAssociation;

impl ParametricModel for ClassicOnePhaseAssociation {
    impl_static_meta!("classic_one_phase_association", "One-phase exponential association (classic)", EquationCategory::Exponential, ["Ymax", "K"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 2) {
            return None;
        }
        let (ymax, k) = (params[0], params[1]);
        let y = ymax * safe_one_minus_exp(-k * t)?;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let (ymax, k) = (params[0], params[1]);
        let (Some(e), Some(one_minus_e)) = (safe_exp(-k * t), safe_one_minus_exp(-k * t)) else {
            return false;
        };
        out[0] = one_minus_e;
        out[1] = ymax * t * e;
        out[..2].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymax, 2.0 / positive_or_default(xmax - xmin, 1.0)]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(0.0), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 && params[1].is_finite() && params[1] > 0.0 {
            push_finite_scalar(&mut out, "HalfLife", core::f64::consts::LN_2 / params[1]);
            push_finite_scalar(&mut out, "Tau", 1.0 / params[1]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot (1 - \\exp(-{} \\cdot X))", ctx.val("Ymax", "Y_{\\max}"), ctx.val("K", "K")))
    }
}

/// Classic two-phase exponential association
/// `Y = Ymax1 * (1 - exp(-K1 * X)) + Ymax2 * (1 - exp(-K2 * X))`.
/// Reference: Seber & Wild (1989) ch. 8; Motulsky & Christopoulos (2004).
pub(super) struct ClassicTwoPhaseAssociation;

impl ParametricModel for ClassicTwoPhaseAssociation {
    impl_static_meta!(
        "classic_two_phase_association",
        "Two-phase exponential association (classic)",
        EquationCategory::Exponential,
        ["Ymax1", "K1", "Ymax2", "K2"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (y1, k1, y2, k2) = (params[0], params[1], params[2], params[3]);
        let y = y1 * safe_one_minus_exp(-k1 * t)? + y2 * safe_one_minus_exp(-k2 * t)?;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 4) || out.len() < 4 {
            return false;
        }
        let (y1, k1, y2, k2) = (params[0], params[1], params[2], params[3]);
        let (Some(e1), Some(e2), Some(om1), Some(om2)) =
            (safe_exp(-k1 * t), safe_exp(-k2 * t), safe_one_minus_exp(-k1 * t), safe_one_minus_exp(-k2 * t))
        else {
            return false;
        };
        out[0] = om1;
        out[1] = y1 * t * e1;
        out[2] = om2;
        out[3] = y2 * t * e2;
        out[..4].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span_x = positive_or_default(xmax - xmin, 1.0);
        vec![0.5 * ymax, 4.0 / span_x, 0.5 * ymax, 0.5 / span_x]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(0.0), None), (None, None), (Some(0.0), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 4 {
            if params[1].is_finite() && params[1] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife1", core::f64::consts::LN_2 / params[1]);
            }
            if params[3].is_finite() && params[3] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife2", core::f64::consts::LN_2 / params[3]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot (1 - \\exp(-{} \\cdot X)) + {} \\cdot (1 - \\exp(-{} \\cdot X))",
            ctx.val("Ymax1", "Y_{\\max,1}"),
            ctx.val("K1", "K_1"),
            ctx.val("Ymax2", "Y_{\\max,2}"),
            ctx.val("K2", "K_2"),
        ))
    }
}
