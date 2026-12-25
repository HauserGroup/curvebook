use curvebook_doc::{Cell, CellValue, SubcolumnMode, TableKind, XColumnMode};
use curvebook_format_core::error::{ImportWarning, ImportWarningKind};
use curvebook_format_core::xml::XmlElement;

use crate::richtext::{pzfx_element_has_nonempty_script, pzfx_element_to_markup, pzfx_element_to_plain_text};

use super::sheet_id::{clamp_title, is_truthy_attr};
use super::summary_format::{extract_element_title, table_attr_or_x_prop};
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
}

impl Default for CellParseOptions {
    fn default() -> Self {
        Self { ev_role: EvFormatRole::Unspecified, column_excluded: false }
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
    pub(super) root_decimal_comma: Option<bool>,
    pub(super) doc_evidence: DecimalEvidence,
    pub(super) table_evidences: Vec<TableDecimalEvidence>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct DecimalEvidence {
    dot: usize,
    comma: usize,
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
        self.attr_dot = self.attr_dot.saturating_add(other.attr_dot);
    }

    /// Read a lone `ddd,ddd` as thousands, flagged as a guess when only series attributes suggest it.
    const fn thousands(self) -> AmbiguousCommaResolution {
        AmbiguousCommaResolution::Thousands { warned_zero_context: self.dot == 0 }
    }

    const fn bias(self) -> EvidenceBias {
        match (self.dot > 0 || self.attr_dot > 0, self.comma > 0) {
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
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct ColumnParseContext {
    col_ev: DecimalEvidence,
    table_ev: DecimalEvidence,
    doc_ev: DecimalEvidence,
    col_decimals: Option<usize>,
    explicit_decimal_comma: Option<bool>,
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct SubcolumnNumericStats {
    numeric_looking_kept_as_text: usize,
    script_numeric_kept_as_text: usize,
    ambiguous_via_decimals_attr: usize,
    ambiguous_zero_context_thousands: usize,
}

impl SubcolumnNumericStats {
    fn merge(&mut self, other: Self) {
        self.numeric_looking_kept_as_text = self.numeric_looking_kept_as_text.saturating_add(other.numeric_looking_kept_as_text);
        self.script_numeric_kept_as_text = self.script_numeric_kept_as_text.saturating_add(other.script_numeric_kept_as_text);
        self.ambiguous_via_decimals_attr = self.ambiguous_via_decimals_attr.saturating_add(other.ambiguous_via_decimals_attr);
        self.ambiguous_zero_context_thousands = self.ambiguous_zero_context_thousands.saturating_add(other.ambiguous_zero_context_thousands);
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
    MalformedNumeric,
}

#[derive(Debug, Clone, Copy)]
enum AmbiguousCommaResolution {
    Decimal { warned_via_decimals_attr: bool },
    Thousands { warned_zero_context: bool },
    ConflictingKeepText,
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
    buf.parse::<f64>().ok().filter(|v| v.is_finite())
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
        (0, 0) => trimmed.parse::<f64>().ok().filter(|v| v.is_finite()).map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::NeutralNumber),
        (0, 1) => trimmed.parse::<f64>().ok().filter(|v| v.is_finite()).map_or(PzfxTokenClass::MalformedNumeric, PzfxTokenClass::DotNumber),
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
    for scope_ev in [ctx.col_ev, ctx.table_ev] {
        match scope_ev.bias() {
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

/// How to read a lone `ddd,ddd` scalar when nothing else in the file settles its separator.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LoneCommaReading {
    /// Machine-written attributes: applications do not group thousands there.
    Decimal,
    /// Hand-typed constants, where `10,000` conventionally means ten thousand.
    Thousands,
}

/// Parsed scalar plus whether its separator was guessed via [`LoneCommaReading`].
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct ParsedScalar {
    pub(super) value: f64,
    pub(super) separator_guessed: bool,
}

pub(super) fn parse_pzfx_scalar_f64(raw: &str, scope: NumericParseScope, lone_comma: LoneCommaReading) -> Option<ParsedScalar> {
    let NumericParseScope { table_ev: local_ev, doc_ev, explicit_decimal_comma } = scope;
    let settled = |value: f64| Some(ParsedScalar { value, separator_guessed: false });
    match classify_pzfx_numeric_token(raw) {
        PzfxTokenClass::NeutralNumber(v) | PzfxTokenClass::DotNumber(v) | PzfxTokenClass::CommaNumber(v) => settled(v),
        PzfxTokenClass::AmbiguousThreeDigitComma { as_decimal, as_thousands } => {
            match resolve_ambiguous_three_digit_comma(ColumnParseContext {
                col_ev: local_ev,
                table_ev: local_ev,
                doc_ev,
                col_decimals: None,
                explicit_decimal_comma,
            }) {
                AmbiguousCommaResolution::Decimal { warned_via_decimals_attr: true } => {
                    let value = if lone_comma == LoneCommaReading::Decimal { as_decimal } else { as_thousands };
                    Some(ParsedScalar { value, separator_guessed: true })
                }
                AmbiguousCommaResolution::Decimal { .. } => settled(as_decimal),
                AmbiguousCommaResolution::Thousands { .. } => settled(as_thousands),
                AmbiguousCommaResolution::ConflictingKeepText => None,
            }
        }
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
        table_ev.merge(DecimalEvidence { dot: 0, comma: attr_ev.comma, attr_dot: attr_ev.dot });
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
    legacy_curvebook_layout: bool,
) -> DocImportContext {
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
    DocImportContext { legacy_curvebook_layout, root_decimal_comma, doc_evidence, table_evidences }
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
    pub(super) subcolumn_mode: SubcolumnMode,
    pub(super) x_sub_stats: &'a [SubcolumnNumericStats],
    pub(super) parsed_y: &'a [ParsedYColumn],
}

pub(super) fn emit_table_numeric_cell_warnings(warnings: &mut Vec<ImportWarning>, table: (&str, &str), view: &TableNumericStatsView<'_>) {
    let (table_id, table_title) = table;
    let mut total = SubcolumnNumericStats::default();
    let retained_x_subs = match view.kind {
        TableKind::Xy if matches!(view.x_mode, XColumnMode::Numbers { .. }) => view.x_mode.subcolumn_count(),
        TableKind::Survival => 1,
        _ => 0,
    };
    for stat in view.x_sub_stats.iter().take(retained_x_subs) {
        total.merge(*stat);
    }
    let retained_y_subs = allowed_y_subcolumns_for_kind(view.kind, view.subcolumn_mode);
    for col in view.parsed_y {
        for stat in col.sub_stats.iter().take(retained_y_subs) {
            total.merge(*stat);
        }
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
}
