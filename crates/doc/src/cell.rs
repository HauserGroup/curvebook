//! Typed cell values, non-destructive cell exclusions (`excluded: bool`), inline `*` exclusion
//! token parsing, replicate subcolumn modes, and pre-summarized `(Mean, SD/SEM/%CV, N)` moment
//! reconstruction (`docs/implementation/data-tables-and-transforms.md` §1.2, §2, §2.1, §6.1).

use crate::error::{DocError, MAX_SUBCOLUMNS, SummaryPointError, validate_subcolumns};
use crate::graph::ErrorBarMetric;

/// Typed content of a single grid cell (`docs/implementation/data-tables-and-transforms.md` §1.2).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub enum CellValue {
    /// Unpopulated cell (missing observation; non-finite `NaN`/`±Inf` inputs also normalize to `Empty` via [`Self::from_finite_or_empty`]).
    #[default]
    Empty,
    /// Numeric scalar observation in the column's data units (finite `f64` when constructed via [`Self::from_finite_or_empty`] or [`Cell::number`]).
    Number(f64),
    /// Categorical label, row/group identifier, or free-form string token.
    Text(String),
}

impl CellValue {
    /// Construct a finite numeric cell value, mapping `NaN` or `±Inf` cleanly to [`Self::Empty`]
    /// (`docs/implementation/data-tables-and-transforms.md` §4.1).
    #[must_use]
    pub fn from_finite_or_empty(value: f64) -> Self {
        if value.is_finite() { Self::Number(value) } else { Self::Empty }
    }

    /// True if the cell holds no value (`Empty`, or whitespace-only text).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        match self {
            Self::Empty => true,
            Self::Number(_) => false,
            Self::Text(s) => s.trim().is_empty(),
        }
    }

    /// Canonical categorical level token: trimmed non-empty text, or a finite number rendered with
    /// `Display` after normalizing `-0.0` to `0.0`; `None` for empty, blank, or non-finite values.
    ///
    /// Single source of truth for every categorical level, group, stratum, and row-membership label.
    #[must_use]
    pub fn categorical_token(&self) -> Option<std::borrow::Cow<'_, str>> {
        match self {
            Self::Empty => None,
            Self::Text(s) => {
                let trimmed = s.trim();
                (!trimmed.is_empty()).then_some(std::borrow::Cow::Borrowed(trimmed))
            }
            Self::Number(v) if v.is_finite() => {
                let norm = if *v == 0.0 { 0.0 } else { *v };
                Some(std::borrow::Cow::Owned(format!("{norm}")))
            }
            Self::Number(_) => None,
        }
    }

    /// Return `Some(x)` iff this cell holds a finite IEEE-754 `f64`.
    #[must_use]
    pub fn finite_f64(&self) -> Option<f64> {
        match self {
            Self::Number(v) if v.is_finite() => Some(*v),
            _ => None,
        }
    }
}

/// Parsing policy controlling how newly entered, pasted, or imported cell text is converted
/// into a [`Cell`] (`docs/design-philosophy.md` §1.1, `DP4`, `R36.8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum CellParseMode {
    /// Numeric/continuous column: parse numbers (honoring decimal/thousands separators),
    /// missing sentinels (`NA`, `NaN`, etc.), and optional `*` exclusions.
    #[default]
    Numeric,
    /// Literal text / categorical / identifier column (`VariableRole::Categorical`,
    /// `VariableRole::Label`, row titles, slice labels): preserve non-empty strings verbatim
    /// as [`CellValue::Text`] without coercing `"Na"`, `"NA"`, `"N/A"`, `"nan"`, `"1e2"`,
    /// `"1.5"`, `"2024-01-02"`, `"MARCH1"`, `"OCT4"`, `"SEPT2"`, or `"*tag"` into `Empty`,
    /// `Number`, dates, or excluded cells. Empty / whitespace-only text clears to [`Cell::empty`].
    LiteralText,
    /// Column whose `VariableRole::Categorical` was inferred rather than chosen: plain numbers parse
    /// as [`CellValue::Number`] so correcting a typo lets the role return to `Continuous`
    /// (`CB-1425`), while every other token stays verbatim as under [`Self::LiteralText`].
    InferredText,
}

/// Grid cell pairing a [`CellValue`] with a non-destructive exclusion mask (`excluded: bool`).
///
/// Excluded cells remain visible in the spreadsheet (rendered in blue italics with an `*` badge)
/// and persist in `.curvebook` archives while downstream statistical tests, fits, transforms, and
/// graphs mask them out without mutating raw observations (`docs/implementation/data-tables-and-transforms.md` §1.2).
#[derive(Debug, Clone, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Cell {
    /// Underlying empty, numeric, or text payload stored in the cell.
    pub value: CellValue,
    /// When `true`, the observation is retained visibly in the sheet (`*` badge) but masked out of [`Self::active_number`], [`Self::active_text`], statistical tests, fits, transforms, and plotted series.
    pub excluded: bool,
}

