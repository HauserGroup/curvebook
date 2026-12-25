//! Numerical primitives, special functions, tail-safe probability distributions, dense linear
//! algebra, quadrature, root-finding, deterministic PRNG, and axis scale transforms for CurveBook.
//!
//! Layer L0 foundation crate: depends on no higher workspace crates; uses `serde` for schema
//! serialization alongside pure-std numerical kernels.
//! Governing spec: `docs/implementation/statistics-implementation.md` (§1), `docs/implementation/graphing-and-layouts.md` (§3.1),
//! and `docs/architecture.md`.
//!
//! # Example
//!
//! ```
//! use curvebook_math::{AxisScale, ConfidenceLevel, LogitDomain, PValueFormat};
//! use curvebook_math::dist::student_t_two_sided_p;
//! use curvebook_math::sum::SummaryMoments;
//!
//! let moments = SummaryMoments::from_slice(&[10.0, 12.0, 14.0, 16.0]).expect("finite sample");
//! assert_eq!(moments.count, 4);
//! assert_eq!(moments.mean, 13.0);
//! assert!((moments.sem().expect("n >= 2") - 1.290_994_448_735_805_6).abs() < 1e-14);
//!
//! let p = student_t_two_sided_p(4.0, 12.0).expect("valid df");
//! assert_eq!(PValueFormat::Apa.format_p(p), ".002");
//! assert_eq!(ConfidenceLevel::DEFAULT_95.alpha(), 0.05);
//!
//! let logit = AxisScale::Logit(LogitDomain::Proportion);
//! assert_eq!(logit.transform(0.5), Some(0.0));
//! assert_eq!(logit.inverse(0.0), Some(0.5));
//! ```
#![forbid(unsafe_code)]
#![doc(test(attr(forbid(unsafe_code))))]
#![deny(clippy::indexing_slicing)]
#![deny(missing_docs)]

pub mod clamp;
pub mod dist;
pub mod error;
pub mod format;
pub mod invariant;
pub mod linalg;
pub mod normality;
pub mod pvalue;
pub mod quad;
pub mod quantile;
pub mod rng;
pub mod roots;
pub mod rout;
pub mod special;
pub mod sum;

pub use clamp::SafeClamp;
pub use dist::noncentral::{noncentral_chi2_ci, noncentral_f_ci, noncentral_t_ci};
pub use error::MathError;
pub use format::{
    format_adaptive_p_value, format_adaptive_scalar, format_checklist_p_clause, format_checklist_p_value, format_estimate_with_se,
    format_exact_float, format_p_clause_from_str, format_sig_figs_tex, format_sig_figs_trimmed, format_significant_digits,
    format_with_decimal_places, se_decimal_places, trim_decimal_trailing_zeros,
};
pub use linalg::{
    Cholesky, DenseMatrix, LeastSquaresSolution, PivotedQr, PivotedQrWorkspace, Svd, SymEigen, cholesky, parameter_dependencies, qr, qr_col_pivoted,
    qr_col_pivoted_into, solve_linear_least_squares, svd, sym_eigen,
};
pub use normality::{NormalityResult, anderson_darling, average_ranks, dagostino_pearson, shapiro_wilk};
pub use pvalue::{ConfidenceLevel, PValueFormat};
pub use quantile::{
    harrell_davis_dot_sorted, harrell_davis_weights, quantile_harrell_davis_sorted, quantile_type6_sorted, quantile_type7_sorted, sorted_finite,
};
pub use rng::DeterministicRng;
pub use rout::{RoutCoreResult, compute_rsdr, rout_detect_outliers_core};
pub use special::with_math_work_budget;
pub use sum::{scaled_norm2, scaled_pooled_sd, scaled_sum_squares};

/// Canonicalize IEEE 754 negative zero (`-0.0`) to positive zero (`+0.0`), preserving `+0.0`,
/// all non-zero finite and infinite values, and `NaN` bit-for-bit without epsilon snapping.
#[inline]
#[must_use]
pub fn normalize_zero(v: f64) -> f64 {
    if v == 0.0 { 0.0 } else { v }
}

