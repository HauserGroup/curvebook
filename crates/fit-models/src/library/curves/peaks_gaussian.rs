//! Gaussian, log-normal, cumulative Gaussian, Lorentzian, and Weibull peak built-in curve models.
//!
//! Full references are listed in [`super`].

use crate::library::{
    ModelMeta, ParametricModel, all_finite_params, checked_eval_1d, data_x_min_max, data_y_min_max, positive_or_default, push_finite_scalar, safe_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};

/// Gaussian peak `Y = Baseline + Amplitude * exp(-0.5 * ((X - Mean) / SD)^2)` (unnormalised:
/// `Amplitude` is the peak height, not an area).
/// Reference: Gaussian line shape, Bevington & Robinson (2003) ch. 2.
pub(super) struct GaussianCurve {
    pub(super) meta: ModelMeta,
    pub(super) with_baseline: bool,
}

impl ParametricModel for GaussianCurve {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        let p_len = if self.with_baseline { 4 } else { 3 };
        if !x0.is_finite() || !all_finite_params(params, p_len) {
            return None;
        }
        let (base, amp, mean, sd) =
            if self.with_baseline { (params[0], params[1], params[2], params[3]) } else { (0.0, params[0], params[1], params[2]) };
        if sd.abs() < 1e-15 {
            return None;
        }
        let z = (x0 - mean) / sd;
        let y = base + amp * safe_exp(-0.5 * z * z)?;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let peak_x = points
            .iter()
            .filter(|p| p.x0().is_finite() && p.y.is_finite())
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .map_or(0.5 * (xmin + xmax), |p| p.x0());
        let sd = positive_or_default((xmax - xmin) / 6.0, 1e-3);
        if self.with_baseline { vec![ymin, ymax - ymin, peak_x, sd] } else { vec![ymax, peak_x, sd] }
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let amp = ctx.val("Amplitude", "\\text{Amplitude}");
        let mean = ctx.val("Mean", "\\text{Mean}");
        let sd = ctx.val("SD", "\\text{SD}");
        if self.with_baseline {
            Some(format!(
                "Y = {} + {amp} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{X - {mean}}}{{{sd}}})^{{2}})",
                ctx.val("Baseline", "\\text{Baseline}")
            ))
        } else {
            Some(format!("Y = {amp} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{X - {mean}}}{{{sd}}})^{{2}})"))
        }
    }
}

/// Area-parameterised Gaussian peak:
/// `Y = (Area / (SD * sqrt(2 * pi))) * exp(-0.5 * ((X - Mean) / SD)^2)`.
///
/// Reference: Bevington & Robinson (2003) ch. 2; Motulsky & Christopoulos (2004).
pub(super) struct GaussianArea;

impl ParametricModel for GaussianArea {
    impl_static_meta!("gaussian_area", "Gaussian (area)", EquationCategory::Gaussian, ["Area", "Mean", "SD"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || params.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [area, mean, sd] = [params[0], params[1], params[2]];
        if sd <= 0.0 {
            return None;
        }
        let z = (x0 - mean) / sd;
        let e = safe_exp(-0.5 * z * z)?;
        let inv_sqrt_2pi = 1.0 / (2.0 * core::f64::consts::PI).sqrt();
        let y = (area * inv_sqrt_2pi / sd) * e;
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || params.len() < 3 || out.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return false;
        }
        let [area, mean, sd] = [params[0], params[1], params[2]];
        if sd <= 0.0 {
            return false;
        }
        let z = (x0 - mean) / sd;
        let Some(e) = safe_exp(-0.5 * z * z) else {
            return false;
        };
        let inv_sqrt_2pi = 1.0 / (2.0 * core::f64::consts::PI).sqrt();
        let phi = (inv_sqrt_2pi / sd) * e;
        let y = area * phi;
        out[0] = phi;
        out[1] = y * z / sd;
        out[2] = y * (z * z - 1.0) / sd;
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let peak_x = points
            .iter()
            .filter(|p| p.x0().is_finite() && p.y.is_finite())
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .map_or(0.5 * (xmin + xmax), |p| p.x0());
        let sd = positive_or_default((xmax - xmin) / 6.0, 1e-3);
        let area = ymax * sd * (2.0 * core::f64::consts::PI).sqrt();
        vec![area, peak_x, sd]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-15), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 && params[0].is_finite() && params[2].is_finite() && params[2] > 0.0 {
            let amp = params[0] / (params[2] * (2.0 * core::f64::consts::PI).sqrt());
            let fwhm = 2.0 * (2.0 * core::f64::consts::LN_2).sqrt() * params[2];
            push_finite_scalar(&mut out, "Amplitude", amp);
            push_finite_scalar(&mut out, "Area", params[0]);
            push_finite_scalar(&mut out, "FWHM", fwhm);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let sd = ctx.val("SD", "\\text{SD}");
        Some(format!(
            "Y = \\frac{{{}}}{{{sd} \\cdot \\sqrt{{2\\pi}}}} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{X - {}}}{{{sd}}})^{{2}})",
            ctx.val("Area", "\\text{Area}"),
            ctx.val("Mean", "\\text{Mean}"),
        ))
    }
}