impl Cell {
    /// Canonical categorical level token of an unexcluded cell (see [`CellValue::categorical_token`]);
    /// `None` when the cell is excluded, empty, or non-finite.
    #[must_use]
    pub fn categorical_token(&self) -> Option<std::borrow::Cow<'_, str>> {
        if self.excluded { None } else { self.value.categorical_token() }
    }

    /// Empty, unexcluded cell.
    #[must_use]
    pub const fn empty() -> Self {
        Self { value: CellValue::Empty, excluded: false }
    }

    /// Finite numeric cell (`NaN` / `±Inf` mapped safely to `Empty`).
    #[must_use]
    pub fn number(value: f64) -> Self {
        Self { value: CellValue::from_finite_or_empty(value), excluded: false }
    }

    /// Excluded numeric cell (`45.6*`).
    #[must_use]
    pub fn excluded_number(value: f64) -> Self {
        Self { value: CellValue::from_finite_or_empty(value), excluded: true }
    }

    /// Text / categorical token cell.
    #[must_use]
    pub fn text(value: impl Into<String>) -> Self {
        Self { value: CellValue::Text(value.into()), excluded: false }
    }

    /// Excluded text / categorical token cell.
    #[must_use]
    pub fn excluded_text(value: impl Into<String>) -> Self {
        Self { value: CellValue::Text(value.into()), excluded: true }
    }

    /// True when the underlying value is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.value.is_empty()
    }

    /// True when the cell carries any user entry: either a non-empty value or an explicit
    /// exclusion mark (`!self.is_empty() || self.excluded`).
    #[must_use]
    pub fn has_entry(&self) -> bool {
        !self.is_empty() || self.excluded
    }

    /// Return `Some(x)` iff `!self.excluded` and `self.value` is a finite `f64`.
    #[must_use]
    pub fn active_number(&self) -> Option<f64> {
        if self.excluded { None } else { self.value.finite_f64() }
    }

    /// Return `Some(x)` iff `self.excluded` and `self.value` is a finite `f64`.
    #[must_use]
    pub fn excluded_number_value(&self) -> Option<f64> {
        if self.excluded { self.value.finite_f64() } else { None }
    }

    /// Return `Some(&str)` iff `!self.excluded` and `self.value` is non-empty text.
    #[must_use]
    pub fn active_text(&self) -> Option<&str> {
        if self.excluded {
            return None;
        }
        match &self.value {
            CellValue::Text(s) if !s.trim().is_empty() => Some(s.as_str()),
            _ => None,
        }
    }

    /// Parse an imported CSV/TSV/clipboard token, honoring inline asterisk exclusion syntax
    /// (`45.6*` or `*45.6` -> `CellValue::Number(45.6)` with `excluded = true`) and regional
    /// decimal separators (`.` vs `,`) (`docs/implementation/data-tables-and-transforms.md` §6.1).
    #[must_use]
    pub fn parse_import_token(raw: &str, decimal_separator: char, parse_asterisk_exclusion: bool) -> Self {
        Self::parse_import_token_with_thousands(raw, decimal_separator, None, parse_asterisk_exclusion)
    }

    /// Parse an imported token with explicit decimal, optional thousands-grouping separators,
    /// and column [`CellParseMode`] (`R36.8`).
    ///
    /// Under [`CellParseMode::LiteralText`], non-empty tokens stay verbatim [`CellValue::Text`]
    /// with `excluded = false` and are never coerced into `Empty`, `Number`, dates, or exclusions.
    #[must_use]
    pub fn parse_import_token_with_mode(
        raw: &str,
        decimal_separator: char,
        thousands_separator: Option<char>,
        parse_asterisk_exclusion: bool,
        mode: CellParseMode,
    ) -> Self {
        match mode {
            CellParseMode::Numeric => Self::parse_import_token_with_thousands(raw, decimal_separator, thousands_separator, parse_asterisk_exclusion),
            CellParseMode::LiteralText => {
                let trimmed = raw.trim();
                if trimmed.is_empty() { Self::empty() } else { Self::text(trimmed) }
            }
            CellParseMode::InferredText => {
                if is_leading_zero_integer_token(raw, false) {
                    let trimmed = raw.trim();
                    if trimmed.is_empty() { Self::empty() } else { Self::text(trimmed) }
                } else {
                    parse_import_number(raw, decimal_separator, thousands_separator).map_or_else(
                        || {
                            let trimmed = raw.trim();
                            if trimmed.is_empty() { Self::empty() } else { Self::text(trimmed) }
                        },
                        Self::number,
                    )
                }
            }
        }
    }

    /// Parse an inline-edited text literal for a [`CellParseMode::LiteralText`] column, preserving
    /// non-empty text verbatim while mapping empty/whitespace-only drafts to [`Self::empty`].
    #[must_use]
    pub fn parse_inline_text_literal(draft: &str) -> Self {
        if draft.trim().is_empty() { Self::empty() } else { Self::text(draft.to_owned()) }
    }

    /// Parse an imported token with explicit decimal and optional thousands-grouping separators.
    #[must_use]
    pub fn parse_import_token_with_thousands(
        raw: &str,
        decimal_separator: char,
        thousands_separator: Option<char>,
        parse_asterisk_exclusion: bool,
    ) -> Self {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("na") || trimmed.eq_ignore_ascii_case("nan") {
            return Self::empty();
        }

        let (core, starred) = if parse_asterisk_exclusion { strip_asterisk_exclusion(trimmed) } else { (trimmed, false) };

        if core.is_empty() {
            return Self::text(trimmed);
        }
        if core.eq_ignore_ascii_case("na") || core.eq_ignore_ascii_case("nan") {
            return Self { value: CellValue::Empty, excluded: starred };
        }

        if let Some(num) = parse_import_number(core, decimal_separator, thousands_separator) {
            return Self { value: CellValue::Number(num), excluded: starred };
        }

        Self { value: CellValue::Text(if starred { core.to_owned() } else { trimmed.to_owned() }), excluded: starred }
    }
}

/// Return `true` when `raw` is a multi-digit leading-zero integer token matching
/// `^[+-−]?0[0-9]+$` (optionally wrapped in leading/trailing `*` exclusion markers when
/// `strip_asterisk` is `true`, e.g. `"00123"`, `"0007"`, `"0042"`, `"+0042"`, `"-0042"`,
/// `"\u{2212}0042"`, `"0042*"`).
///
/// Returns `false` for single zero (`"0"`, `"-0"`, `"+0"`), decimals (`"0.5"`, `"0,5"`,
/// `"0.0"`), scientific notation (`"0e3"`), and ordinary integers (`"42"`).
#[must_use]
pub fn is_leading_zero_integer_token(raw: &str, strip_asterisk: bool) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let core = if strip_asterisk { strip_asterisk_exclusion(trimmed).0 } else { trimmed };
    let Some((_, body)) = split_numeric_sign(core) else {
        return false;
    };
    let bytes = body.as_bytes();
    bytes.len() >= 2 && bytes.first() == Some(&b'0') && bytes.iter().all(u8::is_ascii_digit)
}

/// Strip a single optional leading and/or trailing `*` exclusion marker from a trimmed token.
///
/// Supports trailing (`"45.6*"`), leading (`"*45.6"`), and symmetric (`"*45.6*"`) exclusion
/// wrappers, returning `(core, true)` when at least one outer `*` was stripped, or
/// `(trimmed, false)` otherwise.
#[must_use]
pub fn strip_asterisk_exclusion(raw: &str) -> (&str, bool) {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix('*') {
        (rest.strip_suffix('*').unwrap_or(rest).trim(), true)
    } else if let Some(rest) = trimmed.strip_suffix('*') {
        (rest.trim(), true)
    } else {
        (trimmed, false)
    }
}

/// Parse an ASCII decimal or scientific token, rejecting non-finite overflow and nonzero
/// IEEE-754 underflow (e.g. `"1e-999"`, `"-1e-999"`, `"1e-324"`) while keeping exact zeros
/// (`"0"`, `"-0.0"`, `"0e-999"`) and representable subnormals (`"5e-324"`).
fn parse_finite_no_underflow(raw_ascii: &str) -> Option<f64> {
    let num = raw_ascii.parse::<f64>().ok()?;
    if !num.is_finite() {
        return None;
    }
    if num == 0.0 {
        let body = raw_ascii.strip_prefix(['-', '+']).unwrap_or(raw_ascii);
        let mantissa = body.split(['e', 'E']).next().unwrap_or(body);
        if mantissa.bytes().any(|b| matches!(b, b'1'..=b'9')) {
            return None;
        }
    }
    Some(num)
}

