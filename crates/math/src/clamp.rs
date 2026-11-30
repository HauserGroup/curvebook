//! Non-panicking clamping primitives for IEEE 754 floating-point values and integers.
//!
//! Standard-library `Ord::clamp`, `f32::clamp`, and `f64::clamp` panic if `lo > hi` or if either
//! floating-point bound is `NaN`. This module provides [`SafeClamp::clamp_or_lo`], a total,
//! panic-free alternative that propagates input `NaN`s in accordance with IEEE Std 754-2019
//! (IEEE, 2019) when bounds are valid and returns `lo` when bounds are inverted or `NaN`.

/// Non-panicking clamping extension trait for primitive numeric types.
///
/// Unlike `core::cmp::Ord::clamp`, `f32::clamp`, and `f64::clamp` — which panic when `lo > hi` or
/// when either floating-point bound is `NaN` — [`SafeClamp::clamp_or_lo`] is total and never
/// panics for any combination of inputs.
///
/// # Semantics
///
/// - **Integers** (`usize`, `isize`, `u8`, `u16`, `u32`, `u64`, `u128`, `i8`, `i16`, `i32`,
///   `i64`, `i128`): if `lo > hi`, returns `lo`; otherwise clamps `self` into `[lo, hi]`.
/// - **Floating-point** (`f32`, `f64`):
///   1. If `lo.is_nan() || hi.is_nan() || lo > hi`, returns `lo` (which is `NaN` if `lo` is `NaN`).
///   2. Otherwise, if `self.is_nan()`, returns `self` (propagating the input `NaN`, matching IEEE
///      754-2019 and `f64::clamp`).
///   3. Otherwise clamps `self` into `[lo, hi]` using non-panicking `<` and `>` comparisons
///      (`-0.0` compares equal to `+0.0`, so an in-range signed zero is returned unchanged).
pub trait SafeClamp: Copy {
    /// Clamp `self` into `[lo, hi]`, returning `lo` if `lo > hi` or (for floats) if either bound
    /// is `NaN`.
    #[must_use]
    fn clamp_or_lo(self, lo: Self, hi: Self) -> Self;
}

macro_rules! impl_safe_clamp_int {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl SafeClamp for $ty {
                #[inline]
                fn clamp_or_lo(self, lo: Self, hi: Self) -> Self {
                    if lo > hi {
                        lo
                    } else if self < lo {
                        lo
                    } else if self > hi {
                        hi
                    } else {
                        self
                    }
                }
            }
        )+
    };
}

impl_safe_clamp_int!(usize, isize, u8, u16, u32, u64, u128, i8, i16, i32, i64, i128);

