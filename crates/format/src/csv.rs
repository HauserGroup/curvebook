//! RFC-4180 CSV/TSV parser & writer and typed `DataSheet` import/export.

use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::fmt::Write as _;

use curvebook_doc::error::{MAX_SHEET_ID_BYTES, MAX_TITLE_BYTES};
use curvebook_doc::{
    Cell, CellValue, ColumnDesignHint, ColumnTable, ContingencyTable, DataSetColumn, DataSheet, DelimitedScanError, DelimitedScanOptions,
    DelimitedVisitorError, DocError, GroupedTable, ImportFilterSpec, InfoSheet, MAX_DATA_SETS, MAX_ROWS, MAX_SUBCOLUMNS, MultipleVariablesTable,
    NestedGroupColumn, NestedTable, PartsOfWholeTable, SheetId, SubcolumnMode, SurvivalTable, TableArchetype, TableKind, XColumnMode, XyTable,
    default_column_label, default_missing_sentinels, encode_quoted_excluded_text, escape_quoted_active_text, infer_number_separators,
    is_delimited_missing_sentinel, parse_delimited_field_cell, parse_delimited_token, parse_import_number, scan_delimited, validate_data_sets,
    validate_rows, validate_subcolumns, validate_title,
};

use crate::error::{FormatError, ImportWarning, ImportWarningKind};
use crate::preamble::{build_preamble_info_sheet, extract_preamble_info};

/// Maximum dense `Cell` entries allocated by delimited table import, filtering, or growth.
pub const MAX_IMPORT_CELLS: usize = 10_000_000;

/// Maximum byte length permitted when reading a CSV/TSV or delimited text file from disk.
pub const MAX_CSV_FILE_BYTES: usize = 64 * 1024 * 1024;

/// Configuration for RFC-4180 CSV/TSV parsing and formatting.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CsvOptions {
    pub delimiter: char,
    pub quote_char: char,
    pub decimal_separator: char,
    pub thousands_separator: Option<char>,
    pub header_rows: usize,
    pub has_row_titles: bool,
    pub parse_asterisk_exclusions: bool,
    pub missing_sentinels: Vec<String>,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self::csv()
    }
}

impl CsvOptions {
    /// Standard comma-separated RFC-4180 options with `.` decimals.
    #[must_use]
    pub fn csv() -> Self {
        Self {
            delimiter: ',',
            quote_char: '"',
            decimal_separator: '.',
            thousands_separator: None,
            header_rows: 1,
            has_row_titles: false,
            parse_asterisk_exclusions: true,
            missing_sentinels: default_missing_sentinels(),
        }
    }

    /// Tab-separated options with `.` decimals.
    #[must_use]
    pub fn tsv() -> Self {
        Self { delimiter: '\t', ..Self::csv() }
    }

    /// Semicolon-delimited regional options with `,` decimal separator.
    #[must_use]
    pub fn european_csv() -> Self {
        Self { delimiter: ';', decimal_separator: ',', ..Self::csv() }
    }

    /// Auto-detect delimiter (`,`, `;`, `\t`), decimal separator (`.` vs `,`), and optional
    /// thousands grouping separator from sample text (handling quoted fields and multi-line cells).
    #[must_use]
    pub fn detect(input: &str) -> Self {
        let sample = input.strip_prefix('\u{FEFF}').unwrap_or(input);
        let lines = detect_sample_lines(sample);
        if lines.is_empty() {
            return Self::csv();
        }

        let mut best_delim = ',';
        let mut best_score = 0_usize;
        let mut explained_commas_per_line: Option<Vec<usize>> = None;

        for delim in ['\t', ';'] {
            let counts: Vec<usize> = lines.iter().map(|l| count_unquoted_char(l, delim, '"')).collect();
            let first = counts.first().copied().unwrap_or(0);
            let score = if first > 0 && counts.iter().all(|&c| c == first) {
                first.saturating_mul(lines.len()).saturating_add(10)
            } else {
                counts.iter().sum()
            };
            if score > best_score {
                best_score = score;
                best_delim = delim;
                let (per_line, num_commas) = count_numeric_commas_under_delim(&lines, &counts, delim);
                explained_commas_per_line = (num_commas > 0).then_some(per_line);
            }
        }

        let raw_comma_counts: Vec<usize> = lines.iter().map(|l| count_unquoted_char(l, ',', '"')).collect();
        let effective_comma_counts: Vec<usize> = match explained_commas_per_line {
            Some(ref explained) => raw_comma_counts.iter().zip(explained.iter()).map(|(&raw, &exp)| raw.saturating_sub(exp)).collect(),
            None => raw_comma_counts,
        };
        let first_comma = effective_comma_counts.first().copied().unwrap_or(0);
        let comma_score = if first_comma > 0 && effective_comma_counts.iter().all(|&c| c == first_comma) {
            first_comma.saturating_mul(lines.len()).saturating_add(10)
        } else {
            effective_comma_counts.iter().sum()
        };
        if comma_score > best_score {
            best_delim = ',';
        }

        let mut opts = Self { delimiter: best_delim, ..Self::csv() };
        let sample_tokens = collect_detection_tokens(sample, best_delim);
        let (decimal, thousands) = infer_number_separators(sample_tokens.iter().map(String::as_str), best_delim);
        opts.decimal_separator = decimal;
        opts.thousands_separator = thousands;
        opts
    }

    /// Detect decimal and thousands separators for tab-delimited (`\t`) text.
    #[must_use]
    pub fn detect_tsv(input: &str) -> Self {
        let sample = input.strip_prefix('\u{FEFF}').unwrap_or(input);
        let sample_tokens = collect_detection_tokens(sample, '\t');
        let (decimal, thousands) = infer_number_separators(sample_tokens.iter().map(String::as_str), '\t');
        Self { delimiter: '\t', decimal_separator: decimal, thousands_separator: thousands, ..Self::tsv() }
    }
}

/// Decode raw bytes for delimited text (CSV/TSV/clipboard), supporting UTF-8 (with or without BOM),
/// UTF-16 LE BOM (`0xFF 0xFE`), and UTF-16 BE BOM (`0xFE 0xFF`) while rejecting ZIP archives.
pub fn decode_delimited_text_bytes(bytes: &[u8], format_id: &str) -> Result<String, FormatError> {
    if bytes.starts_with(b"PK\x03\x04") || bytes.starts_with(b"PK\x05\x06") {
        return Err(FormatError::UnsupportedFormat { reason: format!("binary ZIP archive payload cannot be imported as `{format_id}`") });
    }
    if bytes.len() > MAX_CSV_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: format_id.to_owned(),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_CSV_FILE_BYTES,
        });
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return decode_utf16_bytes(rest, false, format_id);
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return decode_utf16_bytes(rest, true, format_id);
    }
    let utf8_bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
    let text = std::str::from_utf8(utf8_bytes)
        .map_err(|err| FormatError::CsvParse { line: 1, reason: format!("invalid UTF-8 in {format_id} input: {err}") })?;
    Ok(text.strip_prefix('\u{FEFF}').unwrap_or(text).to_owned())
}

fn decode_utf16_bytes(bytes: &[u8], big_endian: bool, format_id: &str) -> Result<String, FormatError> {
    if !bytes.len().is_multiple_of(2) {
        return Err(FormatError::CsvParse { line: 1, reason: format!("odd byte length in UTF-16 {format_id} input") });
    }
    let (chunks, _) = bytes.as_chunks::<2>();
    let units = chunks.iter().map(|&[b0, b1]| if big_endian { u16::from_be_bytes([b0, b1]) } else { u16::from_le_bytes([b0, b1]) });
    let mut out = String::with_capacity(bytes.len() / 2);
    for decoded in char::decode_utf16(units) {
        let ch = decoded.map_err(|_| FormatError::CsvParse { line: 1, reason: format!("invalid UTF-16 surrogate in {format_id} input") })?;
        out.push(ch);
    }
    Ok(out.strip_prefix('\u{FEFF}').unwrap_or(&out).to_owned())
}

fn collect_detection_tokens(sample: &str, delim: char) -> Vec<String> {
    let opts = DelimitedScanOptions { delimiter: delim, quote_char: Some('"') };
    let mut tokens = Vec::new();
    let mut fields_seen = 0_usize;
    let _ = scan_delimited(sample, opts, |field| {
        if field.record_index >= 32 || tokens.len() >= 1_024 || fields_seen >= 4_096 {
            return Err(());
        }
        fields_seen = fields_seen.saturating_add(1);
        if field.record_index > 0 || tokens.len() < 32 {
            tokens.push(field.text);
        }
        Ok(())
    });
    if tokens.is_empty() {
        for line in sample.lines().take(16) {
            for part in line.split(delim) {
                if tokens.len() >= 1_024 {
                    break;
                }
                tokens.push(part.trim_matches('"').to_owned());
            }
            if tokens.len() >= 1_024 {
                break;
            }
        }
    }
    tokens
}

fn count_unquoted_char(line: &str, target: char, quote: char) -> usize {
    let mut in_quotes = false;
    let mut count = 0;
    for ch in line.chars() {
        if ch == quote {
            in_quotes = !in_quotes;
        } else if !in_quotes && ch == target {
            count += 1;
        }
    }
    count
}

fn detect_sample_lines(sample: &str) -> Vec<&str> {
    if !sample.contains('\n') && sample.contains('\r') {
        sample.split('\r').filter(|l| !l.trim().is_empty()).take(10).collect()
    } else {
        sample.lines().filter(|l| !l.trim().is_empty()).take(10).collect()
    }
}

fn token_is_numeric_with_comma(raw: &str) -> bool {
    let trimmed = raw.trim().trim_matches('*').trim();
    trimmed.contains(',') && (parse_import_number(trimmed, ',', None).is_some() || parse_import_number(trimmed, '.', Some(',')).is_some())
}

fn split_unquoted_line_fields(line: &str, delim: char, quote: char) -> Vec<String> {
    let mut fields = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in line.chars() {
        if ch == quote {
            in_quotes = !in_quotes;
        } else if !in_quotes && ch == delim {
            fields.push(std::mem::take(&mut current));
        } else {
            current.push(ch);
        }
    }
    fields.push(current);
    fields
}

fn count_numeric_commas_under_delim(lines: &[&str], delim_counts: &[usize], delim: char) -> (Vec<usize>, usize) {
    let mut per_line = Vec::with_capacity(lines.len());
    let mut total = 0_usize;
    for (&line, &dcount) in lines.iter().zip(delim_counts.iter()) {
        if dcount == 0 {
            per_line.push(0);
            continue;
        }
        let mut line_commas = 0_usize;
        for field in split_unquoted_line_fields(line, delim, '"') {
            if token_is_numeric_with_comma(&field) {
                line_commas = line_commas.saturating_add(field.chars().filter(|&c| c == ',').count());
            }
        }
        total = total.saturating_add(line_commas);
        per_line.push(line_commas);
    }
    (per_line, total)
}