/// Parse a numeric token respecting explicit decimal separator (`.` or `,`), optional thousands
/// grouping separator, Unicode minus (`\u{2212}`), and scientific notation (`e`/`E`).
#[must_use]
pub fn parse_import_number(raw: &str, decimal_separator: char, thousands_separator: Option<char>) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }

    let allow_dot = decimal_separator == '.';
    if trimmed.bytes().all(|b| b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'e' | b'E') || (allow_dot && b == b'.')) {
        return parse_finite_no_underflow(trimmed);
    }

    let (neg, body) = split_numeric_sign(trimmed)?;
    if body.is_empty() {
        return None;
    }

    let (mantissa, exp_suffix) = split_exponent(body)?;
    let thousands = thousands_separator.filter(|&sep| sep != decimal_separator);
    let clean_mantissa = normalize_numeric_mantissa(mantissa, decimal_separator, thousands)?;
    let mut assembled = String::with_capacity(clean_mantissa.len() + exp_suffix.as_ref().map_or(0, String::len) + usize::from(neg));
    if neg {
        assembled.push('-');
    }
    assembled.push_str(&clean_mantissa);
    if let Some(exp) = exp_suffix {
        assembled.push('e');
        assembled.push_str(&exp);
    }

    parse_finite_no_underflow(&assembled)
}

/// Parse a literal text cell into `(finite_number, starred_exclusion)` without coercing
/// non-numeric strings or missing-value sentinels (`"Na"`, `"NA"`, `"N/A"`, `"nan"`, `"*tag"`)
/// into `Empty`. Used when a `Categorical`/`Label` column is switched to `Continuous` (`R36.8`).
///
/// The separators must match the locale the text was typed in: under a comma-decimal locale
/// `"1.234"` is 1234 (`CB-1424`).
#[must_use]
pub fn parse_numeric_text_cell(raw: &str, decimal_separator: char, thousands_separator: Option<char>) -> Option<(f64, bool)> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if let Some(num) = parse_import_number(trimmed, decimal_separator, thousands_separator) {
        return Some((num, false));
    }
    let (core, starred) = strip_asterisk_exclusion(trimmed);
    if !starred || core.is_empty() {
        return None;
    }
    parse_import_number(core, decimal_separator, thousands_separator).map(|num| (num, true))
}

/// Resolved `(decimal_separator, thousands_separator)` for a delimited block given a requested
/// locale decimal separator, flagging when unambiguous block evidence overrode a comma-decimal
/// locale (`CB-1538`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResolvedNumberSeparators {
    /// Active decimal separator to pass to cell parsers (`'.'` or `','`).
    pub decimal_separator: char,
    /// Active thousands grouping separator, if any.
    pub thousands_separator: Option<char>,
    /// `true` when unambiguous dot-decimal tokens (`0.567`, `12.34`, `1,234.56`) overrode a
    /// requested comma-decimal locale so callers can emit a non-fatal warning.
    pub overrode_comma_decimal_to_dot: bool,
}

#[derive(Default)]
struct NumberSeparatorEvidence {
    non_empty_tokens: usize,
    us_thousands_hits: usize,
    eu_thousands_hits: usize,
    comma_decimal_candidates: usize,
    comma_non3_decimal_hits: usize,
    dot_decimal_candidates: usize,
    dot_non3_decimal_hits: usize,
}

fn collect_number_separator_evidence<'a, I>(tokens: I) -> NumberSeparatorEvidence
where
    I: IntoIterator<Item = &'a str>,
{
    let mut ev = NumberSeparatorEvidence::default();
    for raw in tokens {
        let token = raw.trim().trim_matches('*').trim();
        if token.is_empty() {
            continue;
        }
        ev.non_empty_tokens = ev.non_empty_tokens.saturating_add(1);
        let Some((_, body)) = split_numeric_sign(token) else {
            continue;
        };
        let Some((mantissa, _)) = split_exponent(body) else {
            continue;
        };
        if mantissa.is_empty() || !mantissa.chars().all(|c| c.is_ascii_digit() || matches!(c, ',' | '.' | ' ' | '\u{00a0}' | '\u{202f}')) {
            continue;
        }
        let comma_count = mantissa.chars().filter(|&c| c == ',').count();
        let dot_count = mantissa.chars().filter(|&c| c == '.').count();

        if comma_count >= 1
            && dot_count == 1
            && let Some((int_raw, frac_raw)) = mantissa.split_once('.')
            && !frac_raw.is_empty()
            && frac_raw.bytes().all(|b| b.is_ascii_digit())
            && strip_thousands_grouping(int_raw, &[',']).is_some()
        {
            ev.us_thousands_hits = ev.us_thousands_hits.saturating_add(1);
            ev.dot_non3_decimal_hits = ev.dot_non3_decimal_hits.saturating_add(1);
            continue;
        }
        if dot_count >= 1
            && comma_count == 1
            && let Some((int_raw, frac_raw)) = mantissa.split_once(',')
            && !frac_raw.is_empty()
            && frac_raw.bytes().all(|b| b.is_ascii_digit())
            && strip_thousands_grouping(int_raw, &['.']).is_some()
        {
            ev.eu_thousands_hits = ev.eu_thousands_hits.saturating_add(1);
            ev.comma_non3_decimal_hits = ev.comma_non3_decimal_hits.saturating_add(1);
            continue;
        }
        if comma_count > 1 && dot_count == 0 && strip_thousands_grouping(mantissa, &[',']).is_some() {
            ev.us_thousands_hits = ev.us_thousands_hits.saturating_add(1);
            continue;
        }
        if dot_count > 1 && comma_count == 0 && strip_thousands_grouping(mantissa, &['.']).is_some() {
            ev.eu_thousands_hits = ev.eu_thousands_hits.saturating_add(1);
            continue;
        }
        if comma_count == 1
            && dot_count == 0
            && let Some((int_raw, frac_raw)) = mantissa.split_once(',')
            && !frac_raw.is_empty()
            && int_raw.bytes().all(|b| b.is_ascii_digit())
            && frac_raw.bytes().all(|b| b.is_ascii_digit())
        {
            ev.comma_decimal_candidates = ev.comma_decimal_candidates.saturating_add(1);
            if int_raw.is_empty() || int_raw.len() > 3 || int_raw.starts_with('0') || frac_raw.len() != 3 {
                ev.comma_non3_decimal_hits = ev.comma_non3_decimal_hits.saturating_add(1);
            }
            continue;
        }
        if dot_count == 1
            && comma_count == 0
            && let Some((int_raw, frac_raw)) = mantissa.split_once('.')
            && !frac_raw.is_empty()
            && int_raw.bytes().all(|b| b.is_ascii_digit())
            && frac_raw.bytes().all(|b| b.is_ascii_digit())
        {
            ev.dot_decimal_candidates = ev.dot_decimal_candidates.saturating_add(1);
            if int_raw.is_empty() || int_raw.len() > 3 || int_raw.starts_with('0') || frac_raw.len() != 3 {
                ev.dot_non3_decimal_hits = ev.dot_non3_decimal_hits.saturating_add(1);
            }
        }
    }
    ev
}

