//! Standard-curve, line, segmental, polynomial, power, rational, logarithmic, and probit built-in models.
//!
//! Full references are listed in [`super`].

use super::estimate_ols_from_pairs;
use crate::library::{ModelMeta, ParametricModel, all_finite_params, data_x_min_max, data_y_min_max, positive_or_default};
use crate::types::{DataPoint, EquationCategory};
use curvebook_doc::{ParameterRule, ParameterScope};
use curvebook_math::SafeClamp;

fn estimate_centered_linear_seed(points: &[DataPoint]) -> (f64, f64, f64) {
    let pairs: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
    if pairs.is_empty() {
        return (0.0, 0.0, 0.0);
    }
    let n = pairs.len() as f64;
    let mean_x = pairs.iter().map(|&(x, _)| x).sum::<f64>() / n;
    let mean_y = pairs.iter().map(|&(_, y)| y).sum::<f64>() / n;
    let (slope, _) = estimate_ols_from_pairs(&pairs);
    (mean_x, mean_y, slope)
}

#[inline]
fn safe_real_pow(base: f64, exp: f64) -> Option<f64> {
    if !base.is_finite() || !exp.is_finite() {
        return None;
    }
    if base == 0.0 {
        if exp < 0.0 {
            return None;
        }
        return Some(if exp == 0.0 { 1.0 } else { 0.0 });
    }
    if base < 0.0 {
        let rounded = exp.round();
        if (exp - rounded).abs() > 1e-12 || !rounded.is_finite() || rounded.abs() > i32::MAX as f64 {
            return None;
        }
        let v = base.powi(rounded as i32);
        return v.is_finite().then_some(v);
    }
    let v = base.powf(exp);
    v.is_finite().then_some(v)
}

/// Horizontal line (constant null model) `Y = Mean`.
/// Reference: Draper & Smith (1998).
pub(super) struct HorizontalLine;

impl ParametricModel for HorizontalLine {
    impl_static_meta!("horizontal_line", "Horizontal line", EquationCategory::StandardCurve, ["Mean"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 1) {
            return None;
        }
        Some(params[0])
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 1) || out.is_empty() {
            return false;
        }
        out[0] = 1.0;
        true
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let ys: Vec<f64> = points.iter().map(|p| p.y).filter(|y| y.is_finite()).collect();
        if ys.is_empty() {
            return vec![0.0];
        }
        if curvebook_math::varies_only_by_rounding(&ys) {
            return vec![ys[0]];
        }
        let mut sum = curvebook_math::sum::NeumaierSum::new();
        for &y in &ys {
            sum.add(y);
        }
        vec![sum.total() / (ys.len() as f64)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {}", ctx.val("Mean", "\\text{Mean}")))
    }
}

/// Straight line `Y = Slope * X + YIntercept` (or through the origin).
/// Reference: Draper & Smith (1998).
pub(super) struct StraightLine {
    pub(super) meta: ModelMeta,
    pub(super) through_origin: bool,
}

impl ParametricModel for StraightLine {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        let p_len = if self.through_origin { 1 } else { 2 };
        if !x0.is_finite() || !all_finite_params(params, p_len) {
            return None;
        }
        let y = if self.through_origin { params[0] * x0 } else { params[0] * x0 + params[1] };
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        let p_len = if self.through_origin { 1 } else { 2 };
        if !x0.is_finite() || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        out[0] = x0;
        if !self.through_origin {
            out[1] = 1.0;
        }
        true
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let y_const = ymax - ymin <= 16.0 * f64::EPSILON * ymin.abs().max(ymax.abs());
        if y_const && !self.through_origin {
            return vec![0.0, ymin];
        }
        let dx = xmax - xmin;
        let x_scale = xmin.abs().max(xmax.abs());
        let slope = if dx.is_finite() && dx > 16.0 * f64::EPSILON * x_scale {
            let s = if y_const { 0.0 } else { (ymax - ymin) / dx };
            if s.is_finite() { s } else { 0.0 }
        } else if self.through_origin && xmin != 0.0 && (ymin / xmin).is_finite() {
            ymin / xmin
        } else {
            1.0
        };
        if self.through_origin {
            vec![slope]
        } else {
            let intercept = ymin - slope * xmin;
            vec![slope, if intercept.is_finite() { intercept } else { ymin }]
        }
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(crate::tex_format::format_polynomial_equation_tex(1, self.through_origin, ctx.params(), ctx.substituted(), ctx.sig_figs()))
    }
}