/// Parse RFC-4180 delimited text into rectangular/jagged string records.
///
/// Strips optional UTF-8 BOM, handles `\r\n` / `\n` / `\r`, quoted delimiters/newlines, and
/// doubled quote escapes (`""`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedCsvField {
    text: String,
    quoted: bool,
}

fn csv_default_limits(input: &str) -> (usize, usize) {
    let max_cols = MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS).saturating_add(4);
    let slot_bytes = std::mem::size_of::<String>().max(1);
    let max_fields_by_bytes = input.len().saturating_mul(4).max(12 * 1024 * 1024) / slot_bytes;
    let max_fields = MAX_IMPORT_CELLS.saturating_add(65_536).min(max_fields_by_bytes);
    (max_cols, max_fields)
}

pub fn parse_delimited_records(input: &str, opts: &CsvOptions) -> Result<Vec<Vec<String>>, FormatError> {
    let (max_cols, max_fields) = csv_default_limits(input);
    parse_delimited_records_with_limits(input, opts, max_cols, max_fields)
}

pub(crate) fn parse_delimited_records_with_limits(
    input: &str,
    opts: &CsvOptions,
    max_cols: usize,
    max_fields: usize,
) -> Result<Vec<Vec<String>>, FormatError> {
    let rows = parse_delimited_records_with_quotes_and_limits(input, opts, max_cols, max_fields)?;
    Ok(rows.into_iter().map(|r| r.into_iter().map(|f| f.text).collect()).collect())
}

fn map_csv_scan_error(err: DelimitedScanError) -> FormatError {
    match err {
        DelimitedScanError::UnexpectedQuoteInUnquotedField { line } => {
            FormatError::CsvParse { line, reason: String::from("unexpected quote inside unquoted field") }
        }
        DelimitedScanError::UnexpectedCharAfterClosingQuote { line, ch } => {
            FormatError::CsvParse { line, reason: format!("unexpected character `{ch}` after closing quote") }
        }
        DelimitedScanError::UnclosedQuotedField { line } => FormatError::CsvParse { line, reason: String::from("unclosed quoted field at EOF") },
    }
}

fn parse_delimited_records_with_quotes_and_limits(
    input: &str,
    opts: &CsvOptions,
    max_cols: usize,
    max_fields: usize,
) -> Result<Vec<Vec<ParsedCsvField>>, FormatError> {
    let mut records: Vec<Vec<ParsedCsvField>> = Vec::new();
    let mut current_row: Vec<ParsedCsvField> = Vec::new();
    let mut total_fields = 0_usize;
    let scan_opts = DelimitedScanOptions { delimiter: opts.delimiter, quote_char: Some(opts.quote_char) };

    scan_delimited(input, scan_opts, |field| {
        if current_row.len() >= max_cols {
            return Err(FormatError::CsvParse { line: field.line, reason: format!("column count exceeds limit {max_cols}") });
        }
        let next_total = total_fields.saturating_add(1);
        if next_total > max_fields {
            return Err(FormatError::CsvParse { line: field.line, reason: format!("delimited field count exceeds limit {max_fields}") });
        }
        total_fields = next_total;
        current_row.push(ParsedCsvField { text: field.text, quoted: field.quoted });
        if field.end_of_record {
            if records.len() >= MAX_ROWS + 16 {
                return Err(FormatError::CsvParse { line: field.line, reason: format!("row count exceeds maximum {MAX_ROWS}") });
            }
            records.push(std::mem::take(&mut current_row));
        }
        Ok(())
    })
    .map_err(|err| match err {
        DelimitedVisitorError::Syntax(s) => map_csv_scan_error(s),
        DelimitedVisitorError::Callback(e) => e,
    })?;

    Ok(records)
}

/// Parse a raw cell token into a typed [`Cell`], honoring missing sentinels, regional decimal
/// separators, thousands separators, and inline `*` exclusions.
#[must_use]
pub fn parse_cell_token(raw: &str, opts: &CsvOptions) -> Cell {
    parse_delimited_token(raw, opts.decimal_separator, opts.thousands_separator, opts.parse_asterisk_exclusions, &opts.missing_sentinels)
}

/// Format a [`Cell`] back to an unquoted delimited field string.
#[must_use]
pub fn format_cell_token(cell: &Cell, opts: &CsvOptions) -> String {
    let mut out = match &cell.value {
        CellValue::Empty => String::new(),
        CellValue::Number(v) if v.is_finite() => {
            let clean = if *v == 0.0 { 0.0 } else { *v };
            let mut s = format!("{clean}");
            if opts.decimal_separator == ',' {
                s = s.replace('.', ",");
            }
            s
        }
        CellValue::Number(_) => String::new(),
        CellValue::Text(s) => s.clone(),
    };
    if cell.excluded && opts.parse_asterisk_exclusions {
        out.push('*');
    }
    out
}

fn parse_csv_field_cell(field: &ParsedCsvField, opts: &CsvOptions) -> Cell {
    let mut cell = parse_delimited_field_cell(
        &field.text,
        field.quoted,
        opts.decimal_separator,
        opts.thousands_separator,
        opts.parse_asterisk_exclusions,
        &opts.missing_sentinels,
    );
    strip_csv_formula_guard_cell(&mut cell);
    cell
}

fn strip_csv_formula_guard(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix('\'')?;
    rest.starts_with(['=', '+', '-', '@', '\t', '\r']).then_some(rest)
}

fn strip_csv_formula_guard_str(raw: &str) -> &str {
    strip_csv_formula_guard(raw).unwrap_or(raw)
}

fn strip_csv_formula_guard_cell(cell: &mut Cell) {
    if let CellValue::Text(ref mut s) = cell.value
        && let Some(rest) = strip_csv_formula_guard(s)
    {
        *s = rest.to_owned();
    }
}

fn can_export_excluded_text_unquoted(safe: &str, opts: &CsvOptions) -> bool {
    if safe.is_empty()
        || safe != safe.trim()
        || safe.contains(opts.delimiter)
        || safe.contains(opts.quote_char)
        || safe.contains('\n')
        || safe.contains('\r')
        || is_delimited_missing_sentinel(safe, &default_missing_sentinels())
    {
        return false;
    }
    let candidate = format!("{safe}*");
    parse_cell_token(&candidate, opts) == Cell::excluded_text(safe.to_owned())
}

/// Neutralize spreadsheet formula-injection prefixes (`=`, `+`, `-`, `@`, `\t`, `\r`) on text
/// exported into CSV/TSV cells and labels while leaving finite numbers untouched, borrowing the
/// input without allocating when no prefix is needed.
pub(crate) fn neutralize_csv_formula_cow(raw: &str, neutralize_formulas: bool) -> Cow<'_, str> {
    if neutralize_formulas && raw.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        let mut out = String::with_capacity(raw.len() + 1);
        out.push('\'');
        out.push_str(raw);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(raw)
    }
}

pub(crate) fn push_localized_finite_float(out: &mut String, val: f64, decimal_separator: char) {
    if !val.is_finite() {
        return;
    }
    let clean = if val == 0.0 { 0.0 } else { val };
    let start = out.len();
    let _ = write!(out, "{clean}");
    if decimal_separator == ',' {
        while let Some(rel_dot) = out.get(start..).and_then(|tail| tail.find('.')) {
            let dot = start + rel_dot;
            out.replace_range(dot..=dot, ",");
        }
    }
}

fn is_ambiguous_csv_text(safe: &str, opts: &CsvOptions) -> bool {
    if safe.is_empty() || safe != safe.trim() || safe.starts_with('*') || safe.ends_with('*') {
        return true;
    }
    if is_delimited_missing_sentinel(safe, &default_missing_sentinels()) {
        return true;
    }
    parse_cell_token(safe, opts) != Cell::text(safe.to_owned())
}

fn needs_csv_quotes(field: &str, opts: &CsvOptions) -> bool {
    field.contains(opts.delimiter) || field.contains(opts.quote_char) || field.contains('\n') || field.contains('\r')
}

fn push_quoted_csv_field(out: &mut String, field: &str, quote_char: char) {
    out.push(quote_char);
    for ch in field.chars() {
        if ch == quote_char {
            out.push(quote_char);
        }
        out.push(ch);
    }
    out.push(quote_char);
}

fn push_csv_field(out: &mut String, field: &str, opts: &CsvOptions) {
    if needs_csv_quotes(field, opts) {
        push_quoted_csv_field(out, field, opts.quote_char);
    } else {
        out.push_str(field);
    }
}

fn quote_csv_field(field: &str, quote_char: char) -> String {
    let mut out = String::with_capacity(field.len() + 2);
    push_quoted_csv_field(&mut out, field, quote_char);
    out
}

/// Escape and quote a single CSV/TSV field per RFC-4180.
#[must_use]
pub fn format_csv_field(field: &str, opts: &CsvOptions) -> String {
    if !needs_csv_quotes(field, opts) {
        return field.to_owned();
    }
    quote_csv_field(field, opts.quote_char)
}

const MAX_PREALLOC_CSV_BYTES: usize = 16 * 1024 * 1024;

pub(crate) struct CsvStreamWriter<'a> {
    out: String,
    scratch: String,
    opts: &'a CsvOptions,
    neutralize_formulas: bool,
    row_idx: usize,
    col_idx: usize,
}

impl<'a> CsvStreamWriter<'a> {
    pub(crate) fn with_estimated_cells(row_count: usize, col_count: usize, opts: &'a CsvOptions, neutralize_formulas: bool) -> Self {
        let est_bytes = row_count.saturating_add(1).saturating_mul(col_count.max(1)).saturating_mul(12).min(MAX_PREALLOC_CSV_BYTES);
        Self { out: String::with_capacity(est_bytes), scratch: String::with_capacity(32), opts, neutralize_formulas, row_idx: 0, col_idx: 0 }
    }

    pub(crate) fn start_row(&mut self) {
        if self.row_idx > 0 {
            self.out.push('\n');
        }
        self.row_idx += 1;
        self.col_idx = 0;
    }

    fn write_sep(&mut self) {
        if self.col_idx > 0 {
            self.out.push(self.opts.delimiter);
        }
        self.col_idx += 1;
    }

    pub(crate) fn write_field(&mut self, text: &str, force_quote: bool) {
        self.write_sep();
        if force_quote || needs_csv_quotes(text, self.opts) {
            push_quoted_csv_field(&mut self.out, text, self.opts.quote_char);
        } else {
            self.out.push_str(text);
        }
    }

    pub(crate) fn write_neutralized_field(&mut self, raw: &str) {
        let safe = neutralize_csv_formula_cow(raw, self.neutralize_formulas);
        self.write_field(&safe, false);
    }