fn infer_from_evidence(ev: &NumberSeparatorEvidence, delimiter: char) -> (char, Option<char>) {
    if ev.eu_thousands_hits > 0 && ev.us_thousands_hits == 0 {
        return (',', Some('.'));
    }
    if ev.us_thousands_hits > 0 && ev.eu_thousands_hits == 0 {
        return ('.', Some(','));
    }
    if delimiter == ',' {
        if ev.comma_non3_decimal_hits > 0 && ev.dot_decimal_candidates == 0 && ev.us_thousands_hits == 0 {
            return (',', None);
        }
        let thousands = (ev.us_thousands_hits > 0 || (ev.comma_decimal_candidates > 0 && ev.comma_non3_decimal_hits == 0)).then_some(',');
        return ('.', thousands);
    }
    if ev.comma_non3_decimal_hits > ev.dot_non3_decimal_hits {
        let thousands = (ev.eu_thousands_hits > 0 || (ev.dot_decimal_candidates > 0 && ev.dot_non3_decimal_hits == 0)).then_some('.');
        return (',', thousands);
    }
    if ev.dot_decimal_candidates > 0 || ev.us_thousands_hits > 0 {
        let thousands = (ev.us_thousands_hits > 0 || (ev.comma_decimal_candidates > 0 && ev.comma_non3_decimal_hits == 0)).then_some(',');
        return ('.', thousands);
    }
    if delimiter == ';' && ev.comma_decimal_candidates > 0 {
        return (',', None);
    }
    if ev.comma_decimal_candidates > 0 && ev.comma_non3_decimal_hits == 0 {
        return ('.', Some(','));
    }
    ('.', None)
}

/// Infer `(decimal_separator, thousands_separator)` from a sample of trimmed cell tokens under
/// an active column delimiter.
#[must_use]
pub fn infer_number_separators<'a, I>(tokens: I, delimiter: char) -> (char, Option<char>)
where
    I: IntoIterator<Item = &'a str>,
{
    let ev = collect_number_separator_evidence(tokens);
    infer_from_evidence(&ev, delimiter)
}

/// Resolve the active decimal and thousands separators for a delimited block given
/// `requested_decimal` (`'.'` or `','`).
///
/// Preserves the comma-decimal locale rule (treating `.` followed by strict 3-digit groups as a
/// thousands separator) for ambiguous blocks such as a lone `"1.234"`, while switching to
/// dot-decimal parsing with [`ResolvedNumberSeparators::overrode_comma_decimal_to_dot`] set when
/// other tokens in the same block can only be dot decimals (`0.567`, `12.34`, `1,234.56`) and no
/// comma-decimal or European-thousands evidence is present (`CB-1538`).
#[must_use]
pub fn resolve_delimited_number_separators<'a, I>(tokens: I, delimiter: char, requested_decimal: char) -> ResolvedNumberSeparators
where
    I: IntoIterator<Item = &'a str>,
{
    let ev = collect_number_separator_evidence(tokens);
    let (inferred_dec, inferred_thousands) = infer_from_evidence(&ev, delimiter);
    if requested_decimal == ',' {
        let unambiguous_dot_block = (ev.us_thousands_hits > 0 || (ev.dot_non3_decimal_hits > 0 && ev.non_empty_tokens > 1))
            && ev.comma_decimal_candidates == 0
            && ev.comma_non3_decimal_hits == 0
            && ev.eu_thousands_hits == 0;
        if unambiguous_dot_block {
            let thousands = (ev.us_thousands_hits > 0 && delimiter != ',').then_some(',');
            return ResolvedNumberSeparators { decimal_separator: '.', thousands_separator: thousands, overrode_comma_decimal_to_dot: true };
        }
        let thousands = (inferred_dec == ',').then_some(inferred_thousands).flatten().or(Some('.'));
        return ResolvedNumberSeparators { decimal_separator: ',', thousands_separator: thousands, overrode_comma_decimal_to_dot: false };
    }
    let thousands = if inferred_dec == requested_decimal { inferred_thousands } else { None };
    ResolvedNumberSeparators { decimal_separator: requested_decimal, thousands_separator: thousands, overrode_comma_decimal_to_dot: false }
}

fn split_numeric_sign(raw: &str) -> Option<(bool, &str)> {
    if let Some(rest) = raw.strip_prefix('-') {
        Some((true, rest.trim_start()))
    } else if let Some(rest) = raw.strip_prefix('\u{2212}') {
        Some((true, rest.trim_start()))
    } else if let Some(rest) = raw.strip_prefix('+') {
        Some((false, rest.trim_start()))
    } else {
        Some((false, raw))
    }
}

fn split_exponent(body: &str) -> Option<(&str, Option<String>)> {
    let Some(exp_pos) = body.find(['e', 'E']) else {
        return Some((body, None));
    };
    let mantissa = body.get(..exp_pos)?;
    let exp_raw = body.get(exp_pos + 1..)?;
    if mantissa.is_empty() || exp_raw.is_empty() {
        return None;
    }
    let (exp_neg, digits) = split_numeric_sign(exp_raw)?;
    if digits.is_empty() || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let exp = if exp_neg { format!("-{digits}") } else { digits.to_owned() };
    Some((mantissa, Some(exp)))
}

fn normalize_numeric_mantissa(mantissa: &str, decimal_separator: char, thousands_separator: Option<char>) -> Option<String> {
    let dec_count = mantissa.chars().filter(|&c| c == decimal_separator).count();
    if dec_count == 1 {
        let (int_raw, frac_raw) = mantissa.split_once(decimal_separator)?;
        if (int_raw.is_empty() && frac_raw.is_empty()) || !frac_raw.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let clean_int = if int_raw.is_empty() {
            String::new()
        } else {
            let mut seps = Vec::with_capacity(5);
            if let Some(t) = thousands_separator {
                seps.push(t);
            }
            for fallback in [if decimal_separator == ',' { '.' } else { ',' }, ' ', '\u{00a0}', '\u{202f}'] {
                if fallback != decimal_separator && !seps.contains(&fallback) {
                    seps.push(fallback);
                }
            }
            strip_thousands_grouping(int_raw, &seps)?
        };
        return Some(format!("{clean_int}.{frac_raw}"));
    }

    if dec_count > 1 {
        return None;
    }

    if mantissa.bytes().all(|b| b.is_ascii_digit()) {
        return (!mantissa.is_empty()).then(|| mantissa.to_owned());
    }

    let mut plain_seps = Vec::with_capacity(4);
    if let Some(t) = thousands_separator {
        plain_seps.push(t);
    }
    for space in [' ', '\u{00a0}', '\u{202f}'] {
        if !plain_seps.contains(&space) {
            plain_seps.push(space);
        }
    }
    if let Some(clean_int) = strip_thousands_grouping(mantissa, &plain_seps) {
        return Some(clean_int);
    }

    // Without explicit thousands separator, allow multi-group comma integers in dot mode (e.g. `1,234,567`)
    // and multi-group dot integers in comma mode (e.g. `1.234.567`), plus ungrouped invariant `.` decimals
    // in comma mode (`12.34`) when dot is not the configured thousands separator.
    let opposite = if decimal_separator == ',' { '.' } else { ',' };
    if thousands_separator != Some(opposite) {
        let opp_count = mantissa.chars().filter(|&c| c == opposite).count();
        if opp_count > 1 && strip_thousands_grouping(mantissa, &[opposite]).is_some() {
            return strip_thousands_grouping(mantissa, &[opposite]);
        }
        if decimal_separator == ','
            && opp_count == 1
            && let Some((int_raw, frac_raw)) = mantissa.split_once('.')
            && !(int_raw.is_empty() && frac_raw.is_empty())
            && int_raw.bytes().all(|b| b.is_ascii_digit())
            && frac_raw.bytes().all(|b| b.is_ascii_digit())
        {
            return Some(mantissa.to_owned());
        }
    }

    None
}