/// Sum of two unnormalised Gaussian peaks (no baseline).
/// Reference: Gaussian line shape, Bevington & Robinson (2003) ch. 2.
pub(super) struct TwoGaussians;

impl ParametricModel for TwoGaussians {
    impl_static_meta!("sum_of_two_gaussians", "Sum of two Gaussians", EquationCategory::Peak, ["Amp1", "Mean1", "SD1", "Amp2", "Mean2", "SD2"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 6) {
            return None;
        }
        let (a1, m1, s1, a2, m2, s2) = (params[0], params[1], params[2], params[3], params[4], params[5]);
        if s1.abs() < 1e-15 || s2.abs() < 1e-15 {
            return None;
        }
        let z1 = (x0 - m1) / s1;
        let z2 = (x0 - m2) / s2;
        let y = a1 * safe_exp(-0.5 * z1 * z1)? + a2 * safe_exp(-0.5 * z2 * z2)?;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let raw_span = (xmax - xmin).max(0.0);
        let width = positive_or_default(raw_span, 1.0) / 8.0;
        vec![ymax, xmin + 0.35 * raw_span, width, 0.5 * ymax, xmin + 0.65 * raw_span, width]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{X - {}}}{{{}}})^{{2}}) + {} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{X - {}}}{{{}}})^{{2}})",
            ctx.val("Amp1", "A_1"),
            ctx.val("Mean1", "\\mu_1"),
            ctx.val("SD1", "\\sigma_1"),
            ctx.val("Amp2", "A_2"),
            ctx.val("Mean2", "\\mu_2"),
            ctx.val("SD2", "\\sigma_2"),
        ))
    }
}

/// Log-normal-shaped peak `Y = Amplitude * exp(-0.5 * (ln(X / GeoMean) / ln(GeoSD))^2)`,
/// parameterised by the geometric mean and the multiplicative (geometric) standard deviation.
/// Reference: Limpert, Stahel & Abbt (2001) (median `mu*` and multiplicative SD `sigma*` form).
pub(super) struct LogGaussian;

impl ParametricModel for LogGaussian {
    impl_static_meta!("log_gaussian", "Log Gaussian", EquationCategory::Peak, ["Amplitude", "GeoMean", "GeoSD"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 3) {
            return None;
        }
        let (amp, gmean, gsd) = (params[0], params[1], params[2]);
        if x0 <= 0.0 || gmean <= 0.0 || gsd <= 1.0 {
            return None;
        }
        let z = (x0 / gmean).ln() / gsd.ln();
        let y = amp * safe_exp(-0.5 * z * z)?;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let ((_, ymax), (xmin, xmax)) = (data_y_min_max(points), data_x_min_max(points));
        let hi = positive_or_default(xmax, 1e-3);
        vec![ymax, positive_or_default(xmin, 0.1 * hi).sqrt() * hi.sqrt(), 2.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-30), None), (Some(1.0 + 1e-9), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{\\ln(X / {})}}{{\\ln({})}})^{{2}})",
            ctx.val("Amplitude", "\\text{Amplitude}"),
            ctx.denom("GeoMean", "\\text{GeoMean}"),
            ctx.val("GeoSD", "\\text{GeoSD}"),
        ))
    }
}

