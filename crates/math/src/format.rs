//! Shared canonical number formatting primitives for scientific display, reports, and TeX output.
//!
//! Hosted at Layer L0 (`curvebook-math`) so document models (`L1`), scientific engines (`L2`),
//! and session/reporting layers (`L5`) share a single tested implementation.
//!
//! References:
//! - IEEE Std 754-2019, *IEEE Standard for Floating-Point Arithmetic* (round-to-nearest-even
//!   decimal conversion and signed-zero normalization).
//! - Taylor, J. R. (1997). *An Introduction to Error Analysis: The Study of Uncertainties in
//!   Physical Measurements* (2nd ed.). University Science Books. (Significant-figure reporting
//!   conventions.)
//! - Steele, G. L., & White, J. L. (1990). How to print floating-point numbers accurately.
//!   *ACM SIGPLAN Notices*, 25(6), 112–126. `doi:10.1145/93548.93559`.
//! - Cole, T. J. (2015). Too many digits: the presentation of numerical data.
//!   *Archives of Disease in Childhood*, 100(7), 608–609. `doi:10.1136/archdischild-2014-307149`.
//! - Wasserstein, R. L., Schirm, A. L., & Lazar, N. A. (2019). Moving to a world beyond "p < 0.05".
//!   *The American Statistician*, 73(sup1), 1–19. `doi:10.1080/00031305.2019.1583913`.

use crate::{SafeClamp, normalize_zero};

/// Strip trailing fractional zeros (and any dangling decimal point) from a decimal numeric string.
///
/// Strings without a decimal point are returned unchanged so integer strings like `"100"` are
/// never truncated.
#[must_use]
pub fn trim_decimal_trailing_zeros(s: &str) -> &str {
    if !s.contains('.') {
        return s;
    }
    let trimmed = s.trim_end_matches('0');
    trimmed.strip_suffix('.').unwrap_or(trimmed)
}

/// Format a floating-point value as an exact integer when `v.fract() == 0.0 && |v| < 1e12`,
/// or as its standard verbatim decimal string otherwise, normalizing `-0.0` to `"0"`.
#[must_use]
pub fn format_exact_float(v: f64) -> String {
    if !v.is_finite() {
        return v.to_string();
    }
    let clean = normalize_zero(v);
    if clean.fract() == 0.0 && clean.abs() < 1e12 { format!("{clean:.0}") } else { clean.to_string() }
}

/// Format a finite floating-point scalar to `sig_figs` significant digits (`1..=15`) for
/// parameter tables and embedded result tables, preserving trailing significant zeros.
///
/// Non-finite values return an empty string. Very small (`|v| < 1e-4`) or large
/// (`|v| >= 10^max(6, sig_figs)`) magnitudes use scientific notation (`{mantissa}e{exp}`).
#[must_use]
pub fn format_significant_digits(value: f64, sig_figs: u8) -> String {
    if !value.is_finite() {
        return String::new();
    }
    let digits = usize::from(sig_figs.clamp_or_lo(1, 15));
    if value == 0.0 {
        if digits <= 1 {
            return String::from("0");
        }
        return format!("{:.prec$}", 0.0_f64, prec = digits - 1);
    }
    let sci = format!("{value:.prec$e}", prec = digits - 1);
    let Some((mantissa_str, exp_str)) = sci.split_once('e') else {
        return sci;
    };
    let Ok(rounded_exp) = exp_str.parse::<i32>() else {
        return sci;
    };
    let max_fixed_exp = (digits as i32).max(6) - 1;
    if rounded_exp < -4 || rounded_exp > max_fixed_exp {
        return format!("{mantissa_str}e{rounded_exp}");
    }
    let decimals = (digits as i32 - 1 - rounded_exp).max(0) as usize;
    let rounded_val = sci.parse::<f64>().unwrap_or(value);
    format!("{rounded_val:.decimals$}")
}