/// Strip strict 3-digit thousands grouping separators (`1,234`, `12,345,678`) from `int_part`.
#[must_use]
pub fn strip_thousands_grouping(int_part: &str, allowed_seps: &[char]) -> Option<String> {
    if int_part.is_empty() {
        return None;
    }
    if int_part.bytes().all(|b| b.is_ascii_digit()) {
        return Some(int_part.to_owned());
    }
    for &sep in allowed_seps {
        if !int_part.contains(sep) {
            continue;
        }
        let mut parts = int_part.split(sep);
        let first = parts.next()?;
        if first.is_empty() || first.len() > 3 || first.starts_with('0') || !first.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        let mut out = String::from(first);
        let mut group_count = 0_usize;
        for part in parts {
            if part.len() != 3 || !part.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            out.push_str(part);
            group_count += 1;
        }
        if group_count > 0 {
            return Some(out);
        }
    }
    None
}

/// Semantic role of a single subcolumn position within a [`SubcolumnMode`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum SubcolumnRole {
    /// Raw individual observation or replicate value (`Y`, `Y1..Yn`).
    RawValue,
    /// Arithmetic sample mean (`Mean`).
    Mean,
    /// Sample standard deviation (`SD`).
    Sd,
    /// Standard error of the mean (`SEM`).
    Sem,
    /// Sample size (`N`).
    SampleSizeN,
    /// Percentage coefficient of variation (`%CV`).
    CvPercent,
    /// Negative error-bar offset (`-Error`).
    MinusError,
    /// Positive error-bar offset (`+Error`).
    PlusError,
    /// Absolute lower error or interval limit (`Lower`).
    LowerLimit,
    /// Absolute upper error or interval limit (`Upper`).
    UpperLimit,
    /// Sample median (`Median`).
    Median,
    /// First quartile / lower quartile (`Q1`).
    Q1,
    /// Third quartile / upper quartile (`Q3`).
    Q3,
}

static RAW_VALUE_ROLES: [SubcolumnRole; MAX_SUBCOLUMNS] = [SubcolumnRole::RawValue; MAX_SUBCOLUMNS];

/// Subcolumn structure within each data-set column (`docs/implementation/data-tables-and-transforms.md` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum SubcolumnMode {
    /// Single value per row (`1` subcolumn).
    #[default]
    Single,
    /// `n` raw replicate subcolumns (`Y1 .. Yn`, `1 <= n <= MAX_SUBCOLUMNS`).
    RawReplicates(usize),
    /// Pre-summarized `[Mean, SD]` (`2` subcolumns, no sample size `N`).
    MeanSd,
    /// Pre-summarized `[Mean, SEM]` (`2` subcolumns, no sample size `N`).
    MeanSem,
    /// Pre-summarized `[Mean, SD, N]` (`3` subcolumns).
    MeanSdN,
    /// Pre-summarized `[Mean, SEM, N]` (`3` subcolumns).
    MeanSemN,
    /// Pre-summarized `[Mean, %CV, N]` (`3` subcolumns).
    MeanCvN,
    /// Pre-summarized `[Mean, -Error, +Error]` (`3` subcolumns).
    MeanLowHigh,
    /// Pre-summarized `[Mean, LowerLimit, UpperLimit]` (`3` subcolumns).
    UpperLowerLimits,
    /// Pre-summarized `[Median, Q1, Q3]` (`3` subcolumns).
    MedianIqr,
}

impl SubcolumnMode {
    /// Number of physical subcolumns per data-set column.
    #[must_use]
    pub const fn subcolumn_count(self) -> usize {
        match self {
            Self::Single => 1,
            Self::RawReplicates(n) => n,
            Self::MeanSd | Self::MeanSem => 2,
            Self::MeanSdN | Self::MeanSemN | Self::MeanCvN | Self::MeanLowHigh | Self::UpperLowerLimits | Self::MedianIqr => 3,
        }
    }

    /// Validate that replicate counts lie within `1..=MAX_SUBCOLUMNS`.
    pub fn validate(self) -> Result<(), DocError> {
        match self {
            Self::RawReplicates(n) => validate_subcolumns(n),
            _ => Ok(()),
        }
    }

    /// True if values represent pre-computed summary statistics rather than raw observations.
    ///
    /// Nonparametric rank tests, normality tests, outlier tests, and robust regression refuse
    /// pre-summarized tables with `RequiresRawReplicates` (`docs/implementation/data-tables-and-transforms.md` §2.1).
    #[must_use]
    pub const fn is_pre_summarized(self) -> bool {
        matches!(
            self,
            Self::MeanSd
                | Self::MeanSem
                | Self::MeanSdN
                | Self::MeanSemN
                | Self::MeanCvN
                | Self::MeanLowHigh
                | Self::UpperLowerLimits
                | Self::MedianIqr
        )
    }

    /// True if parametric `(Mean, SD, N)` within-point sum of squares can be reconstructed rigorously.
    #[must_use]
    pub const fn supports_parametric_moments(self) -> bool {
        matches!(self, Self::MeanSdN | Self::MeanSemN | Self::MeanCvN)
    }

