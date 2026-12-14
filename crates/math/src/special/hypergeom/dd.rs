//! Error-free double-double scalar arithmetic for hypergeometric cancellation fallbacks.
//!
//! References:
//! - Dekker, T. J. (1971). A floating-point technique for extending the available precision.
//!   *Numerische Mathematik*, 18(3), 224-242.
//! - Hida, Y., Li, X. S., & Bailey, D. H. (2000). Quad-double arithmetic: Algorithms,
//!   implementation, and application. LBNL-46996.

use super::{LN_SCALE, SCALE_DN, SCALE_UP};

/// Error-free double-double scalar (`hi + lo`, ~106-bit significand / ~31 decimal digits)
/// following Dekker (1971) and Hida, Li & Bailey (2000), used strictly in cancellation
/// fallbacks for `hyp1f1` and `hyp2f1`.
#[derive(Clone, Copy, Debug)]
pub(super) struct Dd {
    pub(super) hi: f64,
    pub(super) lo: f64,
}

impl Dd {
    pub(super) const ZERO: Self = Self { hi: 0.0, lo: 0.0 };
    pub(super) const ONE: Self = Self { hi: 1.0, lo: 0.0 };

    #[inline]
    pub(super) const fn from_f64(x: f64) -> Self {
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
    pub(super) fn add(self, rhs: Self) -> Self {
        let s = Self::two_sum(self.hi, rhs.hi);
        let t = Self::two_sum(self.lo, rhs.lo);
        let c = Self::quick_two_sum(s.hi, s.lo + t.hi);
        Self::quick_two_sum(c.hi, c.lo + t.lo)
    }

    #[inline]
    pub(super) fn sub(self, rhs: Self) -> Self {
        self.add(Self { hi: -rhs.hi, lo: -rhs.lo })
    }

    #[inline]
    pub(super) fn mul(self, rhs: Self) -> Self {
        let p = Self::two_prod(self.hi, rhs.hi);
        let e = self.hi.mul_add(rhs.lo, self.lo * rhs.hi);
        Self::quick_two_sum(p.hi, p.lo + e)
    }

    #[inline]
    pub(super) fn mul_f64(self, rhs: f64) -> Self {
        let p = Self::two_prod(self.hi, rhs);
        Self::quick_two_sum(p.hi, self.lo.mul_add(rhs, p.lo))
    }

    #[inline]
    pub(super) fn div(self, rhs: Self) -> Self {
        let q1 = self.hi / rhs.hi;
        let r = self.sub(rhs.mul_f64(q1));
        let q2 = r.hi / rhs.hi;
        let r2 = r.sub(rhs.mul_f64(q2));
        let q3 = r2.hi / rhs.hi;
        let c = Self::quick_two_sum(q1, q2);
        c.add(Self::from_f64(q3))
    }

    #[inline]
    pub(super) fn div_f64(self, rhs: f64) -> Self {
        self.div(Self::from_f64(rhs))
    }

    #[inline]
    pub(super) fn sqrt(self) -> Self {
        if self.hi <= 0.0 {
            return Self::ZERO;
        }
        let x = Self::from_f64(self.hi.sqrt());
        // One Newton-Raphson step doubles precision from 53 bits to ~106 bits.
        x.add(self.div(x)).mul_pow2(0.5)
    }

    /// Exact multiplication by a power of two (no mantissa rounding).
    #[inline]
    pub(super) fn mul_pow2(self, pow2: f64) -> Self {
        Self { hi: self.hi * pow2, lo: self.lo * pow2 }
    }

    #[inline]
    pub(super) fn abs_hi(self) -> f64 {
        self.hi.abs()
    }

    #[inline]
    pub(super) fn is_finite(self) -> bool {
        self.hi.is_finite() && self.lo.is_finite()
    }
}

pub(super) fn rescale_dd_pair(a: &mut Dd, b: &mut Dd, ln_scale: &mut f64) {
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