/// Two-segment continuous linear regression with join point `X0`.
/// Reference: Hudson (1966); Seber & Wild (1989) ch. 9.
pub(super) struct SegmentalLinear;

impl ParametricModel for SegmentalLinear {
    impl_static_meta!("segmental_linear", "Segmental linear regression", EquationCategory::StandardCurve, ["Intercept1", "Slope1", "X0", "Slope2"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (b1, s1, x_join, s2) = (params[0], params[1], params[2], params[3]);
        let y = if x0 < x_join { b1 + s1 * x0 } else { b1 + s1 * x_join + s2 * (x0 - x_join) };
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, _) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymin, 1.0, 0.5 * (xmin + xmax), 0.1]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + {} \\cdot \\min(X, {}) + {} \\cdot \\max(0, X - {})",
            ctx.val("Intercept1", "\\text{Intercept}_1"),
            ctx.val("Slope1", "\\text{Slope}_1"),
            ctx.val("X0", "X_0"),
            ctx.val("Slope2", "\\text{Slope}_2"),
            ctx.val("X0", "X_0"),
        ))
    }
}

/// Two-regime straight lines joined by a hyperbolic transition:
/// `Y = Y0 + Slope1 * dx + (Slope2 - Slope1) / 2 * (dx + sqrt(dx^2 + Delta^2) - |Delta|)`,
/// `dx = X - X0`, so `Y(X0) = Y0` and `Delta -> 0` recovers the sharp hinge.
/// Reference: Watts & Bacon (1974) hyperbola transition model, reparameterised so that `Y0` is the
/// value at the join; see also Seber & Wild (1989) ch. 9.
pub(super) struct SmoothHinge;

impl ParametricModel for SmoothHinge {
    impl_static_meta!(
        "hinge_smooth_hyperbolic",
        "Hinge (smooth hyperbolic transition)",
        EquationCategory::StandardCurve,
        ["Y0", "X0", "Slope1", "Slope2", "Delta"]
    );
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 5) {
            return None;
        }
        let (y0, x_join, s1, s2, delta) = (params[0], params[1], params[2], params[3], params[4]);
        let dx = x0 - x_join;
        let smooth = dx.hypot(delta) - delta.abs();
        let y = y0 + s1 * dx + 0.5 * (s2 - s1) * (dx + smooth);
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, _) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymin, 0.5 * xmin + 0.5 * xmax, 1.0, 0.1, positive_or_default((xmax - xmin) * 0.05, 1e-3)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let s1 = ctx.val("Slope1", "\\text{Slope}_1");
        let s2 = ctx.val("Slope2", "\\text{Slope}_2");
        let x0 = ctx.val("X0", "X_0");
        let delta = ctx.val("Delta", "\\Delta");
        let delta_b = ctx.pow_base("Delta", "\\Delta");
        Some(format!(
            "Y = {} + {s1} \\cdot (X - {x0}) + \\frac{{{s2} - {s1}}}{{2}} \\cdot ((X - {x0}) + \\sqrt{{(X - {x0})^{{2}} + {delta_b}^{{2}}}} - |{delta}|)",
            ctx.val("Y0", "Y_0"),
        ))
    }
}

/// Global intersection point of two (or more) straight lines:
/// `Y = YCross + Slope_d * (X - XCross)`, with globally shared `(XCross, YCross)` and local `Slope`
/// per dataset, yielding direct SEs and profile-likelihood CIs for the crossing coordinates.
///
/// Reference: Draper & Smith (1998); Seber & Wild (1989) ch. 9.
pub(super) struct TwoLinesIntersection;