    /// Return `true` when `metric` can be rigorously derived from or directly represented by this
    /// subcolumn structure without silently substituting an unrelated dispersion statistic.
    #[must_use]
    pub const fn supports_error_bar_metric(self, metric: ErrorBarMetric) -> bool {
        match self {
            Self::Single | Self::RawReplicates(_) => match metric {
                ErrorBarMetric::Sd
                | ErrorBarMetric::Sem
                | ErrorBarMetric::ConfidenceInterval95
                | ErrorBarMetric::InterquartileRange
                | ErrorBarMetric::Range => true,
                ErrorBarMetric::ExplicitSubcolumns => false,
            },
            Self::MeanSdN | Self::MeanSemN | Self::MeanCvN => match metric {
                ErrorBarMetric::Sd | ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95 | ErrorBarMetric::ExplicitSubcolumns => true,
                ErrorBarMetric::InterquartileRange | ErrorBarMetric::Range => false,
            },
            Self::MeanSd => match metric {
                ErrorBarMetric::Sd | ErrorBarMetric::ExplicitSubcolumns => true,
                ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95 | ErrorBarMetric::InterquartileRange | ErrorBarMetric::Range => false,
            },
            Self::MeanSem => match metric {
                ErrorBarMetric::Sem | ErrorBarMetric::ExplicitSubcolumns => true,
                ErrorBarMetric::Sd | ErrorBarMetric::ConfidenceInterval95 | ErrorBarMetric::InterquartileRange | ErrorBarMetric::Range => false,
            },
            Self::MedianIqr => match metric {
                ErrorBarMetric::InterquartileRange | ErrorBarMetric::ExplicitSubcolumns => true,
                ErrorBarMetric::Sd | ErrorBarMetric::Sem | ErrorBarMetric::ConfidenceInterval95 | ErrorBarMetric::Range => false,
            },
            Self::MeanLowHigh | Self::UpperLowerLimits => match metric {
                ErrorBarMetric::Sd
                | ErrorBarMetric::Sem
                | ErrorBarMetric::ConfidenceInterval95
                | ErrorBarMetric::InterquartileRange
                | ErrorBarMetric::Range
                | ErrorBarMetric::ExplicitSubcolumns => true,
            },
        }
    }

    const fn fixed_roles(self) -> &'static [SubcolumnRole] {
        match self {
            Self::Single => &[SubcolumnRole::RawValue],
            Self::RawReplicates(_) => &[],
            Self::MeanSd => &[SubcolumnRole::Mean, SubcolumnRole::Sd],
            Self::MeanSem => &[SubcolumnRole::Mean, SubcolumnRole::Sem],
            Self::MeanSdN => &[SubcolumnRole::Mean, SubcolumnRole::Sd, SubcolumnRole::SampleSizeN],
            Self::MeanSemN => &[SubcolumnRole::Mean, SubcolumnRole::Sem, SubcolumnRole::SampleSizeN],
            Self::MeanCvN => &[SubcolumnRole::Mean, SubcolumnRole::CvPercent, SubcolumnRole::SampleSizeN],
            Self::MeanLowHigh => &[SubcolumnRole::Mean, SubcolumnRole::MinusError, SubcolumnRole::PlusError],
            Self::UpperLowerLimits => &[SubcolumnRole::Mean, SubcolumnRole::LowerLimit, SubcolumnRole::UpperLimit],
            Self::MedianIqr => &[SubcolumnRole::Median, SubcolumnRole::Q1, SubcolumnRole::Q3],
        }
    }

    /// Semantic roles for each physical subcolumn position in this mode.
    ///
    /// For [`Self::RawReplicates`] with `n > MAX_SUBCOLUMNS`, the returned slice is clamped to
    /// [`MAX_SUBCOLUMNS`]; use [`Self::role_at`] for unbounded index queries.
    #[must_use]
    pub fn subcolumn_roles(self) -> &'static [SubcolumnRole] {
        match self {
            Self::RawReplicates(n) => RAW_VALUE_ROLES.get(..n).unwrap_or(&RAW_VALUE_ROLES),
            other => other.fixed_roles(),
        }
    }

    /// Semantic role of the subcolumn at zero-based index `idx`, or `None` if `idx >= self.subcolumn_count()`.
    #[must_use]
    pub const fn role_at(self, idx: usize) -> Option<SubcolumnRole> {
        match self {
            Self::RawReplicates(n) => {
                if idx < n {
                    Some(SubcolumnRole::RawValue)
                } else {
                    None
                }
            }
            other => {
                let Some((_, rest)) = other.fixed_roles().split_at_checked(idx) else {
                    return None;
                };
                match rest.first() {
                    Some(&role) => Some(role),
                    None => None,
                }
            }
        }
    }

    /// Return `true` when switching from `self` to `target` changes the semantic role of any
    /// kept subcolumn position `i < self.subcolumn_count().min(target.subcolumn_count())`.
    #[must_use]
    pub fn has_semantic_reinterpretation_to(self, target: Self) -> bool {
        let kept = self.subcolumn_count().min(target.subcolumn_count());
        (0..kept).any(|i| self.role_at(i) != target.role_at(i))
    }

    /// Second-tier subcolumn header labels for the spreadsheet grid.
    #[must_use]
    pub fn subcolumn_labels(self) -> Vec<String> {
        match self {
            Self::Single => vec![String::from("Y")],
            Self::RawReplicates(n) => (1..=n).map(|i| format!("Y{i}")).collect(),
            Self::MeanSd => vec![String::from("Mean"), String::from("SD")],
            Self::MeanSem => vec![String::from("Mean"), String::from("SEM")],
            Self::MeanSdN => vec![String::from("Mean"), String::from("SD"), String::from("N")],
            Self::MeanSemN => vec![String::from("Mean"), String::from("SEM"), String::from("N")],
            Self::MeanCvN => vec![String::from("Mean"), String::from("%CV"), String::from("N")],
            Self::MeanLowHigh => vec![String::from("Mean"), String::from("-Error"), String::from("+Error")],
            Self::UpperLowerLimits => vec![String::from("Mean"), String::from("Lower"), String::from("Upper")],
            Self::MedianIqr => vec![String::from("Median"), String::from("Q1"), String::from("Q3")],
        }
    }

    /// Resolve `(center, lower_endpoint, upper_endpoint)` in data-axis coordinates from a
    /// pre-summarized subcolumn slice (`MeanSd`, `MeanSem`, `MeanSdN`, `MeanSemN`, `MeanCvN`,
    /// `MeanLowHigh`, `UpperLowerLimits`, or `MedianIqr`).
    #[must_use]
    pub fn explicit_bounds(self, subcells: &[Cell]) -> Option<ExplicitErrorBounds> {
        let center = subcells.first()?.active_number()?;
        if !center.is_finite() {
            return None;
        }
        match self {
            Self::Single | Self::RawReplicates(_) => None,
            Self::MeanSd | Self::MeanSem | Self::MeanSdN | Self::MeanSemN => {
                if matches!(self, Self::MeanSdN | Self::MeanSemN) && subcells.get(2).and_then(Cell::active_number).is_some_and(|n| n < 2.0) {
                    return None;
                }
                let d = subcells.get(1)?.active_number()?;
                if !d.is_finite() || d < 0.0 {
                    return None;
                }
                let lower = center - d;
                let upper = center + d;
                (lower.is_finite() && upper.is_finite()).then_some(ExplicitErrorBounds { center, lower, upper })
            }
            Self::MeanCvN => {
                if subcells.get(2).and_then(Cell::active_number).is_some_and(|n| n < 2.0) {
                    return None;
                }
                let cv = subcells.get(1)?.active_number()?;
                if !cv.is_finite() || cv < 0.0 || center == 0.0 {
                    return None;
                }
                let sd = (cv / 100.0) * center.abs();
                let lower = center - sd;
                let upper = center + sd;
                (sd.is_finite() && lower.is_finite() && upper.is_finite()).then_some(ExplicitErrorBounds { center, lower, upper })
            }
            Self::MeanLowHigh => {
                let down = subcells.get(1)?.active_number()?;
                let up = subcells.get(2)?.active_number()?;
                if !down.is_finite() || !up.is_finite() || down < 0.0 || up < 0.0 {
                    return None;
                }
                let lower = center - down;
                let upper = center + up;
                (lower.is_finite() && upper.is_finite()).then_some(ExplicitErrorBounds { center, lower, upper })
            }
            Self::UpperLowerLimits | Self::MedianIqr => {
                let low = subcells.get(1)?.active_number()?;
                let high = subcells.get(2)?.active_number()?;
                if !low.is_finite() || !high.is_finite() {
                    return None;
                }
                let (lower, upper) = if low <= high { (low, high) } else { (high, low) };
                let tol = 16.0 * f64::EPSILON * center.abs().max(lower.abs()).max(upper.abs());
                (center + tol >= lower && center <= upper + tol).then_some(ExplicitErrorBounds {
                    center,
                    lower: lower.min(center),
                    upper: upper.max(center),
                })
            }
        }
    }
}