    pub(crate) fn write_with_scratch(&mut self, neutralize: bool, f: impl FnOnce(&mut String, &CsvOptions)) {
        self.scratch.clear();
        f(&mut self.scratch, self.opts);
        self.write_sep();
        if neutralize && self.neutralize_formulas && self.scratch.starts_with(['=', '+', '-', '@', '\t', '\r']) {
            self.scratch.insert(0, '\'');
        }
        if needs_csv_quotes(&self.scratch, self.opts) {
            push_quoted_csv_field(&mut self.out, &self.scratch, self.opts.quote_char);
        } else {
            self.out.push_str(&self.scratch);
        }
    }

    pub(crate) fn write_fmt_field(&mut self, args: std::fmt::Arguments<'_>, neutralize: bool) {
        self.write_with_scratch(neutralize, |buf, _| {
            let _ = std::fmt::Write::write_fmt(buf, args);
        });
    }

    pub(crate) fn write_float_opt_field(&mut self, val: Option<f64>) {
        let Some(v) = val.filter(|x| x.is_finite()) else {
            self.write_empty_cell();
            return;
        };
        self.write_with_scratch(false, |buf, opts| {
            push_localized_finite_float(buf, v, opts.decimal_separator);
        });
    }

    fn write_label(&mut self, raw: &str) {
        let safe = neutralize_csv_formula_cow(raw, self.neutralize_formulas);
        let force_quote = safe.as_ref() != safe.trim();
        self.write_field(&safe, force_quote);
    }

    fn write_header(&mut self, raw: &str) {
        self.write_label(raw);
    }

    fn write_header_with_suffix(&mut self, raw_base: &str, suffix: &str) {
        let safe_base = neutralize_csv_formula_cow(raw_base, self.neutralize_formulas);
        let force_quote = safe_base.as_ref() != safe_base.trim();
        self.write_sep();
        if force_quote
            || needs_csv_quotes(&safe_base, self.opts)
            || needs_csv_quotes(suffix, self.opts)
            || self.opts.delimiter == ':'
            || self.opts.quote_char == ':'
        {
            let q = self.opts.quote_char;
            self.out.push(q);
            for ch in safe_base.chars() {
                if ch == q {
                    self.out.push(q);
                }
                self.out.push(ch);
            }
            if ':' == q {
                self.out.push(q);
            }
            self.out.push(':');
            for ch in suffix.chars() {
                if ch == q {
                    self.out.push(q);
                }
                self.out.push(ch);
            }
            self.out.push(q);
        } else {
            self.out.push_str(&safe_base);
            self.out.push(':');
            self.out.push_str(suffix);
        }
    }

    pub(crate) fn write_empty_cell(&mut self) {
        self.write_sep();
    }

    pub(crate) fn write_empty_cells(&mut self, count: usize) {
        for _ in 0..count {
            self.write_sep();
        }
    }

    fn write_number_cell(&mut self, v: f64, excluded: bool) {
        self.write_sep();
        if v.is_finite() {
            let clean = if v == 0.0 { 0.0 } else { v };
            self.scratch.clear();
            let _ = write!(self.scratch, "{clean}");
            if self.opts.decimal_separator == ',' {
                while let Some(dot) = self.scratch.find('.') {
                    self.scratch.replace_range(dot..=dot, ",");
                }
            }
            if excluded && self.opts.parse_asterisk_exclusions {
                self.scratch.push('*');
            }
            if needs_csv_quotes(&self.scratch, self.opts) {
                push_quoted_csv_field(&mut self.out, &self.scratch, self.opts.quote_char);
            } else {
                self.out.push_str(&self.scratch);
            }
        } else if excluded && self.opts.parse_asterisk_exclusions {
            if needs_csv_quotes("*", self.opts) {
                push_quoted_csv_field(&mut self.out, "*", self.opts.quote_char);
            } else {
                self.out.push('*');
            }
        }
    }

    fn write_cell(&mut self, cell: &Cell) {
        match &cell.value {
            CellValue::Empty => {
                self.write_sep();
                if cell.excluded && self.opts.parse_asterisk_exclusions {
                    if needs_csv_quotes("*", self.opts) {
                        push_quoted_csv_field(&mut self.out, "*", self.opts.quote_char);
                    } else {
                        self.out.push('*');
                    }
                }
            }
            CellValue::Number(v) => self.write_number_cell(*v, cell.excluded),
            CellValue::Text(raw) => {
                let safe = neutralize_csv_formula_cow(raw, self.neutralize_formulas);
                if cell.excluded && self.opts.parse_asterisk_exclusions {
                    if can_export_excluded_text_unquoted(&safe, self.opts) {
                        self.write_sep();
                        if needs_csv_quotes("*", self.opts) {
                            self.scratch.clear();
                            self.scratch.push_str(&safe);
                            self.scratch.push('*');
                            push_quoted_csv_field(&mut self.out, &self.scratch, self.opts.quote_char);
                        } else {
                            self.out.push_str(&safe);
                            self.out.push('*');
                        }
                    } else {
                        let encoded = encode_quoted_excluded_text(&safe);
                        self.write_field(&encoded, true);
                    }
                } else if self.opts.parse_asterisk_exclusions
                    && let Some(escaped) = escape_quoted_active_text(&safe)
                {
                    self.write_field(&escaped, true);
                } else {
                    let force_quote = is_ambiguous_csv_text(&safe, self.opts);
                    self.write_field(&safe, force_quote);
                }
            }
        }
    }

    pub(crate) fn finish(self) -> String {
        self.out
    }
}

/// Serialize string rows into RFC-4180 delimited text (`\n` line endings).
#[must_use]
pub fn write_delimited_records(rows: &[Vec<String>], opts: &CsvOptions) -> String {
    let est_bytes: usize = rows.iter().map(|row| row.iter().map(String::len).sum::<usize>().saturating_add(row.len())).sum();
    let mut out = String::with_capacity(est_bytes);
    for (r_idx, row) in rows.iter().enumerate() {
        if r_idx > 0 {
            out.push('\n');
        }
        for (c_idx, field) in row.iter().enumerate() {
            if c_idx > 0 {
                out.push(opts.delimiter);
            }
            push_csv_field(&mut out, field, opts);
        }
    }
    out
}

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text, preserving headers, titles, and `*` exclusions.
pub fn export_datasheet_to_csv(sheet: &DataSheet, opts: &CsvOptions) -> Result<String, FormatError> {
    export_datasheet_to_csv_with_neutralization(sheet, opts, true)
}

/// Export a [`DataSheet`] into RFC-4180 CSV/TSV text with configurable spreadsheet formula neutralization.
pub fn export_datasheet_to_csv_with_neutralization(sheet: &DataSheet, opts: &CsvOptions, neutralize_formulas: bool) -> Result<String, FormatError> {
    sheet.archetype.validate()?;
    let out = match &sheet.archetype {
        TableArchetype::Xy(t) => export_xy_csv(t, opts, neutralize_formulas),
        TableArchetype::Column(t) => export_dataset_table_csv(
            "Row Title",
            t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty()),
            &t.row_titles,
            &t.data_sets,
            t.subcolumn_mode,
            t.row_count(),
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Grouped(t) => export_dataset_table_csv(
            &t.row_factor_title,
            t.row_titles.iter().any(|s| !s.is_empty()),
            &t.row_titles,
            &t.data_sets,
            t.subcolumn_mode,
            t.row_count(),
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Contingency(t) => export_dataset_table_csv(
            &t.row_factor_title,
            t.row_titles.iter().any(|s| !s.is_empty()),
            &t.row_titles,
            &t.data_sets,
            SubcolumnMode::Single,
            t.row_count(),
            opts,
            neutralize_formulas,
        ),
        TableArchetype::Survival(t) => export_survival_csv(t, opts, neutralize_formulas),
        TableArchetype::PartsOfWhole(t) => export_parts_of_whole_csv(t, opts, neutralize_formulas),
        TableArchetype::MultipleVariables(t) => export_multivar_csv(t, opts, neutralize_formulas),
        TableArchetype::Nested(t) => export_nested_csv(t, opts, neutralize_formulas),
    };
    Ok(out)
}

fn export_xy_csv(t: &XyTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let is_gen_seq = matches!(t.x_mode, XColumnMode::GeneratedSequence { .. });
    let x_cols = if is_gen_seq { 1 } else { t.x_mode.subcolumn_count() };
    let y_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + x_cols + y_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    if is_gen_seq {
        writer.write_header(&t.x_title);
    } else {
        let x_subs = t.x_mode.subcolumn_count();
        match t.x_mode {
            XColumnMode::Numbers { subcolumn_mode } if subcolumn_mode.is_pre_summarized() => {
                let sub_labels = subcolumn_mode.subcolumn_labels();
                for s in 0..x_subs {
                    let suffix = sub_labels.get(s).map(String::as_str).unwrap_or("X");
                    writer.write_header_with_suffix(&t.x_title, suffix);
                }
            }
            _ => {
                for s in 0..x_subs {
                    if s == 0 {
                        writer.write_header(&t.x_title);
                    } else {
                        let raw = format!("{}:{}", t.x_title, s + 1);
                        writer.write_header(&raw);
                    }
                }
            }
        }
    }
    write_dataset_headers(&mut writer, &t.data_sets, t.y_subcolumn_mode);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        if is_gen_seq {
            let cell = t.materialized_x_cell_at(r);
            writer.write_cell(&cell);
        } else {
            let x_subs = t.x_mode.subcolumn_count();
            for s in 0..x_subs {
                if let Some(cell) = t.x_cells.get(r).and_then(|subs| subs.get(s)) {
                    writer.write_cell(cell);
                } else if let Some(v) = t.x_value_at(r) {
                    writer.write_number_cell(v, false);
                } else {
                    writer.write_empty_cell();
                }
            }
        }
        write_dataset_row(&mut writer, &t.data_sets, r);
    }
    writer.finish()
}

#[allow(clippy::too_many_arguments)]
fn export_dataset_table_csv(
    row_title_header: &str,
    include_row_titles: bool,
    row_titles: &[String],
    data_sets: &[DataSetColumn],
    mode: SubcolumnMode,
    row_count: usize,
    opts: &CsvOptions,
    neutralize_formulas: bool,
) -> String {
    let data_cols: usize = data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + data_cols;
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header(row_title_header);
    }
    write_dataset_headers(&mut writer, data_sets, mode);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        write_dataset_row(&mut writer, data_sets, r);
    }
    writer.finish()
}

fn export_survival_csv(t: &SurvivalTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let cohort_cols: usize = t.cohorts.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = usize::from(include_row_titles) + 1 + cohort_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    writer.write_header(&t.time_title);
    write_dataset_headers(&mut writer, &t.cohorts, SubcolumnMode::Single);

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        match t.times.get(r) {
            Some(cell) => writer.write_cell(cell),
            None => writer.write_empty_cell(),
        }
        write_dataset_row(&mut writer, &t.cohorts, r);
    }
    writer.finish()
}

