use curvebook_doc::{Cell, CellValue, SubcolumnMode, TableKind, XColumnMode, XTimeDisplayFormat};
use curvebook_format_core::error::{ImportWarning, ImportWarningKind};
use curvebook_format_core::xml::XmlElement;

use crate::export::{is_curvebook_created_label, is_legacy_curvebook_created_label};
use crate::richtext::{attr_ci, pzfx_element_has_nonempty_script, pzfx_element_to_markup, pzfx_element_to_plain_text};

use super::sheet_id::{clamp_title, is_truthy_attr};
use super::summary_format::{detect_decimal_separator_attr, extract_element_title, table_attr_or_x_prop};
use super::{OrderedTableEntry, ParsedYColumn};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum EvFormatRole {
    AsteriskAfter,
    AsteriskBefore,
    AsteriskEither,
    NonNumericOrBlank,
    SubcolumnModeFallback,
    Unspecified,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct CellParseOptions {
    pub(super) ev_role: EvFormatRole,
    pub(super) column_excluded: bool,
    pub(super) preserve_leading_zeros: bool,
}

impl Default for CellParseOptions {
    fn default() -> Self {
        Self { ev_role: EvFormatRole::Unspecified, column_excluded: false, preserve_leading_zeros: false }
    }
}

pub(super) fn classify_ev_format(raw: Option<&str>) -> EvFormatRole {
    let trimmed = raw.map(str::trim).unwrap_or("");
    if trimmed.is_empty() {
        return EvFormatRole::Unspecified;
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "asteriskafternumber" | "asteriskafter" | "asterisk-after" => EvFormatRole::AsteriskAfter,
        "asteriskbeforenumber" | "asteriskbefore" | "asterisk-before" => EvFormatRole::AsteriskBefore,
        "asterisk" | "asteriskbeforeorafter" => EvFormatRole::AsteriskEither,
        "blank" | "workingwithexcluded" | "workingwith" | "exclude" | "empty" => EvFormatRole::NonNumericOrBlank,
        _ => EvFormatRole::SubcolumnModeFallback,
    }
}

pub(super) fn element_is_excluded(el: &XmlElement) -> bool {
    is_truthy_attr(el.attr("Excluded"))
}

fn strip_asterisk_for_ev(trimmed: &str, ev_role: EvFormatRole, attr_excluded: bool) -> (&str, bool) {
    match ev_role {
        EvFormatRole::AsteriskAfter => {
            if let Some(core) = trimmed.strip_suffix('*') {
                return (core.trim(), true);
            }
        }
        EvFormatRole::AsteriskBefore => {
            if let Some(core) = trimmed.strip_prefix('*') {
                return (core.trim(), true);
            }
        }
        EvFormatRole::AsteriskEither => {
            if let Some(core) = trimmed.strip_suffix('*').or_else(|| trimmed.strip_prefix('*')) {
                return (core.trim(), true);
            }
        }
        EvFormatRole::NonNumericOrBlank => {}
        EvFormatRole::Unspecified | EvFormatRole::SubcolumnModeFallback => {
            if attr_excluded && let Some(core) = trimmed.strip_suffix('*').or_else(|| trimmed.strip_prefix('*')) {
                return (core.trim(), true);
            }
        }
    }
    (trimmed, false)
}

/// Decimal-separator evidence of one table, collected once and reused while its columns are parsed.
#[derive(Debug, Clone, Default)]
pub(super) struct TableDecimalEvidence {
    pub(super) table_ev: DecimalEvidence,
    pub(super) x_ev: Option<DecimalEvidence>,
    pub(super) x_adv_ev: Option<DecimalEvidence>,
    pub(super) y_evs: Vec<DecimalEvidence>,
}

#[derive(Debug, Clone, Default)]
pub(super) struct DocImportContext {
    /// See [`crate::export::is_legacy_curvebook_created_label`].
    pub(super) legacy_curvebook_layout: bool,
    /// CurveBook wrote the file, and it always writes numbers with a decimal point.
    pub(super) written_by_curvebook: bool,
    pub(super) root_decimal_comma: Option<bool>,
    pub(super) doc_evidence: DecimalEvidence,
    pub(super) table_evidences: Vec<TableDecimalEvidence>,
}

impl DocImportContext {
    /// Everything known about the decimal separator inside `el`, a table or info sheet.
    pub(super) fn numeric_scope(&self, el: &XmlElement, table_ev: DecimalEvidence) -> NumericParseScope {
        NumericParseScope {
            table_ev,
            doc_ev: self.doc_evidence,
            explicit_decimal_comma: detect_decimal_separator_attr(el).or(self.root_decimal_comma),
            written_by_curvebook: self.written_by_curvebook,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DecimalEvidence {
    dot: usize,
    comma: usize,
    /// The part of `dot` made up of lone `ddd.ddd` tokens, which are thousands groups in a decimal-comma file.
    lone_dot: usize,
    /// Dots seen only in series attributes, which need not follow the separator of the cells.
    attr_dot: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum EvidenceBias {
    None,
    Dot,
    Comma,
    Conflicting,
}

impl DecimalEvidence {
    fn record(&mut self, class: PzfxTokenClass) {
        match class {
            PzfxTokenClass::DotNumber(_) => self.dot = self.dot.saturating_add(1),
            PzfxTokenClass::AmbiguousThreeDigitDot { .. } => {
                self.dot = self.dot.saturating_add(1);
                self.lone_dot = self.lone_dot.saturating_add(1);
            }
            PzfxTokenClass::CommaNumber(_) => self.comma = self.comma.saturating_add(1),
            PzfxTokenClass::Empty
            | PzfxTokenClass::PlainText
            | PzfxTokenClass::NeutralNumber(_)
            | PzfxTokenClass::AmbiguousThreeDigitComma { .. }
            | PzfxTokenClass::MalformedNumeric => {}
        }
    }

    fn merge(&mut self, other: Self) {
        self.dot = self.dot.saturating_add(other.dot);
        self.comma = self.comma.saturating_add(other.comma);
        self.lone_dot = self.lone_dot.saturating_add(other.lone_dot);
        self.attr_dot = self.attr_dot.saturating_add(other.attr_dot);
    }

    /// Read a lone `ddd,ddd` as thousands, flagged as a guess when only series attributes suggest it.
    const fn thousands(self) -> AmbiguousCommaResolution {
        AmbiguousCommaResolution::Thousands { warned_zero_context: self.dot == 0 }
    }

    const fn bias(self) -> EvidenceBias {
        // Beside decimal commas, lone `ddd.ddd` tokens are read as thousands and contradict nothing.
        let dots = if self.comma > 0 { self.dot.saturating_sub(self.lone_dot) } else { self.dot };
        Self::bias_of(dots > 0 || self.attr_dot > 0, self.comma > 0)
    }

    /// What the cells say about a lone `ddd.ddd` token, leaving out the tokens in question.
    const fn bias_for_lone_dot(self) -> EvidenceBias {
        Self::bias_of(self.dot > self.lone_dot, self.comma > 0)
    }

    const fn bias_of(dot: bool, comma: bool) -> EvidenceBias {
        match (dot, comma) {
            (false, false) => EvidenceBias::None,
            (true, false) => EvidenceBias::Dot,
            (false, true) => EvidenceBias::Comma,
            (true, true) => EvidenceBias::Conflicting,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct NumericParseScope {
    pub(super) table_ev: DecimalEvidence,
    pub(super) doc_ev: DecimalEvidence,
    pub(super) explicit_decimal_comma: Option<bool>,
    pub(super) written_by_curvebook: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ColumnParseContext {
    col_ev: DecimalEvidence,
    table_ev: DecimalEvidence,
    doc_ev: DecimalEvidence,
    col_decimals: Option<usize>,
    explicit_decimal_comma: Option<bool>,
    written_by_curvebook: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SubcolumnNumericStats {
    numeric_looking_kept_as_text: usize,
    script_numeric_kept_as_text: usize,
    ambiguous_via_decimals_attr: usize,
    ambiguous_zero_context_thousands: usize,
    lone_dot_as_thousands: usize,
    lone_dot_as_decimal: usize,
}

impl SubcolumnNumericStats {
    fn merge(&mut self, other: Self) {
        self.numeric_looking_kept_as_text = self.numeric_looking_kept_as_text.saturating_add(other.numeric_looking_kept_as_text);
        self.script_numeric_kept_as_text = self.script_numeric_kept_as_text.saturating_add(other.script_numeric_kept_as_text);
        self.ambiguous_via_decimals_attr = self.ambiguous_via_decimals_attr.saturating_add(other.ambiguous_via_decimals_attr);
        self.ambiguous_zero_context_thousands = self.ambiguous_zero_context_thousands.saturating_add(other.ambiguous_zero_context_thousands);
        self.lone_dot_as_thousands = self.lone_dot_as_thousands.saturating_add(other.lone_dot_as_thousands);
        self.lone_dot_as_decimal = self.lone_dot_as_decimal.saturating_add(other.lone_dot_as_decimal);
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) enum PzfxTokenClass {
    Empty,
    PlainText,
    NeutralNumber(f64),
    DotNumber(f64),
    CommaNumber(f64),
    AmbiguousThreeDigitComma { as_decimal: f64, as_thousands: f64 },
    AmbiguousThreeDigitDot { as_decimal: f64, as_thousands: f64 },
    MalformedNumeric,
}

#[derive(Debug, Clone, Copy)]
enum AmbiguousCommaResolution {
    Decimal { warned_via_decimals_attr: bool },
    Thousands { warned_zero_context: bool },
    ConflictingKeepText,
}

/// Reading of a lone `ddd.ddd` token, and whether the rest of the file leaves room for doubt.
#[derive(Debug, Clone, Copy)]
struct LoneDotResolution {
    thousands: bool,
    warned: bool,
}

fn split_sign_mantissa_exponent(trimmed: &str) -> Option<(&str, &str, &str)> {
    let (sign, after_sign) = if let Some(rest) = trimmed.strip_prefix('+') {
        ("+", rest)
    } else if let Some(rest) = trimmed.strip_prefix('-') {
        ("-", rest)
    } else {
        ("", trimmed)
    };
    let (mantissa, exp_suffix) = if let Some(pos) = after_sign.find(['e', 'E']) {
        let mant = after_sign.get(..pos)?;
        let exp_full = after_sign.get(pos..)?;
        let exp_body = exp_full.get(1..)?;
        let exp_digits = exp_body.strip_prefix(['+', '-']).unwrap_or(exp_body);
        if exp_digits.is_empty() || !exp_digits.bytes().all(|b| b.is_ascii_digit()) {
            return None;
        }
        (mant, exp_full)
    } else {
        (after_sign, "")
    };
    if mantissa.is_empty() || !mantissa.bytes().any(|b| b.is_ascii_digit()) || !mantissa.bytes().all(|b| b.is_ascii_digit() || b == b'.' || b == b',')
    {
        return None;
    }
    Some((sign, mantissa, exp_suffix))
}

fn is_grouped_thousands(part: &str, sep: char, min_groups_after_first: usize) -> bool {
    let mut groups = part.split(sep);
    let Some(first) = groups.next() else {
        return false;
    };
    if !(1..=3).contains(&first.len()) || first.starts_with('0') || !first.bytes().all(|b| b.is_ascii_digit()) {
        return false;
    }
    let mut tail_count = 0_usize;
    for group in groups {
        if group.len() != 3 || !group.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        tail_count += 1;
    }
    tail_count >= min_groups_after_first
}

fn mantissa_is_exact_zero(mantissa: &str) -> bool {
    mantissa.bytes().all(|b| b == b'0' || b == b'.' || b == b',')
}

/// Parse `s` as a finite `f64`, rejecting nonzero inputs that underflow to `0.0` (e.g. `1e-999`).
fn parse_finite_no_underflow(s: &str, exact_zero: bool) -> Option<f64> {
    s.parse::<f64>().ok().filter(|v| v.is_finite() && (*v != 0.0 || exact_zero))
}

fn parse_finite_assembled(sign: &str, int_digits: &str, frac_digits: Option<&str>, exp_suffix: &str) -> Option<f64> {
    let cap = sign
        .len()
        .saturating_add(int_digits.len())
        .saturating_add(frac_digits.map_or(0, |f| f.len().saturating_add(1)))
        .saturating_add(exp_suffix.len());
    let mut buf = String::with_capacity(cap);
    buf.push_str(sign);
    buf.push_str(int_digits);
    if let Some(frac) = frac_digits {
        buf.push('.');
        buf.push_str(frac);
    }
    buf.push_str(exp_suffix);
    let exact_zero = int_digits.bytes().all(|b| b == b'0') && frac_digits.is_none_or(|f| f.bytes().all(|b| b == b'0'));
    parse_finite_no_underflow(&buf, exact_zero)
}

fn classify_mixed_dot_and_comma(sign: &str, mantissa: &str, exp_suffix: &str, dots: usize, commas: usize) -> PzfxTokenClass {
    if dots == 1
        && let Some((int_part, frac_part)) = mantissa.split_once('.')
        && !frac_part.is_empty()
        && frac_part.bytes().all(|b| b.is_ascii_digit())
        && is_grouped_thousands(int_part, ',', 1)
    {
        let int_digits: String = int_part.bytes().filter(|&b| b != b',').map(char::from).collect();
        return parse_finite_assembled(sign, &int_digits, Some(frac_part), exp_suffix)
            .map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::DotNumber);
    }
    if commas == 1
        && let Some((int_part, frac_part)) = mantissa.split_once(',')
        && !frac_part.is_empty()
        && frac_part.bytes().all(|b| b.is_ascii_digit())
        && is_grouped_thousands(int_part, '.', 1)
    {
        let int_digits: String = int_part.bytes().filter(|&b| b != b'.').map(char::from).collect();
        return parse_finite_assembled(sign, &int_digits, Some(frac_part), exp_suffix)
            .map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::CommaNumber);
    }
    PzfxTokenClass::MalformedNumeric
}

fn classify_single_comma(sign: &str, mantissa: &str, exp_suffix: &str) -> PzfxTokenClass {
    let Some((int_part, frac_part)) = mantissa.split_once(',') else {
        return PzfxTokenClass::MalformedNumeric;
    };
    if int_part.is_empty() || frac_part.is_empty() {
        return PzfxTokenClass::MalformedNumeric;
    }
    if exp_suffix.is_empty() && is_grouped_thousands(mantissa, ',', 1) {
        let joined = format!("{int_part}{frac_part}");
        if let (Some(as_decimal), Some(as_thousands)) =
            (parse_finite_assembled(sign, int_part, Some(frac_part), ""), parse_finite_assembled(sign, &joined, None, ""))
        {
            return PzfxTokenClass::AmbiguousThreeDigitComma { as_decimal, as_thousands };
        }
        return PzfxTokenClass::MalformedNumeric;
    }
    parse_finite_assembled(sign, int_part, Some(frac_part), exp_suffix).map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::CommaNumber)
}

fn classify_single_dot(trimmed: &str, sign: &str, mantissa: &str, exp_suffix: &str) -> PzfxTokenClass {
    let Some(as_decimal) = parse_finite_no_underflow(trimmed, mantissa_is_exact_zero(mantissa)) else {
        return PzfxTokenClass::MalformedNumeric;
    };
    if exp_suffix.is_empty()
        && is_grouped_thousands(mantissa, '.', 1)
        && let Some((int_part, frac_part)) = mantissa.split_once('.')
        && let Some(as_thousands) = parse_finite_assembled(sign, &format!("{int_part}{frac_part}"), None, "")
    {
        return PzfxTokenClass::AmbiguousThreeDigitDot { as_decimal, as_thousands };
    }
    PzfxTokenClass::DotNumber(as_decimal)
}

pub(crate) fn classify_pzfx_numeric_token(raw: &str) -> PzfxTokenClass {
    let trimmed_raw = raw.trim();
    if trimmed_raw.is_empty() {
        return PzfxTokenClass::Empty;
    }
    let normalized_minus;
    let trimmed = if trimmed_raw.contains('\u{2212}') {
        normalized_minus = trimmed_raw.replace('\u{2212}', "-");
        normalized_minus.as_str()
    } else {
        trimmed_raw
    };
    let Some((sign, mantissa, exp_suffix)) = split_sign_mantissa_exponent(trimmed) else {
        return PzfxTokenClass::PlainText;
    };
    let dots = mantissa.bytes().filter(|&b| b == b'.').count();
    let commas = mantissa.bytes().filter(|&b| b == b',').count();
    match (commas, dots) {
        (0, 0) => parse_finite_no_underflow(trimmed, mantissa_is_exact_zero(mantissa))
            .map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::NeutralNumber),
        (0, 1) => classify_single_dot(trimmed, sign, mantissa, exp_suffix),
        (0, _) => {
            if exp_suffix.is_empty() && is_grouped_thousands(mantissa, '.', 2) {
                let digits: String = mantissa.bytes().filter(|&b| b != b'.').map(char::from).collect();
                parse_finite_assembled(sign, &digits, None, "").map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::CommaNumber)
            } else {
                PzfxTokenClass::MalformedNumeric
            }
        }
        (1, 0) => classify_single_comma(sign, mantissa, exp_suffix),
        (_, 0) => {
            if exp_suffix.is_empty() && is_grouped_thousands(mantissa, ',', 2) {
                let digits: String = mantissa.bytes().filter(|&b| b != b',').map(char::from).collect();
                parse_finite_assembled(sign, &digits, None, "").map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::DotNumber)
            } else {
                PzfxTokenClass::MalformedNumeric
            }
        }
        _ => classify_mixed_dot_and_comma(sign, mantissa, exp_suffix, dots, commas),
    }
}

fn resolve_ambiguous_three_digit_comma(ctx: ColumnParseContext) -> AmbiguousCommaResolution {
    if let Some(is_comma) = ctx.explicit_decimal_comma {
        return if is_comma {
            AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: false }
        } else {
            AmbiguousCommaResolution::Thousands { warned_zero_context: false }
        };
    }
    // In a table of decimal commas, the column's lone `ddd.ddd` tokens are thousands and prove no decimal point.
    let lone_dots_are_groups = matches!(ctx.table_ev.bias_for_lone_dot(), EvidenceBias::Comma);
    let col_bias = if lone_dots_are_groups { ctx.col_ev.bias_for_lone_dot() } else { ctx.col_ev.bias() };
    for (scope_ev, bias) in [(ctx.col_ev, col_bias), (ctx.table_ev, ctx.table_ev.bias())] {
        match bias {
            EvidenceBias::Comma => return AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: false },
            EvidenceBias::Dot => return scope_ev.thousands(),
            EvidenceBias::Conflicting => return AmbiguousCommaResolution::ConflictingKeepText,
            EvidenceBias::None => {}
        }
    }
    match ctx.doc_ev.bias() {
        EvidenceBias::Comma => return AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: false },
        EvidenceBias::Dot => return ctx.doc_ev.thousands(),
        // Values stored to three decimals look exactly like `ddd,ddd`, so the column settles it.
        EvidenceBias::Conflicting if ctx.col_decimals != Some(3) => return AmbiguousCommaResolution::ConflictingKeepText,
        EvidenceBias::Conflicting | EvidenceBias::None => {}
    }
    AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: true }
}

/// Decide whether a lone `ddd.ddd` token is a decimal or, in a decimal-comma file, a thousands group.
///
/// Files without any decimal comma keep the plain decimal reading and are never reported.
fn resolve_lone_dot(ctx: ColumnParseContext) -> LoneDotResolution {
    let (col, table) = (ctx.col_ev.bias_for_lone_dot(), ctx.table_ev.bias_for_lone_dot());
    match ctx.explicit_decimal_comma {
        // Unmistakable decimal points contradict the declaration, and decide the reading when they are in the same column.
        Some(true) => {
            let has_dots = |bias| matches!(bias, EvidenceBias::Dot | EvidenceBias::Conflicting);
            return LoneDotResolution { thousands: !has_dots(col), warned: has_dots(col) || has_dots(table) };
        }
        Some(false) => return LoneDotResolution { thousands: false, warned: false },
        None if ctx.written_by_curvebook => return LoneDotResolution { thousands: false, warned: false },
        None => {}
    }
    match (col, table) {
        (EvidenceBias::Dot, _) => LoneDotResolution { thousands: false, warned: false },
        (EvidenceBias::Comma, _) | (EvidenceBias::None, EvidenceBias::Comma) => LoneDotResolution { thousands: true, warned: true },
        (EvidenceBias::Conflicting, _) | (EvidenceBias::None, EvidenceBias::Conflicting) => LoneDotResolution { thousands: false, warned: true },
        (EvidenceBias::None, EvidenceBias::Dot) => LoneDotResolution { thousands: false, warned: false },
        // Commas elsewhere in the file are too weak to change a value, but worth a warning.
        (EvidenceBias::None, EvidenceBias::None) => LoneDotResolution { thousands: false, warned: ctx.doc_ev.comma > 0 },
    }
}

/// How to read a lone `ddd,ddd` scalar when nothing else in the file settles its separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoneCommaReading {
    /// Machine-written attributes: applications do not group thousands there.
    Decimal,
    /// Hand-typed constants, where `10,000` conventionally means ten thousand.
    Thousands,
}

