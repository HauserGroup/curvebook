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
    let abs_v = value.abs();
    let exp = abs_v.log10().floor() as i32;
    let sci = format!("{value:.prec$e}", prec = digits - 1);
    let Some((mantissa_str, exp_str)) = sci.split_once('e') else {
        return sci;
    };
    let rounded_exp = exp_str.parse::<i32>().unwrap_or(exp);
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
}
