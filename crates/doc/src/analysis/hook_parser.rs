//! Column-title numeric hook parser.

/// Failure returned by [`parse_column_title_numeric_hook`] when a data-set column
/// title does not specify an unambiguous finite numeric scalar.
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
        }
    }
}

impl std::error::Error for ColumnTitleHookError {}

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

fn parse_strict_number_with_unit(expr: &str, original_title: &str) -> Result<f64, ColumnTitleHookError> {
    let (head, tail_opt) = match expr.split_once(char::is_whitespace) {
        Some((h, t)) => (h, Some(t.trim())),
        None => (expr, None),
    };
    let num_token = head.strip_suffix('%').unwrap_or(head);
    let Ok(val) = num_token.parse::<f64>() else {
        return Err(ColumnTitleHookError::MissingNumericValue { title: original_title.to_owned() });
    };
    if !val.is_finite() {
        return Err(ColumnTitleHookError::NonFiniteValue { title: original_title.to_owned() });
    }
    if let Some(tail) = tail_opt
        && !tail.is_empty()
    {
        for tok in tail.split_whitespace() {
            let first_ok = tok.chars().next().is_some_and(|c| c.is_alphabetic() || matches!(c, '%' | '°'));
            if !first_ok || tok.contains('=') || tok.chars().any(|c| c.is_ascii_digit()) {
                return Err(ColumnTitleHookError::InvalidTrailingUnit { title: original_title.to_owned() });
            }
        }
    }
    Ok(if val == 0.0 { 0.0 } else { val })
}
