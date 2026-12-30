//! Shared decimal confidence-level parsing and formatting (`(1.0, 99.99]` percent, `EW-A14`).
//!
//! Single source of truth for locale-aware decimal entry backed by [`curvebook_math::ConfidenceLevel`].
//! Aligned with the engine API guard (`(1.0, 99.99]`) that rejects accidental `[0, 1]` fractions
//! such as `0.95` instead of `95`. Never silently clamps out-of-range values.

use curvebook_math::ConfidenceLevel;

/// Format a confidence percentage for display/editing without rounding `99.99` to `100` or `0.01` to `0`.
#[must_use]
pub fn format_confidence_percent(percent: f64, decimal_separator: char) -> String {
    if !percent.is_finite() {
        return percent.to_string();
    }
    let raw = if (percent - percent.round()).abs() < 1e-9 {
        format!("{:.0}", percent.round())
    } else {
        let rounded = (percent * 10_000.0).round() / 10_000.0;
        let s = format!("{rounded:.4}");
        s.trim_end_matches('0').trim_end_matches('.').to_owned()
    };
    if decimal_separator == '.' { raw } else { raw.replace('.', &decimal_separator.to_string()) }
}

/// Parse a user-entered confidence percentage in `decimal_separator` locale into [`ConfidenceLevel`].
///
/// Accepts optional leading/trailing whitespace and a single trailing `%`. Rejects empty input,
/// non-finite tokens (`NaN`, `inf`), wrong decimal separators, accidental `[0, 1]` fractions, and
/// any value outside `(1.0, 99.99]` (including `0`, `0.95`, `1`, and `100`) without clamping.
pub fn parse_confidence_percent_input(raw: &str, decimal_separator: char) -> Result<ConfidenceLevel, String> {
    let trimmed = raw.trim();
    let body = trimmed.strip_suffix('%').map_or(trimmed, str::trim_end);
    if body.is_empty() {
        return Err(String::from("Enter a confidence level in (1, 99.99]% (for example 95 or 99.9)."));
    }
    let other_sep = if decimal_separator == ',' { '.' } else { ',' };
    if body.contains(other_sep) {
        return Err(format!("Use `{decimal_separator}` as the decimal separator (e.g. 99{decimal_separator}9)."));
    }
    if !body.bytes().all(|b| b.is_ascii_digit() || b == decimal_separator as u8 || b == b'-' || b == b'+') {
        return Err(String::from("Enter a finite numeric confidence level in (1, 99.99]%."));
    }
    let value = curvebook_doc::parse_import_number(body, decimal_separator, None)
        .ok_or_else(|| String::from("Enter a finite numeric confidence level in (1, 99.99]%."))?;
    if value <= 1.0 {
        return Err(format!(
            "Confidence level must be greater than 1% and at most 99.99% (got {}; enter 95 for 95%, not 0.95).",
            format_confidence_percent(value, decimal_separator)
        ));
    }
    ConfidenceLevel::from_percent(value)
        .map_err(|_| format!("Confidence level must be in (1, 99.99]% (got {}).", format_confidence_percent(value, decimal_separator)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_90_999_and_limits_in_both_locales() {
        for (pct, sep, expected_str) in [
            (90.0, '.', "90"),
            (95.0, '.', "95"),
            (99.9, '.', "99.9"),
            (99.9, ',', "99,9"),
            (1.01, '.', "1.01"),
            (1.01, ',', "1,01"),
            (99.99, '.', "99.99"),
            (99.99, ',', "99,99"),
        ] {
            let formatted = format_confidence_percent(pct, sep);
            assert_eq!(formatted, expected_str);
            let parsed = parse_confidence_percent_input(&formatted, sep).expect("valid confidence level");
            assert!((parsed.percent() - pct).abs() < 1e-12);
            let with_pct = parse_confidence_percent_input(&format!("{formatted}%"), sep).expect("valid with %");
            assert!((with_pct.percent() - pct).abs() < 1e-12);
        }
    }

    #[test]
    fn rejects_out_of_range_non_finite_wrong_separator_and_garbage_without_clamping() {
        for (bad, sep) in [
            ("", '.'),
            ("   ", '.'),
            ("0", '.'),
            ("0.01", '.'),
            ("0.95", '.'),
            ("1", '.'),
            ("1.0", '.'),
            ("100", '.'),
            ("0.009", '.'),
            ("99.991", '.'),
            ("-95", '.'),
            ("NaN", '.'),
            ("inf", '.'),
            ("-inf", '.'),
            ("abc", '.'),
            ("99,9", '.'),
            ("99.9", ','),
            ("99..9", '.'),
            ("99,,9", ','),
            ("0,95", ','),
            ("1,0", ','),
            ("100,0", ','),
        ] {
            assert!(parse_confidence_percent_input(bad, sep).is_err(), "expected error for `{bad}` (sep `{sep}`)");
        }
    }
}
