//! Locale-safe bounded dimension and arithmetic expression evaluator (`pt`, `mm`, `cm`, `in`, `px`)
//! converting user-entered inspector strings (e.g. `89 mm`, `3,5 in`, `180 / 2`) into canonical
//! `f64` PostScript points (`1 in = 72 pt`).

use std::fmt;

use serde::{Deserialize, Serialize};

const PT_PER_INCH: f64 = 72.0;
const PT_PER_MM: f64 = 72.0 / 25.4;
const PT_PER_CM: f64 = 72.0 / 2.54;
const DEFAULT_DPI: f64 = 96.0;
const MAX_INPUT_BYTES: usize = 256;
const MAX_TOKENS: usize = 64;
const MAX_NESTING_DEPTH: usize = 16;

/// Decimal/thousands separator convention for parsing dimension expressions.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DecimalLocale {
    /// Period decimal separator (`.`) with optional comma thousands grouping (`,`).
    #[default]
    DotComma,
    /// Comma decimal separator (`,`) with optional period thousands grouping (`.`).
    CommaSemicolon,
}

/// Physical or pixel unit recognized by [`eval_dimension_pt`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum DimensionUnit {
    #[default]
    Points,
    Millimeters,
    Centimeters,
    Inches,
    Pixels,
}

impl DimensionUnit {
    /// Exact PostScript points per single unit at `dpi` (defaults to `96.0` for non-finite/non-positive DPI).
    #[must_use]
    pub fn pt_per_unit(self, dpi: f64) -> f64 {
        let safe_dpi = if dpi.is_finite() && dpi > 0.0 { dpi } else { DEFAULT_DPI };
        match self {
            Self::Points => 1.0,
            Self::Millimeters => PT_PER_MM,
            Self::Centimeters => PT_PER_CM,
            Self::Inches => PT_PER_INCH,
            Self::Pixels => PT_PER_INCH / safe_dpi,
        }
    }

    /// Parse a unit suffix case-insensitively.
    #[must_use]
    pub fn parse_suffix(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "pt" | "pts" | "point" | "points" => Some(Self::Points),
            "mm" | "millimeter" | "millimeters" | "millimetre" | "millimetres" => Some(Self::Millimeters),
            "cm" | "centimeter" | "centimeters" | "centimetre" | "centimetres" => Some(Self::Centimeters),
            "in" | "inch" | "inches" | "\"" => Some(Self::Inches),
            "px" | "pixel" | "pixels" => Some(Self::Pixels),
            _ => None,
        }
    }
}

/// Evaluation options for [`eval_dimension_pt`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct UnitExprOptions {
    pub locale: DecimalLocale,
    pub default_unit: DimensionUnit,
    pub dpi: f64,
}

impl Default for UnitExprOptions {
    fn default() -> Self {
        Self { locale: DecimalLocale::DotComma, default_unit: DimensionUnit::Points, dpi: DEFAULT_DPI }
    }
}

/// Typed failure returned by [`eval_dimension_pt`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UnitExprError {
    EmptyInput,
    InputTooLong { len: usize, max: usize },
    TooManyTokens { max: usize },
    NestingTooDeep { max: usize },
    InvalidNumber(String),
    UnknownUnit(String),
    UnexpectedToken(String),
    UnmatchedParen,
    IncompatibleUnits,
    DivisionByZero,
    NonFiniteResult,
}

impl fmt::Display for UnitExprError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::EmptyInput => write!(f, "empty dimension expression"),
            Self::InputTooLong { len, max } => write!(f, "dimension expression too long ({len} > {max} bytes)"),
            Self::TooManyTokens { max } => write!(f, "dimension expression exceeds {max} tokens"),
            Self::NestingTooDeep { max } => write!(f, "dimension expression exceeds {max} levels of parentheses"),
            Self::InvalidNumber(s) => write!(f, "invalid number `{s}`"),
            Self::UnknownUnit(u) => write!(f, "unknown dimension unit `{u}`"),
            Self::UnexpectedToken(t) => write!(f, "unexpected token `{t}`"),
            Self::UnmatchedParen => write!(f, "unmatched parenthesis"),
            Self::IncompatibleUnits => write!(f, "incompatible units in expression"),
            Self::DivisionByZero => write!(f, "division by zero"),
            Self::NonFiniteResult => write!(f, "expression evaluated to a non-finite number"),
        }
    }
}

