//! Locale-aware numeric formatting for scientific axis ticks and *p*-value labels.

use curvebook_math::{AxisScale, PValueFormat, SafeClamp};
use serde::{Deserialize, Serialize};

/// Axis numeric tick formatting style (`docs/implementation/graphing-and-layouts.md` §3.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum AxisTickFormat {
    #[default]
    Decimal,
    PowerOfTenSuperscript,
    ScientificE,
    Antilog,
    EngineeringSi,
}

/// Numeric formatting policy controlling decimal separator, digit grouping, and minus sign.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LocaleNumberPolicy {
    pub decimal_separator: char,
    pub thousands_separator: Option<char>,
    pub minus_sign: String,
}

impl LocaleNumberPolicy {
    /// Standard publication policy using Unicode minus (`U+2212`) and period decimals.
    #[must_use]
    pub fn publication() -> Self {
        Self { decimal_separator: '.', thousands_separator: None, minus_sign: String::from("\u{2212}") }
    }

    /// Publication English locale policy with comma thousands grouping and Unicode minus (`U+2212`).
    #[must_use]
    pub fn english_grouped() -> Self {
        Self { decimal_separator: '.', thousands_separator: Some(','), minus_sign: String::from("\u{2212}") }
    }

    /// European decimal-comma policy with dot thousands grouping and Unicode minus (`U+2212`).
    #[must_use]
    pub fn european() -> Self {
        Self { decimal_separator: ',', thousands_separator: Some('.'), minus_sign: String::from("\u{2212}") }
    }

    /// Return a copy of this policy with the specified thousands grouping separator.
    #[must_use]
    pub fn with_thousands_separator(mut self, thousands_separator: Option<char>) -> Self {
        self.thousands_separator = thousands_separator;
        self
    }
}

impl Default for LocaleNumberPolicy {
    fn default() -> Self {
        Self { decimal_separator: '.', thousands_separator: None, minus_sign: String::from("-") }
    }
}