macro_rules! impl_safe_clamp_float {
    ($($ty:ty),+ $(,)?) => {
        $(
            impl SafeClamp for $ty {
                #[inline]
                fn clamp_or_lo(self, lo: Self, hi: Self) -> Self {
                    if lo.is_nan() || hi.is_nan() || lo > hi {
                        return lo;
                    }
                    if self.is_nan() {
                        return self;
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
        )+
    };
}

impl_safe_clamp_float!(f32, f64);

#[cfg(test)]
mod tests {
    use super::SafeClamp;

    /// Assert two floats are identical, treating every `NaN` as equal and distinguishing `-0.0`
    /// from `+0.0` by sign bit.
    fn assert_same_f64(got: f64, want: f64, case: &str) {
        let same = (got.is_nan() && want.is_nan()) || (got == want && got.is_sign_negative() == want.is_sign_negative());
        assert!(same, "{case}: got {got:?}, want {want:?}");
    }

    fn assert_same_f32(got: f32, want: f32, case: &str) {
        let same = (got.is_nan() && want.is_nan()) || (got == want && got.is_sign_negative() == want.is_sign_negative());
        assert!(same, "{case}: got {got:?}, want {want:?}");
    }

    /// `(value, lo, hi, expected)` cases shared by the integer checks, expressed in `i8` range so
    /// they convert losslessly into every signed integer type.
    const SIGNED_CASES: &[(i8, i8, i8, i8)] = &[
        (-20, -10, 10, -10),
        (-10, -10, 10, -10),
        (0, -10, 10, 0),
        (10, -10, 10, 10),
        (20, -10, 10, 10),
        (0, -3, -3, -3),
        // Inverted bounds (used to panic in `Ord::clamp`) return `lo`.
        (0, 10, -10, 10),
        (-50, 10, -10, 10),
        (i8::MIN, i8::MIN, i8::MAX, i8::MIN),
        (i8::MAX, i8::MIN, i8::MAX, i8::MAX),
        (0, i8::MAX, i8::MIN, i8::MAX),
    ];

    /// Unsigned counterpart of [`SIGNED_CASES`] in `u8` range.
    const UNSIGNED_CASES: &[(u8, u8, u8, u8)] = &[
        (0, 2, 10, 2),
        (2, 2, 10, 2),
        (5, 2, 10, 5),
        (10, 2, 10, 10),
        (20, 2, 10, 10),
        (5, 7, 7, 7),
        // Inverted bounds (used to panic in `Ord::clamp`) return `lo`.
        (5, 10, 2, 10),
        (0, u8::MAX, u8::MIN, u8::MAX),
        (u8::MAX, u8::MIN, u8::MAX, u8::MAX),
        (u8::MIN, u8::MIN, u8::MAX, u8::MIN),
    ];

    macro_rules! check_int_table {
        ($cases:expr, $($ty:ty),+) => {
            $(
                for &(v, lo, hi, want) in $cases {
                    let got = <$ty>::from(v).clamp_or_lo(<$ty>::from(lo), <$ty>::from(hi));
                    assert_eq!(got, <$ty>::from(want), "{}: {v}.clamp_or_lo({lo}, {hi})", stringify!($ty));
                }
            )+
        };
    }

    #[test]
    fn safe_clamp_signed_integers_cover_normal_and_inverted_bounds() {
        check_int_table!(SIGNED_CASES, i8, i16, i32, i64, i128, isize);
    }

    #[test]
    fn safe_clamp_unsigned_integers_cover_normal_and_inverted_bounds() {
        check_int_table!(UNSIGNED_CASES, u8, u16, u32, u64, u128, usize);
    }

    #[test]
    fn safe_clamp_integers_handle_full_type_range() {
        assert_eq!(0_i128.clamp_or_lo(i128::MAX, i128::MIN), i128::MAX);
        assert_eq!(u128::MAX.clamp_or_lo(0, u128::MAX), u128::MAX);
        assert_eq!(usize::MAX.clamp_or_lo(1, 64), 64);
        assert_eq!(isize::MIN.clamp_or_lo(-1, 1), -1);
    }

    const NAN: f64 = f64::NAN;
    const INF: f64 = f64::INFINITY;

    /// `(value, lo, hi, expected)` for `f64::clamp_or_lo`; `NaN` expectations match any `NaN`.
    const F64_CASES: &[(f64, f64, f64, f64)] = &[
        // Normal clamping.
        (-5.0, 0.0, 10.0, 0.0),
        (0.0, 0.0, 10.0, 0.0),
        (4.5, 0.0, 10.0, 4.5),
        (10.0, 0.0, 10.0, 10.0),
        (25.0, 0.0, 10.0, 10.0),
        (4.5, 3.0, 3.0, 3.0),
        // Inverted bounds (used to panic in `f64::clamp`) return `lo`.
        (5.0, 10.0, 2.0, 10.0),
        (-5.0, 10.0, 2.0, 10.0),
        (5.0, INF, 1.0, INF),
        (5.0, 0.0, -INF, 0.0),
        (5.0, INF, -INF, INF),
        (NAN, 10.0, 2.0, 10.0),
        // `NaN` bounds (used to panic in `f64::clamp`) return `lo`.
        (5.0, NAN, 10.0, NAN),
        (5.0, 2.0, NAN, 2.0),
        (NAN, 2.0, NAN, 2.0),
        (5.0, NAN, NAN, NAN),
        (NAN, NAN, NAN, NAN),
        // `NaN` input with valid bounds propagates `NaN`.
        (NAN, 0.0, 1.0, NAN),
        (NAN, -INF, INF, NAN),
        // Infinities with valid bounds.
        (-INF, -10.0, 10.0, -10.0),
        (INF, -10.0, 10.0, 10.0),
        (-INF, -INF, 10.0, -INF),
        (INF, -10.0, INF, INF),
        (42.0, -INF, INF, 42.0),
        // Signed zeros: in-range values keep their sign; clamped values take the bound's sign.
        (-0.0, 0.0, 1.0, -0.0),
        (0.0, -1.0, -0.0, 0.0),
        (-1.0, -0.0, 1.0, -0.0),
        (2.0, -1.0, -0.0, -0.0),
        (0.0, 0.0, -0.0, 0.0),
        (-0.0, -0.0, 0.0, -0.0),
        // `-0.0 > +0.0` is false, so `(+0.0, -0.0)` bounds are valid rather than inverted.
        (1.0, 0.0, -0.0, -0.0),
        (-0.0, 1.0, -1.0, 1.0),
    ];

    #[test]
    fn safe_clamp_f64_handles_normal_inverted_nan_inf_and_neg_zero() {
        for &(v, lo, hi, want) in F64_CASES {
            assert_same_f64(v.clamp_or_lo(lo, hi), want, &format!("{v:?}.clamp_or_lo({lo:?}, {hi:?})"));
        }
    }

    #[test]
    fn safe_clamp_f32_handles_normal_inverted_nan_inf_and_neg_zero() {
        for &(v, lo, hi, want) in F64_CASES {
            let (v, lo, hi, want) = (v as f32, lo as f32, hi as f32, want as f32);
            assert_same_f32(v.clamp_or_lo(lo, hi), want, &format!("{v:?}.clamp_or_lo({lo:?}, {hi:?})"));
        }
        assert_same_f32((0.5_f32).clamp_or_lo(f32::MIN_POSITIVE, 0.25), 0.25, "f32 tiny positive lower bound");
    }

    #[test]
    fn safe_clamp_matches_std_clamp_whenever_std_clamp_is_defined() {
        let samples = [-INF, -1e300, -2.5, -1.0, -0.0, 0.0, 1e-300, 0.5, 1.0, 3.0, 1e300, INF];
        for &lo in &samples {
            for &hi in samples.iter().filter(|&&h| h >= lo) {
                for &v in &samples {
                    let want = if v < lo {
                        lo
                    } else if v > hi {
                        hi
                    } else {
                        v
                    };
                    assert_same_f64(v.clamp_or_lo(lo, hi), want, &format!("{v:?}.clamp_or_lo({lo:?}, {hi:?})"));
                }
            }
        }
    }
}