/// Divide `x` by `scale`, using the precomputed reciprocal `inv_scale = 1.0 / scale` when finite
/// and falling back to direct division `x / scale` in the subnormal regime where `1.0 / scale`
/// overflows to `±Inf` (preventing `0.0 * Inf = NaN` and spurious overflow at subnormal scales
/// such as `5e-324` or `1e-315`; IEEE 754-2019).
#[inline]
#[must_use]
pub fn scale_div(x: f64, scale: f64, inv_scale: f64) -> f64 {
    if inv_scale.is_finite() { x * inv_scale } else { x / scale }
}

/// Return `true` iff `a` and `b` have strictly opposite signs (one strictly negative and one
/// strictly positive), avoiding floating-point product underflow (`(-1e-200) * 1e-200 == -0.0`)
/// and returning `false` when either argument is zero or `NaN` (Brent 1973, Ch. 4).
#[inline]
#[must_use]
pub const fn opposite_signs(a: f64, b: f64) -> bool {
    (a < 0.0 && b > 0.0) || (a > 0.0 && b < 0.0)
}

/// Compute the Wald statistic and two-sided standard-normal *p*-value `(z, p)` from estimate `est`
/// and standard error `se`, handling the degenerate `se == 0.0` boundary without `0.0 / 0.0 = NaN`
/// (Wald 1943; Casella & Berger 2002, §10.3):
/// - Non-finite `est`/`se` or `se < 0.0` yields `(NaN, NaN)`.
/// - `se == 0.0` and `est == 0.0` yields `(0.0, 1.0)`.
/// - `se == 0.0` and `est > 0.0` yields `(+Inf, 0.0)`.
/// - `se == 0.0` and `est < 0.0` yields `(-Inf, 0.0)`.
/// - `se > 0.0` yields `(normalize_zero(est / se), dist::norm_two_sided_p(est / se))` (with `p = 0.0`
///   if `est / se` overflows to `±Inf`).
#[inline]
#[must_use]
pub fn zero_se_z_and_p(est: f64, se: f64) -> (f64, f64) {
    if !est.is_finite() || !se.is_finite() || se < 0.0 {
        return (f64::NAN, f64::NAN);
    }
    if se == 0.0 {
        if est == 0.0 {
            (0.0, 1.0)
        } else if est > 0.0 {
            (f64::INFINITY, 0.0)
        } else {
            (f64::NEG_INFINITY, 0.0)
        }
    } else {
        let z = normalize_zero(est / se);
        let p = if z.is_finite() { dist::norm_two_sided_p(z) } else { 0.0 };
        (z, p)
    }
}

/// Cancellation-free evaluation of `ln(1 - exp(ln_val))` for `ln_val <= 0`.
#[inline]
pub(crate) fn ln_one_minus_exp(ln_val: f64) -> f64 {
    if ln_val >= 0.0 {
        f64::NEG_INFINITY
    } else if ln_val > -std::f64::consts::LN_2 {
        (-ln_val.exp_m1()).ln()
    } else {
        (-ln_val.exp()).ln_1p()
    }
}

/// Multiply finite `v` by `2^{exp}` without intermediate `2^{exp}` overflow/underflow.
#[inline]
pub(crate) fn scale_pow2(mut v: f64, mut exp: i32) -> f64 {
    if v == 0.0 || !v.is_finite() || exp == 0 {
        return v;
    }
    while exp > 1000 {
        v *= f64::from_bits(((1023 + 1000) as u64) << 52);
        exp -= 1000;
        if !v.is_finite() {
            return v;
        }
    }
    while exp < -1000 {
        v *= f64::from_bits(((1023 - 1000) as u64) << 52);
        exp += 1000;
        if v == 0.0 {
            return v;
        }
    }
    v * f64::from_bits(((1023 + exp) as u64) << 52)
}
/// Smooth bi-symmetric base-10 log forward transform
/// `g(u) = sgn(u) * log10(1 + |u| / linthresh)` over all finite `u` for finite `linthresh > 0`
/// (Webber, 2012, *Meas. Sci. Technol.* 24(2), 027001).
///
/// Shared by [`AxisScale::Symlog10`] and continuous colour-bar symlog scaling so axes and colour
/// bars with the same `linthresh` place ticks at identical normalized positions.
/// Returns `None` when `u` or `linthresh` is non-finite or `linthresh <= 0.0`.
#[must_use]
pub fn symlog10_transform(u: f64, linthresh: f64) -> Option<f64> {
    if !u.is_finite() || !linthresh.is_finite() || linthresh <= 0.0 {
        return None;
    }
    if u == 0.0 {
        return Some(0.0);
    }
    let abs_u = u.abs();
    let ratio = abs_u / linthresh;
    let mag = if ratio.is_finite() && ratio <= 1e15 { ratio.ln_1p() / std::f64::consts::LN_10 } else { abs_u.log10() - linthresh.log10() };
    let out = u.signum() * mag;
    out.is_finite().then_some(normalize_zero(out))
}

