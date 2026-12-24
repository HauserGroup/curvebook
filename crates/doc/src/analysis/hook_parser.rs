//! Column-title numeric hook parser with unit-aware series resolution.

/// Failure returned by [`parse_column_title_numeric_hook`] or [`resolve_column_title_hooks`]
/// when a data-set column title does not specify an unambiguous finite numeric scalar or when
/// column titles across datasets carry incompatible units.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ColumnTitleHookError {
    /// Column title was empty or whitespace-only.
    EmptyTitle,
    /// Explicit `lhs = rhs` assignment syntax was malformed or missing a valid identifier on the left-hand side.
    InvalidAssignment {
        /// Original column title.
        title: String,
    },
    /// Column title did not begin with an unambiguous numeric literal (for example, embedded digits or hyphens inside identifiers such as `"Inhibitor-10 nM"`, `"IL-6 10 ng/mL"`, or `"CO2 5%"`).
    MissingNumericValue {
        /// Original column title.
        title: String,
    },
    /// Parsed numeric literal was `NaN`, `±Inf`, or overflowed `f64`.
    NonFiniteValue {
        /// Original column title.
        title: String,
    },
    /// Trailing text after the numeric scalar was not a valid unit token.
    InvalidTrailingUnit {
        /// Original column title.
        title: String,
    },
    /// Column titles across a multi-dataset series carried incompatible or mixed unitless/unit scales.
    IncompatibleUnits {
        /// Reference unit established by the first unit-bearing column title.
        first_unit: String,
        /// Conflicting unit (or `"(none)"` for a non-zero unitless title).
        conflicting_unit: String,
        /// Original column title that failed unit reconciliation.
        title: String,
    },
}

impl std::fmt::Display for ColumnTitleHookError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyTitle => f.write_str("column title is empty and has no numeric hook value"),
            Self::InvalidAssignment { title } => {
                write!(f, "column title `{title}` contains an invalid numeric hook assignment")
            }
            Self::MissingNumericValue { title } => {
                write!(f, "column title `{title}` does not start with an unambiguous finite numeric value")
            }
            Self::NonFiniteValue { title } => {
                write!(f, "column title `{title}` contains a non-finite numeric value")
            }
            Self::InvalidTrailingUnit { title } => {
                write!(f, "column title `{title}` has an invalid or ambiguous trailing unit")
            }
            Self::IncompatibleUnits { first_unit, conflicting_unit, title } => {
                write!(
                    f,
                    "column title `{title}` uses unit `{conflicting_unit}`, which cannot be converted to reference unit `{first_unit}`"
                )
            }
        }
    }
}

impl std::error::Error for ColumnTitleHookError {}

/// Parsed numeric scalar and optional trailing unit extracted from a column header title.
#[derive(Debug, Clone, PartialEq)]
pub struct ColumnTitleNumericHook {
    /// Finite numeric value parsed from the column title.
    pub value: f64,
    /// Optional trailing unit token (for example, `"nM"`, `"uM"`, `"mg/mL"`, `"%"`).
    pub unit: Option<String>,
}

/// Strictly parse an unambiguous finite numeric scalar and optional unit from a column header title.
///
/// # Errors
/// Returns [`ColumnTitleHookError`] if `title` is empty, malformed, ambiguous, or non-finite.
pub fn parse_column_title_numeric_hook_with_unit(title: &str) -> Result<ColumnTitleNumericHook, ColumnTitleHookError> {
    let trimmed = title.trim();
    if trimmed.is_empty() {
        return Err(ColumnTitleHookError::EmptyTitle);
    }

    let value_part = if let Some((lhs, rhs)) = trimmed.split_once('=') {
        if rhs.contains('=') || !is_valid_hook_assignment_lhs(lhs) {
            return Err(ColumnTitleHookError::InvalidAssignment { title: title.to_owned() });
        }
        let rhs_trimmed = rhs.trim();
        if rhs_trimmed.is_empty() {
            return Err(ColumnTitleHookError::MissingNumericValue { title: title.to_owned() });
        }
        rhs_trimmed
    } else {
        trimmed
    };

    parse_strict_number_with_unit(value_part, title)
}

