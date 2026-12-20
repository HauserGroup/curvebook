//! Periodic, damped sinusoidal, and sinc wave built-in curve models.
//!
//! Full references are listed in [`super`].

use crate::library::{
    ModelMeta, ParametricModel, all_finite_params, data_x_min_max, data_y_min_max, positive_or_default, push_finite_scalar, safe_exp,
};
use crate::types::{DataPoint, DerivedScalar, EquationCategory};

/// Sine wave parameterized by `Wavelength` (with optional nonzero `Baseline`):
/// `Y = [Baseline +] Amplitude * sin(2 * pi * X / Wavelength + PhaseShift)` (`Wavelength > 0`,
/// `PhaseShift` in radians), with derived `Frequency = 1 / Wavelength`.
/// Reference: sinusoid fitting, Bloomfield (2000).
pub(super) struct SineWave {
    pub(super) meta: ModelMeta,
    pub(super) with_baseline: bool,
}

impl ParametricModel for SineWave {
    impl_meta_methods!();
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        let p_len = self.meta.params.len();
        if !t.is_finite() || !all_finite_params(params, p_len) {
            return None;
        }
        let (amp, wavelength, phase) = (params[0], params[1], params[2]);
        if wavelength <= 0.0 {
            return None;
        }
        let osc = amp * (2.0 * core::f64::consts::PI * t / wavelength + phase).sin();
        let y = if self.with_baseline { params[3] + osc } else { osc };
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        let p_len = self.meta.params.len();
        if !t.is_finite() || !all_finite_params(params, p_len) || out.len() < p_len {
            return false;
        }
        let (amp, wavelength, phase) = (params[0], params[1], params[2]);
        if wavelength <= 0.0 {
            return false;
        }
        let angle = 2.0 * core::f64::consts::PI * t / wavelength + phase;
        let (s, c) = angle.sin_cos();
        out[0] = s;
        out[1] = -amp * c * (2.0 * core::f64::consts::PI * t) / (wavelength * wavelength);
        out[2] = amp * c;
        if self.with_baseline {
            out[3] = 1.0;
        }
        out[..p_len].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let wavelength = positive_or_default(xmax - xmin, 1.0);
        if self.with_baseline {
            vec![0.5 * (ymax - ymin), wavelength, 0.0, 0.5 * ymax + 0.5 * ymin]
        } else {
            vec![positive_or_default(ymax.abs().max(ymin.abs()), 1.0), wavelength, 0.0]
        }
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        if self.with_baseline {
            vec![(None, None), (Some(1e-15), None), (None, None), (None, None)]
        } else {
            vec![(None, None), (Some(1e-15), None), (None, None)]
        }
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 && params[1].is_finite() && params[1] > 0.0 {
            push_finite_scalar(&mut out, "Frequency", 1.0 / params[1]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let amp = ctx.val("Amplitude", "\\text{Amplitude}");
        let wl = ctx.val("Wavelength", "\\text{Wavelength}");
        let ph = ctx.val("PhaseShift", "\\text{PhaseShift}");
        if self.with_baseline {
            Some(format!("Y = {amp} \\cdot \\sin(\\frac{{2\\pi \\cdot X}}{{{wl}}} + {ph}) + {}", ctx.val("Baseline", "\\text{Baseline}")))
        } else {
            Some(format!("Y = {amp} \\cdot \\sin(\\frac{{2\\pi \\cdot X}}{{{wl}}} + {ph})"))
        }
    }
}

/// Damped sine wave parameterized by `Wavelength` (canonical zero-baseline form):
/// `Y = Amplitude * exp(-K * X) * sin(2 * pi * X / Wavelength + PhaseShift)` (`Wavelength > 0`,
/// `PhaseShift` in radians), with derived `Frequency = 1 / Wavelength` and `HalfLife = ln(2) / K`.
/// Reference: Bloomfield (2000); under-damped linear oscillator decay.
pub(super) struct DampedSineWave;

impl ParametricModel for DampedSineWave {
    impl_static_meta!("damped_sine_wave", "Damped sine wave", EquationCategory::SineWave, ["Amplitude", "K", "Wavelength", "PhaseShift"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (amp, k, wavelength, phase) = (params[0], params[1], params[2], params[3]);
        if wavelength <= 0.0 {
            return None;
        }
        let e = safe_exp(-k * t)?;
        let y = amp * e * (2.0 * core::f64::consts::PI * t / wavelength + phase).sin();
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 4) || out.len() < 4 {
            return false;
        }
        let (amp, k, wavelength, phase) = (params[0], params[1], params[2], params[3]);
        if wavelength <= 0.0 {
            return false;
        }
        let Some(e) = safe_exp(-k * t) else {
            return false;
        };
        let angle = 2.0 * core::f64::consts::PI * t / wavelength + phase;
        let (s, c) = angle.sin_cos();
        out[0] = e * s;
        out[1] = -t * amp * e * s;
        out[2] = -amp * e * c * (2.0 * core::f64::consts::PI * t) / (wavelength * wavelength);
        out[3] = amp * e * c;
        out[..4].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let amp = positive_or_default(ymax.abs().max(ymin.abs()), 1.0);
        let span = positive_or_default(xmax - xmin, 1.0);
        vec![amp, 0.1 / span, span, 0.0]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (None, None), (Some(1e-15), None), (None, None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 3 {
            if params[2].is_finite() && params[2] > 0.0 {
                push_finite_scalar(&mut out, "Frequency", 1.0 / params[2]);
            }
            if params[1].is_finite() && params[1] > 0.0 {
                push_finite_scalar(&mut out, "HalfLife", core::f64::consts::LN_2 / params[1]);
            }
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} \\cdot \\exp(-{} \\cdot X) \\cdot \\sin(\\frac{{2\\pi \\cdot X}}{{{}}} + {})",
            ctx.val("Amplitude", "\\text{Amplitude}"),
            ctx.val("K", "K"),
            ctx.val("Wavelength", "\\text{Wavelength}"),
            ctx.val("PhaseShift", "\\text{PhaseShift}"),
        ))
    }
}

