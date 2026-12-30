//! Shared RFC-4180 style delimited field scanner for CSV/TSV file import and clipboard paste.
//!
//! Strips an optional UTF-8 BOM (`\u{FEFF}`), handles `\r\n`, `\n`, and `\r` record breaks,
//! supports arbitrary Unicode delimiters and optional quote characters with doubled-quote
//! escaping, and emits each field together with its quoted bit, record/field indices, 1-based
//! physical line number, and record-end marker.
//!
//! Dialect-specific policies (such as whether quoted numeric tokens remain text, whether
//! standalone blank lines are preserved or skipped, and row/column/cell budgets) live in the
//! calling adapters in `curvebook-format` and `curvebook-transform`.

use std::fmt;

use crate::cell::{Cell, CellValue, parse_import_number};

/// Configuration for [`scan_delimited`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DelimitedScanOptions {
    /// Field separator character (for example `','`, `'\t'`, or `';'`).
    pub delimiter: char,
    /// Optional quoting character (typically `Some('"')`). When `None`, quoting is disabled.
    pub quote_char: Option<char>,
}

/// Single field emitted by [`scan_delimited`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DelimitedField {
    /// Unescaped field text.
    pub text: String,
    /// `true` if this field was enclosed in the configured quote character.
    pub quoted: bool,
    /// 0-based index of the scanned record containing this field.
    pub record_index: usize,
    /// 0-based index of this field within its record.
    pub field_index: usize,
    /// 1-based physical line number at which this field terminated.
    pub line: usize,
    /// `true` if this field terminated the current record (line break or end of input).
    pub end_of_record: bool,
}

/// Syntax error detected while scanning delimited text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelimitedScanError {
    /// Encountered the configured quote character inside an unquoted field.
    UnexpectedQuoteInUnquotedField {
        /// 1-based physical line number where the unexpected quote occurred.
        line: usize,
    },
    /// Encountered a character other than the delimiter or line break after a closing quote.
    UnexpectedCharAfterClosingQuote {
        /// 1-based physical line number where the unexpected character occurred.
        line: usize,
        /// The unexpected trailing character.
        ch: char,
    },
    /// Reached end-of-input while still inside a quoted field.
    UnclosedQuotedField {
        /// 1-based physical line number at end-of-input.
        line: usize,
    },
}

impl fmt::Display for DelimitedScanError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedQuoteInUnquotedField { line } => write!(f, "line {line}: unexpected quote inside unquoted field"),
            Self::UnexpectedCharAfterClosingQuote { line, ch } => write!(f, "line {line}: unexpected character `{ch}` after closing quote"),
            Self::UnclosedQuotedField { line } => write!(f, "line {line}: unclosed quoted field at EOF"),
        }
    }
}

impl std::error::Error for DelimitedScanError {}

/// Error returned by [`scan_delimited`], distinguishing scanner syntax errors from caller
/// callback errors (such as column, row, or cell limits).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DelimitedVisitorError<E> {
    /// Delimited syntax error detected by the scanner.
    Syntax(DelimitedScanError),
    /// Error returned by the caller's field callback.
    Callback(E),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScanState {
    FieldStart,
    Unquoted,
    Quoted,
    AfterQuote,
}

/// Borrowed field emitted by [`scan_delimited_borrowed`], reusing scratch storage across fields.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BorrowedDelimitedField<'a> {
    /// Unescaped field text (borrowed directly from the input when no doubled quotes occur).
    pub text: &'a str,
    /// `true` when the field was wrapped in quotes.
    pub quoted: bool,
    /// Zero-based logical record index.
    pub record_index: usize,
    /// Zero-based field index within the current record.
    pub field_index: usize,
    /// 1-based physical line number where the field ended.
    pub line: usize,
    /// `true` for the final field of a record.
    pub end_of_record: bool,
}

struct BorrowedScanCursor {
    scratch: String,
    use_scratch: bool,
    slice_start: usize,
    slice_end: usize,
    field_quoted: bool,
    record_index: usize,
    field_index: usize,
    line_no: usize,
}

impl BorrowedScanCursor {
    fn new() -> Self {
        Self {
            scratch: String::new(),
            use_scratch: false,
            slice_start: 0,
            slice_end: 0,
            field_quoted: false,
            record_index: 0,
            field_index: 0,
            line_no: 1,
        }
    }

    fn push_slice(&mut self, text: &str, start: usize, end: usize) {
        if start >= end {
            return;
        }
        if self.use_scratch {
            if let Some(s) = text.get(start..end) {
                self.scratch.push_str(s);
            }
        } else if self.slice_start == self.slice_end {
            self.slice_start = start;
            self.slice_end = end;
        } else if self.slice_end == start {
            self.slice_end = end;
        } else {
            self.promote_to_scratch(text);
            if let Some(s) = text.get(start..end) {
                self.scratch.push_str(s);
            }
        }
    }

    fn promote_to_scratch(&mut self, text: &str) {
        if !self.use_scratch {
            self.scratch.clear();
            if self.slice_start < self.slice_end
                && let Some(existing) = text.get(self.slice_start..self.slice_end)
            {
                self.scratch.push_str(existing);
            }
            self.use_scratch = true;
        }
    }