/// How an ambiguous scalar was written and which reading was chosen, for the import warning.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct SeparatorGuess {
    pub(super) pattern: &'static str,
    pub(super) reading: &'static str,
}

/// Parsed scalar plus the guess behind it when the file does not settle its separator.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ParsedScalar {
    pub(super) value: f64,
    pub(super) guess: Option<SeparatorGuess>,
}

pub(super) fn parse_pzfx_scalar_f64(raw: &str, scope: NumericParseScope, lone_comma: LoneCommaReading) -> Option<ParsedScalar> {
    let NumericParseScope { table_ev: local_ev, doc_ev, explicit_decimal_comma, written_by_curvebook } = scope;
    let ctx = ColumnParseContext { col_ev: local_ev, table_ev: local_ev, doc_ev, col_decimals: None, explicit_decimal_comma, written_by_curvebook };
    let settled = |value: f64| Some(ParsedScalar { value, guess: None });
    let guessed = |value: f64, pattern, reading| Some(ParsedScalar { value, guess: Some(SeparatorGuess { pattern, reading }) });
    match classify_pzfx_numeric_token(raw) {
        PzfxTokenClass::NeutralNumber(v) | PzfxTokenClass::DotNumber(v) | PzfxTokenClass::CommaNumber(v) => settled(v),
        PzfxTokenClass::AmbiguousThreeDigitComma { as_decimal, as_thousands } => match resolve_ambiguous_three_digit_comma(ctx) {
            AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: true } => match lone_comma {
                LoneCommaReading::Decimal => guessed(as_decimal, "ddd,ddd", "decimal-comma"),
                LoneCommaReading::Thousands => guessed(as_thousands, "ddd,ddd", "thousands-grouped"),
            },
            AmbiguousCommaResolution::Decimal { .. } => settled(as_decimal),
            AmbiguousCommaResolution::Thousands { .. } => settled(as_thousands),
            AmbiguousCommaResolution::ConflictingKeepText => None,
        },
        // Attributes need not follow the separator of the cells, so these stay decimals even in a decimal-comma table.
        PzfxTokenClass::AmbiguousThreeDigitDot { as_decimal, .. } if lone_comma == LoneCommaReading::Decimal => {
            let LoneDotResolution { thousands, warned } = resolve_lone_dot(ctx);
            if thousands || warned { guessed(as_decimal, "ddd.ddd", "decimal-point") } else { settled(as_decimal) }
        }
        PzfxTokenClass::AmbiguousThreeDigitDot { as_decimal, as_thousands } => match resolve_lone_dot(ctx) {
            LoneDotResolution { thousands: true, warned: true } => guessed(as_thousands, "ddd.ddd", "thousands-grouped"),
            LoneDotResolution { thousands: false, warned: true } => guessed(as_decimal, "ddd.ddd", "decimal-point"),
            LoneDotResolution { thousands, warned: false } => settled(if thousands { as_thousands } else { as_decimal }),
        },
        PzfxTokenClass::Empty | PzfxTokenClass::PlainText | PzfxTokenClass::MalformedNumeric => None,
    }
}

