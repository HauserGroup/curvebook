//! Analytical preset evaluation and first-order derivatives for mathematical transforms.

use curvebook_doc::MathTransformPreset;
use curvebook_math::dist;

use crate::error::TransformError;

pub(super) fn check_finite(v: f64, label: &str) -> Result<(), TransformError> {
    if !v.is_finite() {
        return Err(TransformError::InvalidSpec { message: format!("{label} requires a finite constant, got {v}") });
    }
    Ok(())
}

pub(super) fn validate_preset(preset: MathTransformPreset) -> Result<(), TransformError> {
    match preset {
        MathTransformPreset::LinearScale { slope, intercept } => {
            check_finite(slope, "LinearScale slope")?;
            check_finite(intercept, "LinearScale intercept")?;
        }
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            check_finite(molar_unit_factor, "molar_unit_factor")?;
            if molar_unit_factor <= 0.0 {
                return Err(TransformError::InvalidSpec { message: format!("molar_unit_factor must be > 0, got {molar_unit_factor}") });
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn eval_preset(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then(|| v.ln()),
        MathTransformPreset::Log10 => (v > 0.0).then(|| v.log10()),
        MathTransformPreset::Log2 => (v > 0.0).then(|| v.log2()),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v)),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then(|| 1.0 / v),
        MathTransformPreset::Sqrt => (v >= 0.0).then(|| v.sqrt()),
        MathTransformPreset::Square => Some(v * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then(|| v.ln() - (-v).ln_1p()),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                dist::norm_ppf(v).ok().map(|z| 5.0 + z)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (0.0..=1.0).contains(&v).then(|| v.sqrt().asin()),
        MathTransformPreset::LinearScale { slope, intercept } => Some(slope * v + intercept),
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| -(v.log10() + molar_unit_factor.log10()))
        }
    }
}

pub(super) fn eval_preset_derivative(preset: MathTransformPreset, v: f64) -> Option<f64> {
    match preset {
        MathTransformPreset::Ln => (v > 0.0).then(|| 1.0 / v),
        MathTransformPreset::Log10 => (v > 0.0).then(|| 1.0 / (v * std::f64::consts::LN_10)),
        MathTransformPreset::Log2 => (v > 0.0).then(|| 1.0 / (v * std::f64::consts::LN_2)),
        MathTransformPreset::Exp10 => Some(10.0_f64.powf(v) * std::f64::consts::LN_10),
        MathTransformPreset::Exp => Some(v.exp()),
        MathTransformPreset::Reciprocal => (v != 0.0).then(|| -1.0 / (v * v)),
        MathTransformPreset::Sqrt => (v > 0.0).then(|| 0.5 / v.sqrt()),
        MathTransformPreset::Square => Some(2.0 * v),
        MathTransformPreset::Logit => (v > 0.0 && v < 1.0).then(|| 1.0 / (v * (1.0 - v))),
        MathTransformPreset::Probit => {
            if v > 0.0 && v < 1.0 {
                let z = dist::norm_ppf(v).ok()?;
                let pdf = dist::norm_pdf(z);
                (pdf > 0.0).then(|| 1.0 / pdf)
            } else {
                None
            }
        }
        MathTransformPreset::ArcsinSqrt => (v > 0.0 && v < 1.0).then(|| 0.5 / (v * (1.0 - v)).sqrt()),
        MathTransformPreset::LinearScale { slope, .. } => Some(slope),
        MathTransformPreset::ConcentrationToNegativeLogM { molar_unit_factor } => {
            (v > 0.0 && molar_unit_factor > 0.0).then(|| -1.0 / (v * std::f64::consts::LN_10))
        }
    }
}