    fn emit<E, F>(&mut self, text: &str, on_field: &mut F, end_of_record: bool) -> Result<(), DelimitedVisitorError<E>>
    where
        F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
    {
        let field_text = if self.use_scratch {
            self.scratch.as_str()
        } else if self.slice_start < self.slice_end {
            text.get(self.slice_start..self.slice_end).unwrap_or("")
        } else {
            ""
        };
        let emitted = BorrowedDelimitedField {
            text: field_text,
            quoted: self.field_quoted,
            record_index: self.record_index,
            field_index: self.field_index,
            line: self.line_no,
            end_of_record,
        };
        let res = on_field(emitted).map_err(DelimitedVisitorError::Callback);
        self.scratch.clear();
        self.use_scratch = false;
        self.slice_start = 0;
        self.slice_end = 0;
        self.field_quoted = false;
        res
    }

    fn finish_record<E, F>(&mut self, text: &str, on_field: &mut F) -> Result<(), DelimitedVisitorError<E>>
    where
        F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
    {
        self.emit(text, on_field, true)?;
        self.record_index += 1;
        self.field_index = 0;
        self.line_no += 1;
        Ok(())
    }

    fn finish_field<E, F>(&mut self, text: &str, on_field: &mut F) -> Result<(), DelimitedVisitorError<E>>
    where
        F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
    {
        self.emit(text, on_field, false)?;
        self.field_index += 1;
        Ok(())
    }
}

fn scan_delimited_borrowed_ascii<E, F>(text: &str, delim_b: u8, quote_b: Option<u8>, on_field: &mut F) -> Result<(), DelimitedVisitorError<E>>
where
    F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
{
    let bytes = text.as_bytes();
    let len = bytes.len();
    let mut pos = 0usize;
    let mut cursor = BorrowedScanCursor::new();
    let mut state = ScanState::FieldStart;

    while pos < len {
        let Some(&b) = bytes.get(pos) else {
            break;
        };
        match state {
            ScanState::Quoted => {
                if quote_b == Some(b) {
                    if bytes.get(pos + 1).copied() == quote_b {
                        cursor.promote_to_scratch(text);
                        cursor.scratch.push(b as char);
                        pos += 2;
                    } else {
                        pos += 1;
                        state = ScanState::AfterQuote;
                    }
                } else {
                    let run_start = pos;
                    while let Some(&cur) = bytes.get(pos) {
                        if quote_b == Some(cur) {
                            break;
                        }
                        if cur == b'\n' || (cur == b'\r' && bytes.get(pos + 1) != Some(&b'\n')) {
                            cursor.line_no += 1;
                        }
                        pos += 1;
                    }
                    cursor.push_slice(text, run_start, pos);
                }
            }
            ScanState::FieldStart if quote_b == Some(b) => {
                cursor.field_quoted = true;
                pos += 1;
                state = ScanState::Quoted;
            }
            ScanState::FieldStart | ScanState::Unquoted | ScanState::AfterQuote if b == delim_b => {
                cursor.finish_field(text, on_field)?;
                pos += 1;
                state = ScanState::FieldStart;
            }
            ScanState::FieldStart | ScanState::Unquoted | ScanState::AfterQuote if b == b'\r' || b == b'\n' => {
                if b == b'\r' && bytes.get(pos + 1) == Some(&b'\n') {
                    pos += 2;
                } else {
                    pos += 1;
                }
                cursor.finish_record(text, on_field)?;
                state = ScanState::FieldStart;
            }
            ScanState::FieldStart | ScanState::Unquoted => {
                if quote_b == Some(b) {
                    return Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnexpectedQuoteInUnquotedField { line: cursor.line_no }));
                }
                let run_start = pos;
                while let Some(&cur) = bytes.get(pos) {
                    if cur == delim_b || cur == b'\r' || cur == b'\n' || quote_b == Some(cur) {
                        break;
                    }
                    pos += 1;
                }
                cursor.push_slice(text, run_start, pos);
                state = ScanState::Unquoted;
            }
            ScanState::AfterQuote => {
                let ch = text.get(pos..).and_then(|tail| tail.chars().next()).unwrap_or(b as char);
                return Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnexpectedCharAfterClosingQuote { line: cursor.line_no, ch }));
            }
        }
    }

    match state {
        ScanState::Quoted => Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnclosedQuotedField { line: cursor.line_no })),
        ScanState::FieldStart => {
            if cursor.field_index > 0 || cursor.use_scratch || cursor.slice_start < cursor.slice_end {
                cursor.emit(text, on_field, true)?;
            }
            Ok(())
        }
        ScanState::Unquoted | ScanState::AfterQuote => cursor.emit(text, on_field, true),
    }
}