pub(super) fn parse_decimals_attr(col_el: &XmlElement) -> Option<usize> {
    col_el.attr("Decimals").map(str::trim).filter(|s| !s.is_empty()).and_then(|s| s.parse::<usize>().ok())
}

pub(super) fn collect_column_decimal_evidence(col_el: &XmlElement) -> DecimalEvidence {
    let mut ev = DecimalEvidence::default();
    for sub_el in col_el.children_named("Subcolumn") {
        for d_el in sub_el.children_named("d") {
            if pzfx_element_has_nonempty_script(d_el) {
                continue;
            }
            let text = pzfx_element_to_plain_text(d_el);
            ev.record(classify_pzfx_numeric_token(text.trim().trim_matches('*')));
        }
    }
    for d_el in col_el.children_named("d") {
        if pzfx_element_has_nonempty_script(d_el) {
            continue;
        }
        let text = pzfx_element_to_plain_text(d_el);
        ev.record(classify_pzfx_numeric_token(text.trim().trim_matches('*')));
    }
    ev
}

pub(super) fn collect_info_decimal_evidence(info_el: &XmlElement) -> DecimalEvidence {
    let mut ev = DecimalEvidence::default();
    for c_el in info_el.children_named("Constant") {
        if c_el.first_child("Value").is_some_and(pzfx_element_has_nonempty_script) {
            continue;
        }
        if let Some(val_raw) = c_el.first_child("Value").map(pzfx_element_to_plain_text).or_else(|| c_el.attr("Value").map(str::to_owned)) {
            ev.record(classify_pzfx_numeric_token(&val_raw));
        }
    }
    ev
}