fn export_parts_of_whole_csv(t: &PartsOfWholeTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let data_cols: usize = t.data_sets.iter().map(DataSetColumn::subcolumn_count).sum();
    let total_cols = 1 + data_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    writer.write_header("Slice");
    write_dataset_headers(&mut writer, &t.data_sets, SubcolumnMode::Single);

    for r in 0..row_count {
        writer.start_row();
        writer.write_label(t.slice_labels.get(r).map(String::as_str).unwrap_or(""));
        write_dataset_row(&mut writer, &t.data_sets, r);
    }
    writer.finish()
}

fn export_multivar_csv(t: &MultipleVariablesTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let total_cols = usize::from(include_row_titles) + t.variables.len();
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    for var in &t.variables {
        writer.write_header(&var.title);
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for var in &t.variables {
            match var.cells.get(r) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
    writer.finish()
}

fn write_nested_subcolumn_header(writer: &mut CsvStreamWriter<'_>, group_title: &str, sub_title: &str, s_idx: usize) {
    let raw_prefix = format!("{group_title}:");
    if let Some(rest) = sub_title.strip_prefix(&raw_prefix)
        && !rest.trim().is_empty()
    {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_group = group_title.trim();
    if trimmed_group.is_empty() {
        writer.write_header(sub_title);
        return;
    }
    let trimmed_prefix = format!("{trimmed_group}:");
    let trimmed_sub = sub_title.trim();
    if let Some(rest) = trimmed_sub.strip_prefix(&trimmed_prefix) {
        if rest.trim().is_empty() {
            writer.write_header(&format!("{trimmed_prefix}{}", s_idx + 1));
        } else {
            writer.write_header(trimmed_sub);
        }
        return;
    }
    let effective_sub = if trimmed_sub.is_empty() { format!("{}", s_idx + 1) } else { trimmed_sub.to_owned() };
    writer.write_header(&format!("{trimmed_prefix}{effective_sub}"));
}

fn export_nested_csv(t: &NestedTable, opts: &CsvOptions, neutralize_formulas: bool) -> String {
    let include_row_titles = t.row_titles_expanded || t.row_titles.iter().any(|s| !s.is_empty());
    let group_cols: usize = t.groups.iter().map(|g| g.biological_unit_count().max(g.subcolumn_titles.len())).sum();
    let total_cols = usize::from(include_row_titles) + group_cols;
    let row_count = t.row_count();
    let mut writer = CsvStreamWriter::with_estimated_cells(row_count, total_cols, opts, neutralize_formulas);

    writer.start_row();
    if include_row_titles {
        writer.write_header("Row Title");
    }
    for g in &t.groups {
        for (s_idx, sub_title) in g.subcolumn_titles.iter().enumerate() {
            write_nested_subcolumn_header(&mut writer, &g.title, sub_title, s_idx);
        }
    }

    for r in 0..row_count {
        writer.start_row();
        if include_row_titles {
            writer.write_label(t.row_titles.get(r).map(String::as_str).unwrap_or(""));
        }
        for g in &t.groups {
            for s in 0..g.biological_unit_count() {
                match g.cells.get(r).and_then(|subs| subs.get(s)) {
                    Some(cell) => writer.write_cell(cell),
                    None => writer.write_empty_cell(),
                }
            }
        }
    }
    writer.finish()
}

fn write_dataset_headers(writer: &mut CsvStreamWriter<'_>, data_sets: &[DataSetColumn], mode: SubcolumnMode) {
    let sub_labels = mode.subcolumn_labels();
    let subs = mode.subcolumn_count();
    for ds in data_sets {
        if subs <= 1 {
            writer.write_header(&ds.title);
        } else {
            for idx in 0..subs {
                let suffix = sub_labels.get(idx).map(String::as_str).unwrap_or("Y");
                writer.write_header_with_suffix(&ds.title, suffix);
            }
        }
    }
}

fn write_dataset_row(writer: &mut CsvStreamWriter<'_>, data_sets: &[DataSetColumn], r: usize) {
    for ds in data_sets {
        let subs = ds.subcolumn_count();
        for s in 0..subs {
            match ds.cell(r, s) {
                Some(cell) => writer.write_cell(cell),
                None => writer.write_empty_cell(),
            }
        }
    }
}

/// Detect contiguous multi-subcolumn `X` headers (`X:Mean/X:SD/X:N`, `X:Mean/X:Lower/X:Upper`,
/// `X/X:2/X:3`, `X:1/X:2/X:3`, or `X:X1/X:X2/...`) starting at `col_offset` so multi-subcolumn
/// `XyTable` CSV/XLSX round-trips preserve `X` subcolumns instead of shifting them into `Y` datasets.
pub(crate) fn detect_xy_x_subcolumn_header(headers: &[&str], col_offset: usize) -> Option<(String, SubcolumnMode)> {
    let first = headers.get(col_offset)?.trim();
    if first.is_empty() {
        return None;
    }

    // 1. Check 3-column pre-summarized X header triples (`{base}:Mean`, `{base}:SD`, `{base}:N`, ...).
    if let (Some(h0), Some(h1), Some(h2)) = (headers.get(col_offset), headers.get(col_offset + 1), headers.get(col_offset + 2))
        && let (Some((p0, s0)), Some((p1, s1)), Some((p2, s2))) = (h0.trim().rsplit_once(':'), h1.trim().rsplit_once(':'), h2.trim().rsplit_once(':'))
    {
        let base = p0.trim();
        if !base.is_empty() && p1.trim() == base && p2.trim() == base {
            let t0 = s0.trim().to_ascii_lowercase();
            let t1 = s1.trim().to_ascii_lowercase();
            let t2 = s2.trim().to_ascii_lowercase();
            let mode = match (t0.as_str(), t1.as_str(), t2.as_str()) {
                ("mean", "sd", "n") => Some(SubcolumnMode::MeanSdN),
                ("mean", "sem", "n") => Some(SubcolumnMode::MeanSemN),
                ("mean", "%cv" | "cv", "n") => Some(SubcolumnMode::MeanCvN),
                ("mean", "-error", "+error") => Some(SubcolumnMode::MeanLowHigh),
                ("mean", "lower" | "lowerlimit" | "lower limit", "upper" | "upperlimit" | "upper limit") => Some(SubcolumnMode::UpperLowerLimits),
                ("median", "q1", "q3") => Some(SubcolumnMode::MedianIqr),
                _ => None,
            };
            if let Some(m) = mode {
                return Some((base.to_owned(), m));
            }
        }
    }

    // 1b. Check 2-column pre-summarized X header pairs (`{base}:Mean`, `{base}:SD` or `{base}:SEM`).
    if let (Some(h0), Some(h1)) = (headers.get(col_offset), headers.get(col_offset + 1))
        && let (Some((p0, s0)), Some((p1, s1))) = (h0.trim().rsplit_once(':'), h1.trim().rsplit_once(':'))
    {
        let base = p0.trim();
        if !base.is_empty() && p1.trim() == base {
            let t0 = s0.trim().to_ascii_lowercase();
            let t1 = s1.trim().to_ascii_lowercase();
            let mode = match (t0.as_str(), t1.as_str()) {
                ("mean", "sd") => Some(SubcolumnMode::MeanSd),
                ("mean", "sem") => Some(SubcolumnMode::MeanSem),
                _ => None,
            };
            if let Some(m) = mode {
                return Some((base.to_owned(), m));
            }
        }
    }

    // 2. Check `{base}`, `{base}:2`, `{base}:3`, ... contiguous sequence.
    let mut numbered_count = 1_usize;
    while numbered_count < MAX_SUBCOLUMNS
        && let Some(next_h) = headers.get(col_offset + numbered_count)
    {
        let expected = format!("{first}:{}", numbered_count + 1);
        if next_h.trim() == expected {
            numbered_count += 1;
        } else {
            break;
        }
    }
    if numbered_count >= 2 {
        return Some((first.to_owned(), SubcolumnMode::RawReplicates(numbered_count)));
    }

    // 3. Check `{base}:1`, `{base}:2`, ... or `{base}:X1`, `{base}:X2`, ... contiguous sequence.
    if let Some((base_raw, suf0_raw)) = first.rsplit_once(':') {
        let base = base_raw.trim();
        let suf0 = suf0_raw.trim();
        let is_x_prefixed = suf0.eq_ignore_ascii_case("x1");
        if !base.is_empty() && (suf0 == "1" || is_x_prefixed) {
            let mut count = 1_usize;
            while count < MAX_SUBCOLUMNS
                && let Some(next_h) = headers.get(col_offset + count)
                && let Some((nb, ns)) = next_h.trim().rsplit_once(':')
            {
                let ns_t = ns.trim();
                let matches_next =
                    if is_x_prefixed { ns_t.eq_ignore_ascii_case(&format!("x{}", count + 1)) } else { ns_t == format!("{}", count + 1) };
                if nb.trim() == base && matches_next {
                    count += 1;
                } else {
                    break;
                }
            }
            if count >= 2 {
                return Some((base.to_owned(), SubcolumnMode::RawReplicates(count)));
            }
        }
    }

    None
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`].
pub fn import_csv_to_datasheet(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_budget_and_x_mode(id, title, input, target_kind, subcolumn_mode, None, opts, MAX_IMPORT_CELLS)
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`] with an explicit optional `X`
/// subcolumn mode for [`TableKind::Xy`] tables (useful for headerless multi-subcolumn `X` inputs).
pub fn import_csv_to_datasheet_with_x_mode(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &CsvOptions,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_budget_and_x_mode(id, title, input, target_kind, subcolumn_mode, x_subcolumn_mode, opts, MAX_IMPORT_CELLS)
}

/// Result of importing delimited text with windowing, column-equality filtering, multi-block
/// splitting, and optional preamble metadata extraction (`R17.7`).
#[derive(Debug, Clone, PartialEq)]
pub struct CsvMultiImportResult {
    /// Emitted typed [`DataSheet`]s (one per block when `split_by_column` is set, else one sheet).
    pub sheets: Vec<DataSheet>,
    /// Optional shared [`InfoSheet`] populated from skipped preamble rows when `extract_preamble_info` is true.
    pub info_sheet: Option<InfoSheet>,
    /// Non-fatal import warnings (for example partial rows with an empty split discriminator).
    pub warnings: Vec<ImportWarning>,
}

/// Import delimited CSV/TSV text into one or more typed [`DataSheet`]s honoring [`ImportFilterSpec`]
/// windowing (`row_window`, `col_window`, `row_match`, `decimate_every_k`), optional
/// `split_by_column`, and optional `extract_preamble_info` (`R17.7`).
#[allow(clippy::too_many_arguments)]
pub fn import_csv_sheets_with_filter(
    base_id: impl Into<SheetId>,
    base_title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
    filter: &ImportFilterSpec,
    split_by_column: Option<usize>,
    extract_preamble_info_flag: bool,
) -> Result<CsvMultiImportResult, FormatError> {
    if split_by_column.is_some() && filter.row_match.is_some() {
        return Err(FormatError::InvalidPipeline {
            reason: String::from("cannot combine `split_by_column` and `filter.row_match` in the same CSV import"),
        });
    }
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }

    let base_id = base_id.into();
    let base_title = base_title.into();
    let mut parse_opts = opts.clone();
    parse_opts.parse_asterisk_exclusions = filter.parse_asterisk_exclusions;
    let prefix_cols = usize::from(parse_opts.has_row_titles)
        + usize::from(
            matches!(target_kind, TableKind::Xy | TableKind::Survival)
                || (matches!(target_kind, TableKind::PartsOfWhole) && !parse_opts.has_row_titles),
        );
    let data_col_limit = if matches!(target_kind, TableKind::Nested) {
        MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS)
    } else {
        MAX_DATA_SETS.saturating_mul(subcolumn_mode.subcolumn_count())
    };
    let max_cols = prefix_cols.saturating_add(data_col_limit).saturating_add(usize::from(split_by_column.is_some() || filter.row_match.is_some()));
    let header_slack = parse_opts.header_rows.saturating_mul(max_cols).min(65_536);
    let max_fields =
        MAX_IMPORT_CELLS.saturating_add(MAX_IMPORT_CELLS.min(MAX_ROWS).saturating_mul(prefix_cols)).saturating_add(header_slack).max(4_096);
    let records = parse_delimited_records_with_quotes_and_limits(input, &parse_opts, max_cols, max_fields)?;

    let (r_start, r_end_opt) = match filter.row_window {
        Some((s, e)) if e < s => return Err(FormatError::InvalidPipeline { reason: String::from("row_window end < start") }),
        Some((s, e)) => (s.min(records.len()), Some(e)),
        None => (0, None),
    };

    let mut warnings = Vec::new();
    let mut used_ids: HashSet<String> = HashSet::new();
    let info_sheet = if extract_preamble_info_flag && r_start > 0 {
        let skipped_rows: Vec<Vec<String>> =
            records.get(..r_start).unwrap_or(&[]).iter().map(|row| row.iter().map(|f| f.text.clone()).collect()).collect();
        let preamble = extract_preamble_info(&skipped_rows, parse_opts.decimal_separator);
        if preamble.is_empty() {
            None
        } else {
            let info_id = make_deterministic_split_id(base_id.as_str(), "info", &mut used_ids);
            let info_title = clamp_csv_title(&format!("{base_title} — Info"));
            build_preamble_info_sheet(info_id, info_title, &preamble, Vec::new())?
        }
    } else {
        None
    };

    let after_start = match r_end_opt {
        Some(e) => {
            let inclusive_end = e.min(records.len().saturating_sub(1));
            if r_start >= records.len() || inclusive_end < r_start { &[][..] } else { records.get(r_start..=inclusive_end).unwrap_or(&[]) }
        }
        None => records.get(r_start..).unwrap_or(&[]),
    };

    let max_raw_cols = after_start.iter().map(Vec::len).max().unwrap_or(0);
    let (c_start, c_end_opt) = match filter.col_window {
        Some((s, e)) if e < s => return Err(FormatError::InvalidPipeline { reason: String::from("col_window end < start") }),
        Some((s, e)) => (s, Some(e.min(max_raw_cols.saturating_sub(1)))),
        None => (0, None),
    };
    let windowed_records: Vec<Vec<ParsedCsvField>> = if c_start == 0 && c_end_opt.is_none() {
        after_start.to_vec()
    } else if max_raw_cols == 0 || c_start >= max_raw_cols {
        Vec::new()
    } else {
        let c_end = c_end_opt.unwrap_or_else(|| max_raw_cols.saturating_sub(1));
        after_start
            .iter()
            .map(|row| (c_start..=c_end).map(|c| row.get(c).cloned().unwrap_or(ParsedCsvField { text: String::new(), quoted: false })).collect())
            .collect()
    };

    let header_count = parse_opts.header_rows.min(windowed_records.len());
    let headers = collapse_delimited_headers(windowed_records.get(..header_count).unwrap_or(&[]));
    let raw_data_rows = windowed_records.get(header_count..).unwrap_or(&[]);

    let step = match filter.decimate_every_k {
        Some(0) => return Err(FormatError::InvalidPipeline { reason: String::from("decimate_every_k must be >= 1") }),
        Some(k) => k,
        None => 1,
    };
    let total_cols = headers.len().max(raw_data_rows.iter().map(Vec::len).max().unwrap_or(0));

    if let Some(raw_disc_col) = split_by_column {
        let disc_col = raw_disc_col
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`split_by_column` index {raw_disc_col} lies outside `col_window`") })?;
        if disc_col >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`split_by_column` index {raw_disc_col} is out of bounds for {total_cols}-column delimited input"),
            });
        }
        let mut block_order: Vec<String> = Vec::new();
        let mut block_map: HashMap<String, Vec<Vec<ParsedCsvField>>> = HashMap::new();
        let mut unlabeled = 0_usize;
        for orig_row in raw_data_rows {
            if orig_row.iter().all(|f| f.text.trim().is_empty()) {
                continue;
            }
            let key = orig_row.get(disc_col).map(|f| f.text.trim().to_owned()).unwrap_or_default();
            if key.is_empty() {
                unlabeled = unlabeled.saturating_add(1);
                continue;
            }
            let mut row = orig_row.clone();
            if disc_col < row.len() {
                row.remove(disc_col);
            }
            if !block_map.contains_key(&key) {
                block_order.push(key.clone());
            }
            block_map.entry(key).or_default().push(row);
        }
        if unlabeled > 0 {
            warnings.push(ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                base_title.as_str(),
                format!("skipped {unlabeled} non-empty row(s) with an empty value in `split_by_column` {raw_disc_col}"),
            ));
        }
        if block_order.is_empty() {
            return Err(FormatError::InvalidPipeline { reason: format!("`split_by_column` {raw_disc_col} produced no non-empty blocks") });
        }
        let mut split_headers = headers;
        if disc_col < split_headers.len() {
            split_headers.remove(disc_col);
        }
        let mut sheets = Vec::with_capacity(block_order.len());
        let mut linked_ids = Vec::with_capacity(block_order.len());
        for block_key in block_order {
            let block_rows: Vec<Vec<ParsedCsvField>> = block_map.remove(&block_key).unwrap_or_default().into_iter().step_by(step).collect();
            let sheet_id = make_deterministic_split_id(base_id.as_str(), &block_key, &mut used_ids);
            let title = clamp_csv_title(&format!("{base_title} — {block_key}"));
            let mut ds = build_datasheet_from_parsed_csv(
                sheet_id.clone(),
                title,
                &split_headers,
                &block_rows,
                header_count,
                target_kind,
                subcolumn_mode,
                None,
                &parse_opts,
                MAX_IMPORT_CELLS,
            )?;
            if let Some(ref info) = info_sheet {
                ds.info_sheet_id = Some(info.id.clone());
            }
            if target_kind == TableKind::Xy {
                warnings.extend(collect_xy_temporal_x_warnings(&ds));
            }
            linked_ids.push(sheet_id);
            sheets.push(ds);
        }
        let final_info = info_sheet.map(|mut info| {
            info.linked_data_sheets = linked_ids;
            info
        });
        return Ok(CsvMultiImportResult { sheets, info_sheet: final_info, warnings });
    }

    let (eff_headers, eff_rows) = if let Some(ref rm) = filter.row_match {
        let rel_col = rm
            .column
            .checked_sub(c_start)
            .ok_or_else(|| FormatError::InvalidPipeline { reason: format!("`row_match.column` index {} lies outside `col_window`", rm.column) })?;
        if rel_col >= total_cols {
            return Err(FormatError::InvalidPipeline {
                reason: format!("`row_match.column` index {} is out of bounds for {total_cols}-column delimited input", rm.column),
            });
        }
        let needle = rm.equals.trim();
        let mut kept = Vec::new();
        for orig_row in raw_data_rows {
            if orig_row.get(rel_col).is_some_and(|f| f.text.trim() == needle) {
                let mut row = orig_row.clone();
                if rm.drop_column && rel_col < row.len() {
                    row.remove(rel_col);
                }
                kept.push(row);
            }
        }
        let decimated: Vec<Vec<ParsedCsvField>> = kept.into_iter().step_by(step).collect();
        let mut h = headers;
        if rm.drop_column && rel_col < h.len() {
            h.remove(rel_col);
        }
        (h, decimated)
    } else {
        let decimated: Vec<Vec<ParsedCsvField>> = raw_data_rows.iter().step_by(step).cloned().collect();
        (headers, decimated)
    };

    let mut ds = build_datasheet_from_parsed_csv(
        base_id.clone(),
        base_title,
        &eff_headers,
        &eff_rows,
        header_count,
        target_kind,
        subcolumn_mode,
        None,
        &parse_opts,
        MAX_IMPORT_CELLS,
    )?;
    if target_kind == TableKind::Xy {
        warnings.extend(collect_xy_temporal_x_warnings(&ds));
    }
    let final_info = info_sheet.map(|mut info| {
        ds.info_sheet_id = Some(info.id.clone());
        info.linked_data_sheets = vec![base_id];
        info
    });
    Ok(CsvMultiImportResult { sheets: vec![ds], info_sheet: final_info, warnings })
}