fn scan_delimited_borrowed_unicode<E, F>(text: &str, opts: DelimitedScanOptions, on_field: &mut F) -> Result<(), DelimitedVisitorError<E>>
where
    F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
{
    let mut cursor = BorrowedScanCursor::new();
    let mut state = ScanState::FieldStart;
    let mut chars = text.char_indices().peekable();

    while let Some((idx, ch)) = chars.next() {
        let next_idx = idx + ch.len_utf8();
        match state {
            ScanState::Quoted => {
                if opts.quote_char == Some(ch) {
                    if chars.peek().map(|&(_, c)| c) == opts.quote_char {
                        let _ = chars.next();
                        cursor.promote_to_scratch(text);
                        cursor.scratch.push(ch);
                    } else {
                        state = ScanState::AfterQuote;
                    }
                } else {
                    if ch == '\n' || (ch == '\r' && chars.peek().map(|&(_, c)| c) != Some('\n')) {
                        cursor.line_no += 1;
                    }
                    cursor.push_slice(text, idx, next_idx);
                }
            }
            ScanState::FieldStart if opts.quote_char == Some(ch) => {
                cursor.field_quoted = true;
                state = ScanState::Quoted;
            }
            ScanState::FieldStart | ScanState::Unquoted | ScanState::AfterQuote if ch == opts.delimiter => {
                cursor.finish_field(text, on_field)?;
                state = ScanState::FieldStart;
            }
            ScanState::FieldStart | ScanState::Unquoted | ScanState::AfterQuote if ch == '\r' || ch == '\n' => {
                if ch == '\r' && chars.peek().map(|&(_, c)| c) == Some('\n') {
                    let _ = chars.next();
                }
                cursor.finish_record(text, on_field)?;
                state = ScanState::FieldStart;
            }
            ScanState::FieldStart => {
                cursor.push_slice(text, idx, next_idx);
                state = ScanState::Unquoted;
            }
            ScanState::Unquoted if opts.quote_char == Some(ch) => {
                return Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnexpectedQuoteInUnquotedField { line: cursor.line_no }));
            }
            ScanState::Unquoted => {
                cursor.push_slice(text, idx, next_idx);
            }
            ScanState::AfterQuote => {
                return Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnexpectedCharAfterClosingQuote { line: cursor.line_no, ch }));
            }
        }
    }

    match state {
        ScanState::Quoted => Err(DelimitedVisitorError::Syntax(DelimitedScanError::UnclosedQuotedField { line: cursor.line_no })),
        ScanState::FieldStart => {
            if cursor.field_index > 0 || cursor.use_scratch || cursor.slice_start < cursor.slice_end {
                cursor.emit(text, on_field, true)?;
            }
            Ok(())
        }
        ScanState::Unquoted | ScanState::AfterQuote => cursor.emit(text, on_field, true),
    }
}