impl ParametricModel for TwoLinesIntersection {
    impl_static_meta!("two_lines_intersection", "Two lines intersection", EquationCategory::StandardCurve, ["XCross", "YCross", "Slope"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [x_cross, y_cross, slope] = [params[0], params[1], params[2]];
        let y = y_cross + slope * (x0 - x_cross);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 3 || out.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return false;
        }
        out[0] = -params[2];
        out[1] = 1.0;
        out[2] = x0 - params[0];
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let first_ds = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| p.data_set_index).min();
        if let Some(ds_a) = first_ds {
            let ds0: Vec<(f64, f64)> =
                points.iter().filter(|p| p.data_set_index == ds_a && p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
            let second_ds =
                points.iter().filter(|p| p.data_set_index > ds_a && p.x0().is_finite() && p.y.is_finite()).map(|p| p.data_set_index).min();
            let ds1: Vec<(f64, f64)> = second_ds.map_or_else(Vec::new, |ds_b| {
                points.iter().filter(|p| p.data_set_index == ds_b && p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect()
            });
            if ds0.len() >= 2 && ds1.len() >= 2 {
                let (m0, b0) = estimate_ols_from_pairs(&ds0);
                let (m1, b1) = estimate_ols_from_pairs(&ds1);
                let dm = m0 - m1;
                if dm.is_finite() && dm.abs() > 16.0 * f64::EPSILON * m0.abs().max(m1.abs()) {
                    let xc = (b1 - b0) / dm;
                    let yc = m0 * xc + b0;
                    if xc.is_finite() && yc.is_finite() {
                        return vec![xc, yc, m0];
                    }
                }
            }
        }
        let pairs: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
        let (slope, intercept) = estimate_ols_from_pairs(&pairs);
        let (xmin, xmax) = data_x_min_max(points);
        let x_mid = 0.5 * (xmin + xmax);
        vec![x_mid, intercept + slope * x_mid, slope]
    }

    fn default_parameter_rules(&self, _points: &[DataPoint]) -> Vec<ParameterRule> {
        vec![
            ParameterRule {
                name: "XCross".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
            ParameterRule {
                name: "YCross".to_owned(),
                scope: ParameterScope::SharedGlobal,
                initial_override: None,
                lower_bound: None,
                upper_bound: None,
            },
        ]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + {} \\cdot (X - {})",
            ctx.val("YCross", "Y_{\\text{cross}}"),
            ctx.val("Slope", "\\text{Slope}"),
            ctx.val("XCross", "X_{\\text{cross}}"),
        ))
    }
}

/// Polynomial `Y = B0 + B1 * X + ... + Bd * X^d` (degree 2–6), linear in its parameters.
/// Reference: polynomial regression, Draper & Smith (1998).
pub(super) struct Polynomial {
    pub(super) meta: ModelMeta,
    degree: usize,
}

impl Polynomial {
    pub(super) fn new(degree: usize) -> Self {
        let (id, name) = match degree {
            2 => ("polynomial_2", "Second order polynomial (quadratic)"),
            3 => ("polynomial_3", "Third order polynomial (cubic)"),
            4 => ("polynomial_4", "Fourth order polynomial"),
            5 => ("polynomial_5", "Fifth order polynomial"),
            _ => ("polynomial_6", "Sixth order polynomial"),
        };
        let params = (0..=degree).map(|k| format!("B{k}")).collect();
        Self { meta: ModelMeta { id, name, category: EquationCategory::Polynomial, params }, degree }
    }
}

impl ParametricModel for Polynomial {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, self.degree + 1) {
            return None;
        }
        let mut acc = 0.0;
        for &c in params[..=self.degree].iter().rev() {
            acc = acc * x0 + c;
        }
        acc.is_finite().then_some(acc)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        let p_len = self.degree + 1;
        if !x0.is_finite() || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        let mut xp = 1.0;
        for slot in &mut out[..=self.degree] {
            *slot = xp;
            xp *= x0;
        }
        out[..=self.degree].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, _) = data_y_min_max(points);
        let mut v = vec![0.0; self.degree + 1];
        v[0] = ymin;
        v
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(crate::tex_format::format_polynomial_equation_tex(self.degree, false, ctx.params(), ctx.substituted(), ctx.sig_figs()))
    }
}

/// Power law `Y = a * X^b` (allometric form; `"power_series"` is retained as a backwards-compatible
/// lookup alias for persisted workspaces).
/// Reference: Huxley (1932).
pub(super) struct PowerCurve;

