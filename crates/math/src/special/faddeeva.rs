//! Faddeeva plasma dispersion function `w(z)`, normalized Voigt profile, Dawson's integral `F(x)`,
//! and the imaginary error function `erfi(x)` in pure IEEE-754 `f64`.
//!
//! Combines exact axis reductions, Maclaurin series near the origin, exponentially convergent
//! midpoint trapezoidal quadrature with analytical pole-residue correction for small `y > 0`,
//! Rybicki's shifted midpoint sum for Dawson's integral, and the even-contracted complex Laplace
//! continued fraction (metered via the scoped math work budget) for large `|z|`.
//!
//! References:
//! - NIST Digital Library of Mathematical Functions (DLMF), Ch. 7 (Error Functions, Dawson's and
//!   Fresnel Integrals): §7.2 (`https://dlmf.nist.gov/7.2`), §7.5, §7.6, §7.9.3, §7.12, and §7.19
//!   (`https://dlmf.nist.gov/7.19`).
//! - Zaghloul, M. R., & Ali, A. N. (2011). Algorithm 916: Computing the Faddeyeva and Voigt
//!   functions. *ACM Transactions on Mathematical Software*, 38(2), Article 15.
//!   `doi:10.1145/2049673.2049679`.
//! - Trefethen, L. N., & Weideman, J. A. C. (2014). The exponentially convergent trapezoidal rule.
//!   *SIAM Review*, 56(3), 385-458. `doi:10.1137/130932132`.
//! - Rybicki, G. B. (1989). Dawson's integral and the sampling theorem. *Computers in Physics*,
//!   3(2), 85-87. `doi:10.1063/1.4822832`.
//! - Smith, R. L. (1962). Algorithm 116: Complex division. *Communications of the ACM*, 5(8), 435.

use std::f64::consts::{FRAC_1_SQRT_2, FRAC_2_SQRT_PI, PI, TAU};

use crate::error::MathError;
use crate::special::erf::{erfcx, exp_neg_sq};
use crate::special::work_budget::charge_math_work_step;

const INV_SQRT_PI: f64 = 0.564_189_583_547_756_3;
const INV_SQRT_2PI: f64 = 0.398_942_280_401_432_7;
const MAX_LAPLACE_CF_ITERS: u32 = 256;
const MIDPOINT_H: f64 = 0.45;
const MIDPOINT_HALF_WIDTH: i32 = 16; // ceil(6.8 / 0.45) + 1 = 17 terms on each side
const DAWSON_H: f64 = 0.225; // 2 * DAWSON_H = 0.45 => exp(-pi^2 / (4 * h^2)) ~ 7e-22

/// Minimal overflow-safe complex `f64` helper (Smith 1962 scaled division).
#[derive(Debug, Clone, Copy)]
struct C64 {
    re: f64,
    im: f64,
}