/// Scan `input` into borrowed delimited fields, reusing scratch capacity across fields and
/// borrowing contiguous slices directly from `input` whenever no escaped quotes occur.
///
/// # Errors
/// Returns [`DelimitedVisitorError::Syntax`] on malformed quoting or unclosed quoted fields, or
/// [`DelimitedVisitorError::Callback`] as soon as `on_field` returns `Err`.
pub fn scan_delimited_borrowed<E, F>(input: &str, opts: DelimitedScanOptions, mut on_field: F) -> Result<(), DelimitedVisitorError<E>>
where
    F: FnMut(BorrowedDelimitedField<'_>) -> Result<(), E>,
{
    let text = input.trim_prefix('\u{FEFF}');
    if text.is_empty() {
        return Ok(());
    }
    if opts.delimiter.is_ascii() && opts.quote_char.is_none_or(|q| q.is_ascii()) {
        scan_delimited_borrowed_ascii(text, opts.delimiter as u8, opts.quote_char.map(|q| q as u8), &mut on_field)
    } else {
        scan_delimited_borrowed_unicode(text, opts, &mut on_field)
    }
}

/// Scan `input` into delimited fields, invoking `on_field` for every completed field in order.
///
/// Unquoted `\r\n`, `\n`, and `\r` terminate the current record through a single shared path.
/// Newlines inside quoted fields are preserved verbatim while still advancing physical line
/// numbers for error reporting.
///
/// # Errors
/// Returns [`DelimitedVisitorError::Syntax`] on malformed quoting or unclosed quoted fields, or
/// [`DelimitedVisitorError::Callback`] as soon as `on_field` returns `Err`.
pub fn scan_delimited<E, F>(input: &str, opts: DelimitedScanOptions, mut on_field: F) -> Result<(), DelimitedVisitorError<E>>
where
    F: FnMut(DelimitedField) -> Result<(), E>,
{
    scan_delimited_borrowed(input, opts, |f| {
        on_field(DelimitedField {
            text: f.text.to_owned(),
            quoted: f.quoted,
            record_index: f.record_index,
            field_index: f.field_index,
            line: f.line,
            end_of_record: f.end_of_record,
        })
    })
}

const QUOTED_EXCLUDED_TAG: &str = "[excluded]";

/// Default case-insensitive/punctuation missing-value tokens recognized in unquoted delimited
/// fields.
#[must_use]
pub fn default_missing_sentinels() -> Vec<String> {
    vec![String::new(), String::from("NA"), String::from("NaN"), String::from("NULL"), String::from(".")]
}

/// Match `token` against configured delimited missing-value sentinels (case-insensitive for
/// alphabetic identifiers of length > 2 or single ASCII-alphabetic sentinels).
#[must_use]
pub fn is_delimited_missing_sentinel(token: &str, sentinels: &[String]) -> bool {
    sentinels.iter().any(|s| {
        if s.is_empty() {
            token.is_empty()
        } else if s.len() <= 2 && !s.chars().all(|c| c.is_ascii_alphabetic()) {
            token == s
        } else {
            token.eq_ignore_ascii_case(s)
        }
    })
}

/// Return non-empty tokens that overlap between `missing` and `excluded` sentinel lists using
/// the same matching semantics as [`is_delimited_missing_sentinel`] (`R39.2`, `EW-A03`).
#[must_use]
pub fn find_conflicting_sentinels(missing: &[String], excluded: &[String]) -> Vec<String> {
    let mut conflicts = Vec::new();
    for ex in excluded {
        let trimmed = ex.trim();
        if trimmed.is_empty() {
            continue;
        }
        let collides = missing.iter().any(|m| {
            let mt = m.trim();
            !mt.is_empty() && is_delimited_missing_sentinel(trimmed, &[mt.to_owned()])
        });
        if collides && !conflicts.iter().any(|c: &String| c.eq_ignore_ascii_case(trimmed)) {
            conflicts.push(trimmed.to_owned());
        }
    }
    conflicts
}

/// Return `true` when `token` resembles an analytical detection/quantification-limit string
/// (for example `<LOQ`, `<0.5`, `<= 0.1`, `>100`, `>=50`, `BLQ`, `BDL`, `LLOQ`, `ULOQ`) that must
/// stay verbatim text for review pending typed bound storage (`R38.28`) rather than being silently
/// coerced to missing, excluded, or `0.0` (`R39.2`, `EW-A03`).
#[must_use]
pub fn looks_like_detection_limit_token(token: &str) -> bool {
    let trimmed = token.trim();
    if trimmed.is_empty() {
        return false;
    }
    if let Some(rest) = trimmed
        .strip_prefix("<=")
        .or_else(|| trimmed.strip_prefix(">="))
        .or_else(|| trimmed.strip_prefix('\u{2264}'))
        .or_else(|| trimmed.strip_prefix('\u{2265}'))
        .or_else(|| trimmed.strip_prefix('<'))
        .or_else(|| trimmed.strip_prefix('>'))
    {
        let body = rest.trim();
        return !body.is_empty()
            && (body.chars().next().is_some_and(|c| c.is_ascii_digit() || c == '.' || c == '-' || c == '+')
                || matches!(
                    body.to_ascii_uppercase().as_str(),
                    "LOQ" | "LOD" | "LLOD" | "LLOQ" | "ULOD" | "ULOQ" | "BLQ" | "BDL" | "DL" | "QL" | "RL" | "MRL"
                ));
    }
    matches!(trimmed.to_ascii_uppercase().as_str(), "BLQ" | "BLOQ" | "BDL" | "BQL" | "ALQ" | "ALOQ" | "LLOQ" | "ULOQ" | "LLOD" | "ULOD")
}

/// Separate missing-value and excluded-value sentinel token lists (`R39.2`, `EW-A03`).
#[derive(Debug, Clone, Copy, Default)]
pub struct SentinelMapping<'a> {
    /// Tokens parsed as [`Cell::empty`] (blank / missing).
    pub missing: &'a [String],
    /// Tokens imported with `excluded = true` while preserving numeric or verbatim text values.
    pub excluded: &'a [String],
}

/// Parse an unquoted delimited cell token into a typed [`Cell`], distinguishing explicit
/// `missing` sentinels (imported as `Cell::empty()`) from `excluded` sentinels (imported with
/// `excluded = true`, keeping numeric value or verbatim text), while never coercing unmapped
/// detection-limit strings to missing, excluded, or `0.0` (`R39.2`, `EW-A03`).
#[must_use]
pub fn parse_delimited_token_with_sentinels(
    raw: &str,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    sentinels: SentinelMapping<'_>,
) -> Cell {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Cell::empty();
    }
    if !sentinels.excluded.is_empty() && is_delimited_missing_sentinel(trimmed, sentinels.excluded) {
        return match parse_import_number(trimmed, decimal_separator, thousands_separator) {
            Some(num) => Cell::excluded_number(num),
            None => Cell::excluded_text(trimmed.to_owned()),
        };
    }
    parse_delimited_token(raw, decimal_separator, thousands_separator, parse_asterisk_exclusions, sentinels.missing)
}