/// Guarded inverse of [`symlog10_transform`]:
/// `g^{-1}(t) = sgn(t) * linthresh * (10^{|t|} - 1)` (Webber, 2012).
///
/// Returns `None` when `t` or `linthresh` is non-finite, `linthresh <= 0.0`, or the inverse
/// overflows `f64`.
#[must_use]
pub fn symlog10_inverse(t: f64, linthresh: f64) -> Option<f64> {
    if !t.is_finite() || !linthresh.is_finite() || linthresh <= 0.0 {
        return None;
    }
    if t == 0.0 {
        return Some(0.0);
    }
    let abs_t = t.abs();
    // For `|t| <= 20`, `exp_m1(|t| * ln 10)` is cancellation-free near zero and safely finite.
    // For `|t| > 20`, `10^{|t|} >> 1` (the `- 1` term is below binary64 ULP), so
    // `10^{|t| + log10(linthresh)}` avoids intermediate overflow when `linthresh < 1` and
    // preserves full precision up to `f64::MAX` (`~1.8e308`).
    let mag = if abs_t <= 20.0 {
        let ex = (abs_t * std::f64::consts::LN_10).exp_m1();
        if ex.is_finite() { linthresh * ex } else { return None }
    } else {
        10.0_f64.powf(abs_t + linthresh.log10())
    };
    let out = t.signum() * mag;
    out.is_finite().then_some(normalize_zero(out))
}

/// Percentage vs unit-proportion domain for [`AxisScale::Logit`] (`docs/implementation/graphing-and-layouts.md` §3.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum LogitDomain {
    /// Percentages `u in (0, 100)`.
    #[default]
    Percent,
    /// Unit proportions `u in (0, 1)`.
    Proportion,
}

/// Scale transformations supported on scientific graph axes (`docs/implementation/graphing-and-layouts.md` §3.1).
///
/// Every scale defines a guarded forward map [`Self::transform`] (`g(u)`) and inverse [`Self::inverse`]
/// (`g^{-1}(t)`); out-of-domain or non-finite inputs yield `None` rather than `NaN` or `±Inf`.
///
/// References:
/// - Webber, J. B. W. (2012). A bi-symmetric log transformation for wide-range data.
///   *Measurement Science and Technology*, 24(2), 027001. `doi:10.1088/0957-0233/24/2/027001`.
/// - Burbidge, J. B., Magee, L., & Robb, A. L. (1988). Alternative transformations to handle
///   extreme values of data. *Journal of the American Statistical Association*, 83(401), 123–127.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum AxisScale {
    /// Identity scale `g(u) = u` over finite `u in (-inf, +inf)`.
    #[default]
    Linear,
    /// Common (base-10) logarithm `g(u) = log10(u)` over strictly positive `u > 0` (`g^{-1}(t) = 10^t`).
    Log10,
    /// Binary (base-2) logarithm `g(u) = log2(u)` over strictly positive `u > 0` (`g^{-1}(t) = 2^t`).
    Log2,
    /// Natural (base-*e*) logarithm `g(u) = ln(u)` over strictly positive `u > 0` (`g^{-1}(t) = exp(t)`).
    Ln,
    /// Logit log-odds transform `ln(p / (1 - p))` over either percentages `u in (0, 100)` or unit
    /// proportions `u in (0, 1)` as selected by [`LogitDomain`].
    Logit(LogitDomain),
    /// Probit (normal probability) scale `g(u) = Phi^{-1}(u / 100)` over percentages `u in (0, 100)`,
    /// where `Phi^{-1}` is the standard normal quantile function.
    Probit,
    /// Reciprocal scale `g(u) = 1 / u` over finite non-zero `u != 0` (useful for Lineweaver–Burk and
    /// Arrhenius-type reciprocal axes).
    Reciprocal,
    /// Smooth bi-symmetric base-10 log transform `g(u) = sgn(u) * log10(1 + |u| / linthresh)`
    /// over all finite `u in (-inf, +inf)` for finite `linthresh > 0` (Webber 2012).
    Symlog10 {
        /// Positive transition threshold separating linear behavior near zero from base-10 log tails.
        linthresh: f64,
    },
    /// Inverse hyperbolic sine transform `g(u) = asinh(u / scale)` over all finite `u in (-inf, +inf)`
    /// for finite `scale > 0` (Johnson 1949; Burbidge, Magee & Robb 1988).
    Asinh {
        /// Positive linear-core scale factor around zero.
        scale: f64,
    },
}