/// Format an axis tick value according to its [`AxisScale`] and [`LocaleNumberPolicy`].
#[must_use]
pub fn format_axis_tick(value: f64, scale: AxisScale, policy: &LocaleNumberPolicy) -> String {
    if let Some(special) = format_non_finite(value, policy) {
        return special;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let abs = clean.abs();
    let style = match scale {
        AxisScale::Log10 | AxisScale::Symlog10 { .. } => {
            if abs > 0.0 && !(1e-3..1e5).contains(&abs) {
                AxisTickFormat::PowerOfTenSuperscript
            } else {
                AxisTickFormat::Decimal
            }
        }
        AxisScale::Log2 | AxisScale::Ln | AxisScale::Asinh { .. } => {
            if abs > 0.0 && !(1e-3..1e5).contains(&abs) {
                AxisTickFormat::ScientificE
            } else {
                AxisTickFormat::Decimal
            }
        }
        AxisScale::Linear | AxisScale::Logit(_) | AxisScale::Probit | AxisScale::Reciprocal => {
            if abs > 0.0 && !(1e-4..1e6).contains(&abs) {
                AxisTickFormat::ScientificE
            } else {
                AxisTickFormat::Decimal
            }
        }
    };
    format_axis_tick_with_format(clean, scale, style, policy)
}

/// Format a series of axis tick values using a single shared notation and uniform precision.
#[must_use]
pub fn format_axis_tick_series(values: &[f64], scale: AxisScale, policy: &LocaleNumberPolicy) -> Vec<String> {
    format_axis_tick_series_with_options(values, scale, None, None, policy)
}

/// Format a series of axis tick values with optional explicit [`AxisTickFormat`] and significant-digit cap.
#[must_use]
pub fn format_axis_tick_series_with_options(
    values: &[f64],
    scale: AxisScale,
    forced_format: Option<AxisTickFormat>,
    max_sig_digits: Option<usize>,
    policy: &LocaleNumberPolicy,
) -> Vec<String> {
    let style = forced_format.unwrap_or_else(|| choose_series_style(values, scale));
    let sig_frac = match max_sig_digits {
        Some(n) => n.saturating_sub(1).min(9),
        None => 9,
    };

    // `(value in label units, size of one label unit, decimals that write it in full)`.
    let parts: Vec<(f64, f64, usize)> = values
        .iter()
        .filter(|v| v.is_finite() && **v != 0.0)
        .filter_map(|&v| {
            let (digits, exp) = decompose_scientific_abs_with_sig(v.abs(), sig_frac)?;
            match style {
                AxisTickFormat::Decimal if scale == AxisScale::Linear => Some((v, 1.0, ((digits.len() as i32) - 1 - exp).max(0) as usize)),
                AxisTickFormat::ScientificE => {
                    let unit = 10.0_f64.powi(exp);
                    Some((v / unit, unit, digits.len().saturating_sub(1)))
                }
                _ => None,
            }
        })
        .collect();
    let shared_dp = shared_label_decimals(&parts);

    values
        .iter()
        .map(|&v| {
            if let Some(special) = format_non_finite(v, policy) {
                return special;
            }
            let clean = if v == 0.0 { 0.0 } else { v };
            match style {
                AxisTickFormat::Decimal => {
                    if scale == AxisScale::Linear {
                        format_fixed_decimal_dp(clean, shared_dp, policy)
                    } else if clean == 0.0 {
                        String::from("0")
                    } else {
                        format_decimal_value_sig(clean, sig_frac, -12, 12, policy)
                    }
                }
                AxisTickFormat::Antilog => {
                    if clean == 0.0 {
                        String::from("0")
                    } else {
                        format_decimal_value_sig(clean, sig_frac, -12, 12, policy)
                    }
                }
                AxisTickFormat::PowerOfTenSuperscript => {
                    if clean == 0.0 {
                        String::from("0")
                    } else {
                        format_power_of_ten(clean, sig_frac, policy)
                    }
                }
                AxisTickFormat::ScientificE => {
                    if clean == 0.0 {
                        String::from("0")
                    } else {
                        format_scientific_e_dp(clean, shared_dp, policy)
                    }
                }
                AxisTickFormat::EngineeringSi => {
                    if clean == 0.0 {
                        String::from("0")
                    } else {
                        format_engineering_si(clean, sig_frac, policy)
                    }
                }
            }
        })
        .collect()
}

/// Decimals shared by all labels of a tick series: at most six, unless six would round a label away
/// from its tick by more than 1 % of the distance to the nearest other tick.
fn shared_label_decimals(parts: &[(f64, f64, usize)]) -> usize {
    let needed = parts.iter().map(|p| p.2).max().unwrap_or(0);
    let mut sorted: Vec<(f64, f64)> = parts.iter().map(|&(v, unit, _)| (v, unit)).collect();
    sorted.sort_by(|a, b| (a.0 * a.1).total_cmp(&(b.0 * b.1)));
    let gaps: Vec<f64> = sorted.iter().zip(sorted.iter().skip(1)).map(|(a, b)| b.0 * b.1 - a.0 * a.1).collect();
    let nearest = |i: usize| {
        let before = i.checked_sub(1).and_then(|k| gaps.get(k));
        before.into_iter().chain(gaps.get(i)).copied().filter(|d| *d > 0.0).fold(f64::INFINITY, f64::min)
    };
    let mut dp = needed.min(6);
    while dp < needed.min(15) && {
        let scale = 10.0_f64.powi(dp as i32);
        sorted.iter().enumerate().any(|(i, &(v, unit))| ((v * scale).round() / scale - v).abs() * unit > 0.01 * nearest(i))
    } {
        dp += 1;
    }
    dp
}

fn choose_series_style(values: &[f64], scale: AxisScale) -> AxisTickFormat {
    let mut has_out_of_band = false;
    for &v in values {
        if !v.is_finite() || v == 0.0 {
            continue;
        }
        let abs = v.abs();
        let outside = match scale {
            AxisScale::Log10 | AxisScale::Log2 | AxisScale::Ln | AxisScale::Symlog10 { .. } | AxisScale::Asinh { .. } => !(1e-3..1e5).contains(&abs),
            AxisScale::Linear | AxisScale::Logit(_) | AxisScale::Probit | AxisScale::Reciprocal => !(1e-4..1e6).contains(&abs),
        };
        if outside {
            has_out_of_band = true;
            break;
        }
    }
    if has_out_of_band {
        if matches!(scale, AxisScale::Log10 | AxisScale::Symlog10 { .. }) {
            AxisTickFormat::PowerOfTenSuperscript
        } else {
            AxisTickFormat::ScientificE
        }
    } else {
        AxisTickFormat::Decimal
    }
}

/// Compute one shared decimal-place count for major tick values on a single axis segment,
/// derived from `step` (or adjacent tick differences when `step` is `None`).
///
/// Returns `None` when the ticks use non-uniform exponential/probability spacing (such as
/// unstepped `Log10`/`Log2`/`Ln`/`Logit`/`Probit` ticks) or lie outside fixed-decimal range.
#[must_use]
pub fn shared_tick_decimals(values: &[f64], scale: AxisScale, step: Option<f64>) -> Option<usize> {
    let mut finite: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).map(|v| if v == 0.0 { 0.0 } else { v }).collect();
    if finite.is_empty() {
        return None;
    }
    let has_explicit_step = step.is_some_and(|s| s.is_finite() && s > 0.0);
    if !has_explicit_step
        && matches!(
            scale,
            AxisScale::Log10
                | AxisScale::Log2
                | AxisScale::Ln
                | AxisScale::Logit(_)
                | AxisScale::Probit
                | AxisScale::Symlog10 { .. }
                | AxisScale::Asinh { .. }
        )
    {
        return None;
    }

    let max_abs = finite.iter().copied().map(f64::abs).fold(0.0_f64, f64::max);
    let min_nonzero_abs = finite.iter().copied().map(f64::abs).filter(|&a| a > 0.0).fold(f64::INFINITY, f64::min);
    if max_abs >= 1e6 || (min_nonzero_abs.is_finite() && max_abs < 1e-4) {
        return None;
    }

    finite.sort_by(f64::total_cmp);
    let dedup_tol = 1e-12 * max_abs.max(1.0);
    finite.dedup_by(|a, b| (*a - *b).abs() <= dedup_tol);

    let eff_step = if let Some(s) = step.filter(|s| s.is_finite() && *s > 0.0) {
        s
    } else if finite.len() >= 2 {
        let mut min_diff = f64::INFINITY;
        for (&a, &b) in finite.iter().zip(finite.iter().skip(1)) {
            let diff = b - a;
            if diff.is_finite() && diff > dedup_tol && diff < min_diff {
                min_diff = diff;
            }
        }
        if !min_diff.is_finite() || min_diff <= 0.0 {
            return Some(0);
        }
        min_diff
    } else if let Some(&first) = finite.first() {
        return Some(clean_decimal_places(first, MAX_FIXED_TICK_DECIMALS).unwrap_or(2));
    } else {
        return None;
    };

    let mut decimals = if let Some(d_step) = clean_decimal_places(eff_step, MAX_FIXED_TICK_DECIMALS) {
        let mut d = d_step;
        for &v in &finite {
            if let Some(dv) = clean_decimal_places(v, MAX_FIXED_TICK_DECIMALS)
                && dv > d
            {
                d = dv;
            }
        }
        d
    } else {
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
        let est = (-eff_step.log10()).ceil().clamp_or_lo(0.0, 6.0) as usize;
        est
    };

    let ascii_policy = LocaleNumberPolicy::default();
    while decimals < MAX_FIXED_TICK_DECIMALS {
        let mut all_distinct = true;
        for (&a, &b) in finite.iter().zip(finite.iter().skip(1)) {
            if format_decimal_fixed(a, decimals, &ascii_policy) == format_decimal_fixed(b, decimals, &ascii_policy) {
                all_distinct = false;
                break;
            }
        }
        if all_distinct {
            break;
        }
        decimals += 1;
    }
    Some(decimals)
}