/// Strictly parse an unambiguous finite numeric scalar from a column header title
/// (`HookSource::ColumnTitleValue` and `ParameterScope::ColumnTitleConstant`).
///
/// Accepts:
/// - Standalone finite numbers (`"10"`, `"-2.5"`, `"1e-7"`),
/// - Finite numbers followed by a trailing unit (`"10 nM"`, `"25.0 uM"`, `"5%"`), and
/// - Explicit assignments (`"[I] = 10 nM"`, `"Conc = 2.5 uM"`).
///
/// Rejects embedded hyphens or digits inside un-assigned identifiers and ranges
/// (`"Inhibitor-10 nM"`, `"IL-6 10 ng/mL"`, `"CO2 5%"`, `"Hot1.5"`, `"10-20 nM"`),
/// multiple numeric tokens (`"10 20"`), empty titles, and non-finite literals (`"NaN"`, `"inf"`).
///
/// # Errors
/// Returns [`ColumnTitleHookError`] if `title` is empty, malformed, ambiguous, or non-finite.
pub fn parse_column_title_numeric_hook(title: &str) -> Result<f64, ColumnTitleHookError> {
    parse_column_title_numeric_hook_with_unit(title).map(|hook| hook.value)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnitDimension {
    MolarConcentration,
    MassConcentration,
    Mass,
    Volume,
    Time,
}

fn canonicalize_unit_token(raw: &str) -> String {
    raw.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['\u{00B5}', '\u{03BC}'], "u")
}

fn known_linear_unit_scale(canon: &str) -> Option<(UnitDimension, f64)> {
    use UnitDimension::{Mass, MassConcentration, MolarConcentration, Time, Volume};
    match canon {
        // Molar concentration (base: M)
        "aM" => Some((MolarConcentration, 1e-18)),
        "fM" => Some((MolarConcentration, 1e-15)),
        "pM" => Some((MolarConcentration, 1e-12)),
        "nM" => Some((MolarConcentration, 1e-9)),
        "uM" => Some((MolarConcentration, 1e-6)),
        "mM" => Some((MolarConcentration, 1e-3)),
        "M" => Some((MolarConcentration, 1.0)),
        // Mass concentration (base: g/mL)
        "pg/L" => Some((MassConcentration, 1e-15)),
        "ng/L" | "pg/mL" => Some((MassConcentration, 1e-12)),
        "ug/L" | "ng/mL" => Some((MassConcentration, 1e-9)),
        "mg/L" | "ug/mL" => Some((MassConcentration, 1e-6)),
        "g/L" | "mg/mL" => Some((MassConcentration, 1e-3)),
        "g/mL" => Some((MassConcentration, 1.0)),
        // Mass (base: g)
        "pg" => Some((Mass, 1e-12)),
        "ng" => Some((Mass, 1e-9)),
        "ug" => Some((Mass, 1e-6)),
        "mg" => Some((Mass, 1e-3)),
        "g" => Some((Mass, 1.0)),
        "kg" => Some((Mass, 1e3)),
        // Volume (base: L)
        "pL" => Some((Volume, 1e-12)),
        "nL" => Some((Volume, 1e-9)),
        "uL" => Some((Volume, 1e-6)),
        "mL" => Some((Volume, 1e-3)),
        "L" => Some((Volume, 1.0)),
        // Time (base: s)
        "ns" => Some((Time, 1e-9)),
        "us" => Some((Time, 1e-6)),
        "ms" => Some((Time, 1e-3)),
        "s" | "sec" | "secs" | "second" | "seconds" => Some((Time, 1.0)),
        "min" | "mins" | "minute" | "minutes" => Some((Time, 60.0)),
        "h" | "hr" | "hrs" | "hour" | "hours" => Some((Time, 3600.0)),
        "d" | "day" | "days" => Some((Time, 86_400.0)),
        _ => None,
    }
}