impl AxisScale {
    /// Alias for [`Self::Ln`] (`ln(u)`).
    pub const NATURAL_LOG: Self = Self::Ln;

    /// Percentage-domain logit scale (`u in (0, 100)`).
    pub const LOGIT_PERCENT: Self = Self::Logit(LogitDomain::Percent);

    /// Unit-proportion logit scale (`u in (0, 1)`).
    pub const LOGIT_PROPORTION: Self = Self::Logit(LogitDomain::Proportion);

    /// Alias for [`Self::Probit`] (`Phi^{-1}(u / 100)`).
    pub const PROBABILITY: Self = Self::Probit;

    /// Guarded forward coordinate bijection `g(u)`, returning `None` (never `NaN` or `+-Inf`) when
    /// `u` lies outside the scale's mathematical domain:
    /// - `Linear`: `u` finite,
    /// - `Log10`, `Log2`, `Ln`: strictly positive `u > 0`,
    /// - `Logit(LogitDomain::Percent)`: percentage `u in (0, 100)` (`ln(u / (100 - u))`),
    /// - `Logit(LogitDomain::Proportion)`: proportion `u in (0, 1)` (`ln(u / (1 - u))`),
    /// - `Probit`: percentage `u in (0, 100)` (`Phi^{-1}(u / 100)`),
    /// - `Reciprocal`: non-zero `u != 0`,
    /// - `Symlog10 { linthresh }`: `u` finite and `linthresh > 0` finite (`sgn(u) * log10(1 + |u| / linthresh)`),
    /// - `Asinh { scale }`: `u` finite and `scale > 0` finite (`asinh(u / scale)`).
    #[must_use]
    pub fn transform(self, u: f64) -> Option<f64> {
        if !u.is_finite() {
            return None;
        }
        let out = match self {
            Self::Linear => u,
            Self::Log10 => {
                if u <= 0.0 {
                    return None;
                }
                u.log10()
            }
            Self::Log2 => {
                if u <= 0.0 {
                    return None;
                }
                u.log2()
            }
            Self::Ln => {
                if u <= 0.0 {
                    return None;
                }
                u.ln()
            }
            Self::Logit(LogitDomain::Percent) => {
                if !(u > 0.0 && u < 100.0) {
                    return None;
                }
                if (25.0..=75.0).contains(&u) { ((2.0 * u - 100.0) / (100.0 - u)).ln_1p() } else { u.ln() - (100.0 - u).ln() }
            }
            Self::Logit(LogitDomain::Proportion) => {
                if !(u > 0.0 && u < 1.0) {
                    return None;
                }
                u.ln() - (-u).ln_1p()
            }
            Self::Probit => {
                if !(u > 0.0 && u < 100.0) {
                    return None;
                }
                dist::norm_ppf(u / 100.0).ok()?
            }
            Self::Reciprocal => {
                if u == 0.0 {
                    return None;
                }
                1.0 / u
            }
            Self::Symlog10 { linthresh } => return symlog10_transform(u, linthresh),
            Self::Asinh { scale } => {
                if !scale.is_finite() || scale <= 0.0 {
                    return None;
                }
                if u == 0.0 {
                    0.0
                } else {
                    let abs_u = u.abs();
                    let ratio = abs_u / scale;
                    let mag = if ratio.is_finite() && ratio <= 1e150 { ratio.asinh() } else { std::f64::consts::LN_2 + abs_u.ln() - scale.ln() };
                    normalize_zero(u.signum() * mag)
                }
            }
        };
        out.is_finite().then_some(normalize_zero(out))
    }