/// Format a single axis tick value using an explicit shared `decimals` count and `policy`.
#[must_use]
pub fn format_axis_tick_fixed(value: f64, scale: AxisScale, decimals: usize, policy: &LocaleNumberPolicy) -> String {
    if let Some(special) = format_non_finite(value, policy) {
        return special;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    let abs = clean.abs();
    if abs > 0.0 && !(1e-5..1e6).contains(&abs) {
        return format_axis_tick(clean, scale, policy);
    }
    format_decimal_fixed(clean, decimals, policy)
}

/// Format all major tick values on a single axis segment with one shared decimal count
/// derived from `step` (or adjacent tick spacing when `step` is `None`).
#[must_use]
pub fn format_axis_ticks_with_step(values: &[f64], scale: AxisScale, step: Option<f64>, policy: &LocaleNumberPolicy) -> Vec<String> {
    if values.is_empty() {
        return Vec::new();
    }
    if let Some(decimals) = shared_tick_decimals(values, scale, step) {
        values.iter().map(|&v| format_axis_tick_fixed(v, scale, decimals, policy)).collect()
    } else {
        values.iter().map(|&v| format_axis_tick(v, scale, policy)).collect()
    }
}

/// Options controlling SI-prefix engineering tick formatting (`CB-1802`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EngineeringSiOptions {
    /// Maximum significant digits when `max_decimals` is `None` (default `None` -> up to 10 sig digits).
    pub max_sig_digits: Option<usize>,
    /// Optional fixed cap on fractional decimal places after scaling into `[1, 1000)` (rolling
    /// values that round to `>= 1000` into the next SI prefix).
    pub max_decimals: Option<usize>,
    /// Insert a space between the scaled number and non-empty SI prefix (`"1.5 k"` vs `"1.5k"`).
    pub space_before_prefix: bool,
    /// Character used for the `10^-6` micro prefix (`'μ'` U+03BC or `'µ'` U+00B5).
    pub micro_sign: char,
    /// Minimum SI prefix exponent (multiple of 3, e.g. `-30` for `q` or `-24` for `y`).
    pub min_exp3: i32,
    /// Maximum SI prefix exponent (multiple of 3, e.g. `30` for `Q` or `24` for `Y`).
    pub max_exp3: i32,
}

