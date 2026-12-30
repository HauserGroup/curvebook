//! Heuristic detection of unquoted decimal-comma values split into extra CSV columns when
//! both the column delimiter and decimal separator are `','`.

use curvebook_doc::parse_import_number;

use super::ParsedCsvField;

/// Returns `Some(max_data_cols)` when `delimiter == ','` and `decimal_separator == ','` appear to
/// have split unquoted decimal-comma numbers (header overflow, mixed quoted/unquoted, leading or
/// interior labels, empty leading X cell, Unicode minus, dot-grouped thousands beside a trailing
/// note, or headerless split pairs).
pub(super) fn detect_decimal_comma_split_columns(header_cols: usize, data_rows: &[Vec<ParsedCsvField>]) -> Option<usize> {
    if header_cols == 0 {
        return detect_headerless_split_columns(data_rows);
    }
    data_rows.iter().filter(|row| row.len() > header_cols).filter(|row| row_has_headed_decimal_comma_split(header_cols, row)).map(Vec::len).max()
}

fn detect_headerless_split_columns(data_rows: &[Vec<ParsedCsvField>]) -> Option<usize> {
    let mut all_even_pure = true;
    let mut saw_row = false;
    let mut max_pure_cols = 0_usize;
    let mut mixed_max_cols: Option<usize> = None;

    for row in data_rows.iter().filter(|r| r.iter().any(|f| !f.text.trim().is_empty())) {
        saw_row = true;
        let even_pure = row.len() >= 2
            && row.len().is_multiple_of(2)
            && row.iter().enumerate().all(|(i, f)| {
                let t = f.text.trim();
                !f.quoted && is_decimal_comma_fragment(t) && (i % 2 == 0 || !t.starts_with(['-', '+', '\u{2212}']))
            });
        if even_pure {
            max_pure_cols = max_pure_cols.max(row.len());
        } else {
            all_even_pure = false;
            // Mixed headerless row (label, missing token, or quoted decimal) plus an unquoted
            // split pair such as `("1", "5")`: avoids false positives on pure odd-width integers.
            let has_non_fragment = row.iter().any(|f| f.quoted || !is_decimal_comma_fragment(f.text.trim()));
            if has_non_fragment && row_has_unquoted_split_pair(row) {
                mixed_max_cols = Some(mixed_max_cols.map_or(row.len(), |prev| prev.max(row.len())));
            }
        }
    }

    if saw_row && all_even_pure && max_pure_cols > 0 { Some(max_pure_cols) } else { mixed_max_cols }
}

fn row_has_headed_decimal_comma_split(header_cols: usize, row: &[ParsedCsvField]) -> bool {
    if row.windows(2).any(|w| {
        let [a, b] = w else { return false };
        !a.quoted && !b.quoted && is_dot_grouped_int_fragment(a.text.trim()) && is_unsigned_decimal_comma_frac(b.text.trim())
    }) {
        return true;
    }

    let is_unquoted_frag = |f: &ParsedCsvField| !f.quoted && is_decimal_comma_fragment(f.text.trim());
    let is_quoted_num = |f: &ParsedCsvField| f.quoted && parse_import_number(f.text.trim(), ',', Some('.')).is_some();

    let mut unquoted = 0_usize;
    let mut quoted = 0_usize;
    let mut last_num_idx: Option<usize> = None;
    for (idx, f) in row.iter().enumerate() {
        if is_unquoted_frag(f) {
            unquoted += 1;
            last_num_idx = Some(idx);
        } else if is_quoted_num(f) {
            quoted += 1;
            last_num_idx = Some(idx);
        }
    }
    if unquoted < 2 {
        return false;
    }
    // Count non-numeric cells appearing *before* the last numeric token (quoted/unquoted leading
    // labels, empty leading X cells, interior labels) without counting trailing text notes.
    let non_trailing_labels = match last_num_idx {
        Some(last) => row.get(..last).unwrap_or(&[]).iter().filter(|f| !is_unquoted_frag(f) && !is_quoted_num(f)).count(),
        None => 0,
    };
    non_trailing_labels + unquoted + quoted > header_cols
}

fn row_has_unquoted_split_pair(row: &[ParsedCsvField]) -> bool {
    row.windows(2).any(|w| {
        let [a, b] = w else { return false };
        !a.quoted && !b.quoted && is_decimal_comma_fragment(a.text.trim()) && is_unsigned_decimal_comma_frac(b.text.trim())
    })
}

fn is_dot_grouped_int_fragment(raw: &str) -> bool {
    let core = raw.strip_prefix(['-', '+', '\u{2212}']).unwrap_or(raw).trim_start();
    let Some((first, rest)) = core.split_once('.') else {
        return false;
    };
    !first.is_empty()
        && first.len() <= 3
        && first.bytes().all(|b| b.is_ascii_digit())
        && rest.split('.').all(|g| g.len() == 3 && g.bytes().all(|b| b.is_ascii_digit()))
}

fn is_unsigned_decimal_comma_frac(raw: &str) -> bool {
    let core = raw.strip_suffix('*').unwrap_or(raw);
    !core.starts_with(['-', '+', '\u{2212}']) && is_decimal_comma_fragment(core)
}

fn is_decimal_comma_fragment(raw: &str) -> bool {
    let core = raw.strip_suffix('*').unwrap_or(raw);
    let core = core.strip_prefix(['-', '+', '\u{2212}']).unwrap_or(core).trim_start();
    if core.is_empty() {
        return false;
    }
    let mant = match core.find(['e', 'E']) {
        Some(idx) => {
            let exp = core.get(idx + 1..).unwrap_or("");
            let exp = exp.strip_prefix(['-', '+', '\u{2212}']).unwrap_or(exp);
            if exp.is_empty() || !exp.bytes().all(|b| b.is_ascii_digit()) {
                return false;
            }
            core.get(..idx).unwrap_or("")
        }
        None => core,
    };
    if mant.is_empty() {
        return false;
    }
    if mant.contains('.') { is_dot_grouped_int_fragment(mant) } else { mant.bytes().all(|b| b.is_ascii_digit()) }
}