/// Sinc wave parameterized by `Wavelength`: `Y = Amplitude * sin(u) / u` with
/// `u = 2 * pi * X / Wavelength` (`Y = Amplitude` at `u = 0`), with derived `Frequency = 1 / Wavelength`.
/// Reference: Bracewell (2000).
pub(super) struct SincWave;

impl ParametricModel for SincWave {
    impl_static_meta!("sinc_wave", "Sinc function", EquationCategory::SineWave, ["Amplitude", "Wavelength"]);
    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let x0 = x.first().copied()?;
        if !x0.is_finite() || !all_finite_params(params, 2) {
            return None;
        }
        let (amp, wavelength) = (params[0], params[1]);
        if wavelength <= 0.0 {
            return None;
        }
        let u = 2.0 * core::f64::consts::PI * x0 / wavelength;
        if !u.is_finite() {
            return None;
        }
        let s = if u.abs() < 1e-12 { 1.0 } else { u.sin() / u };
        let y = amp * s;
        y.is_finite().then_some(y)
    }
    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&x0) = x.first() else {
            return false;
        };
        if !x0.is_finite() || !all_finite_params(params, 2) || out.len() < 2 {
            return false;
        }
        let (amp, wavelength) = (params[0], params[1]);
        if wavelength <= 0.0 {
            return false;
        }
        let u = 2.0 * core::f64::consts::PI * x0 / wavelength;
        if !u.is_finite() {
            return false;
        }
        let s = if u.abs() < 1e-12 { 1.0 } else { u.sin() / u };
        let ds_du = if u.abs() < 1e-6 { -u / 3.0 + (u * u * u) / 30.0 } else { (u * u.cos() - u.sin()) / (u * u) };
        out[0] = s;
        out[1] = amp * ds_du * (-u / wavelength);
        out[..2].iter().all(|v| v.is_finite())
    }
    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let amp = positive_or_default(ymax.abs().max(ymin.abs()), 1.0);
        vec![amp, positive_or_default((xmax - xmin) / 2.0, 1e-3)]
    }
    fn default_bounds(&self) -> Vec<(Option<f64>, Option<f64>)> {
        vec![(None, None), (Some(1e-15), None)]
    }
    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 && params[1].is_finite() && params[1] > 0.0 {
            push_finite_scalar(&mut out, "Frequency", 1.0 / params[1]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        let wl = ctx.denom("Wavelength", "\\text{Wavelength}");
        Some(format!("Y = {} \\cdot \\frac{{\\sin(2\\pi \\cdot X / {wl})}}{{2\\pi \\cdot X / {wl}}}", ctx.val("Amplitude", "\\text{Amplitude}")))
    }
}

