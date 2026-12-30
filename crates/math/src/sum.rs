//! Neumaier compensated summation, error-free dot products, and Chan-Golub-LeVeque shifted
//! two-pass summary moments.
//!
//! Retains >= 14-15 significant digits on stiff benchmark series such as NIST StRD `NumAcc1`-`NumAcc4`
//! where `|mean| / sd > 10^8`.
//!
//! References:
//! - Neumaier, A. (1974). Rundungsfehleranalyse einiger Verfahren zur Summation endlicher Summen.
//!   *ZAMM*, 54(1), 39-51.
//! - Chan, T. F., Golub, G. H., & LeVeque, R. J. (1983). Algorithms for computing the sample
//!   variance: Analysis and recommendations. *The American Statistician*, 37(3), 242-247.
//! - Ogita, T., Rump, S. M., & Oishi, S. (2005). Accurate sum and dot product.
//!   *SIAM Journal on Scientific Computing*, 26(6), 1955-1988.
//! - Blue, J. L. (1978). A portable Fortran program to find the Euclidean norm of a vector.
//!   *ACM Transactions on Mathematical Software*, 4(1), 15-23. `doi:10.1145/355769.355771`.
//! - Anderson, E. (2017). Algorithm 978: Safe scaling in the level 1 BLAS.
//!   *ACM Transactions on Mathematical Software*, 44(1), Article 12. `doi:10.1145/3061665`.
//! - Cohen, J. (1988). *Statistical Power Analysis for the Behavioral Sciences* (2nd ed., §2.2).
//!   Lawrence Erlbaum Associates.
//! - Hedges, L. V., & Olkin, I. (1985). *Statistical Methods for Meta-Analysis* (Ch. 5).
//!   Academic Press.

use crate::SafeClamp;
use crate::error::MathError;
use crate::scale_pow2;

/// Streaming Neumaier (improved Kahan-Babuska) compensated summation accumulator.
#[derive(Debug, Clone, Copy, Default)]
pub struct NeumaierSum {
    sum: f64,
    compensation: f64,
    count: usize,
}

impl NeumaierSum {
    /// Create a zeroed compensated accumulator.
    #[must_use]
    pub const fn new() -> Self {
        Self { sum: 0.0, compensation: 0.0, count: 0 }
    }

    /// Accumulate a single `f64` value while preserving IEEE-754 non-finite semantics.
    #[inline]
    pub fn add(&mut self, value: f64) {
        self.count += 1;
        if !value.is_finite() || !self.sum.is_finite() {
            self.sum += value;
            return;
        }
        let tentative = self.sum + value;
        if self.sum.abs() >= value.abs() {
            self.compensation += (self.sum - tentative) + value;
        } else {
            self.compensation += (value - tentative) + self.sum;
        }
        self.sum = tentative;
    }

    /// Accumulate every element from an iterator.
    pub fn extend_iter<I: IntoIterator<Item = f64>>(&mut self, values: I) {
        for v in values {
            self.add(v);
        }
    }

    /// Number of values fed into the accumulator.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }

    /// Compensated sum of all accumulated terms.
    #[must_use]
    #[inline]
    pub fn total(&self) -> f64 {
        if self.sum.is_finite() { self.sum + self.compensation } else { self.sum }
    }

    /// Merge another [`NeumaierSum`] accumulator into `self`, preserving compensated precision.
    #[inline]
    pub fn merge(&mut self, other: Self) {
        if other.count == 0 {
            return;
        }
        let merged_count = self.count + other.count;
        self.add(other.sum);
        if other.sum.is_finite() && other.compensation != 0.0 {
            self.add(other.compensation);
        }
        self.count = merged_count;
    }
}

/// Compute the Neumaier compensated sum of a slice.
#[must_use]
pub fn sum(values: &[f64]) -> f64 {
    let mut acc = NeumaierSum::new();
    for &v in values {
        acc.add(v);
    }
    acc.total()
}

/// Compute the Neumaier compensated sum of an arbitrary `f64` iterator.
#[must_use]
pub fn sum_iter<I: IntoIterator<Item = f64>>(values: I) -> f64 {
    let mut acc = NeumaierSum::new();
    acc.extend_iter(values);
    acc.total()
}

/// Compensated inner product `sum_i a_i * b_i` using error-free FMA product splitting (`Dot2`).
///
/// # Errors
/// Returns [`MathError::DimensionMismatch`] if `a.len() != b.len()`.
pub fn dot(a: &[f64], b: &[f64]) -> Result<f64, MathError> {
    if a.len() != b.len() {
        return Err(MathError::DimensionMismatch { expected: a.len(), actual: b.len() });
    }
    let mut prod_acc = NeumaierSum::new();
    let mut err_acc = NeumaierSum::new();
    for (&x, &y) in a.iter().zip(b.iter()) {
        let p = x * y;
        if p.is_finite() {
            let err = x.mul_add(y, -p);
            prod_acc.add(p);
            err_acc.add(err);
        } else {
            prod_acc.add(p);
        }
    }
    let primary = prod_acc.total();
    if primary.is_finite() { Ok(primary + err_acc.total()) } else { Ok(primary) }
}

/// Exact base-2 exponent `e` in `-1074..=1023` for finite positive `ax > 0.0` such that
/// `ax * 2^{-e} in [1.0, 2.0)` (IEEE Std 754-2019 binary64 layout).
#[inline]
const fn f64_pow2_exp(ax: f64) -> i32 {
    let bits = ax.to_bits();
    let biased = ((bits >> 52) & 0x7ff) as i32;
    if biased != 0 {
        biased - 1023
    } else {
        let mant = bits & ((1_u64 << 52) - 1);
        let lz = mant.leading_zeros() as i32;
        (63 - lz) - 1074
    }
}