impl ParametricModel for PowerCurve {
    impl_static_meta!("power_law", "Power law (Y = a * X^b)", EquationCategory::StandardCurve, ["a", "b"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 < 0.0 || !all_finite_params(params, 2) {
            return None;
        }
        let val = params[0] * x0.powf(params[1]);
        val.is_finite().then_some(val)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        vec![positive_or_default(ymax, 1.0), 1.0]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot X^{{{}}}", ctx.val("a", "a"), ctx.val("b", "b")))
    }
}

/// Two-term power series `Y = A * X^B + C * X^D`, guarded against `X = 0` with negative exponents
/// and `X < 0` with non-integer exponents.
///
/// Reference: Huxley (1932); Seber & Wild (1989).
pub(super) struct PowerSeriesTwoTerm;

impl ParametricModel for PowerSeriesTwoTerm {
    impl_static_meta!(
        "power_series_two_term",
        "Two-term power series (Y = A * X^B + C * X^D)",
        EquationCategory::StandardCurve,
        ["A", "B", "C", "D"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 4 || !params[..4].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [a, b, c, d] = [params[0], params[1], params[2], params[3]];
        let t1 = a * safe_real_pow(x0, b)?;
        let t2 = c * safe_real_pow(x0, d)?;
        let y = t1 + t2;
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let scale = if ymax.is_finite() && ymax != 0.0 { ymax } else { 1.0 };
        vec![0.5 * scale, 1.0, 0.5 * scale, 2.0]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot X^{{{}}} + {} \\cdot X^{{{}}}", ctx.val("A", "A"), ctx.val("B", "B"), ctx.val("C", "C"), ctx.val("D", "D")))
    }
}

/// Rational Padé (1,1) approximant `Y = (A0 + A1 * X) / (1 + B1 * X)`.
/// Reference: Baker & Graves-Morris (1996).
pub(super) struct Pade11;

impl ParametricModel for Pade11 {
    impl_static_meta!("pade_1_1", "Padé (1,1) approximant", EquationCategory::StandardCurve, ["A0", "A1", "B1"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 3) {
            return None;
        }
        let (a0, a1, b1) = (params[0], params[1], params[2]);
        let denom = 1.0 + b1 * x0;
        if !denom.is_finite() || denom.abs() < 1e-15 {
            return None;
        }
        let y = (a0 + a1 * x0) / denom;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 3) || out.len() < 3 {
            return false;
        }
        let (a0, a1, b1) = (params[0], params[1], params[2]);
        let denom = 1.0 + b1 * x0;
        if !denom.is_finite() || denom.abs() < 1e-15 {
            return false;
        }
        let inv_d = 1.0 / denom;
        let y = (a0 + a1 * x0) * inv_d;
        out[0] = inv_d;
        out[1] = x0 * inv_d;
        out[2] = -y * x0 * inv_d;
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> = points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0(), p.y)).collect();
        let (slope, intercept) = estimate_ols_from_pairs(&pairs);
        vec![intercept, slope, 0.0]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = \\frac{{{} + {} \\cdot X}}{{1 + {} \\cdot X}}", ctx.val("A0", "A_0"), ctx.val("A1", "A_1"), ctx.val("B1", "B_1")))
    }
}

/// Logarithmic curve `Y = a * ln(X) + b` (linear regression on transformed `X`).
/// Reference: Draper & Smith (1998).
pub(super) struct LogarithmicCurve;

impl ParametricModel for LogarithmicCurve {
    impl_static_meta!("logarithmic_curve", "Logarithmic curve (Y = a * ln(X) + b)", EquationCategory::StandardCurve, ["a", "b"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 <= 0.0 || !all_finite_params(params, 2) {
            return None;
        }
        let y = params[0] * x0.ln() + params[1];
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, _) = data_y_min_max(points);
        vec![1.0, ymin]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot \\ln(X) + {}", ctx.val("a", "a"), ctx.val("b", "b")))
    }
}

/// Centered polynomial model: `Y = sum_{k=0..degree} B_k * (X - XCenter)^k`.
/// Reference: centred polynomial regression, Draper & Smith (1998). `XCenter` is meant to be held
/// fixed: with `XCenter` free the model is over-parameterised (same function space as the
/// uncentred polynomial of the same degree).
pub(super) struct CenteredPolynomial {
    pub(super) meta: ModelMeta,
    degree: usize,
}