impl std::error::Error for UnitExprError {}

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Number(f64),
    Unit(DimensionUnit),
    Plus,
    Minus,
    Star,
    Slash,
    LParen,
    RParen,
}

/// Evaluate a bounded, locale-safe dimension/math expression (supporting `pt`, `mm`, `cm`, `in`, `px`
/// and `+`, `-`, `*`, `/`, parentheses) into canonical PostScript points (`f64`).
pub fn eval_dimension_pt(input: &str, opts: UnitExprOptions) -> Result<f64, UnitExprError> {
    if input.len() > MAX_INPUT_BYTES {
        return Err(UnitExprError::InputTooLong { len: input.len(), max: MAX_INPUT_BYTES });
    }
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(UnitExprError::EmptyInput);
    }
    let tokens = tokenize(trimmed, opts.locale)?;
    if tokens.is_empty() {
        return Err(UnitExprError::EmptyInput);
    }
    let mut parser = Parser { tokens: &tokens, pos: 0, depth: 0, opts };
    let val = parser.parse_expr()?;
    if let Some(tok) = parser.peek() {
        return Err(UnitExprError::UnexpectedToken(format!("{tok:?}")));
    }
    let pt = if val.has_unit { val.value } else { val.value * opts.default_unit.pt_per_unit(opts.dpi) };
    if pt.is_finite() { Ok(if pt == 0.0 { 0.0 } else { pt }) } else { Err(UnitExprError::NonFiniteResult) }
}

fn tokenize(input: &str, locale: DecimalLocale) -> Result<Vec<Token>, UnitExprError> {
    let mut tokens = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;

    while let Some(&ch) = chars.get(i) {
        if ch.is_whitespace() {
            i += 1;
            continue;
        }
        if tokens.len() >= MAX_TOKENS {
            return Err(UnitExprError::TooManyTokens { max: MAX_TOKENS });
        }
        match ch {
            '+' => {
                tokens.push(Token::Plus);
                i += 1;
            }
            '-' | '\u{2212}' => {
                tokens.push(Token::Minus);
                i += 1;
            }
            '*' | '\u{00d7}' => {
                tokens.push(Token::Star);
                i += 1;
            }
            '/' | '\u{00f7}' => {
                tokens.push(Token::Slash);
                i += 1;
            }
            '(' => {
                tokens.push(Token::LParen);
                i += 1;
            }
            ')' => {
                tokens.push(Token::RParen);
                i += 1;
            }
            '"' => {
                tokens.push(Token::Unit(DimensionUnit::Inches));
                i += 1;
            }
            c if c.is_ascii_digit() || is_leading_decimal(c, locale) => {
                let (num, next_i) = read_number(&chars, i, locale)?;
                tokens.push(Token::Number(num));
                i = next_i;
            }
            c if c.is_ascii_alphabetic() => {
                let mut ident = String::new();
                while let Some(&ic) = chars.get(i)
                    && ic.is_ascii_alphabetic()
                {
                    ident.push(ic);
                    i += 1;
                }
                let unit = DimensionUnit::parse_suffix(&ident).ok_or(UnitExprError::UnknownUnit(ident))?;
                tokens.push(Token::Unit(unit));
            }
            other => {
                return Err(UnitExprError::UnexpectedToken(other.to_string()));
            }
        }
    }
    Ok(tokens)
}

const fn is_leading_decimal(c: char, locale: DecimalLocale) -> bool {
    match locale {
        DecimalLocale::DotComma => c == '.',
        DecimalLocale::CommaSemicolon => c == ',',
    }
}