fn table_x_is_numeric_source(table_el: &XmlElement, kind: TableKind) -> bool {
    if !matches!(kind, TableKind::Xy | TableKind::Survival) {
        return false;
    }
    let x_fmt = table_el.attr("XFormat").unwrap_or("").trim();
    !(x_fmt.eq_ignore_ascii_case("date")
        || x_fmt.eq_ignore_ascii_case("dates")
        || x_fmt.eq_ignore_ascii_case("startenddate")
        || x_fmt.eq_ignore_ascii_case("start-end-date")
        || x_fmt.eq_ignore_ascii_case("time")
        || x_fmt.eq_ignore_ascii_case("elapsed-time")
        || x_fmt.eq_ignore_ascii_case("series")
        || x_fmt.eq_ignore_ascii_case("start-step")
        || x_fmt.eq_ignore_ascii_case("sequence"))
}

pub(super) fn collect_table_decimal_evidence_plan(table_el: &XmlElement, kind: TableKind) -> TableDecimalEvidence {
    let mut table_ev = DecimalEvidence::default();
    let x_fmt = table_el.attr("XFormat").unwrap_or("").trim();
    if x_fmt.eq_ignore_ascii_case("series") || x_fmt.eq_ignore_ascii_case("start-step") || x_fmt.eq_ignore_ascii_case("sequence") {
        let x_el = table_el.first_child("XColumn");
        let mut attr_ev = DecimalEvidence::default();
        for names in [&["StartAt", "X0", "Start"][..], &["Interval", "DeltaX", "Step"][..]] {
            if let Some((_, val)) = table_attr_or_x_prop(table_el, x_el, names) {
                attr_ev.record(classify_pzfx_numeric_token(&val));
            }
        }
        table_ev.merge(DecimalEvidence { dot: 0, comma: attr_ev.comma, lone_dot: 0, attr_dot: attr_ev.dot });
    }
    let x_el = table_el.first_child("XColumn");
    let x_adv_el = table_el.first_child("XAdvancedColumn");
    let x_ev = x_el.map(collect_column_decimal_evidence);
    let x_adv_ev = x_adv_el.map(collect_column_decimal_evidence);
    if table_x_is_numeric_source(table_el, kind)
        && let Some(primary_ev) = x_ev.or(x_adv_ev)
    {
        table_ev.merge(primary_ev);
    }
    let mut y_evs = Vec::new();
    for y_el in table_el.children_named("YColumn").chain(table_el.children_named("Column")).chain(table_el.children_named("VariableColumn")) {
        let col_ev = collect_column_decimal_evidence(y_el);
        table_ev.merge(col_ev);
        y_evs.push(col_ev);
    }
    TableDecimalEvidence { table_ev, x_ev, x_adv_ev, y_evs }
}