impl Default for EngineeringSiOptions {
    fn default() -> Self {
        Self { max_sig_digits: None, max_decimals: None, space_before_prefix: false, micro_sign: '\u{03BC}', min_exp3: -30, max_exp3: 30 }
    }
}

impl EngineeringSiOptions {
    /// Preset matching publication chart axis engineering-SI ticks (`3` decimal places after
    /// scaling into `[1, 1000)`, space before prefix, `U+00B5` micro sign, `y..=Y` prefix range).
    #[must_use]
    pub const fn chart_ticks() -> Self {
        Self { max_sig_digits: Some(4), max_decimals: Some(3), space_before_prefix: true, micro_sign: '\u{00B5}', min_exp3: -24, max_exp3: 24 }
    }
}

/// Format an axis tick value using an explicit [`AxisTickFormat`] and [`LocaleNumberPolicy`].
#[must_use]
pub fn format_axis_tick_with_format(value: f64, scale: AxisScale, tick_format: AxisTickFormat, policy: &LocaleNumberPolicy) -> String {
    format_axis_tick_with_format_and_sig(value, scale, tick_format, None, policy)
}

/// Format an axis tick value using an explicit [`AxisTickFormat`], optional significant-digit cap
/// (`max_sig_digits`), and [`LocaleNumberPolicy`] (`CB-1802`).
#[must_use]
pub fn format_axis_tick_with_format_and_sig(
    value: f64,
    _scale: AxisScale,
    tick_format: AxisTickFormat,
    max_sig_digits: Option<usize>,
    policy: &LocaleNumberPolicy,
) -> String {
    if let Some(special) = format_non_finite(value, policy) {
        return special;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    if clean == 0.0 {
        return String::from("0");
    }
    let sig_frac = match max_sig_digits {
        Some(n) => n.saturating_sub(1).min(9),
        None => 9,
    };
    match tick_format {
        AxisTickFormat::Decimal => format_decimal_value_sig(clean, sig_frac, -9, 12, policy),
        AxisTickFormat::Antilog => format_decimal_value_sig(clean, sig_frac, -12, 12, policy),
        AxisTickFormat::PowerOfTenSuperscript => format_power_of_ten(clean, sig_frac, policy),
        AxisTickFormat::ScientificE => format_scientific_e_sig(clean, sig_frac, policy),
        AxisTickFormat::EngineeringSi => format_engineering_si(clean, sig_frac, policy),
    }
}

/// Format `value` using engineering SI prefixes configured by [`EngineeringSiOptions`] (`CB-1802`).
#[must_use]
pub fn format_engineering_si_with_options(value: f64, options: EngineeringSiOptions, policy: &LocaleNumberPolicy) -> String {
    if let Some(special) = format_non_finite(value, policy) {
        return special;
    }
    let clean = if value == 0.0 { 0.0 } else { value };
    if clean == 0.0 {
        return String::from("0");
    }
    let sig_frac = match options.max_sig_digits {
        Some(n) => n.saturating_sub(1).min(9),
        None => 9,
    };
    if let Some(max_dp) = options.max_decimals {
        return format_engineering_si_fixed_dp(clean, max_dp.min(9), sig_frac, options, policy);
    }
    let is_neg = clean.is_sign_negative();
    let abs = clean.abs();
    let Some((digits, exp)) = decompose_scientific_abs_with_sig(abs, sig_frac) else {
        return String::from("NaN");
    };
    let exp3 = exp.div_euclid(3) * 3;
    if exp3 < options.min_exp3 || exp3 > options.max_exp3 {
        return format_scientific_e_sig(clean, sig_frac, policy);
    }
    let shift = exp - exp3;
    let (int_digits, frac_digits) = place_decimal_digits(&digits, shift);
    let mut out = assemble_decimal(is_neg, &int_digits, &frac_digits, policy);
    append_si_prefix(&mut out, exp3, options, policy);
    out
}

/// Format a raw `p`-value probability into a publication string (optionally with `P = ` prefix and stars at `alpha = 0.05`).
#[must_use]
pub fn format_pvalue_label(p: f64, format: PValueFormat, include_prefix: bool, include_stars: bool, policy: &LocaleNumberPolicy) -> String {
    format_pvalue_label_at_alpha(p, format, include_prefix, include_stars, policy, 0.05)
}

/// Format a raw `p`-value probability into a publication string (optionally with `P = ` prefix and stars evaluated against `alpha`).
#[must_use]
pub fn format_pvalue_label_at_alpha(
    p: f64,
    format: PValueFormat,
    include_prefix: bool,
    include_stars: bool,
    policy: &LocaleNumberPolicy,
    alpha: f64,
) -> String {
    let raw = if p.is_finite() && (0.0..=1.0).contains(&p) {
        let clean_p = if p == 0.0 { 0.0 } else { p };
        format.format_p(clean_p)
    } else {
        String::from("NaN")
    };
    let formatted_num = apply_policy_simple(&raw, policy);
    let mut out = String::new();
    if include_prefix {
        if formatted_num.starts_with('<') || formatted_num.starts_with('>') {
            out.push_str("P ");
            out.push_str(&formatted_num);
        } else {
            out.push_str("P = ");
            out.push_str(&formatted_num);
        }
    } else {
        out.push_str(&formatted_num);
    }

    if include_stars && p.is_finite() && (0.0..=1.0).contains(&p) {
        let stars = format.stars_at_alpha(p, alpha);
        out.push(' ');
        out.push_str(stars);
    }
    out
}

fn format_non_finite(value: f64, policy: &LocaleNumberPolicy) -> Option<String> {
    if value.is_nan() {
        return Some(String::from("NaN"));
    }
    if value.is_infinite() {
        return if value.is_sign_negative() { Some(format!("{}Inf", policy.minus_sign)) } else { Some(String::from("Inf")) };
    }
    None
}

const MAX_FIXED_TICK_DECIMALS: usize = 9;

fn clean_decimal_places(value: f64, max_decimals: usize) -> Option<usize> {
    if !value.is_finite() || value == 0.0 {
        return Some(0);
    }
    let abs = value.abs();
    if !(1e-12..1e12).contains(&abs) {
        return None;
    }
    for d in 0..=max_decimals {
        #[allow(clippy::cast_possible_truncation, clippy::cast_possible_wrap)]
        let factor = 10.0_f64.powi(d as i32);
        let scaled = abs * factor;
        if !scaled.is_finite() {
            break;
        }
        let rounded = scaled.round();
        if (scaled - rounded).abs() <= (8.0 * f64::EPSILON * scaled.max(1.0)).min(1e-3) {
            return Some(d);
        }
    }
    None
}

fn format_decimal_fixed(value: f64, decimals: usize, policy: &LocaleNumberPolicy) -> String {
    if let Some(special) = format_non_finite(value, policy) {
        return special;
    }
    let prec = decimals.min(MAX_FIXED_TICK_DECIMALS);
    let abs = value.abs();
    if abs >= 1e12 {
        return format_scientific_e(value, policy);
    }
    let formatted = format!("{abs:.prec$}");
    let (int_digits, frac_digits) = formatted.split_once('.').unwrap_or((formatted.as_str(), ""));
    let rounded_zero = int_digits == "0" && frac_digits.chars().all(|c| c == '0');
    let is_neg = value.is_sign_negative() && !rounded_zero;
    assemble_decimal(is_neg, int_digits, frac_digits, policy)
}

fn decompose_scientific_abs_with_sig(abs: f64, sig_frac_digits: usize) -> Option<(String, i32)> {
    let sci = match sig_frac_digits {
        0 => format!("{abs:.0e}"),
        1 => format!("{abs:.1e}"),
        2 => format!("{abs:.2e}"),
        3 => format!("{abs:.3e}"),
        4 => format!("{abs:.4e}"),
        5 => format!("{abs:.5e}"),
        6 => format!("{abs:.6e}"),
        7 => format!("{abs:.7e}"),
        8 => format!("{abs:.8e}"),
        _ => format!("{abs:.9e}"),
    };
    let (mantissa, exp_str) = sci.split_once('e')?;
    let exp = exp_str.parse::<i32>().ok()?;
    let mut digits = String::with_capacity(mantissa.len());
    for ch in mantissa.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        }
    }
    while digits.len() > 1 && digits.ends_with('0') {
        digits.pop();
    }
    if digits.is_empty() {
        digits.push('0');
    }
    Some((digits, exp))
}