enum SigFigParts {
    Zero,
    Fixed { negative: bool, body: String },
    Scientific { negative: bool, mantissa: String, exp: i32 },
}

fn format_decimal_from_digits(digits: &str, exp: i32) -> String {
    if exp < 0 {
        let zeros = "0".repeat((-exp - 1) as usize);
        let raw = format!("0.{zeros}{digits}");
        return trim_decimal_trailing_zeros(&raw).to_owned();
    }
    let pos = (exp + 1) as usize;
    if pos >= digits.len() {
        let zeros = "0".repeat(pos - digits.len());
        return format!("{digits}{zeros}");
    }
    let (head, tail) = digits.split_at_checked(pos).unwrap_or((digits, ""));
    let raw = format!("{head}.{tail}");
    trim_decimal_trailing_zeros(&raw).to_owned()
}

fn decompose_sig_figs_trimmed(value: f64, sig_figs: usize) -> SigFigParts {
    if value == 0.0 {
        return SigFigParts::Zero;
    }
    let figs = sig_figs.clamp_or_lo(1, 15);
    let negative = value.is_sign_negative();
    let abs = value.abs();
    let sci = format!("{abs:.prec$e}", prec = figs - 1);
    let Some((mantissa_raw, exp_raw)) = sci.split_once('e') else {
        return SigFigParts::Fixed { negative, body: abs.to_string() };
    };
    let exp: i32 = exp_raw.parse().unwrap_or(0);
    let digits: String = mantissa_raw.chars().filter(char::is_ascii_digit).collect();
    if digits.chars().all(|c| c == '0') {
        return SigFigParts::Zero;
    }
    if (-4..6).contains(&exp) {
        let body = format_decimal_from_digits(&digits, exp);
        return if body == "0" { SigFigParts::Zero } else { SigFigParts::Fixed { negative, body } };
    }
    let mantissa = if let Some((head, tail)) = digits.split_at_checked(1)
        && !tail.is_empty()
    {
        let raw = format!("{head}.{tail}");
        trim_decimal_trailing_zeros(&raw).to_owned()
    } else {
        digits
    };
    SigFigParts::Scientific { negative, mantissa, exp }
}

/// Format a floating-point number with `sig_figs` significant figures (`1..=15`) and trimmed
/// trailing fractional zeros, using plain decimals in `[1e-4, 1e6)` and `{mantissa}e{exp}` outside.
///
/// Normalizes `-0.0` to `"0"` and formats non-finite values via `Display` (`"NaN"`, `"inf"`, `"-inf"`).
#[must_use]
pub fn format_sig_figs_trimmed(value: f64, sig_figs: usize) -> String {
    if !value.is_finite() {
        return value.to_string();
    }
    match decompose_sig_figs_trimmed(value, sig_figs) {
        SigFigParts::Zero => String::from("0"),
        SigFigParts::Fixed { negative, body } => {
            if negative {
                format!("-{body}")
            } else {
                body
            }
        }
        SigFigParts::Scientific { negative, mantissa, exp } => {
            let prefix = if negative { "-" } else { "" };
            format!("{prefix}{mantissa}e{exp}")
        }
    }
}

/// Format a floating-point number with `sig_figs` significant figures (`1..=15`) and trimmed
/// trailing fractional zeros for TeX-subset equations, using plain decimals in `[1e-4, 1e6)`,
/// `m \times 10^{e}` outside, and TeX symbols (`\text{NaN}`, `\infty`, `-\infty`) for non-finite values.
#[must_use]
pub fn format_sig_figs_tex(value: f64, sig_figs: usize) -> String {
    if value.is_nan() {
        return String::from("\\text{NaN}");
    }
    if value.is_infinite() {
        return if value.is_sign_negative() { String::from("-\\infty") } else { String::from("\\infty") };
    }
    match decompose_sig_figs_trimmed(value, sig_figs) {
        SigFigParts::Zero => String::from("0"),
        SigFigParts::Fixed { negative, body } => {
            if negative {
                format!("-{body}")
            } else {
                body
            }
        }
        SigFigParts::Scientific { negative, mantissa, exp } => {
            let prefix = if negative { "-" } else { "" };
            format!("{prefix}{mantissa} \\times 10^{{{exp}}}")
        }
    }
}