/// Area-scaled lognormal peak:
/// `Y = (A / X) * exp(-0.5 * (ln(X / GeoMean) / ln(GeoSD))^2)` (`X > 0`, `GeoMean > 0`, `GeoSD > 1`),
/// with integrated area `Area = A * sqrt(2 * pi) * ln(GeoSD)` and peak amplitude at
/// `Mode = GeoMean * exp(-ln(GeoSD)^2)`.
///
/// Reference: Limpert, Stahel & Abbt (2001).
pub(super) struct LognormalArea;

impl ParametricModel for LognormalArea {
    impl_static_meta!("lognormal_area", "Lognormal (area)", EquationCategory::Peak, ["A", "GeoMean", "GeoSD"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || x0 <= 0.0 || params.len() < 3 || !params[..3].iter().all(|v| v.is_finite()) {
            return None;
        }
        let [a, gmean, gsd] = [params[0], params[1], params[2]];
        if gmean <= 0.0 || gsd <= 1.0 {
            return None;
        }
        let sigma = gsd.ln();
        let z = (x0 / gmean).ln() / sigma;
        let e = safe_exp(-0.5 * z * z)?;
        let y = (a / x0) * e;
        y.is_finite().then_some(y)
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let ((_, ymax), (xmin, xmax)) = (data_y_min_max(points), data_x_min_max(points));
        let hi = positive_or_default(xmax, 1e-3);
        let gmean = positive_or_default(xmin, 0.1 * hi).sqrt() * hi.sqrt();
        vec![ymax * gmean, gmean, 2.0]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-15), None), (Some(1.0 + 1e-9), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 && params[0].is_finite() && params[1].is_finite() && params[2].is_finite() && params[1] > 0.0 && params[2] > 1.0 {
            let sigma = params[2].ln();
            let area = params[0] * (2.0 * core::f64::consts::PI).sqrt() * sigma;
            let mode = params[1] * (-sigma * sigma).exp();
            let amp = (params[0] / params[1]) * (0.5 * sigma * sigma).exp();
            if amp.is_finite() {
                out.push(DerivedScalar::new("Amplitude", amp, None));
            }
            if area.is_finite() {
                out.push(DerivedScalar::new("Area", area, None));
            }
            if mode.is_finite() {
                out.push(DerivedScalar::new("Mode", mode, None));
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = \\frac{{{}}}{{X}} \\cdot \\exp(-\\frac{{1}}{{2}} \\cdot (\\frac{{\\ln(X / {})}}{{\\ln({})}})^{{2}})",
            ctx.val("A", "A"),
            ctx.denom("GeoMean", "\\text{GeoMean}"),
            ctx.val("GeoSD", "\\text{GeoSD}"),
        ))
    }
}

/// Cumulative Gaussian `Y = Bottom + (Top - Bottom) * Phi((X - Mean) / SD)`.
/// Reference: normal-sigmoid (probit) response curve, Finney (1971).
pub(super) struct CumulativeGaussian;

