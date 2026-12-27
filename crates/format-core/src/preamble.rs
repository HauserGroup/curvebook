//! Shared metadata-preamble extraction for skipped leading rows in `.xlsx` and delimited text
//! imports (`R17.7`).

use curvebook_doc::info::MAX_INFO_NOTES_BYTES;
use curvebook_doc::{ConstantValue, InfoSheet, SheetId, parse_import_number, truncate_utf8_to_bytes, validate_title};

use crate::error::FormatError;

/// Extracted `Key: Value` constants and free-text markdown notes from skipped leading rows.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PreambleInfo {
    /// Ordered `(key, ConstantValue)` metadata constants parsed from single-cell `Key: Value` lines.
    pub constants: Vec<(String, ConstantValue)>,
    /// Free-text non-KV preamble lines joined with newlines for [`InfoSheet::notes_markdown`].
    pub notes_markdown: String,
}

impl PreambleInfo {
    /// Return `true` when neither constants nor notes were extracted.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.constants.is_empty() && self.notes_markdown.trim().is_empty()
    }
}

/// Return `true` when `trimmed` represents an ordinary scalar number rather than an identifier
/// code with leading zeros (`007`), scientific-notation plate/batch code (`12E4`), leading `+`,
/// or `> 15` significant digits that `f64` would round (`CB-1776`).
fn is_lossless_preamble_number(trimmed: &str, decimal_separator: char) -> bool {
    if trimmed.contains(['e', 'E']) || trimmed.starts_with('+') {
        return false;
    }
    let body = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let int_part = body.split(decimal_separator).next().unwrap_or(body);
    if int_part.len() > 1 && int_part.starts_with('0') {
        return false;
    }
    let sig_digits = body.bytes().filter(u8::is_ascii_digit).skip_while(|&b| b == b'0').count();
    sig_digits <= 15
}

/// Parse a raw metadata value token into a typed [`ConstantValue`] honoring `decimal_separator`.
#[must_use]
pub fn parse_preamble_constant_value(raw: &str, decimal_separator: char) -> ConstantValue {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return ConstantValue::Empty;
    }
    if is_lossless_preamble_number(trimmed, decimal_separator)
        && let Some(num) = parse_import_number(trimmed, decimal_separator, None)
        && num.is_finite()
    {
        return ConstantValue::Number(num);
    }
    ConstantValue::Text(trimmed.to_owned())
}

fn is_valid_preamble_key(key: &str) -> bool {
    if key.is_empty() || key.len() > 64 || key.contains('/') || key.contains('\\') {
        return false;
    }
    key.chars().next().is_some_and(|ch| !ch.is_ascii_digit() && ch != '-' && ch != '+' && ch.is_alphanumeric())
}

fn format_constant_value_for_notes(val: &ConstantValue) -> String {
    match val {
        ConstantValue::Empty => String::new(),
        ConstantValue::Number(v) => v.to_string(),
        ConstantValue::Text(s) | ConstantValue::Date(s) => s.clone(),
    }
}