/// Compute the number of fixed decimal places required to display a positive standard error `se`
/// to two significant digits (Cole 2015, *Arch. Dis. Child.* 100(7):608–609; `SP1.6`).
///
/// Returns `None` when `se` is non-finite, non-positive (`<= 0.0`), or outside the fixed-decimal
/// display range (`se < 1e-6` or `se >= 1e13`, including subnormals), signaling callers to fall
/// back to significant-figure / scientific notation formatting.
#[must_use]
pub fn se_decimal_places(se: f64) -> Option<usize> {
    if !se.is_finite() || se <= 0.0 {
        return None;
    }
    let sci = format!("{se:.1e}");
    let (_, exp_str) = sci.split_once('e')?;
    let exp = exp_str.parse::<i32>().ok()?;
    if !(-6..=12).contains(&exp) {
        return None;
    }
    Some((1 - exp).max(0) as usize)
}

/// Format a finite floating-point scalar to an exact count of `decimals` fractional digits
/// (`0..=15`), normalizing signed zero (`-0.0` or values rounding to `-0.00`) to unsigned zero.
///
/// Non-finite values return an empty string. Magnitudes `|value| >= 1e12` fall back to
/// [`format_significant_digits`] (3 significant digits) to avoid unwieldy fixed-decimal strings.
#[must_use]
pub fn format_with_decimal_places(value: f64, decimals: usize) -> String {
    if !value.is_finite() {
        return String::new();
    }
    if value.abs() >= 1e12 {
        return format_significant_digits(value, 3);
    }
    let d = decimals.clamp_or_lo(0, 15);
    let clean = normalize_zero(value);
    let formatted = format!("{clean:.d$}");
    if let Some(rest) = formatted.strip_prefix('-')
        && rest.bytes().all(|b| b == b'0' || b == b'.')
    {
        rest.to_owned()
    } else {
        formatted
    }
}

/// Format a parameter or effect estimate using its paired standard error `se` (Cole 2015; `SP1.6`).
///
/// When `se` yields a valid fixed-decimal count via [`se_decimal_places`] (two significant digits
/// on `se`), `estimate` is rounded to those same decimal places. When `se` is unavailable,
/// zero, non-finite, or outside the fixed-decimal range, falls back to 3 significant digits via
/// [`format_significant_digits`]. Non-finite `estimate` returns an empty string.
#[must_use]
pub fn format_estimate_with_se(estimate: f64, se: Option<f64>) -> String {
    if !estimate.is_finite() {
        return String::new();
    }
    match se.and_then(se_decimal_places) {
        Some(decimals) => format_with_decimal_places(estimate, decimals),
        None => format_significant_digits(estimate, 3),
    }
}

/// Format a raw *P*-value in `[0.0, 1.0]` using the adaptive decimal schedule of Cole (2015)
/// (*Arch. Dis. Child.* 100(7):608–609; `I6.10`):
/// - `p < 0.0001`: `"< 0.0001"`
/// - `0.0001 <= p < 0.001`: 4 decimal places (`0.0004`)
/// - `0.001 <= p < 0.10`: 3 decimal places (`0.042`)
/// - `0.10 <= p < 0.995`: 2 decimal places (`0.23`)
/// - `0.995 <= p < 1.0`: `"> 0.99"`
/// - `p == 1.0`: `"1.00"`
///
/// Non-finite or out-of-range values return `"NaN"`.
#[must_use]
pub fn format_adaptive_p_value(p: f64) -> String {
    if !p.is_finite() || !(0.0..=1.0).contains(&p) {
        return String::from("NaN");
    }
    if p < 0.0001 {
        String::from("< 0.0001")
    } else if p < 0.001 {
        format!("{p:.4}")
    } else if p < 0.10 {
        format!("{p:.3}")
    } else if (0.995..1.0).contains(&p) {
        String::from("> 0.99")
    } else {
        format!("{p:.2}")
    }
}