fn truncate_csv_utf8_to_bytes(s: &str, max_bytes: usize) -> &str {
    if s.len() <= max_bytes {
        return s;
    }
    let mut end = 0_usize;
    for (idx, ch) in s.char_indices() {
        let next = idx + ch.len_utf8();
        if next > max_bytes {
            break;
        }
        end = next;
    }
    s.get(..end).unwrap_or("")
}

fn clamp_csv_title(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.len() <= MAX_TITLE_BYTES && validate_title(trimmed).is_ok() {
        return trimmed.to_owned();
    }
    let clipped = truncate_csv_utf8_to_bytes(trimmed, MAX_TITLE_BYTES.saturating_sub(3));
    format!("{clipped}...")
}

pub(crate) fn make_deterministic_split_id(base_id: &str, block_label: &str, used: &mut HashSet<String>) -> SheetId {
    let mut block_slug = String::with_capacity(block_label.len());
    let mut prev_sep = false;
    for ch in block_label.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            block_slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !block_slug.is_empty() {
            block_slug.push('_');
            prev_sep = true;
        }
    }
    let clean_block = block_slug.trim_matches('_');
    let clean_base = base_id.trim();
    let raw_stem = if clean_block.is_empty() { format!("{clean_base}_block") } else { format!("{clean_base}_{clean_block}") };
    let max_stem = MAX_SHEET_ID_BYTES.saturating_sub(16);
    let stem_trimmed = truncate_csv_utf8_to_bytes(&raw_stem, max_stem).trim_end_matches('_');
    let base = if stem_trimmed.is_empty() || SheetId::try_new(stem_trimmed).is_err() { "csv_block" } else { stem_trimmed };
    if used.insert(base.to_owned())
        && let Ok(id) = SheetId::try_new(base)
    {
        return id;
    }
    let mut n = 2_usize;
    loop {
        let candidate = format!("{base}_{n}");
        if used.insert(candidate.clone())
            && let Ok(id) = SheetId::try_new(&candidate)
        {
            return id;
        }
        n = n.saturating_add(1);
    }
}