/// Attempt to parse a single preamble line as `(key, value)` (`Key: Value` or `Key = Value`),
/// stripping optional leading `#` / `//` comment prefixes.
///
/// Trailing empty cells are ignored by callers before calling this helper so comma-padded lines
/// such as `User: USER,,,,...` extract cleanly. Rejects keys containing path/URL separators,
/// leading digits/signs, or exceeding 64 characters.
#[must_use]
pub fn try_parse_preamble_kv(line: &str) -> Option<(String, String)> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let body = trimmed.trim_start_matches('#').trim_start_matches('/').trim();
    let sep_pos = match (body.find(':'), body.find('=')) {
        (Some(a), Some(b)) => Some(a.min(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }?;
    // Reject bare URLs (`https://example.invalid/study`) whose first `:` is the scheme separator,
    // while accepting metadata keys whose value is a URL (`Website: https://example.invalid/study`, CB-243).
    if body.get(sep_pos..).is_some_and(|rest| rest.starts_with("://")) {
        return None;
    }
    let key = body.get(..sep_pos)?.trim();
    let val = body.get(sep_pos + 1..)?.trim();
    if val.is_empty() || !is_valid_preamble_key(key) {
        return None;
    }
    Some((key.to_owned(), val.to_owned()))
}

/// Extract structured `Key: Value` constants and plain-text notes from skipped leading rows.
///
/// Inspects rows where at most one non-empty cell is present (ignoring trailing empty columns
/// produced by spreadsheet/CSV exports padded to full table width), or two-cell `(Key, Value)`
/// rows where column 0 ends with `:` or `=` and column 1 holds the value. Multi-column non-metadata
/// rows are preserved verbatim as tab-joined lines in `notes_markdown`.
#[must_use]
pub fn extract_preamble_info(rows: &[Vec<String>], decimal_separator: char) -> PreambleInfo {
    let mut constants: Vec<(String, ConstantValue)> = Vec::new();
    let mut notes: Vec<String> = Vec::new();

    for row in rows {
        let non_empty: Vec<&str> = row.iter().map(String::as_str).map(str::trim).filter(|s| !s.is_empty()).collect();
        if non_empty.is_empty() {
            continue;
        }
        if non_empty.len() == 1 {
            let line = non_empty.first().copied().unwrap_or("");
            if let Some((key, val)) = try_parse_preamble_kv(line) {
                let parsed_val = parse_preamble_constant_value(&val, decimal_separator);
                upsert_preamble_constant(&mut constants, key, parsed_val);
            } else {
                notes.push(line.to_owned());
            }
        } else if non_empty.len() == 2 {
            let first = non_empty.first().copied().unwrap_or("");
            let second = non_empty.get(1).copied().unwrap_or("");
            let stripped_first = first.trim_start_matches('#').trim_start_matches('/').trim();
            let cleaned_key = stripped_first.trim_end_matches([':', '=']).trim();
            if (stripped_first.ends_with(':') || stripped_first.ends_with('=')) && is_valid_preamble_key(cleaned_key) {
                let parsed_val = parse_preamble_constant_value(second, decimal_separator);
                upsert_preamble_constant(&mut constants, cleaned_key.to_owned(), parsed_val);
            } else {
                notes.push(non_empty.join("\t"));
            }
        } else {
            notes.push(non_empty.join("\t"));
        }
    }

    PreambleInfo { constants, notes_markdown: notes.join("\n") }
}

fn upsert_preamble_constant(constants: &mut Vec<(String, ConstantValue)>, key: String, value: ConstantValue) {
    if let Some(existing) = constants.iter_mut().find(|(k, _)| k == &key) {
        existing.1 = value;
    } else {
        constants.push((key, value));
    }
}

/// Construct one shared [`InfoSheet`] populated with extracted preamble constants and
/// `notes_markdown`, linked to `linked_data_sheets`. Returns `Ok(None)` when `preamble` is empty.
pub fn build_preamble_info_sheet(
    id: impl Into<SheetId>,
    title: impl Into<String>,
    preamble: &PreambleInfo,
    linked_data_sheets: Vec<SheetId>,
) -> Result<Option<InfoSheet>, FormatError> {
    if preamble.is_empty() {
        return Ok(None);
    }
    let title_str = title.into();
    validate_title(&title_str)?;
    let mut info = InfoSheet::new_preseeded(id, title_str)?;
    info.linked_data_sheets = linked_data_sheets;
    let mut overflow_notes: Vec<String> = Vec::new();
    for (key, val) in &preamble.constants {
        let accepted = validate_title(key).is_ok() && info.set_constant(key.clone(), val.clone(), None).is_ok();
        if !accepted {
            overflow_notes.push(format!("{key}: {}", format_constant_value_for_notes(val)));
        }
    }
    let mut notes = String::new();
    if !preamble.notes_markdown.trim().is_empty() {
        notes.push_str(truncate_utf8_to_bytes(&preamble.notes_markdown, MAX_INFO_NOTES_BYTES));
    }
    for line in overflow_notes {
        if notes.len() >= MAX_INFO_NOTES_BYTES {
            break;
        }
        if !notes.is_empty() {
            notes.push('\n');
        }
        let remaining = MAX_INFO_NOTES_BYTES.saturating_sub(notes.len());
        notes.push_str(truncate_utf8_to_bytes(&line, remaining));
    }
    if !notes.is_empty() {
        info.notes_markdown = notes;
    }
    Ok(Some(info))
}

#[cfg(test)]
mod tests {
    use curvebook_doc::ConstantValue;

    use super::{extract_preamble_info, try_parse_preamble_kv};

    #[test]
    fn preamble_url_metadata_matches_across_single_and_two_cell_layouts() {
        // CB-243: metadata key with URL value must produce the same constant in single-cell and two-cell layouts.
        let single_cell = extract_preamble_info(&[vec![String::from("Website: https://example.invalid/study"), String::new()]], '.');
        let two_cell = extract_preamble_info(&[vec![String::from("Website:"), String::from("https://example.invalid/study")]], '.');
        let expected = vec![(String::from("Website"), ConstantValue::Text(String::from("https://example.invalid/study")))];
        assert_eq!(single_cell.constants, expected);
        assert_eq!(two_cell.constants, expected);
        assert!(single_cell.notes_markdown.is_empty());

        // Bare URLs must still go to general notes and not be parsed as key `https`.
        assert_eq!(try_parse_preamble_kv("https://example.invalid/study"), None);
        let bare = extract_preamble_info(&[vec![String::from("https://example.invalid/study")]], '.');
        assert!(bare.constants.is_empty());
        assert_eq!(bare.notes_markdown, "https://example.invalid/study");
    }

    #[test]
    fn build_preamble_info_sheet_truncates_notes_to_max_info_notes_bytes() {
        use curvebook_doc::info::MAX_INFO_NOTES_BYTES;
        let big = "α".repeat(MAX_INFO_NOTES_BYTES / 2 + 128);
        let preamble =
            super::PreambleInfo { constants: vec![(String::from("bad\0key"), ConstantValue::Text(String::from("overflow")))], notes_markdown: big };
        let info = super::build_preamble_info_sheet("info-big", "Big Preamble", &preamble, vec![])
            .expect("must not fail on >1MiB preamble")
            .expect("info sheet present");
        assert!(info.notes_markdown.len() <= MAX_INFO_NOTES_BYTES);
        info.validate().expect("truncated info sheet must pass InfoSheet::validate");
    }

    #[test]
    fn preamble_preserves_leading_zero_and_exponent_codes_as_text() {
        let rows = vec![
            vec![String::from("Batch: 007")],
            vec![String::from("Plate: 12E4")],
            vec![String::from("Barcode: 12345678901234567890")],
            vec![String::from("Temp: 37.5")],
            vec![String::from("Zero: 0")],
            vec![String::from("Frac: 0.5")],
        ];
        let info = extract_preamble_info(&rows, '.');
        assert_eq!(
            info.constants,
            vec![
                (String::from("Batch"), ConstantValue::Text(String::from("007"))),
                (String::from("Plate"), ConstantValue::Text(String::from("12E4"))),
                (String::from("Barcode"), ConstantValue::Text(String::from("12345678901234567890"))),
                (String::from("Temp"), ConstantValue::Number(37.5)),
                (String::from("Zero"), ConstantValue::Number(0.0)),
                (String::from("Frac"), ConstantValue::Number(0.5)),
            ]
        );
    }
}