impl C64 {
    #[inline]
    const fn new(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    #[inline]
    fn add(self, rhs: Self) -> Self {
        Self { re: self.re + rhs.re, im: self.im + rhs.im }
    }

    #[inline]
    fn mul(self, rhs: Self) -> Self {
        Self { re: self.re * rhs.re - self.im * rhs.im, im: self.re * rhs.im + self.im * rhs.re }
    }

    #[inline]
    fn scale(self, s: f64) -> Self {
        Self { re: self.re * s, im: self.im * s }
    }

    #[inline]
    fn abs_max(self) -> f64 {
        self.re.abs().max(self.im.abs())
    }

    /// Scaled complex division (Smith 1962, ACM Algorithm 116) avoiding intermediate squaring
    /// overflow or underflow.
    #[inline]
    fn div(self, rhs: Self) -> Self {
        if rhs.re.abs() >= rhs.im.abs() {
            let r = rhs.im / rhs.re;
            let denom = rhs.re + rhs.im * r;
            Self { re: (self.re + self.im * r) / denom, im: (self.im - self.re * r) / denom }
        } else {
            let r = rhs.re / rhs.im;
            let denom = rhs.im + rhs.re * r;
            Self { re: (self.re * r + self.im) / denom, im: (self.im * r - self.re) / denom }
        }
    }

    #[inline]
    fn recip(self) -> Self {
        Self::new(1.0, 0.0).div(self)
    }
}

/// Dawson's integral `F(x) = exp(-x^2) * int_0^x exp(t^2) dt` (DLMF §7.2(ii),
/// `https://dlmf.nist.gov/7.2`).
///
/// Odd function on all real `x`: `F(-x) = -F(x)`, `F(±Inf) = 0.0`, and `F(NaN) = NaN`.
/// Achieves ~15-digit relative accuracy across all finite `x`, including subnormals, using the
/// Maclaurin series for `|x| <= 0.5`, Rybicki's shifted midpoint trapezoidal sum for
/// `0.5 < |x| < 10.0`, and the asymptotic expansion for `|x| >= 10.0` (DLMF §7.12.1).
#[must_use]
pub fn dawson(x: f64) -> f64 {
    if x.is_nan() {
        return f64::NAN;
    }
    if x == 0.0 {
        return x;
    }
    if x.is_infinite() {
        return 0.0;
    }
    let ax = x.abs();
    let mag = if ax < 1e-8 {
        // DLMF §7.6.1: F(x) = x - (2/3)*x^3 + O(x^5); exact for subnormals down to 5e-324.
        ax * (1.0 - (2.0 / 3.0) * ax * ax)
    } else if ax <= 0.5 {
        dawson_maclaurin(ax)
    } else if ax > 1e8 {
        // DLMF §7.12.1: F(x) = 1/(2x) * (1 + 1/(2x^2) + ...); for x > 1e8, 1/(2x^2) < 5e-17.
        0.5 / ax
    } else if ax >= 10.0 {
        dawson_asymptotic(ax)
    } else {
        dawson_rybicki_midpoint(ax)
    };
    mag.copysign(x)
}

/// Maclaurin series `F(x) = x * sum_{n>=0} (-2*x^2)^n / (2n+1)!!` for `0 < x <= 0.5`.
fn dawson_maclaurin(x: f64) -> f64 {
    let neg_two_x2 = -2.0 * x * x;
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    for n in 1..32_u32 {
        term *= neg_two_x2 / f64::from(2 * n + 1);
        let next = sum + term;
        if term.abs() <= 0.25 * f64::EPSILON * next.abs() {
            sum = next;
            break;
        }
        sum = next;
    }
    x * sum
}

/// Shifted Rybicki (1989) / Trefethen-Weideman (2014) midpoint trapezoidal rule for `0.5 < x < 10`:
/// `F(x) = (1/sqrt(pi)) * sum_{m odd} exp(-(xp - m*h)^2) / (n0 + m)` with `h = 0.225`, where
/// `n0 = 2 * round(x / (2*h))` and `xp = x - n0 * h`.
fn dawson_rybicki_midpoint(x: f64) -> f64 {
    let two_h = 2.0 * DAWSON_H;
    let n0 = 2 * ((x / two_h).round() as i32);
    let xp = x - f64::from(n0) * DAWSON_H;
    let mut sum = 0.0_f64;
    for j in -16..16_i32 {
        let m = 2 * j + 1;
        let d = xp - f64::from(m) * DAWSON_H;
        sum += (-d * d).exp() / f64::from(n0 + m);
    }
    INV_SQRT_PI * sum
}

/// Asymptotic series `F(x) ~ (1 / (2x)) * sum_{k>=0} (2k-1)!! / (2*x^2)^k` for `10 <= x <= 1e8`
/// (DLMF §7.12.1; smallest term at `k ~ x^2 >= 100` is `< 1e-43`).
fn dawson_asymptotic(x: f64) -> f64 {
    let inv_two_x2 = 0.5 / (x * x);
    let mut sum = 1.0_f64;
    let mut term = 1.0_f64;
    for k in 1..64_u32 {
        term *= f64::from(2 * k - 1) * inv_two_x2;
        let next = sum + term;
        if term <= 0.25 * f64::EPSILON * next {
            sum = next;
            break;
        }
        sum = next;
    }
    (0.5 / x) * sum
}

/// Imaginary error function `erfi(x) = -i * erf(i*x) = (2/sqrt(pi)) * exp(x^2) * dawson(x)`
/// (DLMF §7.2.E5, §7.5.E1).
///
/// Uses the strictly positive Maclaurin series near `0`, extended-precision exponent splitting
/// `x^2 = hi^2 + rem` to avoid squaring precision loss at large `|x|`, and returns `Ok(±Inf)` on
/// overflow (including `±Inf` inputs and `|x|` past the binary64 overflow threshold `~26.714`).
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is `NaN`.
pub fn erfi(x: f64) -> Result<f64, MathError> {
    if x.is_nan() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if x == 0.0 {
        return Ok(0.0);
    }
    let ax = x.abs();
    if ax.is_infinite() || ax > 27.0 {
        return Ok(f64::INFINITY.copysign(x));
    }
    let mag = if ax < 1e-8 {
        // DLMF §7.6.1: erfi(x) = (2/sqrt(pi)) * (x + x^3/3 + ...); exact for subnormals.
        FRAC_2_SQRT_PI * ax * (1.0 + (ax * ax) / 3.0)
    } else if ax <= 0.5 {
        // Strictly positive Maclaurin series: (2/sqrt(pi)) * x * sum_{n>=0} x^(2n) / (n! * (2n+1)).
        let x2 = ax * ax;
        let mut sum = 1.0_f64;
        let mut pow_fact = 1.0_f64;
        for n in 1..32_u32 {
            pow_fact *= x2 / f64::from(n);
            let term = pow_fact / f64::from(2 * n + 1);
            let next = sum + term;
            if term <= 0.25 * f64::EPSILON * next {
                sum = next;
                break;
            }
            sum = next;
        }
        FRAC_2_SQRT_PI * ax * sum
    } else {
        // Split ax into exact 25-bit upper and residual parts so exp(x^2) retains full precision.
        let hi = f64::from_bits(ax.to_bits() & 0xFFFF_FFFF_F000_0000);
        let rem = (ax - hi) * (ax + hi);
        let base = FRAC_2_SQRT_PI * dawson(ax) * rem.exp();
        if ax > 26.0 {
            // Factor exp(hi^2) = exp(0.5*hi^2)^2 to stay finite up to true overflow (~26.714).
            let half_exp = (0.5 * hi * hi).exp();
            (base * half_exp) * half_exp
        } else {
            base * (hi * hi).exp()
        }
    };
    Ok(mag.copysign(x))
}

/// Faddeeva function `w(z) = exp(-z^2) * erfc(-i*z)` for complex `z = x + i*y` in the upper
/// half-plane `y >= 0` (DLMF §7.2.E3, `https://dlmf.nist.gov/7.19`).
///
/// Returns `(Re w(z), Im w(z))`. Uses:
/// - symmetry `w(-x + i*y) = conj(w(x + i*y))`,
/// - exact axis reductions `w(x) = exp(-x^2) + i*(2/sqrt(pi))*dawson(x)` and `w(i*y) = erfcx(y)`,
/// - Maclaurin expansion for tiny `|z|`,
/// - exponentially convergent midpoint trapezoidal quadrature with analytical pole-residue
///   correction (Trefethen & Weideman 2014; Zaghloul & Ali 2011) for `0 < y < 2.5, x < 27.5`
///   achieving `<= 1e-14` relative accuracy down to `y = 1e-12` and subnormals, and
/// - the even-contracted complex Laplace continued fraction (DLMF §7.9.3), metered via the scoped
///   math work budget, for `y >= 2.5` or `x >= 27.5`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` or `y` is non-finite or `y < 0.0`, or
/// [`MathError::NotConverged`] if an iterative kernel exceeds its iteration or work budget.
pub fn faddeeva_w(x: f64, y: f64) -> Result<(f64, f64), MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if !y.is_finite() || y < 0.0 {
        return Err(MathError::DomainError { name: "y", value: y });
    }
    if y == 0.0 {
        let re = exp_neg_sq(x);
        let im = if x == 0.0 { 0.0 } else { FRAC_2_SQRT_PI * dawson(x) };
        return Ok((re, im));
    }
    if x == 0.0 {
        return Ok((erfcx(y), 0.0));
    }
    let ax = x.abs();
    let (re, im_pos) = faddeeva_first_quadrant(ax, y)?;
    let im = if x < 0.0 { -im_pos } else { im_pos };
    Ok((re, im))
}