/// Parse a scanned delimited field into a typed [`Cell`], honoring column [`crate::CellParseMode`]
/// plus distinct `missing` and `excluded` sentinels (`R39.2`, `EW-A03`).
///
/// Quoted fields keep their literal token identity (only finite numbers, `*`-affixed excluded
/// numbers, and CurveBook `[excluded]:`/`[text]:` envelopes coerce under `Numeric` mode).
#[must_use]
pub fn parse_delimited_field_cell_with_sentinels(
    text: &str,
    quoted: bool,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    sentinels: SentinelMapping<'_>,
    mode: crate::cell::CellParseMode,
) -> Cell {
    if !quoted && mode == crate::cell::CellParseMode::Numeric && !sentinels.excluded.is_empty() {
        let trimmed = text.trim();
        if !trimmed.is_empty() && is_delimited_missing_sentinel(trimmed, sentinels.excluded) {
            return match parse_import_number(trimmed, decimal_separator, thousands_separator) {
                Some(num) => Cell::excluded_number(num),
                None => Cell::excluded_text(trimmed.to_owned()),
            };
        }
    }
    parse_delimited_field_cell_with_mode(text, quoted, decimal_separator, thousands_separator, parse_asterisk_exclusions, sentinels.missing, mode)
}

const QUOTED_TEXT_TAG: &str = "[text]";

fn split_tagged_envelope<'a>(text: &'a str, tag: &str) -> Option<(usize, &'a str)> {
    let after_tag = text.strip_prefix(tag)?;
    let backslashes = after_tag.bytes().take_while(|&b| b == b'\\').count();
    let rest = after_tag.get(backslashes..)?.strip_prefix(':')?;
    Some((backslashes, rest))
}

fn push_escaped_envelope(tag: &str, backslashes: usize, rest: &str) -> String {
    let mut out = String::with_capacity(tag.len() + backslashes + 2 + rest.len());
    out.push_str(tag);
    for _ in 0..=backslashes {
        out.push('\\');
    }
    out.push(':');
    out.push_str(rest);
    out
}

fn looks_like_asterisk_excluded_number(safe: &str) -> bool {
    let (core, starred) = crate::cell::strip_asterisk_exclusion(safe);
    if !starred || core.is_empty() {
        return false;
    }
    parse_import_number(core, '.', Some(',')).is_some()
        || parse_import_number(core, ',', Some('.')).is_some()
        || parse_import_number(core, '.', None).is_some()
        || parse_import_number(core, ',', None).is_some()
}

/// Encode excluded text inside a quoted CSV field without colliding with literal `"label*"` text.
#[must_use]
pub fn encode_quoted_excluded_text(safe: &str) -> String {
    format!("{QUOTED_EXCLUDED_TAG}:{safe}")
}

/// Escape an active quoted text cell that begins with `[excluded]\...:` or `[text]\...:`, or
/// resembles a `*`-affixed excluded number (`"123*"`, `"*123"`), so lossless CSV round-trips
/// preserve it as active [`CellValue::Text`].
#[must_use]
pub fn escape_quoted_active_text(safe: &str) -> Option<String> {
    if let Some((backslashes, rest)) = split_tagged_envelope(safe, QUOTED_EXCLUDED_TAG) {
        return Some(push_escaped_envelope(QUOTED_EXCLUDED_TAG, backslashes, rest));
    }
    if let Some((backslashes, rest)) = split_tagged_envelope(safe, QUOTED_TEXT_TAG) {
        return Some(push_escaped_envelope(QUOTED_TEXT_TAG, backslashes, rest));
    }
    if looks_like_asterisk_excluded_number(safe) {
        return Some(format!("{QUOTED_TEXT_TAG}:{safe}"));
    }
    None
}

/// Decode a `[excluded]:...`, `[excluded]\...:...`, `[text]:...`, or `[text]\...:...` envelope
/// inside a quoted delimited field.
#[must_use]
pub fn decode_quoted_excluded_or_escaped_text(text: &str) -> Option<Cell> {
    if let Some((backslashes, rest)) = split_tagged_envelope(text, QUOTED_EXCLUDED_TAG) {
        if backslashes == 0 {
            return Some(Cell::excluded_text(rest.to_owned()));
        }
        let mut out = String::with_capacity(text.len().saturating_sub(1));
        out.push_str(QUOTED_EXCLUDED_TAG);
        for _ in 1..backslashes {
            out.push('\\');
        }
        out.push(':');
        out.push_str(rest);
        return Some(Cell::text(out));
    }
    if let Some((backslashes, rest)) = split_tagged_envelope(text, QUOTED_TEXT_TAG) {
        if backslashes == 0 {
            return Some(Cell::text(rest.to_owned()));
        }
        let mut out = String::with_capacity(text.len().saturating_sub(1));
        out.push_str(QUOTED_TEXT_TAG);
        for _ in 1..backslashes {
            out.push('\\');
        }
        out.push(':');
        out.push_str(rest);
        return Some(Cell::text(out));
    }
    None
}