impl CenteredPolynomial {
    pub(super) fn new(degree: usize) -> Self {
        let clamped = degree.clamp_or_lo(1, 6);
        let (id, name) = match clamped {
            1 => ("centered_poly_1", "Centered polynomial (order 1)"),
            2 => ("centered_poly_2", "Centered polynomial (order 2)"),
            3 => ("centered_poly_3", "Centered polynomial (order 3)"),
            4 => ("centered_poly_4", "Centered polynomial (order 4)"),
            5 => ("centered_poly_5", "Centered polynomial (order 5)"),
            _ => ("centered_poly_6", "Centered polynomial (order 6)"),
        };
        let mut params: Vec<String> = (0..=clamped).map(|k| format!("B{k}")).collect();
        params.push("XCenter".to_owned());
        Self { meta: ModelMeta { id, name, category: EquationCategory::StandardCurve, params }, degree: clamped }
    }
}

impl ParametricModel for CenteredPolynomial {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        let x_center = *params.get(self.degree + 1)?;
        let coeffs = params.get(..=self.degree)?;
        if !x0.is_finite() || !x_center.is_finite() || !coeffs.iter().all(|v| v.is_finite()) {
            return None;
        }
        let dx = x0 - x_center;
        let mut acc = 0.0_f64;
        for &coeff in coeffs.iter().rev() {
            acc = acc * dx + coeff;
        }
        acc.is_finite().then_some(acc)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        let Some(&x_center) = params.get(self.degree + 1) else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, self.degree + 2) || out.len() < self.degree + 2 {
            return false;
        }
        let dx = x0 - x_center;
        let mut pow = 1.0_f64;
        for slot in &mut out[..=self.degree] {
            *slot = pow;
            pow *= dx;
        }
        let mut d_dx = 0.0_f64;
        for (k, &coeff) in params[1..=self.degree].iter().enumerate().rev() {
            d_dx = d_dx * dx + (k + 1) as f64 * coeff;
        }
        out[self.degree + 1] = -d_dx;
        out[..self.degree + 2].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (mean_x, mean_y, slope) = estimate_centered_linear_seed(points);
        let mut guess = vec![0.0_f64; self.degree + 2];
        guess[0] = mean_y;
        guess[1] = slope;
        guess[self.degree + 1] = mean_x;
        guess
    }

    fn default_parameter_rules(&self, points: &[DataPoint]) -> Vec<ParameterRule> {
        let (mean_x, _, _) = estimate_centered_linear_seed(points);
        vec![ParameterRule {
            name: "XCenter".to_owned(),
            scope: ParameterScope::Constant(mean_x),
            initial_override: None,
            lower_bound: None,
            upper_bound: None,
        }]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(crate::tex_format::format_centered_poly_tex(self.degree, ctx))
    }
}

/// Semi-logarithmic standard curve: `Y = Slope * log10(X) + YIntercept`.
/// Reference: linear regression on transformed `X`, Draper & Smith (1998).
pub(super) struct SemiLogLine;