/// Target unit when converting elapsed clock-time X strings (`h:mm:ss` / `m:ss`) to numeric values.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum XTimeUnit {
    Seconds,
    Minutes,
    Hours,
}

impl XTimeUnit {
    const fn divisor_seconds(self) -> f64 {
        match self {
            Self::Seconds => 1.0,
            Self::Minutes => 60.0,
            Self::Hours => 3600.0,
        }
    }
}

/// Parse an unsigned elapsed clock timestamp (`H:MM:SS(.fff)` or `M:SS(.fff)`) into total seconds.
fn parse_elapsed_time_seconds(raw: &str) -> Option<f64> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.chars().any(char::is_whitespace) {
        return None;
    }
    let parts: Vec<&str> = trimmed.split(':').collect();
    let (hours, minutes, sec_part) = match parts.as_slice() {
        [h, m, s] => {
            if h.is_empty() || h.len() > 6 || !h.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            if m.len() != 2 || !m.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let h_val = h.parse::<u64>().ok()?;
            let m_val = m.parse::<u64>().ok()?;
            if m_val >= 60 {
                return None;
            }
            (h_val, m_val, *s)
        }
        [m, s] => {
            if m.is_empty() || m.len() > 6 || !m.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            let m_val = m.parse::<u64>().ok()?;
            (0_u64, m_val, *s)
        }
        _ => return None,
    };
    let (sec_int, sec_frac) = match sec_part.split_once('.') {
        Some((i, f)) => {
            if f.is_empty() || !f.bytes().all(|b| b.is_ascii_digit()) {
                return None;
            }
            (i, Some(f))
        }
        None => (sec_part, None),
    };
    if sec_int.len() != 2 || !sec_int.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let s_int_val = sec_int.parse::<u64>().ok()?;
    if s_int_val >= 60 {
        return None;
    }
    let secs = if sec_frac.is_some() { sec_part.parse::<f64>().ok()? } else { s_int_val as f64 };
    let total = (hours as f64) * 3600.0 + (minutes as f64) * 60.0 + secs;
    total.is_finite().then_some(total)
}

/// Detect structural calendar date strings (`YYYY-MM-DD`, `YYYY/MM/DD`, `MM/DD/YYYY`, optional time tail).
fn looks_like_date_text(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return false;
    }
    let date_token = trimmed.split(['T', ' ']).next().unwrap_or("");
    let sep = if date_token.contains('-') {
        '-'
    } else if date_token.contains('/') {
        '/'
    } else {
        return false;
    };
    let parts: Vec<&str> = date_token.split(sep).collect();
    let [a, b, c] = parts.as_slice() else {
        return false;
    };
    if !a.bytes().all(|ch| ch.is_ascii_digit()) || !b.bytes().all(|ch| ch.is_ascii_digit()) || !c.bytes().all(|ch| ch.is_ascii_digit()) {
        return false;
    }
    let is_year_first = a.len() == 4 && (1..=2).contains(&b.len()) && (1..=2).contains(&c.len());
    let is_year_last = (1..=2).contains(&a.len()) && (1..=2).contains(&b.len()) && c.len() == 4;
    if !is_year_first && !is_year_last {
        return false;
    }
    let (m_str, d_str) = if is_year_first { (*b, *c) } else { (*a, *b) };
    let (Ok(m_val), Ok(d_val)) = (m_str.parse::<u32>(), d_str.parse::<u32>()) else {
        return false;
    };
    if !(1..=31).contains(&d_val) || !(1..=31).contains(&m_val) {
        return false;
    }
    if is_year_first && m_val > 12 {
        return false;
    }
    is_year_first || m_val <= 12 || d_val <= 12
}

/// Convert elapsed clock-time text cells (`h:mm:ss` / `m:ss`) in an XY table's X column to numeric elapsed values.
///
/// Returns `(converted_count, remaining_non_numeric_count)`.
pub fn convert_xy_time_x_cells(ds: &mut DataSheet, unit: XTimeUnit) -> Result<(usize, usize), FormatError> {
    let TableArchetype::Xy(xy) = &mut ds.archetype else {
        return Err(FormatError::InvalidPipeline { reason: String::from("`convert_xy_time_x_cells` is only supported on XY tables") });
    };
    let divisor = unit.divisor_seconds();
    let mut converted = 0_usize;
    let mut remaining_non_numeric = 0_usize;
    for row in &mut xy.x_cells {
        for cell in row {
            if cell.excluded {
                continue;
            }
            let text_opt = match &cell.value {
                CellValue::Text(s) if !s.trim().is_empty() => Some(s.clone()),
                _ => None,
            };
            if let Some(raw) = text_opt {
                if let Some(secs) = parse_elapsed_time_seconds(&raw) {
                    let val = secs / divisor;
                    if val.is_finite() {
                        *cell = Cell::number(val);
                        converted = converted.saturating_add(1);
                    } else {
                        remaining_non_numeric = remaining_non_numeric.saturating_add(1);
                    }
                } else {
                    remaining_non_numeric = remaining_non_numeric.saturating_add(1);
                }
            }
        }
    }
    Ok((converted, remaining_non_numeric))
}

/// Inspect an XY table's X column for elapsed-time or date text strings and emit actionable import warnings (`CB-176`).
#[must_use]
pub fn collect_xy_temporal_x_warnings(ds: &DataSheet) -> Vec<ImportWarning> {
    let TableArchetype::Xy(xy) = &ds.archetype else {
        return Vec::new();
    };
    let mut elapsed_time_count = 0_usize;
    let mut date_text_count = 0_usize;
    for row in &xy.x_cells {
        for cell in row {
            match &cell.value {
                CellValue::Text(s) if !s.trim().is_empty() => {
                    if parse_elapsed_time_seconds(s).is_some() {
                        elapsed_time_count = elapsed_time_count.saturating_add(1);
                    } else if looks_like_date_text(s) {
                        date_text_count = date_text_count.saturating_add(1);
                    }
                }
                _ => {}
            }
        }
    }
    let mut warnings = Vec::new();
    if elapsed_time_count > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            ds.title.as_str(),
            format!(
                "X column `{}` contains {elapsed_time_count} elapsed-time text cell(s) (e.g. `h:mm:ss`) imported as text; XY analyses require numeric X (pass `convert_x_time_unit`: \"seconds\" or \"minutes\" on `table.importCsv` to convert elapsed times to numbers)",
                xy.x_title
            ),
        ));
    }
    if date_text_count > 0 {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            ds.title.as_str(),
            format!(
                "X column `{}` contains {date_text_count} date text cell(s) imported as text; XY analyses require numeric X values (convert dates to numeric elapsed offsets before analyzing)",
                xy.x_title
            ),
        ));
    }
    warnings
}

/// Import delimited CSV/TSV text into a typed [`DataSheet`] bounded by `max_cells`.
pub(crate) fn import_csv_to_datasheet_with_budget(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    opts: &CsvOptions,
    max_cells: usize,
) -> Result<DataSheet, FormatError> {
    import_csv_to_datasheet_with_budget_and_x_mode(id, title, input, target_kind, subcolumn_mode, None, opts, max_cells)
}

#[allow(clippy::too_many_arguments)]
fn import_csv_to_datasheet_with_budget_and_x_mode(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    input: &str,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &CsvOptions,
    max_cells: usize,
) -> Result<DataSheet, FormatError> {
    subcolumn_mode.validate()?;
    if !target_kind.allows_subcolumn_mode(subcolumn_mode) {
        return Err(FormatError::Doc(curvebook_doc::DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: subcolumn_mode }));
    }
    if let Some(x_sub) = explicit_x_subcolumn_mode {
        x_sub.validate()?;
        if target_kind != TableKind::Xy {
            return Err(FormatError::Doc(curvebook_doc::DocError::IncompatibleSubcolumnMode { archetype: target_kind, mode: x_sub }));
        }
    }
    let prefix_cols = usize::from(opts.has_row_titles)
        + match target_kind {
            TableKind::Xy => explicit_x_subcolumn_mode.map_or(MAX_SUBCOLUMNS, SubcolumnMode::subcolumn_count),
            TableKind::Survival => 1,
            TableKind::PartsOfWhole if !opts.has_row_titles => 1,
            _ => 0,
        };
    let data_col_limit = if matches!(target_kind, TableKind::Nested) {
        MAX_DATA_SETS.saturating_mul(MAX_SUBCOLUMNS)
    } else {
        MAX_DATA_SETS.saturating_mul(subcolumn_mode.subcolumn_count())
    };
    let max_cols = prefix_cols.saturating_add(data_col_limit);
    let header_slack = opts.header_rows.saturating_mul(max_cols).min(65_536);
    let max_fields = max_cells.saturating_add(max_cells.min(MAX_ROWS).saturating_mul(prefix_cols)).saturating_add(header_slack).max(4_096);
    let records = parse_delimited_records_with_quotes_and_limits(input, opts, max_cols, max_fields)?;

    let header_count = opts.header_rows.min(records.len());
    let headers = collapse_delimited_headers(records.get(..header_count).unwrap_or(&[]));
    let data_rows = records.get(header_count..).unwrap_or(&[]);
    build_datasheet_from_parsed_csv(
        id.into(),
        title.into(),
        &headers,
        data_rows,
        header_count,
        target_kind,
        subcolumn_mode,
        explicit_x_subcolumn_mode,
        opts,
        max_cells,
    )
}