fn peek_table_kind_quiet(table_type: Option<&str>, ext_table_type: Option<&str>) -> TableKind {
    if let Some(ext) = ext_table_type.map(str::trim).filter(|s| !s.is_empty()) {
        if ext.eq_ignore_ascii_case("nested") {
            return TableKind::Nested;
        }
        if ext.eq_ignore_ascii_case("multiplevariables") || ext.eq_ignore_ascii_case("multiple-variables") {
            return TableKind::MultipleVariables;
        }
    }
    match table_type.map(str::trim).unwrap_or("") {
        "XY" | "xy" => TableKind::Xy,
        "TwoWay" | "Grouped" | "grouped" => TableKind::Grouped,
        "Contingency" | "contingency" => TableKind::Contingency,
        "Survival" | "survival" => TableKind::Survival,
        "PartsOfWhole" | "parts-of-whole" => TableKind::PartsOfWhole,
        "MultipleVariables" | "multiple-variables" => TableKind::MultipleVariables,
        "Nested" | "nested" => TableKind::Nested,
        _ => TableKind::Column,
    }
}

pub(super) fn collect_document_import_context(
    root: &XmlElement,
    ordered_tables: &[OrderedTableEntry<'_>],
    root_decimal_comma: Option<bool>,
    created_label: &str,
) -> DocImportContext {
    let legacy_curvebook_layout = is_legacy_curvebook_created_label(created_label);
    let written_by_curvebook = is_curvebook_created_label(created_label);
    let mut doc_evidence = DecimalEvidence::default();
    for info_el in root.children_named("InfoSequence").flat_map(|s| s.children_named("Info")).chain(root.children_named("Info")) {
        doc_evidence.merge(collect_info_decimal_evidence(info_el));
    }
    let mut table_evidences = Vec::with_capacity(ordered_tables.len());
    for entry in ordered_tables {
        for info_el in entry.el.children_named("Info") {
            doc_evidence.merge(collect_info_decimal_evidence(info_el));
        }
        let kind = peek_table_kind_quiet(entry.el.attr("TableType"), entry.el.attr("ExtTableType"));
        let plan = collect_table_decimal_evidence_plan(entry.el, kind);
        doc_evidence.merge(plan.table_ev);
        table_evidences.push(plan);
    }
    DocImportContext { legacy_curvebook_layout, written_by_curvebook, root_decimal_comma, doc_evidence, table_evidences }
}

fn parse_pzfx_cell_with_context(d_el: &XmlElement, opts: CellParseOptions, ctx: ColumnParseContext, stats: &mut SubcolumnNumericStats) -> Cell {
    let attr_excluded = opts.column_excluded || element_is_excluded(d_el);
    let plain = pzfx_element_to_plain_text(d_el);
    let trimmed = plain.trim();
    if trimmed.is_empty() {
        return Cell { value: CellValue::Empty, excluded: attr_excluded };
    }
    let (candidate, asterisk_excluded) = strip_asterisk_for_ev(trimmed, opts.ev_role, attr_excluded);
    let excluded = attr_excluded || asterisk_excluded;
    let token_class = classify_pzfx_numeric_token(candidate);
    if pzfx_element_has_nonempty_script(d_el) {
        if !matches!(token_class, PzfxTokenClass::Empty | PzfxTokenClass::PlainText) {
            stats.script_numeric_kept_as_text = stats.script_numeric_kept_as_text.saturating_add(1);
        }
        return Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: attr_excluded };
    }
    if opts.preserve_leading_zeros && super::has_redundant_leading_zero(candidate) {
        return Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: attr_excluded };
    }
    match token_class {
        PzfxTokenClass::Empty => {
            if !attr_excluded && asterisk_excluded {
                Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: false }
            } else {
                Cell { value: CellValue::Empty, excluded }
            }
        }
        PzfxTokenClass::NeutralNumber(num) | PzfxTokenClass::DotNumber(num) | PzfxTokenClass::CommaNumber(num) => {
            Cell { value: CellValue::Number(num), excluded }
        }
        PzfxTokenClass::AmbiguousThreeDigitComma { as_decimal, as_thousands } => match resolve_ambiguous_three_digit_comma(ctx) {
            AmbiguousCommaResolution::Decimal { warned_via_decimals_attr } => {
                if warned_via_decimals_attr {
                    stats.ambiguous_via_decimals_attr = stats.ambiguous_via_decimals_attr.saturating_add(1);
                }
                Cell { value: CellValue::Number(as_decimal), excluded }
            }
            AmbiguousCommaResolution::Thousands { warned_zero_context } => {
                if warned_zero_context {
                    stats.ambiguous_zero_context_thousands = stats.ambiguous_zero_context_thousands.saturating_add(1);
                }
                Cell { value: CellValue::Number(as_thousands), excluded }
            }
            AmbiguousCommaResolution::ConflictingKeepText => {
                stats.numeric_looking_kept_as_text = stats.numeric_looking_kept_as_text.saturating_add(1);
                Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: attr_excluded }
            }
        },
        PzfxTokenClass::AmbiguousThreeDigitDot { as_decimal, as_thousands } => {
            let LoneDotResolution { thousands, warned } = resolve_lone_dot(ctx);
            if warned {
                let counter = if thousands { &mut stats.lone_dot_as_thousands } else { &mut stats.lone_dot_as_decimal };
                *counter = counter.saturating_add(1);
            }
            Cell { value: CellValue::Number(if thousands { as_thousands } else { as_decimal }), excluded }
        }
        PzfxTokenClass::MalformedNumeric => {
            stats.numeric_looking_kept_as_text = stats.numeric_looking_kept_as_text.saturating_add(1);
            Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: attr_excluded }
        }
        PzfxTokenClass::PlainText => Cell { value: CellValue::Text(pzfx_element_to_markup(d_el)), excluded: attr_excluded },
    }
}