impl ParametricModel for CumulativeGaussian {
    impl_static_meta!("cumulative_gaussian", "Cumulative Gaussian", EquationCategory::Gaussian, ["Bottom", "Top", "Mean", "SD"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (bottom, top, mean, sd) = (params[0], params[1], params[2], params[3]);
        if sd <= 0.0 {
            return None;
        }
        let z = (x0 - mean) / sd;
        if !z.is_finite() {
            return None;
        }
        let cdf = curvebook_math::dist::norm_cdf(z);
        let y = bottom + (top - bottom) * cdf;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymin, ymax, 0.5 * xmin + 0.5 * xmax, positive_or_default((xmax - xmin) / 6.0, 1e-3)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (None, None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let bot = ctx.val("Bottom", "\\text{Bottom}");
        Some(format!(
            "Y = {bot} + ({} - {bot}) \\cdot \\frac{{1}}{{2}} \\cdot (1 + \\erf(\\frac{{X - {}}}{{{} \\cdot \\sqrt{{2}}}}))",
            ctx.val("Top", "\\text{Top}"),
            ctx.val("Mean", "\\text{Mean}"),
            ctx.val("SD", "\\text{SD}"),
        ))
    }
}

/// Fixed-scale Cumulative Gaussian (`100 * Phi((X - Mean) / SD)` or `Phi((X - Mean) / SD)`).
/// Reference: Finney (1971).
pub(super) struct CumulativeGaussianScaled {
    pub(super) meta: ModelMeta,
    scale: f64,
}

impl CumulativeGaussianScaled {
    pub(super) fn percent() -> Self {
        Self {
            meta: ModelMeta::new("cumulative_gaussian_percent", "Cumulative Gaussian (percentages)", EquationCategory::Gaussian, &["Mean", "SD"]),
            scale: 100.0,
        }
    }

    pub(super) fn fraction() -> Self {
        Self {
            meta: ModelMeta::new("cumulative_gaussian_fraction", "Cumulative Gaussian (fractions)", EquationCategory::Gaussian, &["Mean", "SD"]),
            scale: 1.0,
        }
    }
}

impl ParametricModel for CumulativeGaussianScaled {
    impl_meta_methods!();

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 2) {
            return None;
        }
        let (mean, sd) = (params[0], params[1]);
        if sd <= 0.0 {
            return None;
        }
        let z = (x0 - mean) / sd;
        if !z.is_finite() {
            return None;
        }
        let y = self.scale * curvebook_math::dist::norm_cdf(z);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let (mean, sd) = (params[0], params[1]);
        if sd <= 0.0 {
            return false;
        }
        let z = (x0 - mean) / sd;
        if !z.is_finite() {
            return false;
        }
        let pdf = curvebook_math::dist::norm_pdf(z);
        out[0] = -self.scale * pdf / sd;
        out[1] = -self.scale * pdf * z / sd;
        out[..2].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (xmin, xmax) = data_x_min_max(points);
        vec![0.5 * xmin + 0.5 * xmax, positive_or_default((xmax - xmin) / 6.0, 1e-3)]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-15), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let mean = ctx.val("Mean", "\\text{Mean}");
        let sd = ctx.val("SD", "\\text{SD}");
        if (self.scale - 100.0).abs() < 1e-9 {
            Some(format!("Y = 100 \\cdot \\Phi(\\frac{{X - {mean}}}{{{sd}}})"))
        } else {
            Some(format!("Y = \\Phi(\\frac{{X - {mean}}}{{{sd}}})"))
        }
    }
}

/// Cumulative Gaussian scaled to total count `N`: `Y = N * Phi((X - Mean) / SD)`.
/// Reference: Finney (1971).
pub(super) struct CumulativeGaussianCounts;