/// Overflow- and underflow-safe single-pass sum of squares returning `(scale, sum_sq_scaled)`
/// satisfying `sum_i x_i^2 = scale^2 * sum_sq_scaled` with exact power-of-two rescaling and
/// FMA-compensated Neumaier summation (Blue 1978; Anderson 2017; Neumaier 1974).
///
/// - Propagates `NaN`: returns `(f64::NAN, f64::NAN)` if any element is `NaN` (even when `±Inf`
///   also appears in the stream).
/// - Returns `(f64::INFINITY, 1.0)` if any element is `±Inf` and none are `NaN`.
/// - Returns `(0.0, 0.0)` for empty or all-zero inputs.
/// - For finite non-zero inputs, `scale` is an exact power of two in `[5e-324, 2^1023]` and
///   `sum_sq_scaled >= 1.0`, avoiding overflow and underflow across `[5e-324, f64::MAX]`.
#[must_use]
pub fn scaled_sum_squares(values: impl IntoIterator<Item = f64>) -> (f64, f64) {
    let mut scale_exp: Option<i32> = None;
    let mut ssq = NeumaierSum::new();
    let mut has_inf = false;

    for x in values {
        if x.is_nan() {
            return (f64::NAN, f64::NAN);
        }
        let ax = x.abs();
        if ax == 0.0 {
            continue;
        }
        if ax.is_infinite() {
            has_inf = true;
            continue;
        }
        if has_inf {
            continue;
        }
        let e = f64_pow2_exp(ax);
        let cur_e = match scale_exp {
            None => {
                scale_exp = Some(e);
                e
            }
            Some(prev_e) if e > prev_e => {
                let shift = 2 * (prev_e - e);
                ssq.sum = scale_pow2(ssq.sum, shift);
                ssq.compensation = scale_pow2(ssq.compensation, shift);
                scale_exp = Some(e);
                e
            }
            Some(prev_e) => prev_e,
        };
        let u = scale_pow2(ax, -cur_e);
        let sq = u * u;
        ssq.add(sq);
        let sq_err = u.mul_add(u, -sq);
        if sq_err.is_finite() {
            ssq.add(sq_err);
        }
    }

    if has_inf {
        return (f64::INFINITY, 1.0);
    }
    let Some(cur_e) = scale_exp else {
        return (0.0, 0.0);
    };
    let total = ssq.total();
    if total.is_nan() {
        return (f64::NAN, f64::NAN);
    }
    (scale_pow2(1.0, cur_e), total.max(0.0))
}

/// Overflow- and underflow-safe Euclidean 2-norm `sqrt(sum_i x_i^2)` using power-of-two scaling
/// and FMA-compensated Neumaier summation (Blue 1978; Anderson 2017; Neumaier 1974).
///
/// - Returns `f64::NAN` if any element is `NaN` (including alongside `±Inf`).
/// - Returns `f64::INFINITY` if any element is `±Inf` and no element is `NaN`.
/// - Returns `0.0` for empty or all-zero slices.
/// - Never overflows or underflows on representable vectors at extreme scales such as `1e±160`,
///   `1e±200`, subnormals (`5e-324`), or single-element `[f64::MAX]`.
#[must_use]
pub fn scaled_norm2(values: &[f64]) -> f64 {
    let (scale, sum_sq_scaled) = scaled_sum_squares(values.iter().copied());
    if !scale.is_finite() {
        return scale;
    }
    if scale == 0.0 {
        return 0.0;
    }
    scale * sum_sq_scaled.sqrt()
}

/// Overflow- and underflow-safe pooled standard deviation across `(df, sd)` groups:
/// `s_pooled = s_max * sqrt((sum_i (df_i / df_max) * (sd_i / s_max)^2) / (sum_i df_i / df_max))`,
/// where `s_max = max_{df_i > 0} sd_i` (Cohen 1988, §2.2; Hedges & Olkin 1985, Ch. 5; Blue 1978).
///
/// Groups with `df == 0.0` are permitted (and validated for finite non-negative `sd`) as long as
/// the total degrees of freedom across all groups is strictly positive.
///
/// # Errors
/// Returns [`MathError::EmptyInput`] if `groups` is empty, or [`MathError::InvalidParameter`] if
/// any `df` or `sd` is non-finite or negative, or if the total degrees of freedom is zero.
pub fn scaled_pooled_sd(groups: &[(f64, f64)]) -> Result<f64, MathError> {
    if groups.is_empty() {
        return Err(MathError::EmptyInput);
    }
    let mut df_max = 0.0_f64;
    let mut s_max = 0.0_f64;
    for &(df, sd) in groups {
        if !df.is_finite() || df < 0.0 {
            return Err(MathError::InvalidParameter { name: "df", value: df });
        }
        if !sd.is_finite() || sd < 0.0 {
            return Err(MathError::InvalidParameter { name: "sd", value: sd });
        }
        if df > 0.0 {
            df_max = df_max.max(df);
            s_max = s_max.max(sd);
        }
    }
    if df_max == 0.0 {
        return Err(MathError::InvalidParameter { name: "df", value: 0.0 });
    }
    if s_max == 0.0 {
        return Ok(0.0);
    }
    let mut num_acc = NeumaierSum::new();
    let mut den_acc = NeumaierSum::new();
    for &(df, sd) in groups {
        if df == 0.0 {
            continue;
        }
        let w = df / df_max;
        let r = sd / s_max;
        let r2 = r * r;
        let prod = w * r2;
        num_acc.add(prod);
        let prod_err = w.mul_add(r2, -prod);
        if prod_err.is_finite() {
            num_acc.add(prod_err);
        }
        den_acc.add(w);
    }
    let den = den_acc.total();
    let num = num_acc.total();
    if !den.is_finite() || den <= 0.0 || !num.is_finite() {
        return Err(MathError::InvalidParameter { name: "df", value: den });
    }
    Ok(s_max * (num / den).max(0.0).sqrt())
}

#[inline]
fn pow2_scale_exp_for_max_abs(max_abs: f64) -> (i32, f64, f64) {
    if max_abs == 0.0 || !max_abs.is_finite() || (max_abs > 1e-140 && max_abs < 1e130) {
        return (0, 1.0, 1.0);
    }
    let exp2_shift = (max_abs.log2().floor() as i32).clamp_or_lo(-1000, 1000);
    (exp2_shift, 2.0_f64.powi(exp2_shift), 2.0_f64.powi(-exp2_shift))
}

