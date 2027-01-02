//! RFC-4180 CSV/TSV parser & writer and typed `DataSheet` import/export.

use std::borrow::Cow;

mod decimal_comma;
mod export;
mod import;

pub use export::{
    ExcludedExportMode, count_excluded_cells, export_datasheet_to_csv, export_datasheet_to_csv_with_neutralization, format_cell_grid_delimited,
    format_cell_token, measure_datasheet_csv_bytes,
};
pub use import::{
    CsvFilteredImportSpec, CsvMultiImportResult, collapse_merged_header_rows, detect_xy_x_subcolumn_header, import_csv_sheets_with_filter,
    import_csv_sheets_with_filter_and_roles, import_csv_to_datasheet, import_csv_to_datasheet_with_budget, import_csv_to_datasheet_with_x_mode,
    make_deterministic_split_id,
};

use std::fmt::Write as _;

use curvebook_doc::{
    Cell, CellParseMode, CellValue, DataSheet, DelimitedScanError, DelimitedScanOptions, DelimitedVisitorError, MAX_DATA_SETS, MAX_ROWS,
    MAX_SUBCOLUMNS, SentinelMapping, TableArchetype, default_missing_sentinels, encode_quoted_excluded_text, escape_quoted_active_text,
    infer_number_separators, is_delimited_missing_sentinel, looks_like_detection_limit_token, parse_delimited_field_cell_with_sentinels,
    parse_delimited_token_with_sentinels, parse_import_number, scan_delimited,
};

use crate::error::{FormatError, ImportWarning, ImportWarningKind};

/// Maximum byte prefix scanned during delimiter/separator auto-detection.
const DETECT_SAMPLE_MAX_BYTES: usize = 64 * 1024;

/// Maximum dense `Cell` entries allocated by delimited table import, filtering, or growth.
pub const MAX_IMPORT_CELLS: usize = curvebook_doc::MAX_IMPORT_CELLS;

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
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub excluded_sentinels: Vec<String>,
    #[serde(default, skip_serializing_if = "ExcludedExportMode::is_marked")]
    pub excluded_mode: ExcludedExportMode,
    #[serde(default = "export::default_true", skip_serializing_if = "export::is_true")]
    pub include_column_titles: bool,
}

impl Default for CsvOptions {
    fn default() -> Self {
        Self::csv()
    }
}