fn extract_subcolumn_cells_with_stats(sub_el: &XmlElement, opts: CellParseOptions, ctx: ColumnParseContext) -> (Vec<Cell>, SubcolumnNumericStats) {
    let sub_opts = CellParseOptions { column_excluded: opts.column_excluded || element_is_excluded(sub_el), ..opts };
    let mut stats = SubcolumnNumericStats::default();
    let cells = sub_el.children_named("d").map(|d_el| parse_pzfx_cell_with_context(d_el, sub_opts, ctx, &mut stats)).collect();
    (cells, stats)
}

pub(super) fn warn_x_advanced_excluded_start_dates(adv_el: &XmlElement, table_id: &str, row_count: usize, warnings: &mut Vec<ImportWarning>) {
    let col_excl = element_is_excluded(adv_el);
    let dropped = if let Some(sub_el) = adv_el.children_named("Subcolumn").next() {
        let sub_excl = col_excl || element_is_excluded(sub_el);
        sub_el.children_named("d").take(row_count).filter(|d_el| sub_excl || element_is_excluded(d_el)).count()
    } else {
        adv_el.children_named("d").take(row_count).filter(|d_el| col_excl || element_is_excluded(d_el)).count()
    };
    if dropped > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` XAdvancedColumn had {dropped} excluded start-date/display cell(s); exclusion flag cannot be stored on display labels and was dropped"
            ),
        ));
    }
}

pub(super) fn extract_raw_subcolumn_strings(col_el: &XmlElement) -> Vec<Vec<String>> {
    let subs: Vec<Vec<String>> =
        col_el.children_named("Subcolumn").map(|sub_el| sub_el.children_named("d").map(pzfx_element_to_markup).collect()).collect();
    if !subs.is_empty() {
        return subs;
    }
    let direct: Vec<String> = col_el.children_named("d").map(pzfx_element_to_markup).collect();
    if direct.is_empty() { Vec::new() } else { vec![direct] }
}

pub(super) fn build_column_parse_context(col_el: &XmlElement, col_ev: DecimalEvidence, scope: NumericParseScope) -> ColumnParseContext {
    ColumnParseContext {
        col_ev,
        table_ev: scope.table_ev,
        doc_ev: scope.doc_ev,
        col_decimals: parse_decimals_attr(col_el).filter(|&d| d <= usize::from(curvebook_doc::MAX_DISPLAY_DECIMALS)),
        explicit_decimal_comma: scope.explicit_decimal_comma,
        written_by_curvebook: scope.written_by_curvebook,
    }
}

pub(super) fn extract_labeled_subcolumns(
    col_el: &XmlElement,
    col_ev: DecimalEvidence,
    source_id: &str,
    warnings: &mut Vec<ImportWarning>,
    opts: CellParseOptions,
    scope: NumericParseScope,
) -> (Vec<Option<String>>, Vec<Vec<Cell>>, Vec<SubcolumnNumericStats>) {
    let ctx = build_column_parse_context(col_el, col_ev, scope);
    let mut titles = Vec::new();
    let mut subcolumns = Vec::new();
    let mut sub_stats = Vec::new();
    for sub_el in col_el.children_named("Subcolumn") {
        let sub_title = extract_element_title(sub_el).map(|raw| clamp_title(&raw, source_id, warnings));
        titles.push(sub_title);
        let (cells, stats) = extract_subcolumn_cells_with_stats(sub_el, opts, ctx);
        subcolumns.push(cells);
        sub_stats.push(stats);
    }
    if subcolumns.is_empty() {
        let mut stats = SubcolumnNumericStats::default();
        let direct: Vec<Cell> = col_el.children_named("d").map(|d_el| parse_pzfx_cell_with_context(d_el, opts, ctx, &mut stats)).collect();
        if !direct.is_empty() {
            titles.push(None);
            subcolumns.push(direct);
            sub_stats.push(stats);
        }
    }
    (titles, subcolumns, sub_stats)
}

#[cfg(test)]
pub(super) fn extract_column_subcolumns(col_el: &XmlElement) -> Vec<Vec<Cell>> {
    let opts = CellParseOptions { column_excluded: element_is_excluded(col_el), ..CellParseOptions::default() };
    let ctx = build_column_parse_context(col_el, collect_column_decimal_evidence(col_el), NumericParseScope::default());
    let subs: Vec<Vec<Cell>> = col_el.children_named("Subcolumn").map(|sub_el| extract_subcolumn_cells_with_stats(sub_el, opts, ctx).0).collect();
    if !subs.is_empty() {
        return subs;
    }
    let mut stats = SubcolumnNumericStats::default();
    let direct: Vec<Cell> = col_el.children_named("d").map(|d_el| parse_pzfx_cell_with_context(d_el, opts, ctx, &mut stats)).collect();
    if direct.is_empty() { Vec::new() } else { vec![direct] }
}

pub(super) fn allowed_y_subcolumns_for_kind(kind: TableKind, subcolumn_mode: SubcolumnMode) -> usize {
    match kind {
        TableKind::Nested => usize::MAX,
        TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables => 1,
        TableKind::Xy | TableKind::Column | TableKind::Grouped => subcolumn_mode.subcolumn_count(),
    }
}

pub(super) struct TableNumericStatsView<'a> {
    pub(super) kind: TableKind,
    pub(super) x_mode: &'a XColumnMode,
    pub(super) x_title: &'a str,
    pub(super) subcolumn_mode: SubcolumnMode,
    pub(super) x_sub_stats: &'a [SubcolumnNumericStats],
    pub(super) parsed_y: &'a [ParsedYColumn],
}

/// Lone `ddd.ddd` cells of one table that got the same doubtful reading, with the columns that hold them.
#[derive(Default)]
struct LoneDotCells<'a> {
    cells: usize,
    columns: Vec<&'a str>,
}

impl<'a> LoneDotCells<'a> {
    fn record(&mut self, column: &'a str, cells: usize) {
        if cells > 0 {
            self.cells = self.cells.saturating_add(cells);
            self.columns.push(column);
        }
    }

    fn describe(&self) -> String {
        const MAX_NAMED: usize = 5;
        let named: Vec<String> = self.columns.iter().take(MAX_NAMED).map(|title| format!("`{title}`")).collect();
        let more = self.columns.len().saturating_sub(MAX_NAMED);
        let rest = if more > 0 { format!(" and {more} more") } else { String::new() };
        let noun = if self.columns.len() == 1 { "column" } else { "columns" };
        format!("{} `ddd.ddd` cell(s) in {noun} {}{rest}", self.cells, named.join(", "))
    }
}

pub(super) fn emit_table_numeric_cell_warnings(warnings: &mut Vec<ImportWarning>, table: (&str, &str), view: &TableNumericStatsView<'_>) {
    let (table_id, table_title) = table;
    let mut total = SubcolumnNumericStats::default();
    let mut dots_as_thousands = LoneDotCells::default();
    let mut dots_as_decimals = LoneDotCells::default();
    let mut record_lone_dots = |column, stats: SubcolumnNumericStats| {
        dots_as_thousands.record(column, stats.lone_dot_as_thousands);
        dots_as_decimals.record(column, stats.lone_dot_as_decimal);
    };
    let retained_x_subs = match view.kind {
        TableKind::Xy if matches!(view.x_mode, XColumnMode::Numbers { .. }) => view.x_mode.subcolumn_count(),
        TableKind::Survival => 1,
        _ => 0,
    };
    for stat in view.x_sub_stats.iter().take(retained_x_subs) {
        total.merge(*stat);
    }
    record_lone_dots(view.x_title, total);
    if view.kind == TableKind::Xy && matches!(view.x_mode, XColumnMode::DateOrElapsedTime { .. }) {
        // Text dates have their own warning; only a changed or doubtful number needs reporting here.
        record_lone_dots(view.x_title, view.x_sub_stats.first().copied().unwrap_or_default());
    }
    let retained_y_subs = allowed_y_subcolumns_for_kind(view.kind, view.subcolumn_mode);
    for col in view.parsed_y {
        let mut col_total = SubcolumnNumericStats::default();
        for stat in col.sub_stats.iter().take(retained_y_subs) {
            col_total.merge(*stat);
        }
        record_lone_dots(&col.title, col_total);
        total.merge(col_total);
    }
    if total.script_numeric_kept_as_text > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) kept {} cell(s) with superscript/subscript formatting as text instead of parsing concatenated digits as a number",
                total.script_numeric_kept_as_text
            ),
        ));
    }
    if total.numeric_looking_kept_as_text > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) kept {} numeric-looking cell(s) as text because decimal or thousands separators were malformed, overflowing, or conflicted within the sheet",
                total.numeric_looking_kept_as_text
            ),
        ));
    }
    if total.ambiguous_via_decimals_attr > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) interpreted {} ambiguous `ddd,ddd` cell(s) as decimal-comma numbers",
                total.ambiguous_via_decimals_attr
            ),
        ));
    }
    if total.ambiguous_zero_context_thousands > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) interpreted {} ambiguous `ddd,ddd` cell(s) as thousands-grouped integers",
                total.ambiguous_zero_context_thousands
            ),
        ));
    }
    if dots_as_thousands.cells > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) read {} as thousands (such as `1.234` as 1234) because the file uses a decimal comma; check these values",
                dots_as_thousands.describe()
            ),
        ));
    }
    if dots_as_decimals.cells > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            table_id,
            format!(
                "table `{table_id}` (`{table_title}`) read {} as numbers with decimal points although the file also uses a decimal comma; check whether the dots separate thousands",
                dots_as_decimals.describe()
            ),
        ));
    }
}

/// A finite number written exactly as CurveBook writes it, so reading it as a number loses nothing.
fn canonical_number(raw: &str) -> Option<f64> {
    raw.parse::<f64>().ok().filter(|v| v.is_finite() && v.to_string() == raw)
}

pub(super) fn parse_x_advanced_time_display(
    table_el: &XmlElement,
    adv_el: &XmlElement,
    table_id: &str,
    row_count: usize,
    warnings: &mut Vec<ImportWarning>,
) -> (Option<XTimeDisplayFormat>, Option<Vec<Cell>>) {
    let title = extract_element_title(adv_el).map(|raw| clamp_title(&raw, table_id, warnings)).filter(|s| !s.is_empty());
    let display_decimals = super::parse_display_decimals_u8(adv_el);
    let format_hint = attr_ci(adv_el, "xformat")
        .or_else(|| attr_ci(adv_el, "format"))
        .or_else(|| attr_ci(table_el, "xformat"))
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|raw| clamp_title(raw, table_id, warnings));
    let mut raw_subs = extract_raw_subcolumn_strings(adv_el).into_iter();
    warn_x_advanced_excluded_start_dates(adv_el, table_id, row_count, warnings);
    let mut formatted_labels = raw_subs
        .next()
        .map(|raw_col| {
            raw_col
                .into_iter()
                .take(row_count)
                .map(|raw| clamp_title(raw.trim(), &format!("table `{table_id}` XAdvancedColumn"), warnings))
                .collect::<Vec<String>>()
        })
        .unwrap_or_default();
    if formatted_labels.iter().all(|s| s.is_empty()) {
        formatted_labels.clear();
    }
    // Beside real dates, entries such as `9.10` are dates too; beside plain numbers they are numbers.
    let first_is_numeric = !formatted_labels.is_empty() && formatted_labels.iter().all(|s| s.is_empty() || canonical_number(s).is_some());
    let end_dates = adv_el.children_named("Subcolumn").nth(1).and_then(|sub_el| {
        let sub_excluded = element_is_excluded(sub_el);
        let mut cells: Vec<Cell> = sub_el
            .children_named("d")
            .take(row_count)
            .map(|d_el| {
                let s = clamp_title(pzfx_element_to_markup(d_el).trim(), &format!("table `{table_id}` XAdvancedColumn"), warnings);
                let number = canonical_number(&s).filter(|_| first_is_numeric);
                let value = match number {
                    Some(v) => CellValue::Number(v),
                    None if s.is_empty() => CellValue::Empty,
                    None => CellValue::Text(s),
                };
                Cell { value, excluded: sub_excluded || element_is_excluded(d_el) }
            })
            .collect();
        if cells.iter().all(|c| c.is_empty() && !c.excluded) {
            return None;
        }
        cells.resize(row_count, Cell::empty());
        Some(cells)
    });
    let td = XTimeDisplayFormat { title, display_decimals, format_hint, formatted_labels };
    ((!td.is_empty()).then_some(td), end_dates)
}