    /// Guarded inverse transform `g^{-1}(t)` mapping axis-space `t` back to data-space `u`.
    #[must_use]
    pub fn inverse(self, t: f64) -> Option<f64> {
        if !t.is_finite() {
            return None;
        }
        let out = match self {
            Self::Linear => t,
            Self::Log10 => 10.0_f64.powf(t),
            Self::Log2 => t.exp2(),
            Self::Ln => t.exp(),
            Self::Logit(LogitDomain::Percent) => {
                if t >= 0.0 {
                    100.0 / (1.0 + (-t).exp())
                } else {
                    let e = t.exp();
                    100.0 * e / (1.0 + e)
                }
            }
            Self::Logit(LogitDomain::Proportion) => {
                if t >= 0.0 {
                    1.0 / (1.0 + (-t).exp())
                } else {
                    let e = t.exp();
                    e / (1.0 + e)
                }
            }
            Self::Probit => 100.0 * dist::norm_cdf(t),
            Self::Reciprocal => {
                if t == 0.0 {
                    return None;
                }
                1.0 / t
            }
            Self::Symlog10 { linthresh } => return symlog10_inverse(t, linthresh),
            Self::Asinh { scale } => {
                if !scale.is_finite() || scale <= 0.0 {
                    return None;
                }
                if t == 0.0 {
                    0.0
                } else {
                    let abs_t = t.abs();
                    // For `|t| > 700`, `sinh(|t|) = exp(|t|) / 2` to full binary64 precision;
                    // folding `ln(scale) - ln(2)` into the exponent avoids intermediate overflow
                    // when `scale < 1` and `u` is near `1e308`.
                    let mag = if abs_t <= 700.0 { scale * abs_t.sinh() } else { (abs_t - std::f64::consts::LN_2 + scale.ln()).exp() };
                    normalize_zero(t.signum() * mag)
                }
            }
        };
        let in_domain = match self {
            Self::Linear | Self::Symlog10 { .. } | Self::Asinh { .. } => out.is_finite(),
            Self::Log10 | Self::Log2 | Self::Ln => out.is_finite() && out > 0.0,
            Self::Logit(LogitDomain::Percent) | Self::Probit => out.is_finite() && out > 0.0 && out < 100.0,
            Self::Logit(LogitDomain::Proportion) => out.is_finite() && out > 0.0 && out < 1.0,
            Self::Reciprocal => out.is_finite() && out != 0.0,
        };
        in_domain.then_some(normalize_zero(out))
    }

    /// Map domain coordinate `u` into normalized segment coordinate `[0, 1]` over `[min, max]`.
    #[must_use]
    pub fn normalize_in_domain(self, u: f64, domain_min: f64, domain_max: f64) -> Option<f64> {
        let g_u = self.transform(u)?;
        let g_min = self.transform(domain_min)?;
        let g_max = self.transform(domain_max)?;
        let span = g_max - g_min;
        if !span.is_finite() || span == 0.0 {
            return None;
        }
        let s = (g_u - g_min) / span;
        s.is_finite().then_some(s)
    }
}

#[cfg(test)]
mod tests {
    use super::{AxisScale, LogitDomain, normalize_zero, opposite_signs, scale_div, zero_se_z_and_p};

    #[test]
    fn scale_div_handles_normal_subnormal_and_zero_numerators() {
        for &s in &[5e-324_f64, 1e-315, 1e-8, 1.0, 1e160] {
            let inv = 1.0 / s;
            let one = scale_div(s, s, inv);
            assert!((one - 1.0).abs() <= 1e-12, "scale={s:e}: got {one}");
            let zero = scale_div(0.0, s, inv);
            assert_eq!(zero, 0.0, "scale={s:e}: 0 / scale must not be NaN");
            let neg_one = scale_div(-s, s, inv);
            assert!((neg_one + 1.0).abs() <= 1e-12, "scale={s:e}: got {neg_one}");
        }
    }

    #[test]
    fn opposite_signs_avoids_underflow_and_rejects_zeros_and_nan() {
        assert!(opposite_signs(-1e-300, 1e-300));
        assert!(opposite_signs(5e-324, -5e-324));
        assert!(opposite_signs(-1e308, 1e308));
        assert!(opposite_signs(f64::NEG_INFINITY, f64::INFINITY));
        assert!(!opposite_signs(1.0, 2.0));
        assert!(!opposite_signs(-1.0, -2.0));
        assert!(!opposite_signs(0.0, 1.0));
        assert!(!opposite_signs(-0.0, 1.0));
        assert!(!opposite_signs(0.0, -0.0));
        assert!(!opposite_signs(f64::NAN, 1.0));
        assert!(!opposite_signs(f64::NAN, -1.0));
    }