fn format_decimal_value_sig(value: f64, sig_frac_digits: usize, min_fixed_exp: i32, max_fixed_exp: i32, policy: &LocaleNumberPolicy) -> String {
    let is_neg = value.is_sign_negative();
    let abs = value.abs();
    let Some((digits, exp)) = decompose_scientific_abs_with_sig(abs, sig_frac_digits) else {
        return String::from("NaN");
    };
    if exp < min_fixed_exp || exp > max_fixed_exp {
        return format_scientific_e(value, policy);
    }

    let (int_digits, frac_digits) = place_decimal_digits(&digits, exp);
    assemble_decimal(is_neg, &int_digits, &frac_digits, policy)
}

fn format_fixed_decimal_dp(value: f64, dp: usize, policy: &LocaleNumberPolicy) -> String {
    format_decimal_fixed(value, dp, policy)
}

fn place_decimal_digits(digits: &str, exp: i32) -> (String, String) {
    if exp >= 0 {
        let int_len = (exp as usize) + 1;
        if digits.len() <= int_len {
            let mut int_part = String::with_capacity(int_len);
            int_part.push_str(digits);
            for _ in digits.len()..int_len {
                int_part.push('0');
            }
            (int_part, String::new())
        } else if let Some((int_part, frac_part)) = digits.split_at_checked(int_len) {
            (int_part.to_owned(), frac_part.to_owned())
        } else {
            (digits.to_owned(), String::new())
        }
    } else {
        let leading_zeros = ((-exp) as usize).saturating_sub(1);
        let mut frac = String::with_capacity(leading_zeros + digits.len());
        for _ in 0..leading_zeros {
            frac.push('0');
        }
        frac.push_str(digits);
        (String::from("0"), frac)
    }
}