/// Format a diagnostic checklist *P*-value to four fixed decimal places with a `< 0.0001` display
/// floor (Cole 2015, *Arch. Dis. Child.* 100(7):608–609; Wasserstein et al. 2019; `SP1.5`).
///
/// Returns `"unavailable"` for non-finite inputs, `"< 0.0001"` for `0.0 <= p < 1e-4`, and
/// `format!("{p:.4}")` otherwise.
#[must_use]
pub fn format_checklist_p_value(p: f64) -> String {
    if !p.is_finite() {
        String::from("unavailable")
    } else if (0.0..1e-4).contains(&p) {
        String::from("< 0.0001")
    } else {
        format!("{p:.4}")
    }
}

/// Format a *P*-value clause from a pre-formatted string (`"P = 0.0423"`, `"P < 0.0001"`, or
/// `"P > 0.9999"`), omitting `=` whenever `formatted_p` starts with `<` or `>` (`CB-1546`).
#[must_use]
pub fn format_p_clause_from_str(label: &str, formatted_p: &str) -> String {
    if formatted_p.starts_with('<') || formatted_p.starts_with('>') {
        format!("{label} {formatted_p}")
    } else {
        format!("{label} = {formatted_p}")
    }
}

/// Format a checklist *P*-value clause (`"P = 0.0423"`, `"P < 0.0001"`, or `"P > 0.9999"`),
/// omitting `=` whenever [`format_checklist_p_value`] returns a `< ...` or `> ...` bound (`CB-1546`).
#[must_use]
pub fn format_checklist_p_clause(label: &str, p: f64) -> String {
    format_p_clause_from_str(label, &format_checklist_p_value(p))
}

/// Format a diagnostic or summary scalar adaptively to `sig_figs` significant digits (`1..=15`)
/// for checklist and methods-report prose (Taylor 1997; Cole 2015).
///
/// Returns `"unavailable"` for non-finite values and delegates finite values to
/// [`format_significant_digits`].
#[must_use]
pub fn format_adaptive_scalar(value: f64, sig_figs: u8) -> String {
    if !value.is_finite() { String::from("unavailable") } else { format_significant_digits(value, sig_figs) }
}

#[cfg(test)]
mod tests {
    use super::{format_exact_float, format_sig_figs_tex, format_sig_figs_trimmed, format_significant_digits, trim_decimal_trailing_zeros};

    #[test]
    fn trim_decimal_trailing_zeros_preserves_integers() {
        assert_eq!(trim_decimal_trailing_zeros("100"), "100");
        assert_eq!(trim_decimal_trailing_zeros("100.000"), "100");
        assert_eq!(trim_decimal_trailing_zeros("1.2300"), "1.23");
        assert_eq!(trim_decimal_trailing_zeros("0.00"), "0");
    }

    #[test]
    fn format_exact_float_handles_integers_and_negative_zero() {
        assert_eq!(format_exact_float(-0.0), "0");
        assert_eq!(format_exact_float(42.0), "42");
        assert_eq!(format_exact_float(0.05), "0.05");
        assert_eq!(format_exact_float(f64::NAN), "NaN");
    }