fn read_number(chars: &[char], start: usize, locale: DecimalLocale) -> Result<(f64, usize), UnitExprError> {
    let mut raw = String::new();
    let mut i = start;
    while let Some(&c) = chars.get(i) {
        if c.is_ascii_digit() || c == '.' || c == ',' {
            raw.push(c);
            i += 1;
        } else {
            break;
        }
    }
    let parsed = parse_locale_number(&raw, locale)?;
    Ok((parsed, i))
}

fn parse_locale_number(raw: &str, locale: DecimalLocale) -> Result<f64, UnitExprError> {
    let (dec_sep, grp_sep) = match locale {
        DecimalLocale::DotComma => ('.', ','),
        DecimalLocale::CommaSemicolon => (',', '.'),
    };
    let dec_count = raw.chars().filter(|&c| c == dec_sep).count();
    if dec_count > 1 {
        return Err(UnitExprError::InvalidNumber(raw.to_owned()));
    }

    let (int_part, frac_part) = match raw.split_once(dec_sep) {
        Some((a, b)) => (a, Some(b)),
        None => (raw, None),
    };

    if let Some(frac) = frac_part
        && (frac.contains(grp_sep) || !frac.chars().all(|c| c.is_ascii_digit()))
    {
        return Err(UnitExprError::InvalidNumber(raw.to_owned()));
    }

    let clean_int = if int_part.contains(grp_sep) {
        let mut groups = int_part.split(grp_sep);
        let first = groups.next().unwrap_or("");
        if first.is_empty() || first.len() > 3 || !first.chars().all(|c| c.is_ascii_digit()) {
            return Err(UnitExprError::InvalidNumber(raw.to_owned()));
        }
        let mut assembled = String::from(first);
        let mut saw_group = false;
        for g in groups {
            if g.len() != 3 || !g.chars().all(|c| c.is_ascii_digit()) {
                return Err(UnitExprError::InvalidNumber(raw.to_owned()));
            }
            assembled.push_str(g);
            saw_group = true;
        }
        if !saw_group {
            return Err(UnitExprError::InvalidNumber(raw.to_owned()));
        }
        assembled
    } else {
        if !int_part.chars().all(|c| c.is_ascii_digit()) {
            return Err(UnitExprError::InvalidNumber(raw.to_owned()));
        }
        int_part.to_owned()
    };

    let normalized = match frac_part {
        Some(f) if clean_int.is_empty() && f.is_empty() => return Err(UnitExprError::InvalidNumber(raw.to_owned())),
        Some(f) => format!("{clean_int}.{f}"),
        None => clean_int,
    };
    let val = normalized.parse::<f64>().map_err(|_| UnitExprError::InvalidNumber(raw.to_owned()))?;
    if val.is_finite() { Ok(val) } else { Err(UnitExprError::NonFiniteResult) }
}

#[derive(Debug, Clone, Copy)]
struct Qty {
    value: f64,
    has_unit: bool,
}