fn assemble_decimal(is_neg: bool, int_digits: &str, frac_digits: &str, policy: &LocaleNumberPolicy) -> String {
    let is_zero = int_digits == "0" && frac_digits.chars().all(|c| c == '0');
    if is_zero && frac_digits.is_empty() {
        return String::from("0");
    }
    let mut out = String::with_capacity(int_digits.len() + frac_digits.len() + 8);
    if is_neg && !is_zero {
        out.push_str(&policy.minus_sign);
    }
    push_grouped_integer(&mut out, int_digits, policy.thousands_separator);
    if !frac_digits.is_empty() {
        out.push(policy.decimal_separator);
        out.push_str(frac_digits);
    }
    out
}

fn push_grouped_integer(out: &mut String, int_digits: &str, separator: Option<char>) {
    let Some(sep) = separator else {
        out.push_str(int_digits);
        return;
    };
    let len = int_digits.len();
    if len <= 3 {
        out.push_str(int_digits);
        return;
    }
    for (idx, ch) in int_digits.chars().enumerate() {
        if idx > 0 && (len - idx).is_multiple_of(3) {
            out.push(sep);
        }
        out.push(ch);
    }
}

fn format_power_of_ten(value: f64, sig_frac_digits: usize, policy: &LocaleNumberPolicy) -> String {
    let is_neg = value.is_sign_negative();
    let abs = value.abs();
    let Some((digits, exp)) = decompose_scientific_abs_with_sig(abs, sig_frac_digits) else {
        return String::from("NaN");
    };
    let mut out = String::new();
    if is_neg {
        out.push_str(&policy.minus_sign);
    }
    if digits != "1" {
        let (int_digits, frac_digits) = place_decimal_digits(&digits, 0);
        out.push_str(&int_digits);
        if !frac_digits.is_empty() {
            out.push(policy.decimal_separator);
            out.push_str(&frac_digits);
        }
        out.push('\u{00D7}');
    }
    out.push_str("10^{");
    if exp < 0 {
        out.push_str(&policy.minus_sign);
        out.push_str(&exp.unsigned_abs().to_string());
    } else {
        out.push_str(&exp.to_string());
    }
    out.push('}');
    out
}