/// Reconcile parsed `(title, hook)` entries across a multi-dataset series onto a single common
/// unit scale (the first unit-bearing title's unit).
///
/// - When all titles share the same unit (including unrecognized custom units), values are kept as-is.
/// - When titles use different units within the same known SI/scientific family (for example `"0 nM"`,
///   `"100 nM"`, `"1 uM"`), every value is converted to the reference unit (`[0.0, 100.0, 1000.0]` in `nM`).
/// - Unitless `0.0` (e.g. a `"0"` vehicle column) is accepted alongside any linear scale unit.
/// - Conflicting/unconvertible units or non-zero unitless values mixed with unit-bearing titles fail
///   with [`ColumnTitleHookError::IncompatibleUnits`].
///
/// # Errors
/// Returns [`ColumnTitleHookError`] if units are incompatible or conversion overflows to non-finite.
pub fn resolve_column_title_hooks(hooks: &[(&str, ColumnTitleNumericHook)]) -> Result<(Vec<f64>, Option<String>), ColumnTitleHookError> {
    let ref_unit = hooks.iter().find_map(|(_, h)| h.unit.as_deref());
    let Some(target_raw) = ref_unit else {
        return Ok((hooks.iter().map(|(_, h)| h.value).collect(), None));
    };
    let target_canon = canonicalize_unit_token(target_raw);
    let target_known = known_linear_unit_scale(&target_canon);

    let mut out = Vec::with_capacity(hooks.len());
    for (title, hook) in hooks {
        match hook.unit.as_deref() {
            None => {
                if hook.value == 0.0 {
                    out.push(0.0);
                } else {
                    return Err(ColumnTitleHookError::IncompatibleUnits {
                        first_unit: target_raw.to_owned(),
                        conflicting_unit: String::from("(none)"),
                        title: (*title).to_owned(),
                    });
                }
            }
            Some(unit_raw) => {
                let unit_canon = canonicalize_unit_token(unit_raw);
                if unit_canon == target_canon {
                    out.push(hook.value);
                } else if let (Some((dim_u, scale_u)), Some((dim_t, scale_t))) = (known_linear_unit_scale(&unit_canon), target_known)
                    && dim_u == dim_t
                {
                    let converted = hook.value * (scale_u / scale_t);
                    if !converted.is_finite() {
                        return Err(ColumnTitleHookError::NonFiniteValue { title: (*title).to_owned() });
                    }
                    out.push(if converted == 0.0 { 0.0 } else { converted });
                } else {
                    return Err(ColumnTitleHookError::IncompatibleUnits {
                        first_unit: target_raw.to_owned(),
                        conflicting_unit: unit_raw.to_owned(),
                        title: (*title).to_owned(),
                    });
                }
            }
        }
    }
    Ok((out, Some(target_raw.to_owned())))
}

fn is_valid_hook_assignment_lhs(lhs: &str) -> bool {
    let l = lhs.trim();
    if l.is_empty() || l.parse::<f64>().is_ok() || !l.chars().any(char::is_alphabetic) {
        return false;
    }
    let Some(first) = l.chars().next() else {
        return false;
    };
    if first != '[' && !first.is_alphabetic() {
        return false;
    }
    let mut bracket_depth: i32 = 0;
    for ch in l.chars() {
        match ch {
            '[' => bracket_depth += 1,
            ']' => {
                bracket_depth -= 1;
                if bracket_depth < 0 {
                    return false;
                }
            }
            _ => {}
        }
    }
    bracket_depth == 0
}

fn parse_strict_number_with_unit(expr: &str, original_title: &str) -> Result<ColumnTitleNumericHook, ColumnTitleHookError> {
    let (head, tail_opt) = match expr.split_once(char::is_whitespace) {
        Some((h, t)) => (h, Some(t.trim())),
        None => (expr, None),
    };
    let (num_token, has_inline_pct) = match head.strip_suffix('%') {
        Some(stripped) => (stripped, true),
        None => (head, false),
    };
    let Ok(val) = num_token.parse::<f64>() else {
        return Err(ColumnTitleHookError::MissingNumericValue { title: original_title.to_owned() });
    };
    if !val.is_finite() {
        return Err(ColumnTitleHookError::NonFiniteValue { title: original_title.to_owned() });
    }
    let unit = if let Some(tail) = tail_opt
        && !tail.is_empty()
    {
        for tok in tail.split_whitespace() {
            let first_ok = tok.chars().next().is_some_and(|c| c.is_alphabetic() || matches!(c, '%' | '°'));
            if !first_ok || tok.contains('=') || tok.chars().any(|c| c.is_ascii_digit()) {
                return Err(ColumnTitleHookError::InvalidTrailingUnit { title: original_title.to_owned() });
            }
        }
        Some(if has_inline_pct { format!("% {tail}") } else { tail.to_owned() })
    } else if has_inline_pct {
        Some(String::from("%"))
    } else {
        None
    };
    Ok(ColumnTitleNumericHook { value: if val == 0.0 { 0.0 } else { val }, unit })
}