    #[test]
    fn zero_se_z_and_p_handles_zero_positive_overflow_and_invalid_inputs() {
        assert_eq!(zero_se_z_and_p(0.0, 0.0), (0.0, 1.0));
        assert_eq!(zero_se_z_and_p(-0.0, 0.0), (0.0, 1.0));
        assert_eq!(zero_se_z_and_p(2.5, 0.0), (f64::INFINITY, 0.0));
        assert_eq!(zero_se_z_and_p(-2.5, 0.0), (f64::NEG_INFINITY, 0.0));

        // oracle: Abramowitz & Stegun Table 26.1 / R `qnorm(0.975) == 1.959963984540054`, two-sided `p == 0.05`.
        let (z, p) = zero_se_z_and_p(1.959_963_984_540_054, 1.0);
        assert!((z - 1.959_963_984_540_054).abs() < 1e-12);
        assert!((p - 0.05).abs() < 1e-12);

        let (z_ovf, p_ovf) = zero_se_z_and_p(1e300, 1e-300);
        assert_eq!((z_ovf, p_ovf), (f64::INFINITY, 0.0));

        let (z_neg_se, p_neg_se) = zero_se_z_and_p(1.0, -1.0);
        assert!(z_neg_se.is_nan() && p_neg_se.is_nan());
        let (z_nan, p_nan) = zero_se_z_and_p(f64::NAN, 1.0);
        assert!(z_nan.is_nan() && p_nan.is_nan());
        let (z_inf, p_inf) = zero_se_z_and_p(1.0, f64::INFINITY);
        assert!(z_inf.is_nan() && p_inf.is_nan());
    }

    #[test]
    fn normalize_zero_canonicalizes_negative_zero_only() {
        let neg_zero = normalize_zero(-0.0);
        assert_eq!(neg_zero, 0.0);
        assert!(!neg_zero.is_sign_negative());

        let pos_zero = normalize_zero(0.0);
        assert_eq!(pos_zero, 0.0);
        assert!(!pos_zero.is_sign_negative());

        assert!(normalize_zero(f64::NAN).is_nan());
        assert_eq!(normalize_zero(f64::INFINITY), f64::INFINITY);
        assert_eq!(normalize_zero(f64::NEG_INFINITY), f64::NEG_INFINITY);
        let tiny_neg = -f64::from_bits(1);
        assert_eq!(normalize_zero(tiny_neg).to_bits(), tiny_neg.to_bits());
        assert_eq!(normalize_zero(-42.5), -42.5);
        assert_eq!(normalize_zero(42.5), 42.5);
    }

    #[test]
    fn axis_scale_variants_are_distinct() {
        assert_eq!(AxisScale::default(), AxisScale::Linear);
        assert_eq!(LogitDomain::default(), LogitDomain::Percent);
        assert_ne!(AxisScale::Linear, AxisScale::Log10);
        assert_ne!(AxisScale::Log2, AxisScale::Ln);
        assert_ne!(AxisScale::Logit(LogitDomain::Percent), AxisScale::Logit(LogitDomain::Proportion));
    }