fn format_scientific_e(value: f64, policy: &LocaleNumberPolicy) -> String {
    format_scientific_e_sig(value, 9, policy)
}

fn format_scientific_e_sig(value: f64, sig_frac_digits: usize, policy: &LocaleNumberPolicy) -> String {
    let Some((digits, _)) = decompose_scientific_abs_with_sig(value.abs(), sig_frac_digits) else {
        return String::from("NaN");
    };
    let dp = digits.len().saturating_sub(1);
    format_scientific_e_dp(value, dp, policy)
}

/// Format `value` as `d.ddde±x` with exactly `mantissa_dp` rounded mantissa digits. Both callers
/// derive `mantissa_dp` from a decomposition already capped at their significant-digit limit.
fn format_scientific_e_dp(value: f64, mantissa_dp: usize, policy: &LocaleNumberPolicy) -> String {
    let is_neg = value.is_sign_negative() && value != 0.0;
    let abs = value.abs();
    let Some((digits, exp)) = decompose_scientific_abs_with_sig(abs, mantissa_dp) else {
        return String::from("NaN");
    };
    let (int_digits, mut frac_digits) = place_decimal_digits(&digits, 0);
    while frac_digits.len() < mantissa_dp {
        frac_digits.push('0');
    }
    let mut out = String::new();
    if is_neg {
        out.push_str(&policy.minus_sign);
    }
    out.push_str(&int_digits);
    if !frac_digits.is_empty() {
        out.push(policy.decimal_separator);
        out.push_str(&frac_digits);
    }
    out.push('e');
    if exp < 0 {
        out.push_str(&policy.minus_sign);
        out.push_str(&exp.unsigned_abs().to_string());
    } else {
        out.push_str(&exp.to_string());
    }
    out
}

fn format_engineering_si_fixed_dp(
    value: f64,
    max_dp: usize,
    sci_fallback_sig_frac: usize,
    options: EngineeringSiOptions,
    policy: &LocaleNumberPolicy,
) -> String {
    let abs = value.abs();
    let log3 = (abs.log10() / 3.0).floor();
    if !log3.is_finite() {
        return format_scientific_e_sig(value, sci_fallback_sig_frac, policy);
    }
    #[allow(clippy::cast_possible_truncation)]
    let mut exp3 = (log3 as i32) * 3;
    let min_probe = options.min_exp3.saturating_sub(3);
    if exp3 < min_probe || exp3 > options.max_exp3 {
        return format_scientific_e_sig(value, sci_fallback_sig_frac, policy);
    }
    let mut scaled = abs / 10.0_f64.powi(exp3);
    while scaled >= 1000.0 && exp3 <= options.max_exp3 {
        exp3 += 3;
        scaled = abs / 10.0_f64.powi(exp3);
    }
    while scaled < 1.0 && exp3 >= min_probe {
        exp3 -= 3;
        scaled = abs / 10.0_f64.powi(exp3);
    }
    let mut rounded = format!("{scaled:.max_dp$}");
    if rounded.split('.').next().and_then(|int_part| int_part.parse::<u64>().ok()).is_some_and(|n| n >= 1000) {
        exp3 += 3;
        scaled = abs / 10.0_f64.powi(exp3);
        rounded = format!("{scaled:.max_dp$}");
    }
    if exp3 < options.min_exp3 || exp3 > options.max_exp3 {
        return format_scientific_e_sig(value, sci_fallback_sig_frac, policy);
    }
    if rounded.contains('.') {
        while rounded.ends_with('0') {
            let _ = rounded.pop();
        }
        if rounded.ends_with('.') {
            let _ = rounded.pop();
        }
    }
    let (int_digits, frac_digits) = rounded.split_once('.').unwrap_or((rounded.as_str(), ""));
    let is_neg = value.is_sign_negative();
    let mut out = assemble_decimal(is_neg, int_digits, frac_digits, policy);
    append_si_prefix(&mut out, exp3, options, policy);
    out
}

fn append_si_prefix(out: &mut String, exp3: i32, options: EngineeringSiOptions, policy: &LocaleNumberPolicy) {
    if exp3 == -6 {
        if options.space_before_prefix {
            out.push(' ');
        }
        out.push(options.micro_sign);
    } else if let Some(prefix) = si_prefix(exp3) {
        if !prefix.is_empty() {
            if options.space_before_prefix {
                out.push(' ');
            }
            out.push_str(prefix);
        }
    } else if exp3 < 0 {
        out.push('e');
        out.push_str(&policy.minus_sign);
        out.push_str(&exp3.unsigned_abs().to_string());
    } else {
        out.push('e');
        out.push_str(&exp3.to_string());
    }
}