impl ParametricModel for CumulativeGaussianCounts {
    impl_static_meta!("cumulative_gaussian_counts", "Cumulative Gaussian (counts)", EquationCategory::Gaussian, ["N", "Mean", "SD"]);

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 3) {
            return None;
        }
        let (n, mean, sd) = (params[0], params[1], params[2]);
        if sd <= 0.0 {
            return None;
        }
        let z = (x0 - mean) / sd;
        if !z.is_finite() {
            return None;
        }
        let y = n * curvebook_math::dist::norm_cdf(z);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 3) || out.len() < 3 {
            return false;
        }
        let (n, mean, sd) = (params[0], params[1], params[2]);
        if sd <= 0.0 {
            return false;
        }
        let z = (x0 - mean) / sd;
        if !z.is_finite() {
            return false;
        }
        let cdf = curvebook_math::dist::norm_cdf(z);
        let pdf = curvebook_math::dist::norm_pdf(z);
        out[0] = cdf;
        out[1] = -n * pdf / sd;
        out[2] = -n * pdf * z / sd;
        out[..3].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![positive_or_default(ymax, 1.0), 0.5 * xmin + 0.5 * xmax, positive_or_default((xmax - xmin) / 6.0, 1e-3)]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(Some(0.0), None), (None, None), (Some(1e-15), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!("Y = {} \\cdot \\Phi(\\frac{{X - {}}}{{{}}})", ctx.val("N", "N"), ctx.val("Mean", "\\text{Mean}"), ctx.val("SD", "\\text{SD}")))
    }
}

/// Lorentzian (Cauchy) peak `Y = Amplitude / (1 + ((X - Center) / Width)^2)`, where
/// `Width` is the half-width at half maximum (HWHM) and derived `FWHM = 2 * Width`.
/// Reference: Lorentzian distribution, Bevington & Robinson (2003) ch. 2.
pub(super) struct LorentzianPeak;

impl ParametricModel for LorentzianPeak {
    impl_static_meta!("lorentzian", "Lorentzian", EquationCategory::Peak, ["Amplitude", "Center", "Width"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 3) {
            return None;
        }
        let (amp, center, width) = (params[0], params[1], params[2]);
        if width <= 0.0 {
            return None;
        }
        let z = (x0 - center) / width;
        let y = amp / (1.0 + z * z);
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 3) || out.len() < 3 {
            return false;
        }
        let (amp, center, width) = (params[0], params[1], params[2]);
        if width <= 0.0 {
            return false;
        }
        let z = (x0 - center) / width;
        let denom = 1.0 + z * z;
        let inv_d = 1.0 / denom;
        let inv_d2 = inv_d * inv_d;
        out[0] = inv_d;
        out[1] = 2.0 * amp * z * inv_d2 / width;
        out[2] = 2.0 * amp * z * z * inv_d2 / width;
        out[..3].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let peak_x = points
            .iter()
            .filter(|p| p.x0().is_finite() && p.y.is_finite())
            .max_by(|a, b| a.y.total_cmp(&b.y))
            .map_or(0.5 * (xmin + xmax), |p| p.x0());
        vec![ymax, peak_x, positive_or_default((xmax - xmin) / 8.0, 1e-3)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-15), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 && params[2].is_finite() && params[2] > 0.0 {
            push_finite_scalar(&mut out, "FWHM", 2.0 * params[2]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = \\frac{{{}}}{{1 + (\\frac{{X - {}}}{{{}}})^{{2}}}}",
            ctx.val("Amplitude", "\\text{Amplitude}"),
            ctx.val("Center", "\\text{Center}"),
            ctx.val("Width", "\\text{Width}"),
        ))
    }
}

/// Sum of two HWHM Lorentzian (Cauchy) peaks:
/// `Y = Amplitude1 / (1 + ((X - Center1) / Width1)^2) + Amplitude2 / (1 + ((X - Center2) / Width2)^2)`.
/// Reference: Bevington & Robinson (2003) ch. 2.
pub(super) struct TwoLorentzians;

