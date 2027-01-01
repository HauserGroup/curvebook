//! Error-free double-double scalar arithmetic (`hi + lo`, ~106-bit significand / ~31 decimal
//! digits) shared across `crates/math/src/special` (factorial/log-factorial tables, Pochhammer
//! products, and hypergeometric cancellation fallbacks).
//!
//! References:
//! - Dekker, T. J. (1971). A floating-point technique for extending the available precision.
//!   *Numerische Mathematik*, 18(3), 224-242.
//! - Hida, Y., Li, X. S., & Bailey, D. H. (2000). Quad-double arithmetic: Algorithms,
//!   implementation, and application. LBNL-46996.

/// Exact power-of-two rescaling factors (`2^512` and `2^-512`) so mantissa bits incur zero rounding.
pub(crate) const SCALE_UP: f64 = f64::from_bits(0x5ff0_0000_0000_0000);
/// Exact power-of-two downward rescaling factor (`2^-512`).
pub(crate) const SCALE_DN: f64 = f64::from_bits(0x1ff0_0000_0000_0000);
/// Natural logarithm of [`SCALE_UP`] (`512 * ln 2`).
pub(crate) const LN_SCALE: f64 = 512.0 * std::f64::consts::LN_2;

/// Error-free double-double scalar (`hi + lo`, ~106-bit significand / ~31 decimal digits)
/// following Dekker (1971) and Hida, Li & Bailey (2000).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Dd {
    pub(crate) hi: f64,
    pub(crate) lo: f64,
}

impl Dd {
    pub(crate) const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    pub(crate) const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    #[inline]
    pub(crate) const fn from_f64(x: f64) -> Self {
        Self { hi: x, lo: 0.0 }
    }

    #[inline]
    fn quick_two_sum(a: f64, b: f64) -> Self {
        let s = a + b;
        let e = b - (s - a);
        Self { hi: s, lo: e }
    }

    #[inline]
    fn two_sum(a: f64, b: f64) -> Self {
        let s = a + b;
        let v = s - a;
        let e = (a - (s - v)) + (b - v);
        Self { hi: s, lo: e }
    }

    #[inline]
    fn two_prod(a: f64, b: f64) -> Self {
        let p = a * b;
        let e = a.mul_add(b, -p);
        Self { hi: p, lo: e }
    }

    #[inline]
    pub(crate) fn add(self, rhs: Self) -> Self {
        let s = Self::two_sum(self.hi, rhs.hi);
        let t = Self::two_sum(self.lo, rhs.lo);
        let c = Self::quick_two_sum(s.hi, s.lo + t.hi);
        Self::quick_two_sum(c.hi, c.lo + t.lo)
    }

    #[inline]
    pub(crate) fn sub(self, rhs: Self) -> Self {
        self.add(Self { hi: -rhs.hi, lo: -rhs.lo })
    }

    #[inline]
    pub(crate) fn mul(self, rhs: Self) -> Self {
        let p = Self::two_prod(self.hi, rhs.hi);
        let e = self.hi.mul_add(rhs.lo, self.lo * rhs.hi);
        Self::quick_two_sum(p.hi, p.lo + e)
    }

    #[inline]
    pub(crate) fn mul_f64(self, rhs: f64) -> Self {
        let p = Self::two_prod(self.hi, rhs);
        Self::quick_two_sum(p.hi, self.lo.mul_add(rhs, p.lo))
    }

    #[inline]
    pub(crate) fn div(self, rhs: Self) -> Self {
        let q1 = self.hi / rhs.hi;
        let r = self.sub(rhs.mul_f64(q1));
        let q2 = r.hi / rhs.hi;
        let r2 = r.sub(rhs.mul_f64(q2));
        let q3 = r2.hi / rhs.hi;
        let c = Self::quick_two_sum(q1, q2);
        c.add(Self::from_f64(q3))
    }

    #[inline]
    pub(crate) fn div_f64(self, rhs: f64) -> Self {
        self.div(Self::from_f64(rhs))
    }