/// Parse an unquoted delimited cell token into a typed [`Cell`], honoring column [`crate::CellParseMode`] (`R36.8`).
///
/// Under [`crate::CellParseMode::LiteralText`], non-empty strings stay verbatim [`CellValue::Text`]
/// with `excluded = false` (no missing-sentinel, numeric, date, or `*` exclusion coercion).
#[must_use]
pub fn parse_delimited_token_with_mode(
    raw: &str,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    missing_sentinels: &[String],
    mode: crate::cell::CellParseMode,
) -> Cell {
    match mode {
        crate::cell::CellParseMode::Numeric => {
            parse_delimited_token(raw, decimal_separator, thousands_separator, parse_asterisk_exclusions, missing_sentinels)
        }
        crate::cell::CellParseMode::LiteralText => {
            let trimmed = raw.trim();
            if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed.to_owned()) }
        }
        crate::cell::CellParseMode::InferredText => {
            Cell::parse_import_token_with_mode(raw, decimal_separator, thousands_separator, parse_asterisk_exclusions, mode)
        }
    }
}

/// Parse an unquoted delimited cell token into a typed [`Cell`], honoring missing sentinels,
/// regional decimal/thousands separators, and inline `*` exclusions.
#[must_use]
pub fn parse_delimited_token(
    raw: &str,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    missing_sentinels: &[String],
) -> Cell {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Cell::empty();
    }
    if parse_asterisk_exclusions && trimmed == "*" {
        return Cell { value: CellValue::Empty, excluded: true };
    }
    if is_delimited_missing_sentinel(trimmed, missing_sentinels) {
        return Cell::empty();
    }

    let (core, excluded) = if parse_asterisk_exclusions { crate::cell::strip_asterisk_exclusion(trimmed) } else { (trimmed, false) };

    if core.is_empty() || is_delimited_missing_sentinel(core, missing_sentinels) {
        return Cell { value: CellValue::Empty, excluded };
    }

    if let Some(num) = parse_import_number(core, decimal_separator, thousands_separator) {
        return Cell { value: CellValue::Number(num), excluded };
    }

    Cell { value: CellValue::Text(core.to_owned()), excluded }
}

/// Parse a scanned delimited field into a typed [`Cell`], honoring column [`crate::CellParseMode`] (`R36.8`).
///
/// Under [`crate::CellParseMode::LiteralText`]:
/// - Explicit CurveBook round-trip envelopes (`[excluded]:...` / `[text]:...`) inside quoted
///   fields still decode when `parse_asterisk_exclusions` is enabled so exported excluded text
///   round-trips losslessly.
/// - Every other non-empty quoted or unquoted field stays verbatim [`CellValue::Text`] with
///   `excluded = false` (never coerced to `Empty`, `Number`, date, or excluded cell).
#[must_use]
pub fn parse_delimited_field_cell_with_mode(
    text: &str,
    quoted: bool,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    missing_sentinels: &[String],
    mode: crate::cell::CellParseMode,
) -> Cell {
    match mode {
        crate::cell::CellParseMode::Numeric => {
            parse_delimited_field_cell(text, quoted, decimal_separator, thousands_separator, parse_asterisk_exclusions, missing_sentinels)
        }
        crate::cell::CellParseMode::InferredText
            if !crate::cell::is_leading_zero_integer_token(text, false)
                && crate::cell::parse_import_number(text, decimal_separator, thousands_separator).is_some() =>
        {
            Cell::parse_import_token_with_mode(text, decimal_separator, thousands_separator, parse_asterisk_exclusions, mode)
        }
        crate::cell::CellParseMode::LiteralText | crate::cell::CellParseMode::InferredText => {
            if quoted {
                if parse_asterisk_exclusions && let Some(cell) = decode_quoted_excluded_or_escaped_text(text) {
                    return cell;
                }
                if text.trim().is_empty() { Cell::empty() } else { Cell::text(text.to_owned()) }
            } else {
                let trimmed = text.trim();
                if trimmed.is_empty() { Cell::empty() } else { Cell::text(trimmed.to_owned()) }
            }
        }
    }
}

/// Parse a scanned delimited field into a typed [`Cell`].
///
/// Whole-field quoted finite numbers parse as [`CellValue::Number`] identically to unquoted
/// numbers, and quoted `*`-affixed numbers (such as `"99.95*"` from `quote_all` CSV exports)
/// parse as excluded numbers when `parse_asterisk_exclusions` is enabled (active literal text
/// colliding with that form is escaped via [`escape_quoted_active_text`] as `"[text]:..."`).
/// Quoted missing sentinels (`""`, `"NA"`, `"."`, `"NULL"`, `"NaN"`), inline asterisk-suffixed
/// non-numeric strings (`"abc*"`), and other non-numeric strings stay [`CellValue::Text`].
#[must_use]
pub fn parse_delimited_field_cell(
    text: &str,
    quoted: bool,
    decimal_separator: char,
    thousands_separator: Option<char>,
    parse_asterisk_exclusions: bool,
    missing_sentinels: &[String],
) -> Cell {
    if quoted {
        if parse_asterisk_exclusions && let Some(cell) = decode_quoted_excluded_or_escaped_text(text) {
            return cell;
        }
        if let Some(num) = parse_import_number(text, decimal_separator, thousands_separator) {
            return Cell::number(num);
        }
        if parse_asterisk_exclusions {
            let (core, starred) = crate::cell::strip_asterisk_exclusion(text);
            if starred && let Some(num) = parse_import_number(core, decimal_separator, thousands_separator) {
                return Cell::excluded_number(num);
            }
        }
        Cell::text(text.to_owned())
    } else {
        parse_delimited_token(text, decimal_separator, thousands_separator, parse_asterisk_exclusions, missing_sentinels)
    }
}