#[inline]
fn pow2_scale_for_max_abs(max_abs: f64) -> (f64, f64) {
    let (_, scale, inv_scale) = pow2_scale_exp_for_max_abs(max_abs);
    (scale, inv_scale)
}

fn max_deviation_and_scale_exp(values: &[f64], mean: f64, max_abs: f64) -> (i32, f64, f64, bool) {
    let mut max_dev = 0.0_f64;
    let mut dev_overflow = false;
    for &x in values {
        let d = (x - mean).abs();
        if d.is_finite() {
            max_dev = max_dev.max(d);
        } else {
            dev_overflow = true;
        }
    }
    let ref_mag = if dev_overflow { max_abs } else { max_dev };
    let (exp2_shift, scale, inv_scale) = pow2_scale_exp_for_max_abs(ref_mag);
    (exp2_shift, scale, inv_scale, dev_overflow)
}

fn max_deviation_and_scale(values: &[f64], mean: f64, max_abs: f64) -> (f64, f64, bool) {
    let (_, scale, inv_scale, dev_overflow) = max_deviation_and_scale_exp(values, mean, max_abs);
    (scale, inv_scale, dev_overflow)
}

/// Compensated univariate location and dispersion summary computed via Chan-Golub-LeVeque's
/// shifted two-pass algorithm with Neumaier compensation and exact power-of-two overflow scaling.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SummaryMoments {
    /// Number of finite observations `n`.
    pub count: usize,
    /// Compensated total `sum_i x_i`.
    pub sum: f64,
    /// Sample arithmetic mean `sum / n`.
    pub mean: f64,
    /// Centered sum of squared deviations `sum_i (x_i - mean)^2 >= 0`.
    pub css: f64,
    /// Exact power-of-two rescaled `(scale, css_scaled)` when `|x_i - mean|` lies in the extreme
    /// exponent tails, preserving full FMA compensation and finite `sample_sd` / `sem` when
    /// `css = scale^2 * css_scaled` overflows `f64::MAX`.
    #[serde(default)]
    scaled_css: Option<(f64, f64)>,
}

impl SummaryMoments {
    /// Compute compensated moments over a non-empty slice of finite observations.
    ///
    /// # Errors
    /// Returns [`MathError::EmptyInput`] if `values.is_empty()` or [`MathError::DomainError`] if any
    /// element is `NaN` or infinite.
    pub fn from_slice(values: &[f64]) -> Result<Self, MathError> {
        let Some(&first) = values.first() else {
            return Err(MathError::EmptyInput);
        };
        let mut sum_acc = NeumaierSum::new();
        let mut max_abs = 0.0_f64;
        let mut all_equal = true;
        for &x in values {
            if !x.is_finite() {
                return Err(MathError::DomainError { name: "x", value: x });
            }
            if x != first {
                all_equal = false;
            }
            max_abs = max_abs.max(x.abs());
            sum_acc.add(x);
        }
        let count = values.len();
        let n_f = count as f64;
        let total = sum_acc.total();
        if all_equal {
            // Exact constant-slice fast path (`pitfalls.md` #19): avoids IEEE-754 rounding dust
            // such as `3 * 0.1 / 3 != 0.1` producing spurious non-zero sample variance.
            return Ok(Self { count, sum: total, mean: crate::normalize_zero(first), css: 0.0, scaled_css: None });
        }
        let mean = if total.is_finite() {
            total / n_f
        } else {
            let (s_m, inv_m) = pow2_scale_for_max_abs(max_abs);
            let mut scaled_sum = NeumaierSum::new();
            for &x in values {
                scaled_sum.add(x * inv_m);
            }
            s_m * (scaled_sum.total() / n_f)
        };
        if !mean.is_finite() {
            return Err(MathError::DomainError { name: "mean", value: mean });
        }

        let (scale, inv_scale, dev_overflow) = max_deviation_and_scale(values, mean, max_abs);
        let mut dev_acc = NeumaierSum::new();
        let mut sq_acc = NeumaierSum::new();
        for &x in values {
            let d = if dev_overflow { x * inv_scale - mean * inv_scale } else { (x - mean) * inv_scale };
            dev_acc.add(d);
            let sq = d * d;
            let sq_err = d.mul_add(d, -sq);
            sq_acc.add(sq);
            if sq_err.is_finite() {
                sq_acc.add(sq_err);
            }
        }
        let residual = dev_acc.total();
        let css_s = (sq_acc.total() - (residual * residual) / n_f).max(0.0);
        let (css, scaled_css) = if scale == 1.0 { (css_s, None) } else { (((css_s * scale) * scale).max(0.0), Some((scale, css_s))) };
        Ok(Self { count, sum: total, mean, css, scaled_css })
    }

    /// Return `(scale, css_scaled)` where `css = scale^2 * css_scaled` and `scale` is an exact
    /// power of two, allowing callers to form scale-invariant variance ratios without overflow.
    #[inline]
    #[must_use]
    pub fn scaled_m2(&self) -> (f64, f64) {
        self.scaled_css.unwrap_or((1.0, self.css))
    }

    /// Unbiased sample variance `css / (n - 1)`.
    ///
    /// # Errors
    /// Returns [`MathError::InvalidParameter`] when `count < 2`.
    pub fn sample_variance(&self) -> Result<f64, MathError> {
        if self.count < 2 {
            return Err(MathError::InvalidParameter { name: "n", value: self.count as f64 });
        }
        let (scale, css_s) = self.scaled_m2();
        Ok(((css_s / ((self.count - 1) as f64)) * scale) * scale)
    }

    /// Sample standard deviation `sqrt(css / (n - 1))`.
    ///
    /// # Errors
    /// Returns [`MathError::InvalidParameter`] when `count < 2`.
    pub fn sample_sd(&self) -> Result<f64, MathError> {
        if self.count < 2 {
            return Err(MathError::InvalidParameter { name: "n", value: self.count as f64 });
        }
        let (scale, css_s) = self.scaled_m2();
        Ok(scale * (css_s / ((self.count - 1) as f64)).sqrt())
    }