impl ParametricModel for TwoLorentzians {
    impl_static_meta!(
        "sum_of_two_lorentzians",
        "Sum of two Lorentzians",
        EquationCategory::Peak,
        ["Amplitude1", "Center1", "Width1", "Amplitude2", "Center2", "Width2"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 6) {
            return None;
        }
        let (a1, c1, w1, a2, c2, w2) = (params[0], params[1], params[2], params[3], params[4], params[5]);
        if w1 <= 0.0 || w2 <= 0.0 {
            return None;
        }
        let z1 = (x0 - c1) / w1;
        let z2 = (x0 - c2) / w2;
        let y = a1 / (1.0 + z1 * z1) + a2 / (1.0 + z2 * z2);
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 6) || out.len() < 6 {
            return false;
        }
        let (a1, c1, w1, a2, c2, w2) = (params[0], params[1], params[2], params[3], params[4], params[5]);
        if w1 <= 0.0 || w2 <= 0.0 {
            return false;
        }
        let z1 = (x0 - c1) / w1;
        let d1 = 1.0 / (1.0 + z1 * z1);
        out[0] = d1;
        out[1] = 2.0 * a1 * z1 * d1 * d1 / w1;
        out[2] = 2.0 * a1 * z1 * z1 * d1 * d1 / w1;

        let z2 = (x0 - c2) / w2;
        let d2 = 1.0 / (1.0 + z2 * z2);
        out[3] = d2;
        out[4] = 2.0 * a2 * z2 * d2 * d2 / w2;
        out[5] = 2.0 * a2 * z2 * z2 * d2 * d2 / w2;
        out[..6].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let span = (xmax - xmin).max(0.0);
        let width = positive_or_default(span / 12.0, 1e-3);
        vec![ymax, xmin + 0.35 * span, width, 0.5 * ymax, xmin + 0.65 * span, width]
    }

    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-15), None), (None, None), (None, None), (Some(1e-15), None)]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 6 {
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "FWHM1", 2.0 * params[2]);
            }
            if params[5].is_finite() && params[5] > 0.0 {
                push_finite_scalar(&mut out, "FWHM2", 2.0 * params[5]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = \\frac{{{}}}{{1 + (\\frac{{X - {}}}{{{}}})^{{2}}}} + \\frac{{{}}}{{1 + (\\frac{{X - {}}}{{{}}})^{{2}}}}",
            ctx.val("Amplitude1", "A_1"),
            ctx.val("Center1", "c_1"),
            ctx.val("Width1", "w_1"),
            ctx.val("Amplitude2", "A_2"),
            ctx.val("Center2", "c_2"),
            ctx.val("Width2", "w_2"),
        ))
    }
}

/// Scaled Weibull density `Y = Amplitude * (k / lambda) * (X / lambda)^(k - 1) * exp(-(X / lambda)^k)`
/// with `Scale = lambda`, `Shape = k` (`Amplitude` is the area under the curve).
/// Reference: Weibull (1951).
pub(super) struct WeibullPeak;

impl ParametricModel for WeibullPeak {
    impl_static_meta!("weibull_peak", "Weibull density curve", EquationCategory::Peak, ["Amplitude", "Scale", "Shape"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let (x0, [amp, scale, shape]) = checked_eval_1d::<3>(x, params)?;
        if x0 < 0.0 || scale <= 0.0 || shape <= 0.0 {
            return None;
        }
        if x0 == 0.0 {
            if (shape - 1.0).abs() <= 1e-15 {
                let y = amp / scale;
                return y.is_finite().then_some(y);
            }
            return (shape > 1.0).then_some(0.0);
        }
        let u = x0 / scale;
        if !u.is_finite() {
            return None;
        }
        let e = safe_exp(-u.powf(shape))?;
        let y = amp * (shape / scale) * u.powf(shape - 1.0) * e;
        y.is_finite().then_some(y)
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (_, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        vec![ymax * positive_or_default(xmax - xmin, 1.0), positive_or_default(xmax.abs(), 1.0) * 0.5, 2.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-30), None), (Some(1e-30), None)]
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let shape = ctx.val("Shape", "\\text{Shape}");
        let scale = ctx.val("Scale", "\\text{Scale}");
        Some(format!(
            "Y = {} \\cdot \\frac{{{shape}}}{{{scale}}} \\cdot (\\frac{{X}}{{{scale}}})^{{{shape} - 1}} \\cdot \\exp(-(\\frac{{X}}{{{scale}}})^{{{shape}}})",
            ctx.val("Amplitude", "\\text{Amplitude}"),
        ))
    }
}