/// Plottable `(center, lower_endpoint, upper_endpoint)` resolved from pre-summarized subcolumns.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct ExplicitErrorBounds {
    /// Central point location in data-axis units (`Mean` for parametric/interval modes or `Median` for [`SubcolumnMode::MedianIqr`]).
    pub center: f64,
    /// Lower error-bar endpoint in data-axis units (`center - SD`, `center - SEM`, `center - (%CV/100)*|center|`, `center - (-Error)`, `LowerLimit`, or `Q1`).
    pub lower: f64,
    /// Upper error-bar endpoint in data-axis units (`center + SD`, `center + SEM`, `center + (%CV/100)*|center|`, `center + (+Error)`, `UpperLimit`, or `Q3`).
    pub upper: f64,
}

/// Retired legacy-compatibility visual layout enum for [`crate::GroupedTable::replicate_stacking`].
/// Retained for lossless `v17` `.curvebook` deserialization; not exposed in UI.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize)]
pub enum ReplicateStacking {
    /// Display replicate subcolumns (`Y1 .. Yn`) horizontally side-by-side within each row (`row = factor A level`, `subcolumn = subject/replicate`).
    #[default]
    SideBySide,
    /// Display replicates stacked vertically across consecutive rows under a single column.
    Stacked,
}

/// Rigorously reconstructed parametric summary observation from `MeanSdN`, `MeanSemN`, or
/// `MeanCvN` subcolumns (`docs/implementation/data-tables-and-transforms.md` §2.1):
///
/// `SS_within = (n - 1) * SD^2`, where `SD = SEM * sqrt(n)` or `(%CV / 100) * |Mean|`.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct SummarizedPoint {
    /// Sample arithmetic mean in data units.
    pub mean: f64,
    /// Reconstructed sample standard deviation (`>= 0`, finite) in data units (`SD`, `SEM * sqrt(n)`, or `(%CV / 100) * |mean|`).
    pub sd: f64,
    /// Integer replicate count `n >= 1.0` stored as `f64` for exact moment algebra.
    pub n: f64,
    /// Reconstructed within-cell sum of squared deviations `(n - 1) * sd^2` (`0.0` when `n == 1.0`).
    pub ss_within: f64,
    /// Within-cell degrees of freedom `n - 1.0` (`>= 0.0`).
    pub df_within: f64,
}

impl SummarizedPoint {
    /// Maximum integer sample size `N` accepted by [`Self::reconstruct`] (`u32::MAX`), guaranteeing
    /// exact `usize` conversion without silent saturation on both 32-bit (`wasm32`) and 64-bit hosts.
    pub const MAX_SAMPLE_SIZE: f64 = u32::MAX as f64;

    /// Reconstruct `(mean, sd, n, ss_within, df_within)` from a 3-cell subcolumn slice.
    ///
    /// Returns `Ok(None)` when the mean cell is empty or excluded. Flags missing `N`, `N < 1`,
    /// `N > MAX_SAMPLE_SIZE`, fractional `N`, negative/non-finite spread, undefined `%CV` at
    /// `mean == 0`, or overflowing `sd`/`ss_within` as explicit [`SummaryPointError`] diagnostics
    /// rather than silently assuming `N = 1` or saturating downstream integer casts.
    pub fn reconstruct(mode: SubcolumnMode, subcells: &[Cell]) -> Result<Option<Self>, SummaryPointError> {
        if !mode.supports_parametric_moments() {
            return Err(SummaryPointError::NotParametricSummaryMode { mode });
        }
        let Some(mean) = subcells.first().and_then(Cell::active_number) else {
            return Ok(None);
        };
        let spread = subcells.get(1).and_then(Cell::active_number).ok_or(SummaryPointError::MissingSpread)?;
        if !spread.is_finite() || spread < 0.0 {
            return Err(SummaryPointError::NegativeSpread { spread });
        }
        let n = subcells.get(2).and_then(Cell::active_number).ok_or(SummaryPointError::MissingSampleSize)?;
        if !n.is_finite() || n < 1.0 || n.fract() != 0.0 || n > Self::MAX_SAMPLE_SIZE {
            return Err(SummaryPointError::SampleSizeBelowOne { n });
        }
        let sd = match mode {
            SubcolumnMode::MeanSdN => spread,
            SubcolumnMode::MeanSemN => spread * n.sqrt(),
            SubcolumnMode::MeanCvN => {
                if mean == 0.0 {
                    return Err(SummaryPointError::MissingSpread);
                }
                (spread / 100.0) * mean.abs()
            }
            _ => return Err(SummaryPointError::NotParametricSummaryMode { mode }),
        };
        let df_within = n - 1.0;
        let sd_sq = sd * sd;
        let ss_within = df_within * sd_sq;
        if !sd.is_finite() || !sd_sq.is_finite() || !df_within.is_finite() || !ss_within.is_finite() || ss_within < 0.0 {
            return Err(SummaryPointError::SpreadOverflow { spread });
        }
        Ok(Some(Self { mean, sd, n, ss_within, df_within }))
    }
}

#[cfg(test)]
mod parse_import_number_tests {
    use super::parse_import_number;