    /// Standard error of the mean `sample_sd / sqrt(n)`.
    ///
    /// Computes from the scaled sum of squares and restores units after dividing by `sqrt(n)`
    /// so extreme-magnitude inputs whose SD overflows `f64::MAX` still yield a finite SEM when
    /// representable.
    ///
    /// # Errors
    /// Returns [`MathError::InvalidParameter`] when `count < 2`.
    pub fn sem(&self) -> Result<f64, MathError> {
        if self.count < 2 {
            return Err(MathError::InvalidParameter { name: "n", value: self.count as f64 });
        }
        let (scale, css_s) = self.scaled_m2();
        let n_f = self.count as f64;
        let df_f = (self.count - 1) as f64;
        Ok(scale * (css_s / (df_f * n_f)).sqrt())
    }

    /// Population variance `css / n`.
    #[must_use]
    pub fn population_variance(&self) -> f64 {
        let (scale, css_s) = self.scaled_m2();
        ((css_s / (self.count as f64)) * scale) * scale
    }

    /// Population standard deviation `sqrt(css / n)`.
    #[must_use]
    pub fn population_sd(&self) -> f64 {
        let (scale, css_s) = self.scaled_m2();
        scale * (css_s / (self.count as f64)).sqrt()
    }
}

/// Compensated arithmetic mean of a non-empty finite slice.
///
/// # Errors
/// Returns [`MathError::EmptyInput`] or [`MathError::DomainError`] on invalid input.
pub fn mean(values: &[f64]) -> Result<f64, MathError> {
    Ok(SummaryMoments::from_slice(values)?.mean)
}

/// Centered sum of squared deviations `sum_i (x_i - mean)^2` via shifted two-pass Neumaier sum.
///
/// # Errors
/// Returns [`MathError::EmptyInput`] or [`MathError::DomainError`] on invalid input.
pub fn centered_sum_of_squares(values: &[f64]) -> Result<f64, MathError> {
    Ok(SummaryMoments::from_slice(values)?.css)
}

/// Unbiased sample variance (`n - 1` denominator) of a finite slice with `n >= 2`.
///
/// # Errors
/// Returns an error if `values.len() < 2` or any value is non-finite.
pub fn sample_variance(values: &[f64]) -> Result<f64, MathError> {
    SummaryMoments::from_slice(values)?.sample_variance()
}

/// Sample standard deviation (`n - 1` denominator) of a finite slice with `n >= 2`.
///
/// # Errors
/// Returns an error if `values.len() < 2` or any value is non-finite.
pub fn sample_sd(values: &[f64]) -> Result<f64, MathError> {
    SummaryMoments::from_slice(values)?.sample_sd()
}

fn scaled_cross_sum(x: &[f64], mx_mean: f64, y: &[f64], my_mean: f64) -> (i32, i32, f64, f64, f64) {
    let max_x = x.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    let max_y = y.iter().fold(0.0_f64, |m, &v| m.max(v.abs()));
    let (ex, sx, inv_sx, ovf_x) = max_deviation_and_scale_exp(x, mx_mean, max_x);
    let (ey, sy, inv_sy, ovf_y) = max_deviation_and_scale_exp(y, my_mean, max_y);
    let n_f = x.len() as f64;

    let mut dx_acc = NeumaierSum::new();
    let mut dy_acc = NeumaierSum::new();
    let mut cross_acc = NeumaierSum::new();
    for (&xi, &yi) in x.iter().zip(y.iter()) {
        let dx = if ovf_x { xi * inv_sx - mx_mean * inv_sx } else { (xi - mx_mean) * inv_sx };
        let dy = if ovf_y { yi * inv_sy - my_mean * inv_sy } else { (yi - my_mean) * inv_sy };
        dx_acc.add(dx);
        dy_acc.add(dy);
        let p = dx * dy;
        let err = dx.mul_add(dy, -p);
        cross_acc.add(p);
        if err.is_finite() {
            cross_acc.add(err);
        }
    }
    let cross_centered = cross_acc.total() - (dx_acc.total() * dy_acc.total()) / n_f;
    (ex, ey, sx, sy, cross_centered)
}