    #[test]
    fn format_sig_figs_trimmed_and_tex_match_expected_forms() {
        assert_eq!(format_sig_figs_trimmed(0.0, 4), "0");
        assert_eq!(format_sig_figs_trimmed(-0.0, 4), "0");
        assert_eq!(format_sig_figs_trimmed(12.345, 3), "12.3");
        assert_eq!(format_sig_figs_trimmed(2.500, 4), "2.5");
        assert_eq!(format_sig_figs_trimmed(100.0, 3), "100");
        assert_eq!(format_sig_figs_trimmed(0.0001234, 3), "0.000123");
        assert_eq!(format_sig_figs_trimmed(0.00001234, 3), "1.23e-5");
        assert_eq!(format_sig_figs_trimmed(-0.00001234, 3), "-1.23e-5");
        assert_eq!(format_sig_figs_trimmed(1_234_567.0, 4), "1.235e6");
        assert_eq!(format_sig_figs_trimmed(9.999, 2), "10");

        assert_eq!(format_sig_figs_tex(f64::NAN, 4), "\\text{NaN}");
        assert_eq!(format_sig_figs_tex(f64::INFINITY, 4), "\\infty");
        assert_eq!(format_sig_figs_tex(f64::NEG_INFINITY, 4), "-\\infty");
        assert_eq!(format_sig_figs_tex(0.00001234, 3), "1.23 \\times 10^{-5}");
        assert_eq!(format_sig_figs_tex(1_234_567.0, 4), "1.235 \\times 10^{6}");
    }

    #[test]
    fn format_significant_digits_preserves_trailing_zeros() {
        assert_eq!(format_significant_digits(0.0, 1), "0");
        assert_eq!(format_significant_digits(0.0, 3), "0.00");
        assert_eq!(format_significant_digits(12.345, 4), "12.35");
        assert_eq!(format_significant_digits(9.999, 3), "10.0");
        assert_eq!(format_significant_digits(f64::NAN, 4), "");
    }

    #[test]
    fn se_driven_rounding_follows_cole_2015_and_handles_edge_cases() {
        use super::{format_estimate_with_se, format_with_decimal_places, se_decimal_places};

        // 2 significant digits on SE -> decimal places.
        assert_eq!(se_decimal_places(0.0341), Some(3));
        assert_eq!(se_decimal_places(0.0999), Some(2)); // rounds to 0.10 -> 2 dp
        assert_eq!(se_decimal_places(0.341), Some(2));
        assert_eq!(se_decimal_places(3.41), Some(1));
        assert_eq!(se_decimal_places(12.34), Some(0));
        assert_eq!(se_decimal_places(123.4), Some(0));
        assert_eq!(se_decimal_places(1.23e-5), Some(6));
        assert_eq!(se_decimal_places(1.23e-6), Some(7));

        // Degenerate, non-finite, subnormal, and out-of-range SEs return None.
        assert_eq!(se_decimal_places(0.0), None);
        assert_eq!(se_decimal_places(-0.0), None);
        assert_eq!(se_decimal_places(-0.5), None);
        assert_eq!(se_decimal_places(f64::NAN), None);
        assert_eq!(se_decimal_places(f64::INFINITY), None);
        assert_eq!(se_decimal_places(f64::NEG_INFINITY), None);
        assert_eq!(se_decimal_places(f64::MIN_POSITIVE), None);
        assert_eq!(se_decimal_places(5e-324), None);
        assert_eq!(se_decimal_places(1e-9), None);
        assert_eq!(se_decimal_places(1e15), None);

        // Estimate rounds to match SE decimal places; signed zero normalized.
        assert_eq!(format_estimate_with_se(1.23456, Some(0.0341)), "1.235");
        assert_eq!(format_with_decimal_places(0.0341, 3), "0.034");
        assert_eq!(format_estimate_with_se(-0.0001, Some(0.341)), "0.00");
        assert_eq!(format_estimate_with_se(-0.0, Some(0.341)), "0.00");

        // Fallback to 3 significant digits when SE is unavailable or degenerate.
        assert_eq!(format_estimate_with_se(12.3456, None), "12.3");
        assert_eq!(format_estimate_with_se(12.3456, Some(0.0)), "12.3");
        assert_eq!(format_estimate_with_se(12.3456, Some(f64::NAN)), "12.3");
        assert_eq!(format_estimate_with_se(1.2345e-8, Some(1e-10)), "1.23e-8");
        assert_eq!(format_estimate_with_se(1.2345e13, Some(1.0)), "1.23e13");
        assert_eq!(format_estimate_with_se(f64::NAN, Some(0.1)), "");
        assert_eq!(format_estimate_with_se(f64::INFINITY, Some(0.1)), "");
    }