#[cfg(test)]
mod tests {
    use crate::cell::Cell;

    use super::{DelimitedField, DelimitedScanError, DelimitedScanOptions, DelimitedVisitorError, scan_delimited};

    fn collect_fields(input: &str, opts: DelimitedScanOptions) -> Result<Vec<DelimitedField>, DelimitedScanError> {
        let mut out = Vec::new();
        scan_delimited::<(), _>(input, opts, |f| {
            out.push(f);
            Ok(())
        })
        .map_err(|err| match err {
            DelimitedVisitorError::Syntax(s) => s,
            DelimitedVisitorError::Callback(()) => panic!("infallible callback"),
        })?;
        Ok(out)
    }

    #[test]
    fn scans_bom_crlf_lf_cr_quoted_newlines_and_unicode_quote() {
        let opts = DelimitedScanOptions { delimiter: '§', quote_char: Some('«') };
        let input = "\u{FEFF}«123«§456\r\n«a««b\nc«§\r\n\n««";
        let fields = collect_fields(input, opts).unwrap();
        assert_eq!(
            fields,
            vec![
                DelimitedField { text: "123".into(), quoted: true, record_index: 0, field_index: 0, line: 1, end_of_record: false },
                DelimitedField { text: "456".into(), quoted: false, record_index: 0, field_index: 1, line: 1, end_of_record: true },
                DelimitedField { text: "a«b\nc".into(), quoted: true, record_index: 1, field_index: 0, line: 3, end_of_record: false },
                DelimitedField { text: String::new(), quoted: false, record_index: 1, field_index: 1, line: 3, end_of_record: true },
                DelimitedField { text: String::new(), quoted: false, record_index: 2, field_index: 0, line: 4, end_of_record: true },
                DelimitedField { text: String::new(), quoted: true, record_index: 3, field_index: 0, line: 5, end_of_record: true },
            ]
        );
    }

    #[test]
    fn reports_syntax_errors_with_physical_line_numbers() {
        let opts = DelimitedScanOptions { delimiter: ',', quote_char: Some('"') };
        assert_eq!(collect_fields("a,b\nc\"d,e", opts).unwrap_err(), DelimitedScanError::UnexpectedQuoteInUnquotedField { line: 2 });
        assert_eq!(collect_fields("\"a\nb\"x,1", opts).unwrap_err(), DelimitedScanError::UnexpectedCharAfterClosingQuote { line: 2, ch: 'x' });
        assert_eq!(collect_fields("a,b\n\"unclosed\r\nline", opts).unwrap_err(), DelimitedScanError::UnclosedQuotedField { line: 3 });
    }

    #[test]
    fn stops_immediately_on_callback_error_and_handles_disabled_quotes() {
        let opts = DelimitedScanOptions { delimiter: '"', quote_char: None };
        let fields = collect_fields("1\"2\"3\n4\"5", opts).unwrap();
        assert_eq!(fields.len(), 5);
        assert!(fields.iter().all(|f| !f.quoted));

        let mut seen = 0usize;
        let err = scan_delimited("a,b,c,d", DelimitedScanOptions { delimiter: ',', quote_char: Some('"') }, |_| {
            seen += 1;
            if seen == 2 { Err("limit") } else { Ok(()) }
        })
        .unwrap_err();
        assert_eq!(err, DelimitedVisitorError::Callback("limit"));
        assert_eq!(seen, 2);
    }