    #[inline]
    pub(crate) fn sqrt(self) -> Self {
        if self.hi <= 0.0 {
            return Self::ZERO;
        }
        let x = Self::from_f64(self.hi.sqrt());
        // One Newton-Raphson step doubles precision from 53 bits to ~106 bits.
        x.add(self.div(x)).mul_pow2(0.5)
    }

    /// Exact multiplication by a power of two (no mantissa rounding).
    #[inline]
    pub(crate) fn mul_pow2(self, pow2: f64) -> Self {
        Self { hi: self.hi * pow2, lo: self.lo * pow2 }
    }

    #[inline]
    pub(crate) fn abs_hi(self) -> f64 {
        self.hi.abs()
    }

    #[inline]
    pub(crate) fn is_finite(self) -> bool {
        self.hi.is_finite() && self.lo.is_finite()
    }
}

pub(crate) fn rescale_dd_pair(a: &mut Dd, b: &mut Dd, ln_scale: &mut f64) {
    let peak = a.abs_hi().max(b.abs_hi());
    if peak > 1e150 {
        *a = a.mul_pow2(SCALE_DN);
        *b = b.mul_pow2(SCALE_DN);
        *ln_scale += LN_SCALE;
    } else if peak > 0.0 && peak < 1e-150 {
        *a = a.mul_pow2(SCALE_UP);
        *b = b.mul_pow2(SCALE_UP);
        *ln_scale -= LN_SCALE;
    }
}

#[cfg(test)]
mod tests {
    use super::{Dd, LN_SCALE, rescale_dd_pair};

    #[test]
    fn dd_is_finite_rejects_nonfinite_hi_or_lo() {
        assert!(Dd::ZERO.is_finite());
        assert!(Dd::from_f64(1.5).is_finite());
        assert!(Dd { hi: 1.0, lo: 1e-20 }.is_finite());
        for bad in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert!(!Dd { hi: bad, lo: 0.0 }.is_finite());
            assert!(!Dd { hi: 1.0, lo: bad }.is_finite());
        }
    }

    #[test]
    fn rescale_dd_pair_scales_overflow_and_underflow_preserving_value() {
        // Overflow regime: peak > 1e150 scales down by 2^-512 and adds LN_SCALE.
        let orig_a = 1.5e200_f64;
        let orig_b = -2.25e199_f64;
        let mut a = Dd::from_f64(orig_a);
        let mut b = Dd::from_f64(orig_b);
        let mut ln_scale = 0.0_f64;
        rescale_dd_pair(&mut a, &mut b, &mut ln_scale);
        assert!((ln_scale - LN_SCALE).abs() < 1e-14);
        assert!(a.abs_hi() < 1e150 && a.abs_hi() > 1.0);
        assert!((a.hi.ln() + ln_scale - orig_a.ln()).abs() < 1e-13);
        assert!(((-b.hi).ln() + ln_scale - (-orig_b).ln()).abs() < 1e-13);

        // Underflow regime: 0 < peak < 1e-150 scales up by 2^512 and subtracts LN_SCALE.
        let small_a = 3.0e-200_f64;
        let small_b = 1.25e-201_f64;
        let mut a = Dd::from_f64(small_a);
        let mut b = Dd::from_f64(small_b);
        let mut ln_scale = 0.0_f64;
        rescale_dd_pair(&mut a, &mut b, &mut ln_scale);
        assert!((ln_scale + LN_SCALE).abs() < 1e-14);
        assert!(a.abs_hi() > 1e-150 && a.abs_hi() < 1.0);
        assert!((a.hi.ln() + ln_scale - small_a.ln()).abs() < 1e-13);
        assert!((b.hi.ln() + ln_scale - small_b.ln()).abs() < 1e-13);

        // Normal range is untouched.
        let mut a = Dd::from_f64(2.0);
        let mut b = Dd::from_f64(3.0);
        let mut ln_scale = 0.0_f64;
        rescale_dd_pair(&mut a, &mut b, &mut ln_scale);
        assert_eq!(a.hi, 2.0);
        assert_eq!(b.hi, 3.0);
        assert_eq!(ln_scale, 0.0);
    }
}