    #[test]
    fn adaptive_p_value_follows_cole_2015_schedule() {
        use super::format_adaptive_p_value;

        assert_eq!(format_adaptive_p_value(0.0), "< 0.0001");
        assert_eq!(format_adaptive_p_value(0.000_04), "< 0.0001");
        assert_eq!(format_adaptive_p_value(0.0001), "0.0001");
        assert_eq!(format_adaptive_p_value(0.000_42), "0.0004");
        assert_eq!(format_adaptive_p_value(0.001), "0.001");
        assert_eq!(format_adaptive_p_value(0.0423), "0.042");
        assert_eq!(format_adaptive_p_value(0.0994), "0.099");
        assert_eq!(format_adaptive_p_value(0.10), "0.10");
        assert_eq!(format_adaptive_p_value(0.234), "0.23");
        assert_eq!(format_adaptive_p_value(0.994), "0.99");
        assert_eq!(format_adaptive_p_value(0.996), "> 0.99");
        assert_eq!(format_adaptive_p_value(1.0), "1.00");
        assert_eq!(format_adaptive_p_value(f64::NAN), "NaN");
        assert_eq!(format_adaptive_p_value(-0.01), "NaN");
        assert_eq!(format_adaptive_p_value(1.01), "NaN");
        assert_eq!(format_adaptive_p_value(f64::INFINITY), "NaN");
    }

    #[test]
    fn checklist_p_value_and_adaptive_scalar_handle_bounds_and_non_finite() {
        use super::{format_adaptive_scalar, format_checklist_p_value};

        assert_eq!(format_checklist_p_value(f64::NAN), "unavailable");
        assert_eq!(format_checklist_p_value(f64::INFINITY), "unavailable");
        assert_eq!(format_checklist_p_value(f64::NEG_INFINITY), "unavailable");
        assert_eq!(format_checklist_p_value(0.0), "< 0.0001");
        assert_eq!(format_checklist_p_value(-0.0), "< 0.0001");
        assert_eq!(format_checklist_p_value(f64::from_bits(1)), "< 0.0001");
        assert_eq!(format_checklist_p_value(9.9999e-5), "< 0.0001");
        assert_eq!(format_checklist_p_value(1e-4), "0.0001");
        assert_eq!(format_checklist_p_value(0.04234), "0.0423");
        assert_eq!(format_checklist_p_value(1.0), "1.0000");
        assert_eq!(super::format_checklist_p_clause("P", 0.04234), "P = 0.0423");
        assert_eq!(super::format_checklist_p_clause("P", 1e-6), "P < 0.0001");
        assert_eq!(super::format_p_clause_from_str("P", "> 0.9999"), "P > 0.9999");

        assert_eq!(format_adaptive_scalar(f64::NAN, 3), "unavailable");
        assert_eq!(format_adaptive_scalar(f64::INFINITY, 3), "unavailable");
        assert_eq!(format_adaptive_scalar(f64::NEG_INFINITY, 3), "unavailable");
        assert_eq!(format_adaptive_scalar(0.0, 3), "0.00");
        assert_eq!(format_adaptive_scalar(-0.0, 3), "0.00");
        assert_eq!(format_adaptive_scalar(12.345, 4), "12.35");
        assert_eq!(format_adaptive_scalar(1.234e-200, 3), "1.23e-200");
        assert_eq!(format_adaptive_scalar(1.234e200, 3), "1.23e200");
        assert_eq!(format_adaptive_scalar(f64::from_bits(1), 3), format_significant_digits(f64::from_bits(1), 3));
    }
}