/// Shifted two-pass compensated sample covariance (`n - 1` denominator).
///
/// # Errors
/// Returns an error if `x.len() != y.len()`, `x.len() < 2`, or any element is non-finite.
pub fn covariance(x: &[f64], y: &[f64]) -> Result<f64, MathError> {
    if x.len() != y.len() {
        return Err(MathError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    if x.len() < 2 {
        return Err(MathError::InvalidParameter { name: "n", value: x.len() as f64 });
    }
    let mx = mean(x)?;
    let my = mean(y)?;
    let (ex, ey, _, _, cross_s) = scaled_cross_sum(x, mx, y, my);
    Ok(scale_pow2(cross_s / ((x.len() - 1) as f64), ex + ey))
}

/// Compensated Pearson product-moment correlation coefficient `r` in `[-1, 1]`.
///
/// # Errors
/// Returns [`MathError::DomainError`] if either series has zero variance, or a dimension/domain error.
pub fn pearson_r(x: &[f64], y: &[f64]) -> Result<f64, MathError> {
    if x.len() != y.len() {
        return Err(MathError::DimensionMismatch { expected: x.len(), actual: y.len() });
    }
    if x.len() < 2 {
        return Err(MathError::InvalidParameter { name: "n", value: x.len() as f64 });
    }
    let mx = SummaryMoments::from_slice(x)?;
    let my = SummaryMoments::from_slice(y)?;
    let (smx, css_x) = mx.scaled_m2();
    let (smy, css_y) = my.scaled_m2();
    if css_x == 0.0 || css_y == 0.0 {
        return Err(MathError::DomainError { name: "variance", value: 0.0 });
    }
    let (_, _, sx, sy, cross_s) = scaled_cross_sum(x, mx.mean, y, my.mean);
    let scale_ratio = (sx / smx) * (sy / smy);
    let sd_x = css_x.sqrt();
    let sd_y = css_y.sqrt();
    let r = if sd_x >= sd_y { ((cross_s / sd_x) / sd_y) * scale_ratio } else { ((cross_s / sd_y) / sd_x) * scale_ratio };
    Ok(r.clamp_or_lo(-1.0, 1.0))
}

/// Sample lag-1 autocorrelation coefficient matching the NIST StRD univariate definition:
/// `r_1 = sum_{i=0}^{n-2} (x_i - mean)(x_{i+1} - mean) / sum_{i=0}^{n-1} (x_i - mean)^2`.
///
/// # Errors
/// Returns an error if `values.len() < 2`, any value is non-finite, or all values are identical.
pub fn lag1_autocorrelation(values: &[f64]) -> Result<f64, MathError> {
    if values.len() < 2 {
        return Err(MathError::InvalidParameter { name: "n", value: values.len() as f64 });
    }
    let moments = SummaryMoments::from_slice(values)?;
    let (scale, css_s) = moments.scaled_m2();
    if css_s == 0.0 {
        return Err(MathError::DomainError { name: "variance", value: 0.0 });
    }
    let m = moments.mean;
    let inv_scale = 1.0 / scale;
    let dev_overflow = values.iter().any(|&x| !(x - m).is_finite());
    let scaled_dev = |v: f64| if dev_overflow { v * inv_scale - m * inv_scale } else { (v - m) * inv_scale };

    let mut dev_all = NeumaierSum::new();
    for &x in values {
        dev_all.add(scaled_dev(x));
    }
    let delta = dev_all.total() / (values.len() as f64);

    let mut acc = NeumaierSum::new();
    let mut pair_dev_acc = NeumaierSum::new();
    for pair in values.windows(2) {
        if let [a, b] = *pair {
            let da = scaled_dev(a);
            let db = scaled_dev(b);
            pair_dev_acc.add(da);
            pair_dev_acc.add(db);
            let p = da * db;
            let err = da.mul_add(db, -p);
            acc.add(p);
            if err.is_finite() {
                acc.add(err);
            }
        }
    }
    acc.add(-delta * pair_dev_acc.total());
    acc.add(((values.len() - 1) as f64) * delta * delta);
    Ok((acc.total() / css_s).clamp_or_lo(-1.0, 1.0))
}

/// Whether finite `values` differ by no more than the rounding error of the largest one, so that
/// they hold no variation to explain (also true for an empty slice; false when any value is not finite).
///
/// Storing or adding `n` equal values leaves each within a few units in the last place of the
/// largest magnitude (Higham, 2002, *Accuracy and Stability of Numerical Algorithms*, 2nd ed., SIAM,
/// ch. 4). A range of at most `16 * f64::EPSILON * max|y|` bounds the total sum of squares by
/// `n * (16 * f64::EPSILON * max|y|)^2`. The bound is relative, so small values (nanomolar data) and
/// small steps on a large baseline still count as variation.
#[must_use]
pub fn varies_only_by_rounding(values: &[f64]) -> bool {
    if values.iter().any(|v| !v.is_finite()) {
        return false;
    }
    let (lo, hi) = values.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &v| (lo.min(v), hi.max(v)));
    values.is_empty() || hi - lo <= 16.0 * f64::EPSILON * lo.abs().max(hi.abs())
}

#[cfg(test)]
mod tests {
    use super::{
        NeumaierSum, SummaryMoments, covariance, dot, lag1_autocorrelation, pearson_r, sample_sd, scaled_norm2, scaled_pooled_sd, scaled_sum_squares,
        sum, sum_iter, varies_only_by_rounding,
    };
    use crate::error::MathError;

    #[test]
    fn neumaier_beats_cancellation() {
        let vals = [1.0, 1e100, 1.0, -1e100];
        assert_eq!(sum(&vals), 2.0);
    }

    #[test]
    fn neumaier_preserves_ieee_infinities_and_nan() {
        let mut acc = NeumaierSum::new();
        acc.add(f64::INFINITY);
        acc.add(1.0);
        assert!(acc.total().is_infinite() && acc.total().is_sign_positive());

        let mut nan_acc = NeumaierSum::new();
        nan_acc.add(1.0);
        nan_acc.add(f64::NAN);
        assert!(nan_acc.total().is_nan());
    }

    #[test]
    fn compensated_dot_resolves_ill_conditioned_cancellation() {
        let a = [1e50, 1.0, -1e50, 3.0];
        let b = [1e50, 2.0, 1e50, 4.0];
        assert_eq!(dot(&a, &b).unwrap(), 14.0);
    }

    #[test]
    fn stiff_variance_numacc1_and_numacc4_exact() {
        // NIST StRD NumAcc1 (`NumAcc1.dat`): [10000001, 10000003, 10000002] -> mean = 10000002, sd = 1.0, r(1) = -0.5
        let numacc1 = [10_000_001.0, 10_000_003.0, 10_000_002.0];
        let m1 = SummaryMoments::from_slice(&numacc1).unwrap();
        assert!((m1.mean - 10_000_002.0).abs() <= 1e-15 * m1.mean);
        assert!((m1.sample_sd().unwrap() - 1.0).abs() <= 1e-15);

        // Binary-exact stiff benchmark at mean / sd = 8e8 (> 10^8) retains full 15+ digits:
        let mut stiff_bin = Vec::with_capacity(1001);
        let base = 100_000_000.25_f64;
        stiff_bin.push(base);
        for _ in 0..500 {
            stiff_bin.push(base - 0.125);
            stiff_bin.push(base + 0.125);
        }
        assert!((sample_sd(&stiff_bin).unwrap() - 0.125).abs() < 1e-15);

        // NIST StRD NumAcc4: 1001 observations centered at 10_000_000.2 with decimal sd = 0.1.
        // Because 10_000_000.1_f64 and 10_000_000.3_f64 round at 2^-29 (~1.86e-9), the exact SD of
        // the IEEE-754 f64 vector is sqrt(0.5 * ((x_hi - m)^2 + (x_lo - m)^2)) = 0.100000000558793545.
        let mut numacc4 = Vec::with_capacity(1001);
        numacc4.push(10_000_000.2);
        for _ in 0..500 {
            numacc4.push(10_000_000.1);
            numacc4.push(10_000_000.3);
        }
        let sd4 = sample_sd(&numacc4).unwrap();
        let exact_f64_sd4 = (0.5 * ((10_000_000.3_f64 - 10_000_000.2_f64).powi(2) + (10_000_000.2_f64 - 10_000_000.1_f64).powi(2))).sqrt();
        assert!((sd4 - exact_f64_sd4).abs() < 1e-15, "sd4 = {sd4:.17e} vs {exact_f64_sd4:.17e}");
        assert!((sd4 - 0.1).abs() < 1e-9, "sd4 = {sd4:.17e}");
        let r1 = lag1_autocorrelation(&numacc1).unwrap();
        assert!((r1 - (-0.5)).abs() <= 1e-15, "NumAcc1 r1 = {r1:.17e}");
    }

    #[test]
    fn covariance_and_pearson_r_shifted_invariance() {
        let x = [1e9 + 1.0, 1e9 + 2.0, 1e9 + 3.0, 1e9 + 4.0];
        let y = [2e9 + 2.0, 2e9 + 4.0, 2e9 + 6.0, 2e9 + 8.0];
        assert!((covariance(&x, &y).unwrap() - (10.0 / 3.0)).abs() < 1e-14);
        assert!((pearson_r(&x, &y).unwrap() - 1.0).abs() < 1e-15);
    }

    #[test]
    fn neumaier_scaling_cancellation_and_summary_moments_invariance() {
        let xs = [1.25, -3.5, 0.0625, 12.75, -7.125, 4.5, -0.875, 2.0];
        let base_sum = sum(&xs);

        // Scaling homogeneity: sum(c * x) == c * sum(x) across wide positive/negative scales.
        for &c in &[-1e6_f64, -3.5, -0.125, 0.25, 3.25, 1e6] {
            let scaled: Vec<f64> = xs.iter().map(|&v| c * v).collect();
            let lhs = sum(&scaled);
            let rhs = c * base_sum;
            let tol = 1e-13 * rhs.abs().max(1.0);
            assert!((lhs - rhs).abs() <= tol, "scale={c}: sum(c*x)={lhs:.17e} vs c*sum(x)={rhs:.17e}");
        }

        // Catastrophic cancellation stability: bracketing small terms with +-big preserves exact sum.
        for &big in &[1e16_f64, 1e100] {
            let mut bracketed = Vec::with_capacity(xs.len() + 2);
            bracketed.push(big);
            bracketed.extend_from_slice(&xs);
            bracketed.push(-big);
            assert!((sum(&bracketed) - base_sum).abs() <= 1e-14, "big={big:e}: sum={:.17e} vs {base_sum:.17e}", sum(&bracketed));
        }

        // SummaryMoments::sem and SummaryMoments::population_sd scaling equivariance & shift invariance.
        let m0 = SummaryMoments::from_slice(&xs).unwrap();
        let base_sem = m0.sem().unwrap();
        let base_pop_sd = m0.population_sd();

        for &shift in &[-1e6_f64, -12.5, 42.0, 1e6] {
            let shifted: Vec<f64> = xs.iter().map(|&v| v + shift).collect();
            let ms = SummaryMoments::from_slice(&shifted).unwrap();
            assert!((ms.sem().unwrap() - base_sem).abs() <= 1e-11 * base_sem, "shift={shift}: sem mismatch");
            assert!((ms.population_sd() - base_pop_sd).abs() <= 1e-11 * base_pop_sd, "shift={shift}: population_sd mismatch");
        }

        for &c in &[-1e6_f64, -2.5, 1e-160, 0.5, 7.5, 1e160] {
            let scaled: Vec<f64> = xs.iter().map(|&v| c * v).collect();
            let mc = SummaryMoments::from_slice(&scaled).unwrap();
            let exp_sem = c.abs() * base_sem;
            let exp_pop_sd = c.abs() * base_pop_sd;
            assert!((mc.sem().unwrap() - exp_sem).abs() <= 1e-12 * exp_sem, "scale={c:e}: sem mismatch");
            assert!((mc.population_sd() - exp_pop_sd).abs() <= 1e-12 * exp_pop_sd, "scale={c:e}: population_sd mismatch");
        }
    }

    #[test]
    fn neumaier_extend_iter_count_and_sum_iter() {
        let mut acc = NeumaierSum::new();
        assert_eq!(acc.count(), 0);
        acc.add(1.0);
        assert_eq!(acc.count(), 1);
        acc.extend_iter([1e100, 1.0, -1e100]);
        assert_eq!(acc.count(), 4);
        assert_eq!(acc.total(), 2.0);
        assert_eq!(sum_iter([1.0, 1e100, 1.0, -1e100]), 2.0);
        assert_eq!(sum_iter(std::iter::empty()), 0.0);
    }

    #[test]
    fn extreme_magnitude_dev_overflow_and_ldexp_scaling() {
        // `x - mean` overflows f64::MAX for x[0] = -1e308, mean = 1e308 / 3.0 -> exercises dev_overflow path.
        // Analytic values for [-a, a, a]: sample_sd = sqrt(4/3) * a, r_1 = -1/6, pearson_r(x, x) = 1.
        let a = 1e308_f64;
        let x = [-a, a, a];
        let m = SummaryMoments::from_slice(&x).unwrap();
        let expected_sd = (4.0_f64 / 3.0).sqrt() * a;
        assert!((m.sample_sd().unwrap() - expected_sd).abs() <= 1e-14 * expected_sd);
        assert!((lag1_autocorrelation(&x).unwrap() - (-1.0 / 6.0)).abs() <= 1e-14);
        assert!((pearson_r(&x, &x).unwrap() - 1.0).abs() <= 1e-14);
        let neg_x = [a, -a, -a];
        assert!((pearson_r(&x, &neg_x).unwrap() - (-1.0)).abs() <= 1e-14);

        // Combined scale exponents |ex + ey| > 1000 exercise multi-step ldexp_pow2 loops without overflow/underflow.
        let hi = [1e152_f64, 2e152, 3e152];
        let cov_hi = covariance(&hi, &hi).unwrap();
        assert!((cov_hi - 1e304).abs() <= 1e-13 * 1e304, "cov_hi = {cov_hi:e}");
        let lo = [1e-152_f64, 2e-152, 3e-152];
        let cov_lo = covariance(&lo, &lo).unwrap();
        assert!((cov_lo - 1e-304).abs() <= 1e-13 * 1e-304, "cov_lo = {cov_lo:e}");
    }

    #[test]
    fn scaled_variances_and_small_sample_boundaries() {
        // Explicit scaled sample_variance / population_variance paths (scale != 1.0).
        let hi = SummaryMoments::from_slice(&[1e150_f64, 2e150, 3e150]).unwrap();
        assert!((hi.sample_variance().unwrap() - 1e300).abs() <= 1e-13 * 1e300);
        assert!((hi.population_variance() - (2.0 / 3.0) * 1e300).abs() <= 1e-13 * 1e300);

        let lo = SummaryMoments::from_slice(&[1e-150_f64, 2e-150, 3e-150]).unwrap();
        assert!((lo.sample_variance().unwrap() - 1e-300).abs() <= 1e-13 * 1e-300);
        assert!((lo.population_variance() - (2.0 / 3.0) * 1e-300).abs() <= 1e-13 * 1e-300);

        // n < 2 boundaries for sample_variance and lag1_autocorrelation; n == 2 exact check.
        assert!(SummaryMoments::from_slice(&[5.0]).unwrap().sample_variance().is_err());
        assert!(lag1_autocorrelation(&[]).is_err());
        assert!(lag1_autocorrelation(&[5.0]).is_err());
        assert!((lag1_autocorrelation(&[1.0, 2.0]).unwrap() - (-0.5)).abs() <= 1e-15);
    }

    #[test]
    fn two_pass_mean_residual_correction_on_stiff_series() {
        // Non-dyadic mean (1e12 + 1/3) produces a nonzero first-pass mean rounding residual,
        // exercising the second-pass centering corrections in SummaryMoments, covariance, and lag1_autocorrelation.
        let base = 1e12_f64;
        let x = [base, base, base + 1.0];
        let m = SummaryMoments::from_slice(&x).unwrap();
        assert!((m.sample_variance().unwrap() - (1.0 / 3.0)).abs() <= 1e-12);
        assert!((covariance(&x, &x).unwrap() - (1.0 / 3.0)).abs() <= 1e-12);
        assert!((lag1_autocorrelation(&x).unwrap() - (-1.0 / 6.0)).abs() <= 1e-12);
    }

    #[test]
    fn neumaier_merge_preserves_catastrophic_cancellation_and_count() {
        let mut a = NeumaierSum::new();
        a.extend_iter([1e16, 1.0]);
        let mut b = NeumaierSum::new();
        b.extend_iter([-1e16, 2.0]);
        a.merge(b);
        assert_eq!(a.count(), 4);
        assert_eq!(a.total(), 3.0);

        // Merging an empty accumulator is a no-op; merging into an empty accumulator adopts values.
        let empty = NeumaierSum::new();
        a.merge(empty);
        assert_eq!(a.count(), 4);
        assert_eq!(a.total(), 3.0);

        let mut dst = NeumaierSum::new();
        dst.merge(a);
        assert_eq!(dst.count(), 4);
        assert_eq!(dst.total(), 3.0);

        // Non-finite merge propagates NaN.
        let mut nan_acc = NeumaierSum::new();
        nan_acc.add(f64::NAN);
        dst.merge(nan_acc);
        assert_eq!(dst.count(), 5);
        assert!(dst.total().is_nan());
    }

    #[test]
    fn scaled_norm2_and_sum_squares_preserve_scale_invariance_and_nan_semantics() {
        // Empty and signed-zero inputs yield exact +0.0.
        assert_eq!(scaled_norm2(&[]), 0.0);
        assert_eq!(scaled_norm2(&[0.0, -0.0, 0.0]), 0.0);
        assert_eq!(scaled_sum_squares(std::iter::empty()), (0.0, 0.0));
        assert_eq!(scaled_sum_squares([0.0, -0.0]), (0.0, 0.0));

        // Exact Pythagorean triples and extreme scale equivariance across 400+ orders of magnitude.
        for &c in &[1e-200_f64, 1e-160, 1e-10, 1.0, 1e10, 1e160, 1e200] {
            let v = [3.0 * c, -4.0 * c];
            let expected = 5.0 * c;
            let got = scaled_norm2(&v);
            assert!((got - expected).abs() <= 2e-15 * expected, "scale={c:e}: got {got:e} vs {expected:e}");

            let (s, ssq) = scaled_sum_squares(v);
            assert!(s.is_finite() && s > 0.0 && ssq.is_finite() && ssq >= 1.0);
            let recon = s * ssq.sqrt();
            assert!((recon - expected).abs() <= 2e-15 * expected, "scale={c:e}: recon {recon:e} vs {expected:e}");
        }

        // Subnormal and near-MAX boundary preservation without overflow or underflow.
        let tiny = f64::from_bits(1); // 5e-324
        assert_eq!(scaled_norm2(&[tiny]), tiny);
        assert_eq!(scaled_norm2(&[f64::MIN_POSITIVE, f64::MIN_POSITIVE]), f64::MIN_POSITIVE * 2.0_f64.sqrt());
        assert_eq!(scaled_norm2(&[f64::MAX]), f64::MAX);
        let hi_pair = scaled_norm2(&[1e308, 1e308]);
        let exp_hi = 1e308 * 2.0_f64.sqrt();
        assert!((hi_pair - exp_hi).abs() <= 2e-15 * exp_hi, "hi_pair={hi_pair:e}");

        // Streaming rescaling across increasing magnitudes matches descending order.
        let asc = [1e-200_f64, 1e-100, 1.0, 1e100, 3e200, 4e200];
        let desc = [4e200_f64, 3e200, 1e100, 1.0, 1e-100, 1e-200];
        assert!((scaled_norm2(&asc) - 5e200).abs() <= 2e-15 * 5e200);
        assert_eq!(scaled_norm2(&asc), scaled_norm2(&desc));

        // NaN always propagates (even alongside +-Inf); +-Inf without NaN returns +Inf.
        assert!(scaled_norm2(&[f64::NAN]).is_nan());
        assert!(scaled_norm2(&[1.0, f64::NAN]).is_nan());
        assert!(scaled_norm2(&[f64::INFINITY, f64::NAN]).is_nan());
        assert!(scaled_norm2(&[f64::NAN, f64::NEG_INFINITY]).is_nan());
        assert_eq!(scaled_norm2(&[1.0, f64::INFINITY]), f64::INFINITY);
        assert_eq!(scaled_norm2(&[1.0, f64::NEG_INFINITY]), f64::INFINITY);

        let (sn, ssqn) = scaled_sum_squares([f64::INFINITY, f64::NAN]);
        assert!(sn.is_nan() && ssqn.is_nan());
        assert_eq!(scaled_sum_squares([1.0, f64::NEG_INFINITY]), (f64::INFINITY, 1.0));
    }

    #[test]
    fn varies_only_by_rounding_separates_rounding_noise_from_small_real_steps() {
        for y in [0.0, 0.1, 0.7, 7.4, 98.6, -7.4, 1e300, 1e-300, f64::from_bits(1)] {
            assert!(varies_only_by_rounding(&[y; 7]), "{y:e}");
        }
        assert!(varies_only_by_rounding(&[0.3, 0.1 + 0.2, 0.3]));
        assert!(varies_only_by_rounding(&[]));
        // Real variation: small steps on a large baseline, nanomolar data, a sign change and subnormals.
        assert!(!varies_only_by_rounding(&[1e6, 1e6 + 1e-3]));
        assert!(!varies_only_by_rounding(&[1.0, 1.0 + 17.0 * f64::EPSILON]));
        assert!(!varies_only_by_rounding(&[1e-9, 1.1e-9]));
        assert!(!varies_only_by_rounding(&[-1e-12, 1e-12]));
        assert!(!varies_only_by_rounding(&[0.0, f64::from_bits(1)]));
        assert!(!varies_only_by_rounding(&[-f64::MAX, f64::MAX]));
        for bad in [f64::NAN, f64::INFINITY] {
            assert!(!varies_only_by_rounding(&[1.0, bad]));
        }
    }

    #[test]
    fn scaled_pooled_sd_preserves_scale_invariance_and_validates_inputs() {
        // Exact analytical pooled SD: sqrt((3 * 3^2 + 3 * 4^2) / 6) = sqrt(12.5) across 1e+-200.
        let base_expected = 12.5_f64.sqrt();
        for &c in &[1e-200_f64, 1e-160, 1.0, 1e160, 1e200] {
            let got = scaled_pooled_sd(&[(3.0, 3.0 * c), (3.0, 4.0 * c)]).unwrap();
            let expected = base_expected * c;
            assert!((got - expected).abs() <= 2e-15 * expected, "scale={c:e}: got {got:e} vs {expected:e}");
        }

        // Subnormal, f64::MAX, huge df, and zero-df auxiliary group handling.
        let tiny = f64::from_bits(1);
        assert_eq!(scaled_pooled_sd(&[(4.0, tiny), (4.0, tiny)]).unwrap(), tiny);
        assert_eq!(scaled_pooled_sd(&[(4.0, f64::MAX), (4.0, f64::MAX)]).unwrap(), f64::MAX);
        assert!((scaled_pooled_sd(&[(1e308, 2.0), (1e308, 2.0)]).unwrap() - 2.0).abs() <= 1e-15);
        // Zero-df group with huge SD must not pollute s_max of active groups.
        assert_eq!(scaled_pooled_sd(&[(0.0, 1e200), (5.0, 2e-200)]).unwrap(), 2e-200);
        // All-zero SDs with positive df return exact 0.0.
        assert_eq!(scaled_pooled_sd(&[(4.0, 0.0), (6.0, 0.0)]).unwrap(), 0.0);

        // Input rejection.
        assert!(matches!(scaled_pooled_sd(&[]), Err(MathError::EmptyInput)));
        assert!(matches!(scaled_pooled_sd(&[(0.0, 1.0), (0.0, 2.0)]), Err(MathError::InvalidParameter { name: "df", .. })));
        assert!(matches!(scaled_pooled_sd(&[(-1.0, 1.0)]), Err(MathError::InvalidParameter { name: "df", .. })));
        assert!(matches!(scaled_pooled_sd(&[(f64::NAN, 1.0)]), Err(MathError::InvalidParameter { name: "df", .. })));
        assert!(matches!(scaled_pooled_sd(&[(f64::INFINITY, 1.0)]), Err(MathError::InvalidParameter { name: "df", .. })));
        assert!(matches!(scaled_pooled_sd(&[(5.0, -0.5)]), Err(MathError::InvalidParameter { name: "sd", .. })));
        assert!(matches!(scaled_pooled_sd(&[(5.0, f64::NAN)]), Err(MathError::InvalidParameter { name: "sd", .. })));
        assert!(matches!(scaled_pooled_sd(&[(5.0, f64::INFINITY)]), Err(MathError::InvalidParameter { name: "sd", .. })));
        assert!(matches!(scaled_pooled_sd(&[(0.0, f64::NAN), (5.0, 1.0)]), Err(MathError::InvalidParameter { name: "sd", .. })));
    }

    #[test]
    fn summary_moments_exact_zero_variance_on_non_dyadic_constants() {
        for &c in &[0.1_f64, 0.2, 0.3, 1.0, 100.0, -0.1, 0.0] {
            for n in [2_usize, 3, 7, 13] {
                let vals = vec![c; n];
                let m = SummaryMoments::from_slice(&vals).unwrap();
                assert_eq!(m.mean, c, "constant {c} (n={n}) mean must be exact");
                assert_eq!(m.css, 0.0, "constant {c} (n={n}) css must be exact 0.0");
                assert_eq!(m.sample_variance().unwrap(), 0.0, "constant {c} (n={n}) sample_variance must be 0.0");
                assert_eq!(m.sample_sd().unwrap(), 0.0, "constant {c} (n={n}) sample_sd must be 0.0");
            }
        }
    }
}