fn format_engineering_si(value: f64, sig_frac_digits: usize, policy: &LocaleNumberPolicy) -> String {
    let is_neg = value.is_sign_negative();
    let abs = value.abs();
    let Some((digits, exp)) = decompose_scientific_abs_with_sig(abs, sig_frac_digits) else {
        return String::from("NaN");
    };
    let exp3 = exp.div_euclid(3) * 3;
    let shift = exp - exp3;
    let (int_digits, frac_digits) = place_decimal_digits(&digits, shift);
    let mut out = assemble_decimal(is_neg, &int_digits, &frac_digits, policy);
    if let Some(prefix) = si_prefix(exp3) {
        out.push_str(prefix);
    } else if exp3 < 0 {
        out.push('e');
        out.push_str(&policy.minus_sign);
        out.push_str(&exp3.unsigned_abs().to_string());
    } else {
        out.push('e');
        out.push_str(&exp3.to_string());
    }
    out
}

const fn si_prefix(exp3: i32) -> Option<&'static str> {
    match exp3 {
        30 => Some("Q"),
        27 => Some("R"),
        24 => Some("Y"),
        21 => Some("Z"),
        18 => Some("E"),
        15 => Some("P"),
        12 => Some("T"),
        9 => Some("G"),
        6 => Some("M"),
        3 => Some("k"),
        0 => Some(""),
        -3 => Some("m"),
        -6 => Some("\u{03BC}"),
        -9 => Some("n"),
        -12 => Some("p"),
        -15 => Some("f"),
        -18 => Some("a"),
        -21 => Some("z"),
        -24 => Some("y"),
        -27 => Some("r"),
        -30 => Some("q"),
        _ => None,
    }
}

fn apply_policy_simple(raw: &str, policy: &LocaleNumberPolicy) -> String {
    let mut out = String::with_capacity(raw.len() + 2);
    for ch in raw.chars() {
        match ch {
            '-' => out.push_str(&policy.minus_sign),
            '.' => out.push(policy.decimal_separator),
            _ => out.push(ch),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use curvebook_math::AxisScale;

    use super::{AxisTickFormat, LocaleNumberPolicy, format_axis_tick_series_with_options};

    #[test]
    fn power_of_ten_and_engineering_si_honor_max_sig_digits() {
        let policy = LocaleNumberPolicy::default();
        let vals = [1.234_567_89e-6, 9.876_543_21e3];

        let p10 = format_axis_tick_series_with_options(&vals, AxisScale::Log10, Some(AxisTickFormat::PowerOfTenSuperscript), Some(3), &policy);
        assert_eq!(p10, vec![String::from("1.23\u{00D7}10^{-6}"), String::from("9.88\u{00D7}10^{3}")]);

        let eng = format_axis_tick_series_with_options(&vals, AxisScale::Linear, Some(AxisTickFormat::EngineeringSi), Some(3), &policy);
        assert_eq!(eng, vec![String::from("1.23\u{03BC}"), String::from("9.88k")]);
    }

    #[test]
    fn format_axis_tick_with_sig_and_engineering_si_chart_options_match_precision() {
        use super::{EngineeringSiOptions, format_axis_tick_with_format_and_sig, format_engineering_si_with_options};

        let policy = LocaleNumberPolicy::publication();
        assert_eq!(
            format_axis_tick_with_format_and_sig(9.9996e5, AxisScale::Log10, AxisTickFormat::PowerOfTenSuperscript, Some(4), &policy),
            "10^{6}"
        );
        assert_eq!(
            format_axis_tick_with_format_and_sig(1.234_567e-6, AxisScale::Linear, AxisTickFormat::ScientificE, Some(4), &policy),
            "1.235e\u{2212}6"
        );
        let chart_si = EngineeringSiOptions::chart_ticks();
        assert_eq!(format_engineering_si_with_options(1e-6, chart_si, &policy), "1 \u{00B5}");
        assert_eq!(format_engineering_si_with_options(999.9996, chart_si, &policy), "1 k");
        assert_eq!(format_engineering_si_with_options(999.999e24, chart_si, &policy), "999.999 Y");
        assert_eq!(format_engineering_si_with_options(999.9996e24, chart_si, &policy), "1e27");
        assert_eq!(format_engineering_si_with_options(1e-28, chart_si, &policy), "1e\u{2212}28");
    }
}