/// Evaluate `w(x + i*y)` for finite `x > 0, y > 0`.
fn faddeeva_first_quadrant(x: f64, y: f64) -> Result<(f64, f64), MathError> {
    // Near the origin: w(z) = 1 + (2i/sqrt(pi))*z - z^2 - (4i/(3*sqrt(pi)))*z^3 + O(z^4).
    // Preserves full precision for subnormals without intermediate underflow.
    if x < 1e-8 && y < 1e-8 {
        let re = 1.0 - FRAC_2_SQRT_PI * y + (y * y - x * x);
        let im = FRAC_2_SQRT_PI * x - 2.0 * x * y;
        return Ok((re, im));
    }
    // Large |z| or y >= 2.5 (or x >= 27.5 where exp(-x^2) underflows below binary64 subnormal):
    // asymptotic leading term for max(x, y) > 1e8, else complex Laplace continued fraction.
    if y >= 2.5 || x >= 27.5 {
        if x > 1e8 || y > 1e8 {
            // w(z) ~ i / (sqrt(pi) * z) = (y + i*x) / (sqrt(pi) * (x^2 + y^2));
            // scale by m = max(x, y) to prevent squaring overflow up to f64::MAX.
            let m = x.max(y);
            let xr = x / m;
            let yr = y / m;
            let inv = INV_SQRT_PI / (xr * xr + yr * yr);
            return Ok(((yr * inv) / m, (xr * inv) / m));
        }
        return faddeeva_laplace_cf(x, y);
    }
    faddeeva_midpoint_with_pole(x, y)
}

