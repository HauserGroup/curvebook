//! Crate-private non-panicking clamp for `curvebook-palette`.
//!
//! Mirrors `curvebook_math::SafeClamp::clamp_or_lo` exactly. It is defined locally because
//! `curvebook-palette` intentionally carries no `curvebook-math` dependency (`FA-SEC01-22`).

/// Non-panicking replacement for `f64::clamp` / `Ord::clamp` (both are banned by `clippy.toml`).
pub(crate) trait SafeClamp: PartialOrd + Copy {
    /// Clamp `self` into `[lo, hi]`.
    ///
    /// Returns `lo` when the bounds are unordered (`lo > hi`, or either bound is `NaN`). A `NaN`
    /// input with valid bounds propagates unchanged, matching `f64::clamp`.
    #[must_use]
    fn clamp_or_lo(self, lo: Self, hi: Self) -> Self {
        match lo.partial_cmp(&hi) {
            Some(std::cmp::Ordering::Less | std::cmp::Ordering::Equal) => {}
            _ => return lo,
        }
        if self < lo {
            lo
        } else if self > hi {
            hi
        } else {
            self
        }
    }
}

impl SafeClamp for f64 {}
impl SafeClamp for usize {}

#[cfg(test)]
mod tests {
    use super::SafeClamp;

    #[test]
    fn palette_clamp_matches_math_safe_clamp_semantics() {
        assert_eq!(1.5_f64.clamp_or_lo(0.0, 1.0), 1.0);
        assert_eq!((-0.5_f64).clamp_or_lo(0.0, 1.0), 0.0);
        assert_eq!(0.25_f64.clamp_or_lo(0.0, 1.0), 0.25);
        assert_eq!(0.5_f64.clamp_or_lo(1.0, 0.0), 1.0);
        assert_eq!(0.5_f64.clamp_or_lo(0.0, f64::NAN), 0.0);
        assert!(0.5_f64.clamp_or_lo(f64::NAN, 1.0).is_nan());
        assert!(f64::NAN.clamp_or_lo(0.0, 1.0).is_nan());
        assert!((-0.0_f64).clamp_or_lo(0.0, 1.0).is_sign_negative());
        assert_eq!(0_usize.clamp_or_lo(1, 256), 1);
        assert_eq!(999_usize.clamp_or_lo(1, 256), 256);
        assert_eq!(5_usize.clamp_or_lo(9, 2), 9);
    }
}
