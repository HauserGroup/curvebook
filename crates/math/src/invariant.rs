//! Defensive invariant macros (`never!` and `always!`) for crash-free production code.
//!
//! In debug and test builds (`cfg(debug_assertions)`), a violated invariant trips `debug_assert!`
//! so broken assumptions fail loudly in CI and fuzzing. In release builds, the macros never panic
//! and instead evaluate to the condition's boolean value so callers can take a safe fallback.

/// Assert that `cond` is always `false` in debug/test builds, while evaluating to `cond`
/// without panicking in release builds so callers can take a safe fallback.
///
/// # Examples
///
/// ```
/// fn safe_reciprocal(x: f64) -> Option<f64> {
///     if curvebook_math::never!(x == 0.0, "expected non-zero denominator") {
///         return None;
///     }
///     Some(1.0 / x)
/// }
///
/// assert_eq!(safe_reciprocal(2.0), Some(0.5));
/// ```
#[macro_export]
macro_rules! never {
    ($cond:expr $(,)?) => {{
        let violated: bool = $cond;
        debug_assert!(!violated, "invariant violated: never!({})", stringify!($cond));
        violated
    }};
    ($cond:expr, $($arg:tt)+) => {{
        let violated: bool = $cond;
        debug_assert!(!violated, $($arg)+);
        violated
    }};
}

/// Assert that `cond` is always `true` in debug/test builds, while evaluating to `cond`
/// without panicking in release builds so callers can take a safe fallback when `!always!(...)`.
///
/// # Examples
///
/// ```
/// fn require_positive(x: f64) -> Option<f64> {
///     if !curvebook_math::always!(x > 0.0, "expected positive value, got {x}") {
///         return None;
///     }
///     Some(x.sqrt())
/// }
///
/// assert_eq!(require_positive(4.0), Some(2.0));
/// ```
#[macro_export]
macro_rules! always {
    ($cond:expr $(,)?) => {{
        let holds: bool = $cond;
        debug_assert!(holds, "invariant violated: always!({})", stringify!($cond));
        holds
    }};
    ($cond:expr, $($arg:tt)+) => {{
        let holds: bool = $cond;
        debug_assert!(holds, $($arg)+);
        holds
    }};
}

#[cfg(test)]
mod tests {
    #[test]
    fn never_returns_false_when_invariant_holds() {
        let mut fallback_ran = false;
        if crate::never!(1 + 1 == 3) {
            fallback_ran = true;
        }
        assert!(!fallback_ran);

        if crate::never!(false, "formatted {}", 42) {
            fallback_ran = true;
        }
        assert!(!fallback_ran);
    }

    #[test]
    fn always_returns_true_when_invariant_holds() {
        let mut fallback_ran = false;
        if !crate::always!(1 + 1 == 2) {
            fallback_ran = true;
        }
        assert!(!fallback_ran);

        if !crate::always!(true, "formatted {}", 42) {
            fallback_ran = true;
        }
        assert!(!fallback_ran);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "invariant violated: never!(true)")]
    fn never_panics_in_debug_when_violated() {
        let _ = crate::never!(true);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "custom never msg: 7")]
    fn never_panics_in_debug_with_custom_message() {
        let _ = crate::never!(true, "custom never msg: {}", 7);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "invariant violated: always!(false)")]
    fn always_panics_in_debug_when_violated() {
        let _ = crate::always!(false);
    }

    #[cfg(debug_assertions)]
    #[test]
    #[should_panic(expected = "custom always msg: 9")]
    fn always_panics_in_debug_with_custom_message() {
        let _ = crate::always!(false, "custom always msg: {}", 9);
    }
}