impl ParametricModel for SemiLogLine {
    impl_static_meta!("semi_log_line", "Semi-log line (Y vs log10(X))", EquationCategory::StandardCurve, ["Slope", "YIntercept"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 <= 0.0 || !all_finite_params(params, 2) {
            return None;
        }
        let y = params[0] * x0.log10() + params[1];
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || x0 <= 0.0 || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let lx = x0.log10();
        out[0] = lx;
        out[1] = 1.0;
        lx.is_finite()
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> =
            points.iter().filter(|p| p.x0() > 0.0 && p.x0().is_finite() && p.y.is_finite()).map(|p| (p.x0().log10(), p.y)).collect();
        let (slope, intercept) = estimate_ols_from_pairs(&pairs);
        vec![slope, intercept]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot \\log(X) + {}", ctx.val("Slope", "\\text{Slope}"), ctx.val("YIntercept", "\\text{YIntercept}")))
    }
}

/// Semilog line with linear `X` and base-10 log `Y`: `Y = 10^(Slope * X + YIntercept)`.
/// Reference: Motulsky & Christopoulos (2004).
pub(super) struct SemilogXLinYLog;

impl ParametricModel for SemilogXLinYLog {
    impl_static_meta!("semilog_x_lin_y_log", "Semilog line (X linear, Y log)", EquationCategory::StandardCurve, ["Slope", "YIntercept"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 2) {
            return None;
        }
        let exp = params[0] * x0 + params[1];
        if !exp.is_finite() || !(-300.0..=300.0).contains(&exp) {
            return None;
        }
        let y = 10.0_f64.powf(exp);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let exp = params[0] * x0 + params[1];
        if !exp.is_finite() || !(-300.0..=300.0).contains(&exp) {
            return false;
        }
        let y = 10.0_f64.powf(exp);
        let factor = y * core::f64::consts::LN_10;
        out[0] = factor * x0;
        out[1] = factor;
        out[..2].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> =
            points.iter().filter(|p| p.x0().is_finite() && p.y.is_finite() && p.y > 0.0).map(|p| (p.x0(), p.y.log10())).collect();
        if pairs.len() >= 2 {
            let (slope, intercept) = estimate_ols_from_pairs(&pairs);
            if slope.is_finite() && intercept.is_finite() {
                return vec![slope, intercept];
            }
        }
        vec![0.1, 0.0]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = 10^{{{} \\cdot X + {}}}", ctx.val("Slope", "\\text{Slope}"), ctx.val("YIntercept", "\\text{YIntercept}")))
    }
}

/// Power-law standard curve in log10-log10 form: `Y = 10^(Slope * log10(X) + LogYIntercept)`.
/// Reference: the allometric power law of Huxley (1932) written in log-log form.
pub(super) struct LogLogLine;

impl ParametricModel for LogLogLine {
    impl_static_meta!("log_log_line", "Log-log regression line", EquationCategory::StandardCurve, ["Slope", "LogYIntercept"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 <= 0.0 || !all_finite_params(params, 2) {
            return None;
        }
        let exponent = params[0] * x0.log10() + params[1];
        let y = 10.0_f64.powf(exponent);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || x0 <= 0.0 || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let Some(y) = self.eval(x, params, 0) else {
            return false;
        };
        out[0] = y * x0.ln();
        out[1] = y * core::f64::consts::LN_10;
        out[0].is_finite() && out[1].is_finite()
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> = points
            .iter()
            .filter(|p| p.x0() > 0.0 && p.y > 0.0 && p.x0().is_finite() && p.y.is_finite())
            .map(|p| (p.x0().log10(), p.y.log10()))
            .collect();
        let (slope, log_intercept) = estimate_ols_from_pairs(&pairs);
        vec![slope, log_intercept]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = 10^{{{} \\cdot \\log(X) + {}}}", ctx.val("Slope", "\\text{Slope}"), ctx.val("LogYIntercept", "\\text{LogYIntercept}")))
    }
}

/// Probit percentage curve: `Y = NormalCdf(Slope * X + Intercept) * 100`.
/// Reference: Finney (1971). Uses the modern normal-equivalent-deviate scale (no classical `+5`
/// probit offset).
pub(super) struct ProbitLine;

impl ParametricModel for ProbitLine {
    impl_static_meta!("probit_line", "Probit curve", EquationCategory::StandardCurve, ["Slope", "Intercept"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 2) {
            return None;
        }
        let z = params[0] * x0 + params[1];
        if !z.is_finite() {
            return None;
        }
        let y = curvebook_math::dist::norm_cdf(z) * 100.0;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 2 || out.len() < 2 {
            return false;
        }
        let z = params[0] * x0 + params[1];
        if !z.is_finite() {
            return false;
        }
        let scale = 100.0 * curvebook_math::dist::norm_pdf(z);
        out[0] = scale * x0;
        out[1] = scale;
        out[0].is_finite() && out[1].is_finite()
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let pairs: Vec<(f64, f64)> = points
            .iter()
            .filter(|p| p.x0().is_finite() && p.y.is_finite())
            .filter_map(|p| {
                let prob = (p.y / 100.0).clamp_or_lo(0.01, 0.99);
                curvebook_math::dist::norm_ppf(prob).ok().map(|z| (p.x0(), z))
            })
            .collect();
        let (slope, intercept) = estimate_ols_from_pairs(&pairs);
        vec![slope, intercept]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = 100 \\cdot \\Phi({} \\cdot X + {})", ctx.val("Slope", "\\text{Slope}"), ctx.val("Intercept", "\\text{Intercept}")))
    }
}