#[allow(clippy::too_many_arguments)]
fn build_datasheet_from_parsed_csv(
    id: SheetId,
    title: String,
    headers: &[ParsedCsvField],
    data_rows: &[Vec<ParsedCsvField>],
    header_count: usize,
    target_kind: TableKind,
    subcolumn_mode: SubcolumnMode,
    explicit_x_subcolumn_mode: Option<SubcolumnMode>,
    opts: &CsvOptions,
    max_cells: usize,
) -> Result<DataSheet, FormatError> {
    let row_count = data_rows.len();
    validate_rows(row_count)?;

    let raw_col_count = headers.len().max(data_rows.iter().map(Vec::len).max().unwrap_or(0));
    let has_row_titles = opts.has_row_titles && raw_col_count > 0;
    let mut col_offset = usize::from(has_row_titles);
    let err_line = header_count.saturating_add(1);

    let arch = match target_kind {
        TableKind::Xy => {
            let header_strs: Vec<&str> = headers.iter().map(|f| f.text.as_str()).collect();
            let detected_x = detect_xy_x_subcolumn_header(&header_strs, col_offset);
            let x_sub_mode = explicit_x_subcolumn_mode.or_else(|| detected_x.as_ref().map(|(_, m)| *m)).unwrap_or(SubcolumnMode::Single);
            let x_subs = x_sub_mode.subcolumn_count();
            let x_title_field = headers.get(col_offset).filter(|f| !f.text.trim().is_empty());
            let x_col_idx = col_offset;
            let available_x_cols = raw_col_count.saturating_sub(col_offset).min(x_subs);
            col_offset = col_offset.saturating_add(available_x_cols);
            let subs = subcolumn_mode.subcolumn_count();
            let data_cols = raw_col_count.saturating_sub(col_offset);
            let ds_count = data_cols.div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, x_subs, err_line, max_cells)?;
            let mut xy = XyTable::new_with_x_mode(XColumnMode::Numbers { subcolumn_mode: x_sub_mode }, subcolumn_mode, ds_count, row_count)?;
            xy.x_title = match detected_x {
                Some((base, _)) => sanitize_title(strip_csv_formula_guard_str(&base))?,
                None => match x_title_field {
                    Some(f) => header_field_title(f)?,
                    None => String::from("X"),
                },
            };
            assign_row_titles(&mut xy.row_titles, data_rows, has_row_titles);
            xy.row_titles_expanded = opts.has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                for s in 0..available_x_cols {
                    if let Some(tok) = rec.get(x_col_idx + s) {
                        xy.set_x_subcell(r, s, parse_csv_field_cell(tok, opts))?;
                    }
                }
            }
            populate_datasets(&mut xy.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Xy(xy)
        }
        TableKind::Column => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, 0, err_line, max_cells)?;
            let hint = if subcolumn_mode.is_pre_summarized() { ColumnDesignHint::PrecomputedError } else { ColumnDesignHint::UnpairedReplicates };
            let mut col = ColumnTable::new_with_subcolumns(hint, subcolumn_mode, ds_count, row_count)?;
            assign_row_titles(&mut col.row_titles, data_rows, has_row_titles);
            col.row_titles_expanded = opts.has_row_titles;
            populate_datasets(&mut col.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Column(col)
        }
        TableKind::Grouped => {
            let subs = subcolumn_mode.subcolumn_count();
            let ds_count = raw_col_count.saturating_sub(col_offset).div_ceil(subs);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, subs, 0, err_line, max_cells)?;
            let mut grp = GroupedTable::new(subcolumn_mode, ds_count, row_count)?;
            assign_row_titles(&mut grp.row_titles, data_rows, has_row_titles);
            populate_datasets(&mut grp.data_sets, data_rows, headers, col_offset, subs, opts)?;
            TableArchetype::Grouped(grp)
        }
        TableKind::Contingency => {
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 0, err_line, max_cells)?;
            let mut cont = ContingencyTable::new(ds_count, row_count)?;
            assign_row_titles(&mut cont.row_titles, data_rows, has_row_titles);
            populate_datasets(&mut cont.data_sets, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::Contingency(cont)
        }
        TableKind::Survival => {
            let time_title_field = headers.get(col_offset).filter(|f| !f.text.trim().is_empty());
            let time_col = col_offset;
            if raw_col_count > col_offset {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 1, err_line, max_cells)?;
            let mut surv = SurvivalTable::new(ds_count, row_count)?;
            surv.time_title = match time_title_field {
                Some(f) => header_field_title(f)?,
                None => String::from("Elapsed Time"),
            };
            assign_row_titles(&mut surv.row_titles, data_rows, has_row_titles);
            surv.row_titles_expanded = opts.has_row_titles;
            for (r, rec) in data_rows.iter().enumerate() {
                if let Some(tok) = rec.get(time_col)
                    && let Some(slot) = surv.times.get_mut(r)
                {
                    *slot = parse_csv_field_cell(tok, opts);
                }
            }
            populate_datasets(&mut surv.cohorts, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::Survival(surv)
        }
        TableKind::PartsOfWhole => {
            let label_col = col_offset;
            if raw_col_count > col_offset && !opts.has_row_titles {
                col_offset += 1;
            }
            let ds_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(ds_count)?;
            validate_csv_cell_budget(row_count, ds_count, 1, 0, err_line, max_cells)?;
            let mut pow = PartsOfWholeTable::new(ds_count, row_count)?;
            if has_row_titles {
                assign_row_titles(&mut pow.slice_labels, data_rows, true);
            } else if !opts.has_row_titles {
                pow.slice_labels =
                    data_rows.iter().map(|r| r.get(label_col).map(|f| strip_csv_formula_guard_str(&f.text).to_owned()).unwrap_or_default()).collect();
            }
            populate_datasets(&mut pow.data_sets, data_rows, headers, col_offset, 1, opts)?;
            TableArchetype::PartsOfWhole(pow)
        }
        TableKind::MultipleVariables => {
            let var_count = raw_col_count.saturating_sub(col_offset);
            validate_data_sets(var_count)?;
            validate_csv_cell_budget(row_count, var_count, 1, 0, err_line, max_cells)?;
            let mut mv = MultipleVariablesTable::new(var_count, row_count)?;
            assign_row_titles(&mut mv.row_titles, data_rows, has_row_titles);
            mv.row_titles_expanded = opts.has_row_titles;
            for (idx, var) in mv.variables.iter_mut().enumerate() {
                let c = col_offset + idx;
                if let Some(h) = headers.get(c).filter(|s| !s.text.trim().is_empty()) {
                    var.title = header_field_title(h)?;
                }
                for (r, rec) in data_rows.iter().enumerate() {
                    if let Some(tok) = rec.get(c)
                        && let Some(slot) = var.cells.get_mut(r)
                    {
                        *slot = parse_csv_field_cell(tok, opts);
                    }
                }
                var.refresh_inferred_role();
            }
            TableArchetype::MultipleVariables(mv)
        }
        TableKind::Nested => import_csv_nested_table(&CsvNestedContext {
            headers,
            data_rows,
            col_offset,
            raw_col_count,
            row_count,
            has_row_titles,
            subcolumn_mode,
            opts,
            err_line,
            max_cells,
        })?,
    };

    Ok(DataSheet::new(id, title, arch)?)
}

struct CsvNestedContext<'a> {
    headers: &'a [ParsedCsvField],
    data_rows: &'a [Vec<ParsedCsvField>],
    col_offset: usize,
    raw_col_count: usize,
    row_count: usize,
    has_row_titles: bool,
    subcolumn_mode: SubcolumnMode,
    opts: &'a CsvOptions,
    err_line: usize,
    max_cells: usize,
}

fn import_csv_nested_table(ctx: &CsvNestedContext<'_>) -> Result<TableArchetype, FormatError> {
    let expected_value_cols = ctx.raw_col_count.saturating_sub(ctx.col_offset);
    let mut value_headers: Vec<String> = ctx.headers.get(ctx.col_offset..).unwrap_or(&[]).iter().map(|f| f.text.clone()).collect();
    if value_headers.len() < expected_value_cols {
        value_headers.resize(expected_value_cols, String::new());
    }
    let groups_spec = parse_nested_column_groups(&value_headers, ctx.col_offset, ctx.subcolumn_mode);
    let group_count = groups_spec.len();
    validate_data_sets(group_count)?;
    let mut total_units: usize = 0;
    for spec in &groups_spec {
        let units = spec.col_indices.len().max(1);
        validate_subcolumns(units)?;
        total_units = total_units
            .checked_add(units)
            .ok_or_else(|| FormatError::CsvParse { line: ctx.err_line, reason: String::from("table cell count overflow") })?;
    }
    let total_cells = ctx
        .row_count
        .checked_mul(total_units)
        .ok_or_else(|| FormatError::CsvParse { line: ctx.err_line, reason: String::from("table cell count overflow") })?;
    check_csv_cell_limit(total_cells, ctx.err_line, ctx.max_cells)?;

    let mut nested = NestedTable::new(group_count, 1, ctx.row_count)?;
    assign_row_titles(&mut nested.row_titles, ctx.data_rows, ctx.has_row_titles);
    nested.row_titles_expanded = ctx.opts.has_row_titles;
    for (g_idx, spec) in groups_spec.iter().enumerate() {
        let stripped_group = strip_csv_formula_guard_str(&spec.group_title);
        let title_str = if stripped_group.trim().is_empty() { default_column_label(g_idx) } else { sanitize_title(stripped_group)? };
        let units = spec.col_indices.len().max(1);
        let mut grp = NestedGroupColumn::new(title_str, units, ctx.row_count)?;
        for (u_idx, raw_sub) in spec.sub_titles.iter().enumerate() {
            if let Some(sub_title) = raw_sub.as_ref().map(|s| strip_csv_formula_guard_str(s).trim()).filter(|s| !s.is_empty())
                && let Some(slot) = grp.subcolumn_titles.get_mut(u_idx)
            {
                *slot = sanitize_title(sub_title)?;
            }
        }
        for (r, rec) in ctx.data_rows.iter().enumerate() {
            for (u_idx, &col_idx) in spec.col_indices.iter().enumerate() {
                if let Some(tok) = rec.get(col_idx)
                    && let Some(row_cells) = grp.cells.get_mut(r)
                    && let Some(cell) = row_cells.get_mut(u_idx)
                {
                    *cell = parse_csv_field_cell(tok, ctx.opts);
                }
            }
        }
        if let Some(slot) = nested.groups.get_mut(g_idx) {
            *slot = grp;
        }
    }
    Ok(TableArchetype::Nested(nested))
}

struct NestedColumnGroupSpec {
    group_title: String,
    col_indices: Vec<usize>,
    sub_titles: Vec<Option<String>>,
}