    #[test]
    fn axis_scale_transforms_and_inverses_roundtrip_without_nans() {
        let preexisting_scales = [
            (AxisScale::Linear, -12.5),
            (AxisScale::Log10, 1e-6),
            (AxisScale::Log2, 8.0),
            (AxisScale::Ln, std::f64::consts::E),
            (AxisScale::Reciprocal, 4.0),
            (AxisScale::Logit(LogitDomain::Percent), 25.0),
            (AxisScale::Logit(LogitDomain::Proportion), 0.25),
            (AxisScale::Probit, 97.5),
        ];
        for (scale, u) in preexisting_scales {
            let t = scale.transform(u).unwrap();
            let u_back = scale.inverse(t).unwrap();
            assert!((u_back - u).abs() < 1e-12, "{scale:?}: {u} -> {t} -> {u_back}");
        }
        assert!(AxisScale::Log10.transform(0.0).is_none());
        assert!(AxisScale::Log10.transform(-1.0).is_none());
        assert!(AxisScale::Reciprocal.transform(0.0).is_none());
        assert!(AxisScale::Logit(LogitDomain::Percent).transform(0.0).is_none());
        assert!(AxisScale::Logit(LogitDomain::Percent).transform(100.0).is_none());
        assert!(AxisScale::Logit(LogitDomain::Proportion).transform(0.0).is_none());
        assert!(AxisScale::Logit(LogitDomain::Proportion).transform(1.0).is_none());
        assert!(AxisScale::Logit(LogitDomain::Proportion).transform(25.0).is_none());
        assert!(AxisScale::Probit.transform(100.0).is_none());
        assert!((AxisScale::Probit.normalize_in_domain(50.0, 5.0, 95.0).unwrap() - 0.5).abs() < 1e-14);
        assert!((AxisScale::Logit(LogitDomain::Proportion).normalize_in_domain(0.5, 0.1, 0.9).unwrap() - 0.5).abs() < 1e-14);
    }