/// Even-contracted complex Laplace continued fraction (DLMF §7.9.3) using modified Lentz's method:
/// `w(z) = (i * z / sqrt(pi)) / (z^2 - 1/2 - (1 * 1/2) / (z^2 - 5/2 - (2 * 3/2) / (z^2 - 9/2 - ...)))`.
fn faddeeva_laplace_cf(x: f64, y: f64) -> Result<(f64, f64), MathError> {
    let z2 = C64::new(x * x - y * y, 2.0 * x * y);
    let tiny = 1e-300_f64;

    let mut f = C64::new(z2.re - 0.5, z2.im);
    if f.abs_max() < tiny {
        f = C64::new(tiny, 0.0);
    }
    let mut c = f;
    let mut d = C64::new(0.0, 0.0);

    for k in 1..=MAX_LAPLACE_CF_ITERS {
        charge_math_work_step()?;
        let kf = f64::from(k);
        let a_k = -kf * (kf - 0.5);
        let b_k = C64::new(z2.re - (2.0 * kf + 0.5), z2.im);

        d = b_k.add(d.scale(a_k));
        if d.abs_max() < tiny {
            d = C64::new(tiny, 0.0);
        }
        c = b_k.add(c.recip().scale(a_k));
        if c.abs_max() < tiny {
            c = C64::new(tiny, 0.0);
        }
        d = d.recip();
        let delta = c.mul(d);
        f = f.mul(delta);
        if (delta.re - 1.0).abs() <= 0.5 * f64::EPSILON && delta.im.abs() <= 0.5 * f64::EPSILON {
            // Numerator i * z / sqrt(pi) = (-y + i*x) / sqrt(pi).
            let numer = C64::new(-y * INV_SQRT_PI, x * INV_SQRT_PI);
            let out = numer.div(f);
            return Ok((out.re, out.im));
        }
    }
    Err(MathError::NotConverged { algorithm: "faddeeva_laplace_cf", iterations: MAX_LAPLACE_CF_ITERS as usize })
}

/// Exponentially convergent midpoint trapezoidal quadrature on `w(z) = (i/pi) int exp(-(x-s)^2)/(s+iy) ds`
/// at `s_k = (k + 1/2) * h` (`h = 0.45`, aliasing error `~ exp(-pi^2 / h^2) ~ 7e-22`), plus the
/// analytical pole-residue correction `2 * exp(-z^2) / (1 + exp(2*pi*y/h))` (Trefethen & Weideman
/// 2014; Zaghloul & Ali 2011).
fn faddeeva_midpoint_with_pole(x: f64, y: f64) -> Result<(f64, f64), MathError> {
    let h_over_pi = MIDPOINT_H / PI;
    let y2 = y * y;
    let (mut re, mut im) = if x < 1.0 {
        // Pair +s_k and -s_k symmetrically to eliminate cancellation in Im w(z) as x -> 0+.
        let ex2 = (-x * x).exp();
        let mut re_sum = 0.0_f64;
        let mut im_sum = 0.0_f64;
        if x < 1e-9 {
            // sinh(2*x*s) = 2*x*s and cosh(2*x*s) = 1 to full f64 precision; factor x out to
            // prevent subnormal underflow inside the loop.
            for k in 0..=MIDPOINT_HALF_WIDTH {
                charge_math_work_step()?;
                let s = (f64::from(k) + 0.5) * MIDPOINT_H;
                let denom = s * s + y2;
                let e_base = ex2 * (-s * s).exp();
                re_sum += (2.0 * e_base) / denom;
                im_sum += (4.0 * s * s * e_base) / denom;
            }
            ((h_over_pi * y) * re_sum, x * (h_over_pi * im_sum))
        } else {
            for k in 0..=MIDPOINT_HALF_WIDTH {
                charge_math_work_step()?;
                let s = (f64::from(k) + 0.5) * MIDPOINT_H;
                let denom = s * s + y2;
                let t = 2.0 * x * s;
                let e_base = ex2 * (-s * s).exp();
                re_sum += (2.0 * e_base * t.cosh()) / denom;
                im_sum += (2.0 * s * e_base * t.sinh()) / denom;
            }
            ((h_over_pi * y) * re_sum, h_over_pi * im_sum)
        }
    } else {
        let k0 = (x / MIDPOINT_H - 0.5).round() as i32;
        let mut re_sum = 0.0_f64;
        let mut im_sum = 0.0_f64;
        for k in (k0 - MIDPOINT_HALF_WIDTH)..=(k0 + MIDPOINT_HALF_WIDTH) {
            charge_math_work_step()?;
            let s = (f64::from(k) + 0.5) * MIDPOINT_H;
            let d = x - s;
            let e = (-d * d).exp();
            let denom = s * s + y2;
            re_sum += e / denom;
            im_sum += (s * e) / denom;
        }
        ((h_over_pi * y) * re_sum, h_over_pi * im_sum)
    };

    // Pole-residue correction at s = -i*y: 2 * exp(-x^2 + y^2) / (1 + exp(2*pi*y/h)) * exp(-2i*x*y).
    let ex_neg_x2 = exp_neg_sq(x);
    if ex_neg_x2 != 0.0 {
        let p_arg = (TAU * y) / MIDPOINT_H;
        // Since y < 2.5 and h = 0.45, p_arg < 35, so exp(p_arg) is always finite and well-scaled.
        let scale = (2.0 * ex_neg_x2 * y2.exp()) / (1.0 + p_arg.exp());
        if scale != 0.0 {
            if x < 1e-9 {
                re += scale;
                im -= x * (2.0 * y * scale);
            } else {
                let (sin_a, cos_a) = (2.0 * x * y).sin_cos();
                re += scale * cos_a;
                im -= scale * sin_a;
            }
        }
    }
    Ok((re, im))
}