    #[test]
    fn ascii_fast_path_matches_locale_and_edge_cases() {
        // Plain ASCII numbers under dot-decimal mode
        assert_eq!(parse_import_number("42", '.', None), Some(42.0));
        assert_eq!(parse_import_number("  -3.125  ", '.', Some(',')), Some(-3.125));
        assert_eq!(parse_import_number("+0.5", '.', None), Some(0.5));
        assert_eq!(parse_import_number(".5", '.', None), Some(0.5));
        assert_eq!(parse_import_number("5.", '.', None), Some(5.0));
        assert_eq!(parse_import_number("1.25e-3", '.', None), Some(1.25e-3));
        assert_eq!(parse_import_number("2E+4", '.', None), Some(2.0e4));
        assert!(parse_import_number("-0.0", '.', None).is_some_and(|v| v == 0.0 && v.is_sign_negative()));

        // Non-finite / malformed tokens must still return None
        assert_eq!(parse_import_number("1e1000", '.', None), None);
        assert_eq!(parse_import_number("inf", '.', None), None);
        assert_eq!(parse_import_number("NaN", '.', None), None);
        assert_eq!(parse_import_number(".", '.', None), None);
        assert_eq!(parse_import_number("1.2.3", '.', None), None);
        assert_eq!(parse_import_number("1e", '.', None), None);
        assert_eq!(parse_import_number("", '.', None), None);

        // Comma-decimal mode: integers fast-path, dot-grouped thousands fall through to slow path
        assert_eq!(parse_import_number("-1200", ',', Some('.')), Some(-1200.0));
        assert_eq!(parse_import_number("1.234", ',', Some('.')), Some(1234.0));
        assert_eq!(parse_import_number("1.234,5", ',', Some('.')), Some(1234.5));

        // Slow path: Unicode minus & thousands grouping
        assert_eq!(parse_import_number("\u{2212}1,234.5", '.', Some(',')), Some(-1234.5));
        assert_eq!(parse_import_number("- 42.5", '.', None), Some(-42.5));

        // Nonzero scientific underflow must return None (never silently collapse to 0.0)
        for bad in ["1e-999", "-1e-999", "1.5e-999", "1e-324", "1e-400", "\u{2212}1e-999"] {
            assert_eq!(parse_import_number(bad, '.', None), None, "expected None for underflow {bad:?}");
        }
        assert_eq!(parse_import_number("1,5e-999", ',', Some('.')), None);
        assert_eq!(parse_import_number("1,0e-999", ',', Some('.')), None);

        // Exact zeros and representable subnormals must remain Some(...)
        for zero in ["0", "0.0", "-0", "-0.0", "0e5", "0e-999", "0.0E+999"] {
            assert!(parse_import_number(zero, '.', None).is_some_and(|v| v == 0.0), "expected Some(0.0) for {zero:?}");
        }
        assert!(parse_import_number("0,0e999", ',', Some('.')).is_some_and(|v| v == 0.0));
        assert_eq!(parse_import_number("5e-324", '.', None), Some(5e-324));
    }

    #[test]
    fn resolve_delimited_number_separators_preserves_single_cell_parity_and_overrides_dot_blocks() {
        use super::resolve_delimited_number_separators;

        // Single-cell `"12.34"` under comma locale stays comma-decimal (matches `table.setCell` / CB-125).
        let single = resolve_delimited_number_separators(["12.34"], ';', ',');
        assert_eq!(single.decimal_separator, ',');
        assert!(!single.overrode_comma_decimal_to_dot);

        // Multi-token dot-decimal block overrides comma locale with warning flag (`CB-1538`).
        let block = resolve_delimited_number_separators(["1.234", "0.567", "12.34", "2.5", "1.250"], '\t', ',');
        assert_eq!(block.decimal_separator, '.');
        assert_eq!(block.thousands_separator, None);
        assert!(block.overrode_comma_decimal_to_dot);

        // Ambiguous 3-decimal block keeps comma-decimal locale.
        let amb = resolve_delimited_number_separators(["1.234", "5.678"], '\t', ',');
        assert_eq!(amb.decimal_separator, ',');
        assert_eq!(amb.thousands_separator, Some('.'));
        assert!(!amb.overrode_comma_decimal_to_dot);
    }

    #[test]
    fn leading_zero_integer_token_classification_matches_id_contract() {
        use super::is_leading_zero_integer_token;

        for yes in ["00123", "0007", "0042", "00", "000", "+0042", "-0042", "\u{2212}0042", "  00123  "] {
            assert!(is_leading_zero_integer_token(yes, false), "expected true for {yes:?}");
            assert!(is_leading_zero_integer_token(yes, true), "expected true (strip_asterisk) for {yes:?}");
        }
        for starred in ["0042*", "*0042", "*0042*", "+0042*", "-0042*"] {
            assert!(is_leading_zero_integer_token(starred, true), "expected true (strip_asterisk) for {starred:?}");
            assert!(!is_leading_zero_integer_token(starred, false), "expected false (!strip_asterisk) for {starred:?}");
        }
        for no in ["", "   ", "0", "-0", "+0", "\u{2212}0", "0*", "-0*", "0.5", "0,5", "0.0", "0,0", "0e3", "0E-3", "00.5", "00e3", "7", "42", "123"]
        {
            assert!(!is_leading_zero_integer_token(no, false), "expected false for {no:?}");
            assert!(!is_leading_zero_integer_token(no, true), "expected false (strip_asterisk) for {no:?}");
        }
    }

    #[test]
    fn explicit_bounds_rejects_n_lt_2_and_center_outside_limits() {
        use super::{Cell, ExplicitErrorBounds, SubcolumnMode};

        // Parametric N < 2 modes must not expose an error interval.
        for mode in [SubcolumnMode::MeanSdN, SubcolumnMode::MeanSemN, SubcolumnMode::MeanCvN] {
            let n1 = [Cell::number(10.0), Cell::number(2.0), Cell::number(1.0)];
            assert_eq!(mode.explicit_bounds(&n1), None, "{mode:?} with N=1 must return None");
            let n2 = [Cell::number(10.0), Cell::number(2.0), Cell::number(2.0)];
            assert!(mode.explicit_bounds(&n2).is_some(), "{mode:?} with N=2 must return Some");
        }

        // UpperLowerLimits and MedianIqr must require lower <= center <= upper.
        for mode in [SubcolumnMode::UpperLowerLimits, SubcolumnMode::MedianIqr] {
            assert_eq!(mode.explicit_bounds(&[Cell::number(5.0), Cell::number(8.0), Cell::number(12.0)]), None, "{mode:?} center < lower");
            assert_eq!(mode.explicit_bounds(&[Cell::number(15.0), Cell::number(8.0), Cell::number(12.0)]), None, "{mode:?} center > upper");
            assert_eq!(
                mode.explicit_bounds(&[Cell::number(8.0), Cell::number(8.0), Cell::number(12.0)]),
                Some(ExplicitErrorBounds { center: 8.0, lower: 8.0, upper: 12.0 })
            );
            assert_eq!(
                mode.explicit_bounds(&[Cell::number(12.0), Cell::number(8.0), Cell::number(12.0)]),
                Some(ExplicitErrorBounds { center: 12.0, lower: 8.0, upper: 12.0 })
            );
            // 1-ULP boundary rounding (e.g., 0.3 vs 0.1 + 0.2) is accepted and snapped to lower <= center <= upper.
            assert_eq!(
                mode.explicit_bounds(&[Cell::number(0.3), Cell::number(0.1 + 0.2), Cell::number(1.0)]),
                Some(ExplicitErrorBounds { center: 0.3, lower: 0.3, upper: 1.0 })
            );
        }
    }
}