    #[test]
    fn symlog10_and_asinh_roundtrip_and_edge_cases() {
        // Documented relative tolerance for Symlog10 / Asinh round-trips across ~600 orders of
        // magnitude (`5e-324` to `1e308`): `1e-13 * |u|` (allowing ~1e-13 relative error from
        // exponent-scaling `ln(10)` / `ln(2)` near `1e308`), with explicit non-invertible
        // underflow assertions where `|u| / (linthresh * ln(10))` underflows below `0.5 * 2^-1074`.
        let cases = [
            // Standard positive, negative, linear core (`|u| << linthresh`), and wide range.
            (AxisScale::Symlog10 { linthresh: 1.0 }, -250.0),
            (AxisScale::Symlog10 { linthresh: 1.0 }, 250.0),
            (AxisScale::Symlog10 { linthresh: 1.0 }, 0.25),
            (AxisScale::Symlog10 { linthresh: 1.0 }, -0.25),
            (AxisScale::Symlog10 { linthresh: 1.0 }, 1e-12),
            (AxisScale::Symlog10 { linthresh: 1.0 }, -1e-9),
            (AxisScale::Symlog10 { linthresh: 0.01 }, 100.0),
            (AxisScale::Symlog10 { linthresh: 0.01 }, -1e-12),
            // Subnormals and near-`1e308`.
            (AxisScale::Symlog10 { linthresh: 5e-324 }, 5e-324),
            (AxisScale::Symlog10 { linthresh: 5e-324 }, -5e-324),
            (AxisScale::Symlog10 { linthresh: 1.0 }, f64::MIN_POSITIVE),
            (AxisScale::Symlog10 { linthresh: 1.0 }, 1e308),
            (AxisScale::Symlog10 { linthresh: 1.0 }, -1e308),
            (AxisScale::Symlog10 { linthresh: 0.01 }, 1e308),
            (AxisScale::Symlog10 { linthresh: 0.01 }, -1e308),
            (AxisScale::Symlog10 { linthresh: 1e-200 }, 1e200),
            (AxisScale::Symlog10 { linthresh: 1e-200 }, -1e200),
            (AxisScale::Symlog10 { linthresh: 1e200 }, 1e300),
            (AxisScale::Symlog10 { linthresh: 1e200 }, -1e300),
            // Asinh: standard, linear core (`|u| << scale`), subnormals, and near-`1e308`.
            (AxisScale::Asinh { scale: 2.0 }, -150.0),
            (AxisScale::Asinh { scale: 2.0 }, 150.0),
            (AxisScale::Asinh { scale: 2.0 }, 0.5),
            (AxisScale::Asinh { scale: 2.0 }, -0.5),
            (AxisScale::Asinh { scale: 2.0 }, 1e-12),
            (AxisScale::Asinh { scale: 2.0 }, -1e-9),
            (AxisScale::Asinh { scale: 1.0 }, 5e-324),
            (AxisScale::Asinh { scale: 1.0 }, -5e-324),
            (AxisScale::Asinh { scale: 5e-324 }, 5e-324),
            (AxisScale::Asinh { scale: 5e-324 }, -5e-324),
            (AxisScale::Asinh { scale: 1.0 }, f64::MIN_POSITIVE),
            (AxisScale::Asinh { scale: 1.0 }, 1e308),
            (AxisScale::Asinh { scale: 1.0 }, -1e308),
            (AxisScale::Asinh { scale: 0.01 }, 1e308),
            (AxisScale::Asinh { scale: 0.01 }, -1e308),
            (AxisScale::Asinh { scale: 1e-200 }, 1e200),
            (AxisScale::Asinh { scale: 1e-200 }, -1e200),
            (AxisScale::Asinh { scale: 1e200 }, 1e300),
            (AxisScale::Asinh { scale: 1e200 }, -1e300),
        ];
        for (scale, u) in cases {
            let t = scale.transform(u).unwrap();
            assert!(t.is_finite(), "{scale:?}: transform({u:e}) must be finite");
            let u_back = scale.inverse(t).unwrap();
            let tol = 1e-13 * u.abs();
            assert!((u_back - u).abs() <= tol, "{scale:?}: {u:e} -> {t:e} -> {u_back:e} (err={:e}, tol={tol:e})", (u_back - u).abs());
            // Odd symmetry: g(-u) == -g(u).
            let t_neg = scale.transform(-u).unwrap();
            assert_eq!(t_neg, normalize_zero(-t), "{scale:?}: odd symmetry failed at u={u:e}");
        }

        // Explicit subnormal underflow cases: `5e-324 / ln(10) < 0.5 * f64::from_bits(1)` rounds
        // to exact `0.0` in binary64, so `Symlog10 { linthresh: 1.0 }` is non-invertible there.
        for u in [5e-324_f64, -5e-324_f64] {
            let scale = AxisScale::Symlog10 { linthresh: 1.0 };
            let t = scale.transform(u).unwrap();
            assert_eq!(t, 0.0, "Symlog10(linthresh=1.0) at {u:e} must underflow to 0.0");
            assert!(!t.is_sign_negative());
            assert_eq!(scale.inverse(t), Some(0.0));
        }

        // Exact +0.0 / -0.0 canonicalization.
        for scale in [AxisScale::Symlog10 { linthresh: 1.0 }, AxisScale::Asinh { scale: 2.0 }] {
            for z in [0.0_f64, -0.0_f64] {
                let t = scale.transform(z).unwrap();
                assert_eq!(t, 0.0);
                assert!(!t.is_sign_negative(), "{scale:?}: transform({z:?}) must canonicalize to +0.0");
                let u_back = scale.inverse(z).unwrap();
                assert_eq!(u_back, 0.0);
                assert!(!u_back.is_sign_negative(), "{scale:?}: inverse({z:?}) must canonicalize to +0.0");
            }
        }

        // Invalid parameters, non-finite inputs, and inverse overflow reject cleanly with None.
        assert!(AxisScale::Symlog10 { linthresh: 0.0 }.transform(1.0).is_none());
        assert!(AxisScale::Symlog10 { linthresh: -1.0 }.transform(1.0).is_none());
        assert!(AxisScale::Symlog10 { linthresh: f64::NAN }.transform(1.0).is_none());
        assert!(AxisScale::Symlog10 { linthresh: f64::INFINITY }.transform(1.0).is_none());
        assert!(AxisScale::Symlog10 { linthresh: 1.0 }.transform(f64::NAN).is_none());
        assert!(AxisScale::Symlog10 { linthresh: 1.0 }.transform(f64::INFINITY).is_none());
        assert!(AxisScale::Symlog10 { linthresh: 1.0 }.inverse(1000.0).is_none());
        assert!(AxisScale::Asinh { scale: 0.0 }.transform(1.0).is_none());
        assert!(AxisScale::Asinh { scale: -2.0 }.transform(1.0).is_none());
        assert!(AxisScale::Asinh { scale: f64::NAN }.transform(1.0).is_none());
        assert!(AxisScale::Asinh { scale: f64::INFINITY }.transform(1.0).is_none());
        assert!(AxisScale::Asinh { scale: 1.0 }.transform(f64::NAN).is_none());
        assert!(AxisScale::Asinh { scale: 1.0 }.transform(f64::NEG_INFINITY).is_none());
        assert!(AxisScale::Asinh { scale: 1.0 }.inverse(1000.0).is_none());
    }
}