/// Normalized Voigt probability density `V(x; sigma, gamma)` (DLMF §7.19,
/// `https://dlmf.nist.gov/7.19`), the convolution of a zero-mean Gaussian with standard deviation
/// `sigma >= 0` and a zero-centered Lorentzian (Cauchy) profile with half-width at half-maximum
/// `gamma >= 0`, satisfying `int_{-inf}^{+inf} V(x; sigma, gamma) dx = 1`.
///
/// Reduces smoothly to the pure Gaussian `exp(-x^2 / (2*sigma^2)) / (sigma * sqrt(2*pi))` when
/// `gamma == 0` and to the pure Lorentzian `gamma / (pi * (x^2 + gamma^2))` when `sigma == 0`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if `x` is non-finite, [`MathError::InvalidParameter`] if
/// `sigma` or `gamma` is non-finite, negative, or both are zero, or [`MathError::NotConverged`] if
/// the underlying Faddeeva evaluation exceeds its work budget.
pub fn voigt_profile(x: f64, sigma: f64, gamma: f64) -> Result<f64, MathError> {
    if !x.is_finite() {
        return Err(MathError::DomainError { name: "x", value: x });
    }
    if !sigma.is_finite() || sigma < 0.0 {
        return Err(MathError::InvalidParameter { name: "sigma", value: sigma });
    }
    if !gamma.is_finite() || gamma < 0.0 {
        return Err(MathError::InvalidParameter { name: "gamma", value: gamma });
    }
    if sigma == 0.0 && gamma == 0.0 {
        return Err(MathError::InvalidParameter { name: "sigma", value: sigma });
    }
    if sigma == 0.0 {
        return Ok(lorentzian_pdf(x, gamma));
    }
    if gamma == 0.0 {
        let u = (x / sigma) * FRAC_1_SQRT_2;
        return Ok((INV_SQRT_2PI * exp_neg_sq(u)) / sigma);
    }
    let ax = x.abs();
    let max_xg = ax.max(gamma);
    // When max(|x|, gamma) > 1e9 * sigma, the Gaussian correction O(sigma^2 / (x^2 + gamma^2)) is
    // < 1e-18 << f64::EPSILON; using the scaled Lorentzian avoids x/sigma or gamma/sigma overflow.
    if max_xg / sigma > 1e9 {
        return Ok(lorentzian_pdf(ax, gamma));
    }
    let u = (ax / sigma) * FRAC_1_SQRT_2;
    let v = (gamma / sigma) * FRAC_1_SQRT_2;
    let (re_w, _) = faddeeva_w(u, v)?;
    Ok((INV_SQRT_2PI * re_w) / sigma)
}

/// Overflow- and underflow-safe pure Lorentzian density `gamma / (pi * (x^2 + gamma^2))`.
#[inline]
fn lorentzian_pdf(x: f64, gamma: f64) -> f64 {
    let scale = x.abs().max(gamma);
    let xr = x / scale;
    let gr = gamma / scale;
    (gr / (PI * (xr * xr + gr * gr))) / scale
}

#[cfg(test)]
#[path = "faddeeva_tests.rs"]
mod tests;