/// Recognize an optional spreadsheet `sep=<char>` directive on line 1 (with optional UTF-8 BOM
/// and optional surrounding quotes such as `"sep=;"`), returning `(Some(delim), rest)` (`CB-1777`).
pub(super) fn strip_sep_directive(input: &str) -> (Option<char>, &str) {
    let body = input.trim_prefix('\u{FEFF}');
    let (first_line, rest) = if let Some(idx) = body.find(['\r', '\n']) {
        let line = body.get(..idx).unwrap_or("");
        let after = body.get(idx..).unwrap_or("");
        let tail = if let Some(s) = after.strip_prefix("\r\n") {
            s
        } else if let Some(s) = after.strip_prefix('\n') {
            s
        } else {
            after.trim_prefix('\r')
        };
        (line, tail)
    } else {
        (body, "")
    };
    let unwrapped = first_line.strip_prefix('"').and_then(|s| s.strip_suffix('"')).unwrap_or(first_line);
    let Some(prefix) = unwrapped.get(..4) else {
        return (None, input);
    };
    if !prefix.eq_ignore_ascii_case("sep=") {
        return (None, input);
    }
    let Some(rem) = unwrapped.get(4..) else {
        return (None, input);
    };
    let mut chars = rem.chars();
    let Some(delim) = chars.next() else {
        return (None, input);
    };
    if chars.next().is_some() || delim.is_ascii_alphanumeric() || matches!(delim, '"' | '\r' | '\n') {
        return (None, input);
    }
    (Some(delim), rest)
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
            excluded_sentinels: Vec::new(),
            excluded_mode: ExcludedExportMode::Marked,
            include_column_titles: true,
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
        let sample = input.trim_prefix('\u{FEFF}');
        if let (Some(sep), rest) = strip_sep_directive(sample) {
            let mut opts = Self { delimiter: sep, ..Self::csv() };
            let sample_tokens = collect_detection_tokens(rest, sep);
            let (decimal, thousands) = infer_number_separators(sample_tokens.iter().map(String::as_str), sep);
            opts.decimal_separator = decimal;
            opts.thousands_separator = thousands;
            return opts;
        }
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

    /// Detect the column delimiter of `input` when its decimal separator is already known.
    ///
    /// Under a decimal comma, `1,5` is one number, so a comma is the delimiter only when it cannot be
    /// the decimal mark (`1,2,3`), when decimal commas are quoted (`"1,5","2,5"`), or when a `sep=`
    /// line says so. A single column of numbers has no delimiter and reports a tab.
    #[must_use]
    pub fn detect_delimiter_for_decimal(input: &str, decimal_separator: char) -> char {
        let detected = Self::detect(input).delimiter;
        let sample = input.trim_prefix('\u{FEFF}');
        if detected != ',' || decimal_separator != ',' || strip_sep_directive(sample).0.is_some() {
            return detected;
        }
        let has_decimal_comma = |delim: char| {
            collect_detection_tokens(sample, delim).iter().any(|tok| tok.contains(',') && parse_import_number(tok, ',', Some('.')).is_some())
        };
        if has_decimal_comma(',') {
            return ',';
        }
        let lines = detect_sample_lines(sample);
        let count = |delim: char| lines.iter().map(|line| count_unquoted_char(line, delim, '"')).sum::<usize>();
        let alternative = if count(';') > count('\t') { ';' } else { '\t' };
        if has_decimal_comma(alternative) { alternative } else { ',' }
    }

    /// Infer the decimal separator of `input` when its column delimiter is already known.
    #[must_use]
    pub fn detect_decimal_for_delimiter(input: &str, delimiter: char) -> char {
        let sample = input.trim_prefix('\u{FEFF}');
        infer_number_separators(collect_detection_tokens(sample, delimiter).iter().map(String::as_str), delimiter).0
    }

    /// Detect decimal and thousands separators for tab-delimited (`\t`) text.
    #[must_use]
    pub fn detect_tsv(input: &str) -> Self {
        let sample = input.trim_prefix('\u{FEFF}');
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
    let utf8_bytes = bytes.trim_prefix(&[0xEF, 0xBB, 0xBF]);
    let text = std::str::from_utf8(utf8_bytes)
        .map_err(|err| FormatError::CsvParse { line: 1, reason: format!("invalid UTF-8 in {format_id} input: {err}") })?;
    Ok(text.trim_prefix('\u{FEFF}').to_owned())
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
    Ok(out.trim_prefix('\u{FEFF}').to_owned())
}

fn bounded_detect_prefix(sample: &str) -> &str {
    if sample.len() <= DETECT_SAMPLE_MAX_BYTES {
        return sample;
    }
    let mut end = DETECT_SAMPLE_MAX_BYTES;
    while end > 0 && !sample.is_char_boundary(end) {
        end -= 1;
    }
    sample.get(..end).unwrap_or("")
}

fn collect_detection_tokens(sample: &str, delim: char) -> Vec<String> {
    let bounded = bounded_detect_prefix(sample);
    let opts = DelimitedScanOptions { delimiter: delim, quote_char: Some('"') };
    let mut tokens = Vec::new();
    let mut fields_seen = 0_usize;
    let _ = scan_delimited(bounded, opts, |field| {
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
        for line in bounded.split(['\n', '\r']).filter(|l| !l.trim().is_empty()).take(16) {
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
    let prefix = bounded_detect_prefix(sample);
    let truncated = prefix.len() < sample.len();
    let bytes = prefix.as_bytes();
    let mut out = Vec::new();
    let mut in_quotes = false;
    let mut rec_start = 0_usize;
    let mut i = 0_usize;

    while i < bytes.len() {
        match bytes.get(i).copied() {
            Some(b'"') => {
                if in_quotes && bytes.get(i + 1) == Some(&b'"') {
                    i += 2;
                    continue;
                }
                in_quotes = !in_quotes;
                i += 1;
            }
            Some(b'\r' | b'\n') if !in_quotes => {
                if let Some(rec) = prefix.get(rec_start..i)
                    && !rec.trim().is_empty()
                {
                    out.push(rec);
                    if out.len() >= 10 {
                        return out;
                    }
                }
                if bytes.get(i) == Some(&b'\r') && bytes.get(i + 1) == Some(&b'\n') {
                    i += 2;
                } else {
                    i += 1;
                }
                rec_start = i;
            }
            _ => {
                i += 1;
            }
        }
    }

    if out.len() < 10
        && (!truncated || out.is_empty())
        && let Some(rec) = prefix.get(rec_start..)
        && !rec.trim().is_empty()
    {
        out.push(rec);
    }
    out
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
pub(super) struct ParsedCsvField {
    pub(super) text: String,
    pub(super) quoted: bool,
}

pub(super) fn csv_default_limits(input: &str) -> (usize, usize) {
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

pub(super) fn map_csv_scan_error(err: DelimitedScanError) -> FormatError {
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

pub(super) fn parse_delimited_records_with_quotes_and_limits(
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
    parse_delimited_token_with_sentinels(
        raw,
        opts.decimal_separator,
        opts.thousands_separator,
        opts.parse_asterisk_exclusions,
        SentinelMapping { missing: &opts.missing_sentinels, excluded: &opts.excluded_sentinels },
    )
}

pub(super) fn push_detection_limit_review_warning(
    rows: &[Vec<ParsedCsvField>],
    opts: &CsvOptions,
    source_label: &str,
    warnings: &mut Vec<crate::error::ImportWarning>,
) {
    let mut seen: Vec<String> = Vec::new();
    for row in rows {
        for field in row {
            let t = field.text.trim();
            if !field.quoted
                && looks_like_detection_limit_token(t)
                && !is_delimited_missing_sentinel(t, &opts.missing_sentinels)
                && !is_delimited_missing_sentinel(t, &opts.excluded_sentinels)
                && !seen.iter().any(|s| s == t)
                && seen.len() < 8
            {
                seen.push(t.to_owned());
            }
        }
    }
    if !seen.is_empty() {
        warnings.push(crate::error::ImportWarning::new(
            crate::error::ImportWarningKind::CoercedValue,
            source_label,
            format!("Retained detection-limit token(s) as text for review (never coerced to missing, excluded, or 0): {}.", seen.join(", ")),
        ));
    }
}

pub(super) fn parse_csv_field_cell(field: &ParsedCsvField, opts: &CsvOptions) -> Cell {
    parse_csv_field_cell_with_mode(field, opts, CellParseMode::Numeric)
}

pub(super) fn parse_csv_field_cell_with_mode(field: &ParsedCsvField, opts: &CsvOptions, mode: CellParseMode) -> Cell {
    let mut cell = parse_delimited_field_cell_with_sentinels(
        &field.text,
        field.quoted,
        opts.decimal_separator,
        opts.thousands_separator,
        opts.parse_asterisk_exclusions,
        SentinelMapping { missing: &opts.missing_sentinels, excluded: &opts.excluded_sentinels },
        mode,
    );
    strip_csv_formula_guard_cell(&mut cell);
    cell
}

fn strip_csv_formula_guard(raw: &str) -> Option<&str> {
    let rest = raw.strip_prefix('\'')?;
    rest.starts_with(['=', '+', '-', '@', '\t', '\r']).then_some(rest)
}

pub(super) fn strip_csv_formula_guard_str(raw: &str) -> &str {
    strip_csv_formula_guard(raw).unwrap_or(raw)
}

fn strip_csv_formula_guard_cell(cell: &mut Cell) {
    if let CellValue::Text(ref mut s) = cell.value
        && let Some(rest) = strip_csv_formula_guard(s)
    {
        *s = rest.to_owned();
    }
}

/// Neutralize spreadsheet formula-injection prefixes (`=`, `+`, `-`, `@`, `\t`, `\r`) on text
/// exported into CSV/TSV cells and labels while leaving finite numbers untouched, borrowing the
/// input without allocating when no prefix is needed.
pub fn neutralize_csv_formula_cow(raw: &str, neutralize_formulas: bool) -> Cow<'_, str> {
    if neutralize_formulas && raw.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        let mut out = String::with_capacity(raw.len() + 1);
        out.push('\'');
        out.push_str(raw);
        Cow::Owned(out)
    } else {
        Cow::Borrowed(raw)
    }
}

pub fn push_localized_finite_float(out: &mut String, val: f64, decimal_separator: char) {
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

pub trait CsvSink {
    fn push_char(&mut self, ch: char);
    fn push_str(&mut self, s: &str);
}

impl CsvSink for String {
    #[inline]
    fn push_char(&mut self, ch: char) {
        self.push(ch);
    }

    #[inline]
    fn push_str(&mut self, s: &str) {
        self.push_str(s);
    }
}

#[derive(Default)]
pub struct CountingCsvSink {
    bytes: u64,
}

impl CountingCsvSink {
    #[inline]
    #[must_use]
    pub const fn bytes(&self) -> u64 {
        self.bytes
    }
}

impl std::fmt::Write for CountingCsvSink {
    #[inline]
    fn write_str(&mut self, s: &str) -> std::fmt::Result {
        self.bytes = self.bytes.saturating_add(s.len() as u64);
        Ok(())
    }

    #[inline]
    fn write_char(&mut self, c: char) -> std::fmt::Result {
        self.bytes = self.bytes.saturating_add(c.len_utf8() as u64);
        Ok(())
    }
}

impl CsvSink for CountingCsvSink {
    #[inline]
    fn push_char(&mut self, ch: char) {
        self.bytes = self.bytes.saturating_add(ch.len_utf8() as u64);
    }

    #[inline]
    fn push_str(&mut self, s: &str) {
        self.bytes = self.bytes.saturating_add(s.len() as u64);
    }
}

fn push_quoted_csv_field<W: CsvSink>(out: &mut W, field: &str, quote_char: char) {
    out.push_char(quote_char);
    for ch in field.chars() {
        if ch == quote_char {
            out.push_char(quote_char);
        }
        out.push_char(ch);
    }
    out.push_char(quote_char);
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

pub struct CsvStreamWriter<'a, W = String> {
    out: W,
    scratch: String,
    opts: &'a CsvOptions,
    neutralize_formulas: bool,
    row_idx: usize,
    col_idx: usize,
}

impl<'a> CsvStreamWriter<'a, String> {
    #[must_use]
    pub fn with_estimated_cells(row_count: usize, col_count: usize, opts: &'a CsvOptions, neutralize_formulas: bool) -> Self {
        let est_bytes = row_count.saturating_add(1).saturating_mul(col_count.max(1)).saturating_mul(12).min(MAX_PREALLOC_CSV_BYTES);
        Self { out: String::with_capacity(est_bytes), scratch: String::with_capacity(32), opts, neutralize_formulas, row_idx: 0, col_idx: 0 }
    }
}

impl<'a, W: CsvSink> CsvStreamWriter<'a, W> {
    pub fn with_sink(out: W, opts: &'a CsvOptions, neutralize_formulas: bool) -> Self {
        Self { out, scratch: String::with_capacity(32), opts, neutralize_formulas, row_idx: 0, col_idx: 0 }
    }

    pub fn start_row(&mut self) {
        if self.row_idx > 0 {
            self.out.push_char('\n');
        }
        self.row_idx += 1;
        self.col_idx = 0;
    }

    fn write_sep(&mut self) {
        if self.col_idx > 0 {
            self.out.push_char(self.opts.delimiter);
        }
        self.col_idx += 1;
    }

    pub fn write_field(&mut self, text: &str, force_quote: bool) {
        self.write_sep();
        if force_quote || needs_csv_quotes(text, self.opts) {
            push_quoted_csv_field(&mut self.out, text, self.opts.quote_char);
        } else {
            self.out.push_str(text);
        }
    }

    pub fn write_neutralized_field(&mut self, raw: &str) {
        let safe = neutralize_csv_formula_cow(raw, self.neutralize_formulas);
        self.write_field(&safe, false);
    }

    pub fn write_with_scratch(&mut self, neutralize: bool, f: impl FnOnce(&mut String, &CsvOptions)) {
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

    pub fn write_fmt_field(&mut self, args: std::fmt::Arguments<'_>, neutralize: bool) {
        self.write_with_scratch(neutralize, |buf, _| {
            let _ = std::fmt::Write::write_fmt(buf, args);
        });
    }

    pub fn write_float_opt_field(&mut self, val: Option<f64>) {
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
            self.out.push_char(q);
            for ch in safe_base.chars() {
                if ch == q {
                    self.out.push_char(q);
                }
                self.out.push_char(ch);
            }
            if ':' == q {
                self.out.push_char(q);
            }
            self.out.push_char(':');
            for ch in suffix.chars() {
                if ch == q {
                    self.out.push_char(q);
                }
                self.out.push_char(ch);
            }
            self.out.push_char(q);
        } else {
            self.out.push_str(&safe_base);
            self.out.push_char(':');
            self.out.push_str(suffix);
        }
    }

    pub fn write_empty_cell(&mut self) {
        self.write_sep();
    }

    pub fn write_empty_cells(&mut self, count: usize) {
        for _ in 0..count {
            self.write_sep();
        }
    }

    pub(super) const fn include_column_titles(&self) -> bool {
        self.opts.include_column_titles
    }

    fn write_number_cell(&mut self, v: f64, excluded: bool) {
        self.write_sep();
        if excluded && self.opts.excluded_mode == ExcludedExportMode::Blank {
            return;
        }
        let mark_excluded = excluded && self.opts.excluded_mode == ExcludedExportMode::Marked && self.opts.parse_asterisk_exclusions;
        if v.is_finite() {
            let clean = if v == 0.0 { 0.0 } else { v };
            self.scratch.clear();
            let _ = write!(self.scratch, "{clean}");
            if self.opts.decimal_separator == ',' {
                while let Some(dot) = self.scratch.find('.') {
                    self.scratch.replace_range(dot..=dot, ",");
                }
            }
            if mark_excluded {
                self.scratch.push('*');
            }
            if needs_csv_quotes(&self.scratch, self.opts) {
                push_quoted_csv_field(&mut self.out, &self.scratch, self.opts.quote_char);
            } else {
                self.out.push_str(&self.scratch);
            }
        } else if mark_excluded {
            if needs_csv_quotes("*", self.opts) {
                push_quoted_csv_field(&mut self.out, "*", self.opts.quote_char);
            } else {
                self.out.push_char('*');
            }
        }
    }

    fn write_cell(&mut self, cell: &Cell) {
        if cell.excluded && self.opts.excluded_mode == ExcludedExportMode::Blank {
            self.write_empty_cell();
            return;
        }
        let mark_excluded = cell.excluded && self.opts.excluded_mode == ExcludedExportMode::Marked && self.opts.parse_asterisk_exclusions;
        match &cell.value {
            CellValue::Empty => {
                self.write_sep();
                if mark_excluded {
                    if needs_csv_quotes("*", self.opts) {
                        push_quoted_csv_field(&mut self.out, "*", self.opts.quote_char);
                    } else {
                        self.out.push_char('*');
                    }
                }
            }
            CellValue::Number(v) => self.write_number_cell(*v, cell.excluded),
            CellValue::Text(raw) => {
                let safe = neutralize_csv_formula_cow(raw, self.neutralize_formulas);
                if mark_excluded {
                    let encoded = encode_quoted_excluded_text(&safe);
                    self.write_field(&encoded, true);
                } else if self.opts.excluded_mode == ExcludedExportMode::Marked
                    && self.opts.parse_asterisk_exclusions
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

    pub fn finish(self) -> W {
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