fn parse_nested_column_groups(value_headers: &[String], col_offset: usize, subcolumn_mode: SubcolumnMode) -> Vec<NestedColumnGroupSpec> {
    if value_headers.is_empty() {
        return Vec::new();
    }

    let split_pairs: Vec<Option<(&str, &str)>> =
        value_headers.iter().map(|h| h.rsplit_once(':').filter(|(p, s)| !p.trim().is_empty() && !s.trim().is_empty())).collect();

    let all_colon = split_pairs.iter().all(Option::is_some);
    let any_adjacent_colon_match = split_pairs.windows(2).any(|w| matches!(*w, [Some((p1, _)), Some((p2, _))] if p1.trim() == p2.trim()));

    if all_colon || any_adjacent_colon_match {
        return group_nested_by_colon(value_headers, &split_pairs, col_offset);
    }

    let chunk = match subcolumn_mode {
        SubcolumnMode::RawReplicates(k) if k > 1 => k,
        _ => 1,
    };
    if chunk > 1 && value_headers.len() >= chunk && value_headers.len().is_multiple_of(chunk) {
        return value_headers
            .chunks(chunk)
            .enumerate()
            .map(|(chunk_idx, cols)| {
                let start = col_offset + chunk_idx * chunk;
                let group_title = cols.first().map(|s| s.trim().to_owned()).unwrap_or_default();
                let col_indices = (start..start + cols.len()).collect();
                let sub_titles = cols.iter().map(|s| (!s.trim().is_empty()).then(|| s.trim().to_owned())).collect();
                NestedColumnGroupSpec { group_title, col_indices, sub_titles }
            })
            .collect();
    }

    value_headers
        .iter()
        .enumerate()
        .map(|(i, h)| {
            let trimmed = h.trim().to_owned();
            NestedColumnGroupSpec { group_title: trimmed, col_indices: vec![col_offset + i], sub_titles: vec![None] }
        })
        .collect()
}

fn group_nested_by_colon(value_headers: &[String], split_pairs: &[Option<(&str, &str)>], col_offset: usize) -> Vec<NestedColumnGroupSpec> {
    let mut groups: Vec<NestedColumnGroupSpec> = Vec::new();
    for (i, h) in value_headers.iter().enumerate() {
        let col_idx = col_offset + i;
        if let Some((prefix, _)) = split_pairs.get(i).copied().flatten() {
            let prefix_trimmed = prefix.trim();
            if let Some(last) = groups.last_mut()
                && last.group_title == prefix_trimmed
                && !last.sub_titles.first().is_some_and(Option::is_none)
            {
                last.col_indices.push(col_idx);
                last.sub_titles.push(Some(h.trim().to_owned()));
                continue;
            }
            groups.push(NestedColumnGroupSpec {
                group_title: prefix_trimmed.to_owned(),
                col_indices: vec![col_idx],
                sub_titles: vec![Some(h.trim().to_owned())],
            });
        } else {
            groups.push(NestedColumnGroupSpec { group_title: h.trim().to_owned(), col_indices: vec![col_idx], sub_titles: vec![None] });
        }
    }
    groups
}

fn check_csv_cell_limit(total_cells: usize, line: usize, max_cells: usize) -> Result<(), FormatError> {
    if total_cells > max_cells {
        return Err(FormatError::CsvParse {
            line,
            reason: format!("dense cell allocation {total_cells} exceeds remaining import budget {max_cells} (cap {MAX_IMPORT_CELLS})"),
        });
    }
    Ok(())
}

fn validate_csv_cell_budget(
    rows: usize,
    cols: usize,
    subs: usize,
    extra_cols_per_row: usize,
    line: usize,
    max_cells: usize,
) -> Result<(), FormatError> {
    let per_row = cols
        .checked_mul(subs)
        .and_then(|v| v.checked_add(extra_cols_per_row))
        .ok_or_else(|| FormatError::CsvParse { line, reason: String::from("table cell count overflow") })?;
    let total_cells = rows.checked_mul(per_row).ok_or_else(|| FormatError::CsvParse { line, reason: String::from("table cell count overflow") })?;
    check_csv_cell_limit(total_cells, line, max_cells)
}

fn assign_row_titles(dst: &mut [String], data_rows: &[Vec<ParsedCsvField>], has_row_titles: bool) {
    if !has_row_titles {
        return;
    }
    for (slot, rec) in dst.iter_mut().zip(data_rows.iter()) {
        if let Some(first) = rec.first() {
            *slot = strip_csv_formula_guard_str(&first.text).to_owned();
        }
    }
}

fn sanitize_title(raw: &str) -> Result<String, FormatError> {
    let trimmed = raw.trim().to_owned();
    validate_title(&trimmed)?;
    Ok(trimmed)
}

fn header_field_title(field: &ParsedCsvField) -> Result<String, FormatError> {
    let clean = strip_csv_formula_guard_str(&field.text);
    if field.quoted {
        validate_title(clean)?;
        Ok(clean.to_owned())
    } else {
        sanitize_title(clean)
    }
}

fn collapse_delimited_headers(header_rows: &[Vec<ParsedCsvField>]) -> Vec<ParsedCsvField> {
    match header_rows {
        [] => Vec::new(),
        [single] => single.clone(),
        many => {
            let raw_rows: Vec<Vec<String>> = many.iter().map(|row| row.iter().map(|f| f.text.clone()).collect()).collect();
            let col_count = many.iter().map(Vec::len).max().unwrap_or(0);
            let collapsed = collapse_merged_header_rows(&raw_rows);
            collapsed
                .into_iter()
                .enumerate()
                .take(col_count.max(many.first().map_or(0, Vec::len)))
                .map(|(col_idx, text)| {
                    let quoted = many.iter().any(|row| row.get(col_idx).is_some_and(|f| f.quoted));
                    ParsedCsvField { text, quoted }
                })
                .collect()
        }
    }
}

/// Collapse multi-row (possibly horizontally merged/blank-spanned) header rows into single column titles.
///
/// For `rows.len() > 1`, non-empty labels in upper header tiers are carried forward across adjacent
/// empty cells up to the last non-empty header column, then non-empty distinct tiers per column are
/// joined with `" - "`.
#[must_use]
pub fn collapse_merged_header_rows(rows: &[Vec<String>]) -> Vec<String> {
    match rows {
        [] => Vec::new(),
        [single] => single.clone(),
        many => {
            let active_cols = many.iter().map(|r| r.iter().rposition(|s| !s.trim().is_empty()).map_or(0, |idx| idx + 1)).max().unwrap_or(0);
            if active_cols == 0 {
                return Vec::new();
            }

            let mut expanded: Vec<Vec<String>> = Vec::with_capacity(many.len());
            for (tier_idx, row) in many.iter().enumerate() {
                let mut tier = Vec::with_capacity(active_cols);
                let mut carry: Option<String> = None;
                let fill_blanks = tier_idx + 1 < many.len();
                for col in 0..active_cols {
                    let cell = row.get(col).map(|s| s.trim()).unwrap_or("");
                    if !cell.is_empty() {
                        carry = Some(cell.to_owned());
                        tier.push(cell.to_owned());
                    } else if fill_blanks
                        && let Some(ref carried) = carry
                        && many.iter().skip(tier_idx + 1).any(|lower| lower.get(col).is_some_and(|s| !s.trim().is_empty()))
                    {
                        tier.push(carried.clone());
                    } else {
                        tier.push(String::new());
                    }
                }
                expanded.push(tier);
            }

            let mut out = Vec::with_capacity(active_cols);
            for col in 0..active_cols {
                let mut parts: Vec<&str> = Vec::with_capacity(expanded.len());
                for tier in &expanded {
                    if let Some(val) = tier.get(col).map(String::as_str)
                        && !val.is_empty()
                        && parts.last().copied() != Some(val)
                    {
                        parts.push(val);
                    }
                }
                out.push(parts.join(" - "));
            }
            out
        }
    }
}

fn populate_datasets(
    data_sets: &mut [DataSetColumn],
    data_rows: &[Vec<ParsedCsvField>],
    headers: &[ParsedCsvField],
    col_offset: usize,
    subs: usize,
    opts: &CsvOptions,
) -> Result<(), FormatError> {
    for (ds_idx, ds) in data_sets.iter_mut().enumerate() {
        let base_col = col_offset + ds_idx * subs;
        if let Some(raw_header) = headers.get(base_col).filter(|s| !s.text.trim().is_empty()) {
            let unguarded = strip_csv_formula_guard_str(&raw_header.text);
            let base = if subs > 1 { unguarded.rsplit_once(':').map_or(unguarded, |(lhs, _)| lhs) } else { unguarded };
            ds.title = if raw_header.quoted {
                validate_title(base)?;
                base.to_owned()
            } else {
                sanitize_title(base)?
            };
        }
        for (r, rec) in data_rows.iter().enumerate() {
            for s in 0..subs {
                if let Some(tok) = rec.get(base_col + s)
                    && let Some(slot) = ds.cell_mut(r, s)
                {
                    *slot = parse_csv_field_cell(tok, opts);
                }
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod dialect_tests {
    use curvebook_doc::Cell;

    use super::{
        CsvOptions, parse_csv_field_cell, parse_delimited_records, parse_delimited_records_with_limits,
        parse_delimited_records_with_quotes_and_limits,
    };
    use crate::error::FormatError;

    #[test]
    fn format_dialect_parses_quoted_numeric_blank_lines_and_unicode_quotes() {
        let mut opts = CsvOptions::csv();
        opts.delimiter = '§';
        opts.quote_char = '«';
        let input = "\u{FEFF}«42.5«§42.5\r\n\r\n«a««b\nc«§««";
        let rows = parse_delimited_records_with_quotes_and_limits(input, &opts, 16, 64).unwrap();
        assert_eq!(rows.len(), 3);
        assert_eq!(parse_csv_field_cell(&rows[0][0], &opts), Cell::number(42.5));
        assert_eq!(parse_csv_field_cell(&rows[0][1], &opts), Cell::number(42.5));
        // Standalone blank line is preserved as a single empty unquoted field in format::csv.
        assert_eq!(rows[1].len(), 1);
        assert_eq!(rows[1][0].text, "");
        assert!(!rows[1][0].quoted);
        assert_eq!(rows[2][0].text, "a«b\nc");
        assert!(rows[2][0].quoted);
        assert_eq!(parse_csv_field_cell(&rows[2][1], &opts), Cell::text(""));
    }

    #[test]
    fn format_dialect_enforces_limits_and_reports_line_numbers() {
        let opts = CsvOptions::csv();
        assert!(matches!(parse_delimited_records("a,b\nc\"d,e", &opts), Err(FormatError::CsvParse { line: 2, .. })));
        assert!(matches!(parse_delimited_records("\"a\nb\"z,1", &opts), Err(FormatError::CsvParse { line: 2, .. })));
        assert!(matches!(parse_delimited_records("1,2\n\"unclosed", &opts), Err(FormatError::CsvParse { line: 2, .. })));
        assert!(matches!(parse_delimited_records_with_limits("1,2,3", &opts, 2, 100), Err(FormatError::CsvParse { line: 1, .. })));
        assert!(matches!(parse_delimited_records_with_limits("1,2\n3,4", &opts, 10, 3), Err(FormatError::CsvParse { line: 2, .. })));
    }
}