/// Classic frequency-parameterized sine wave
/// `Y = Baseline + Amplitude * sin(2 * pi * Frequency * X + PhaseShift)`.
/// Reference: Bloomfield (2000).
pub(super) struct ClassicSineWave;

impl ParametricModel for ClassicSineWave {
    impl_static_meta!(
        "classic_sine_wave",
        "Sine wave (frequency, classic)",
        EquationCategory::SineWave,
        ["Amplitude", "Frequency", "PhaseShift", "Baseline"]
    );

    fn eval(&self, x: &[f64], params: &[f64], _dataset_index: usize) -> Option<f64> {
        let t = x.first().copied()?;
        if !t.is_finite() || !all_finite_params(params, 4) {
            return None;
        }
        let (amp, freq, phase, base) = (params[0], params[1], params[2], params[3]);
        let y = base + amp * (2.0 * core::f64::consts::PI * freq * t + phase).sin();
        y.is_finite().then_some(y)
    }

    fn grad(&self, x: &[f64], params: &[f64], _dataset_index: usize, out: &mut [f64]) -> bool {
        let Some(&t) = x.first() else {
            return false;
        };
        if !t.is_finite() || !all_finite_params(params, 4) || out.len() < 4 {
            return false;
        }
        let (amp, freq, phase) = (params[0], params[1], params[2]);
        let angle = 2.0 * core::f64::consts::PI * freq * t + phase;
        let (s, c) = angle.sin_cos();
        out[0] = s;
        out[1] = amp * c * (2.0 * core::f64::consts::PI * t);
        out[2] = amp * c;
        out[3] = 1.0;
        out[..4].iter().all(|v| v.is_finite())
    }

    fn initial_guess(&self, points: &[DataPoint]) -> Vec<f64> {
        let (ymin, ymax) = data_y_min_max(points);
        let (xmin, xmax) = data_x_min_max(points);
        let amp = 0.5 * (ymax - ymin);
        let base = 0.5 * ymax + 0.5 * ymin;
        let freq = 1.0 / positive_or_default(xmax - xmin, 1.0);
        vec![amp, freq, 0.0, base]
    }

    fn derived_transforms(&self, params: &[f64]) -> Vec<DerivedScalar> {
        let mut out = Vec::new();
        if params.len() >= 2 && params[1].is_finite() && params[1].abs() > 1e-15 {
            push_finite_scalar(&mut out, "Wavelength", 1.0 / params[1]);
        }
        out
    }
    fn format_tex(&self, ctx: &crate::tex_format::TexEquationCtx<'_>) -> Option<String> {
        Some(format!(
            "Y = {} + {} \\cdot \\sin(2\\pi \\cdot {} \\cdot X + {})",
            ctx.val("Baseline", "\\text{Baseline}"),
            ctx.val("Amplitude", "\\text{Amplitude}"),
            ctx.factor("Frequency", "\\text{Frequency}"),
            ctx.val("PhaseShift", "\\text{PhaseShift}"),
        ))
    }
}