struct Parser<'a> {
    tokens: &'a [Token],
    pos: usize,
    depth: usize,
    opts: UnitExprOptions,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<&'a Token> {
        self.tokens.get(self.pos)
    }

    fn bump(&mut self) -> Option<&'a Token> {
        let tok = self.tokens.get(self.pos)?;
        self.pos += 1;
        Some(tok)
    }

    fn parse_expr(&mut self) -> Result<Qty, UnitExprError> {
        let mut lhs = self.parse_term()?;
        while let Some(op) = self.peek() {
            let is_add = match op {
                Token::Plus => true,
                Token::Minus => false,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_term()?;
            lhs = self.combine_additive(lhs, rhs, is_add)?;
        }
        Ok(lhs)
    }

    fn combine_additive(&self, lhs: Qty, rhs: Qty, is_add: bool) -> Result<Qty, UnitExprError> {
        let (a, b, has_unit) = match (lhs.has_unit, rhs.has_unit) {
            (true, true) => (lhs.value, rhs.value, true),
            (true, false) => (lhs.value, rhs.value * self.opts.default_unit.pt_per_unit(self.opts.dpi), true),
            (false, true) => (lhs.value * self.opts.default_unit.pt_per_unit(self.opts.dpi), rhs.value, true),
            (false, false) => (lhs.value, rhs.value, false),
        };
        let value = if is_add { a + b } else { a - b };
        if !value.is_finite() {
            return Err(UnitExprError::NonFiniteResult);
        }
        Ok(Qty { value, has_unit })
    }

    fn parse_term(&mut self) -> Result<Qty, UnitExprError> {
        let mut lhs = self.parse_unary()?;
        while let Some(op) = self.peek() {
            let is_mul = match op {
                Token::Star => true,
                Token::Slash => false,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary()?;
            lhs = if is_mul {
                if lhs.has_unit && rhs.has_unit {
                    return Err(UnitExprError::IncompatibleUnits);
                }
                let value = lhs.value * rhs.value;
                if !value.is_finite() {
                    return Err(UnitExprError::NonFiniteResult);
                }
                Qty { value, has_unit: lhs.has_unit || rhs.has_unit }
            } else {
                if rhs.value == 0.0 {
                    return Err(UnitExprError::DivisionByZero);
                }
                if !lhs.has_unit && rhs.has_unit {
                    return Err(UnitExprError::IncompatibleUnits);
                }
                let value = lhs.value / rhs.value;
                if !value.is_finite() {
                    return Err(UnitExprError::NonFiniteResult);
                }
                Qty { value, has_unit: lhs.has_unit && !rhs.has_unit }
            };
        }
        Ok(lhs)
    }

    fn parse_unary(&mut self) -> Result<Qty, UnitExprError> {
        match self.peek() {
            Some(Token::Plus) => {
                self.bump();
                self.parse_unary()
            }
            Some(Token::Minus) => {
                self.bump();
                let mut inner = self.parse_unary()?;
                inner.value = -inner.value;
                Ok(inner)
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Result<Qty, UnitExprError> {
        let base = match self.bump() {
            Some(Token::Number(n)) => Qty { value: *n, has_unit: false },
            Some(Token::LParen) => {
                self.depth += 1;
                if self.depth > MAX_NESTING_DEPTH {
                    return Err(UnitExprError::NestingTooDeep { max: MAX_NESTING_DEPTH });
                }
                let inner = self.parse_expr()?;
                match self.bump() {
                    Some(Token::RParen) => {
                        self.depth -= 1;
                        inner
                    }
                    _ => return Err(UnitExprError::UnmatchedParen),
                }
            }
            Some(other) => return Err(UnitExprError::UnexpectedToken(format!("{other:?}"))),
            None => return Err(UnitExprError::EmptyInput),
        };

        if let Some(Token::Unit(unit)) = self.peek() {
            let u = *unit;
            self.bump();
            if base.has_unit {
                return Err(UnitExprError::IncompatibleUnits);
            }
            let value = base.value * u.pt_per_unit(self.opts.dpi);
            if !value.is_finite() {
                return Err(UnitExprError::NonFiniteResult);
            }
            Ok(Qty { value, has_unit: true })
        } else {
            Ok(base)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn evaluates_units_and_arithmetic_in_both_locales() {
        let dot = UnitExprOptions::default();
        let mm = eval_dimension_pt("89 mm", dot).unwrap();
        assert!((mm - 89.0 * PT_PER_MM).abs() < 1e-9);
        assert!((eval_dimension_pt("3.5 in", dot).unwrap() - 252.0).abs() < 1e-9);
        assert!((eval_dimension_pt("180 / 2", dot).unwrap() - 90.0).abs() < 1e-9);
        assert!((eval_dimension_pt("2.54 cm", dot).unwrap() - 72.0).abs() < 1e-9);
        assert!((eval_dimension_pt("96 px", dot).unwrap() - 72.0).abs() < 1e-9);

        let comma = UnitExprOptions { locale: DecimalLocale::CommaSemicolon, ..Default::default() };
        assert!((eval_dimension_pt("3,5 in", comma).unwrap() - 252.0).abs() < 1e-9);
        assert!((eval_dimension_pt("1.000,5 pt", comma).unwrap() - 1000.5).abs() < 1e-9);
        assert_eq!(eval_dimension_pt("10 / 0", dot), Err(UnitExprError::DivisionByZero));
    }
}