    #[test]
    fn quoted_active_asterisk_text_round_trips_without_colliding_with_excluded_numbers() {
        let escaped = super::escape_quoted_active_text("123*").expect("123* must escape");
        assert_eq!(escaped, "[text]:123*");
        let parsed = super::parse_delimited_field_cell(&escaped, true, '.', None, true, &[]);
        assert_eq!(parsed, Cell::text("123*"));

        let escaped_prefix = super::escape_quoted_active_text("*45.5").expect("*45.5 must escape");
        assert_eq!(super::parse_delimited_field_cell(&escaped_prefix, true, '.', None, true, &[]), Cell::text("*45.5"));

        // Literal `[text]:123*` also round-trips via backslash escaping.
        let escaped_lit = super::escape_quoted_active_text("[text]:123*").expect("literal [text]: must escape");
        assert_eq!(super::parse_delimited_field_cell(&escaped_lit, true, '.', None, true, &[]), Cell::text("[text]:123*"));

        // Unescaped quoted excluded number from `quote_all=true` CSVs still parses as excluded number.
        assert_eq!(super::parse_delimited_field_cell("99.95*", true, '.', None, true, &[]), Cell::excluded_number(99.95));
        assert_eq!(super::parse_delimited_field_cell("*45.6*", true, '.', None, true, &[]), Cell::excluded_number(45.6));

        // Symmetric `*45.6*` active text also escapes and round-trips losslessly.
        let escaped_both = super::escape_quoted_active_text("*45.6*").expect("*45.6* must escape");
        assert_eq!(super::parse_delimited_field_cell(&escaped_both, true, '.', None, true, &[]), Cell::text("*45.6*"));

        // Asterisk-exclusion parity across cell.rs and delimited.rs for "NA*", "NaN*", and "*45.6*".
        let sentinels = super::default_missing_sentinels();
        for tok in ["NA*", "*NA", "*NA*", "NaN*", "*NaN*"] {
            assert_eq!(
                Cell::parse_import_token_with_thousands(tok, '.', None, true),
                Cell { value: crate::cell::CellValue::Empty, excluded: true },
                "parse_import_token_with_thousands({tok})"
            );
            assert_eq!(
                super::parse_delimited_token(tok, '.', None, true, &sentinels),
                Cell { value: crate::cell::CellValue::Empty, excluded: true },
                "parse_delimited_token({tok})"
            );
        }
        assert_eq!(Cell::parse_import_token_with_thousands("*45.6*", '.', None, true), Cell::excluded_number(45.6));
        assert_eq!(super::parse_delimited_token("*45.6*", '.', None, true, &sentinels), Cell::excluded_number(45.6));
        assert_eq!(crate::cell::parse_numeric_text_cell("*45.6*", '.', None), Some((45.6, true)));
    }

    #[test]
    fn scan_delimited_borrowed_matches_owned_scanner() {
        let opts = DelimitedScanOptions { delimiter: ',', quote_char: Some('"') };
        let input = "\u{FEFF}a,\"b\"\"c\",d\r\n\"e\nf\",,g";
        let owned = collect_fields(input, opts).unwrap();
        let mut borrowed = Vec::new();
        super::scan_delimited_borrowed::<(), _>(input, opts, |f| {
            borrowed.push(DelimitedField {
                text: f.text.to_owned(),
                quoted: f.quoted,
                record_index: f.record_index,
                field_index: f.field_index,
                line: f.line,
                end_of_record: f.end_of_record,
            });
            Ok(())
        })
        .unwrap();
        assert_eq!(borrowed, owned);
    }

    #[test]
    fn sentinel_mapping_distinguishes_missing_excluded_zero_quoted_and_detection_limits() {
        let missing = vec![String::from("NA"), String::from("NULL")];
        let excluded = vec![String::from("BAD"), String::from("-99")];
        let map = super::SentinelMapping { missing: &missing, excluded: &excluded };

        assert_eq!(super::find_conflicting_sentinels(&missing, &[String::from("na"), String::from("BAD")]), vec![String::from("na")]);
        assert!(super::find_conflicting_sentinels(&missing, &excluded).is_empty());

        // Literal zero, blank, missing sentinel, excluded numeric/text sentinels, quoted tokens.
        assert_eq!(
            super::parse_delimited_field_cell_with_sentinels("0", false, '.', None, true, map, crate::CellParseMode::Numeric),
            Cell::number(0.0)
        );
        assert_eq!(super::parse_delimited_field_cell_with_sentinels("", false, '.', None, true, map, crate::CellParseMode::Numeric), Cell::empty());
        assert_eq!(super::parse_delimited_field_cell_with_sentinels("na", false, '.', None, true, map, crate::CellParseMode::Numeric), Cell::empty());
        assert_eq!(
            super::parse_delimited_field_cell_with_sentinels("-99", false, '.', None, true, map, crate::CellParseMode::Numeric),
            Cell::excluded_number(-99.0)
        );
        assert_eq!(
            super::parse_delimited_field_cell_with_sentinels("bad", false, '.', None, true, map, crate::CellParseMode::Numeric),
            Cell::excluded_text(String::from("bad"))
        );
        // Quoted tokens preserve verbatim text identity.
        assert_eq!(
            super::parse_delimited_field_cell_with_sentinels("NA", true, '.', None, true, map, crate::CellParseMode::Numeric),
            Cell::text(String::from("NA"))
        );
        assert_eq!(
            super::parse_delimited_field_cell_with_sentinels("BAD", true, '.', None, true, map, crate::CellParseMode::Numeric),
            Cell::text(String::from("BAD"))
        );
        // Detection-limit tokens remain active verbatim Text (never missing, excluded, or 0.0).
        for tok in ["<LOQ", "<0.5", "<= 0.1", ">100", ">=50", "BLQ", "BDL", "ULOQ"] {
            assert!(super::looks_like_detection_limit_token(tok), "expected detection-limit token: {tok}");
            let cell = super::parse_delimited_field_cell_with_sentinels(tok, false, '.', None, true, map, crate::CellParseMode::Numeric);
            assert_eq!(cell, Cell::text(tok.to_owned()), "token {tok} must stay active verbatim text");
        }
        assert!(!super::looks_like_detection_limit_token("0.0"));
        assert!(!super::looks_like_detection_limit_token("SampleA"));
    }
}
