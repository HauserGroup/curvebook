//! Bounded delimited-text preview slicing, encoding normalization, and long-to-wide unstacking (`CB-650`).

use curvebook_doc::Cell;
use curvebook_format::{CsvOptions, MAX_CSV_FILE_BYTES, parse_delimited_records};

use crate::grid_view::format_cell_display;
use crate::i18n::LocalePreset;

/// Maximum data rows materialized in the live preview table to keep per-frame layout bounded.
pub const MAX_PREVIEW_ROWS: usize = 40;

/// Maximum columns materialized in the live preview table to keep horizontal scrolling responsive.
pub const MAX_PREVIEW_COLS: usize = 24;

/// Maximum non-empty data rows parsed during live wizard/grid preview (`CB-301`).
pub const MAX_PREVIEW_PARSE_ROWS: usize = 512;

/// Maximum input bytes scanned during live delimited preview so huge buffers are never split whole.
pub const MAX_PREVIEW_PARSE_BYTES: usize = 2 * 1024 * 1024;

/// Maximum total delimited fields scanned during live delimited preview.
pub const MAX_PREVIEW_PARSE_FIELDS: usize = 524_288;

/// Canonical lowercase identifier for an import character encoding label (`CB-363`).
#[must_use]
pub fn canonical_encoding_id(encoding: &str) -> &'static str {
    match encoding.trim().to_ascii_lowercase().as_str() {
        "utf-16le" => "utf-16le",
        "utf-16be" => "utf-16be",
        "utf-16" | "utf16" => "utf-16",
        "latin-1" | "latin1" | "iso-8859-1" => "latin-1",
        _ => "utf-8",
    }
}

/// Human-facing label corresponding to [`canonical_encoding_id`].
#[must_use]
pub fn encoding_display_label(encoding: &str) -> &'static str {
    match canonical_encoding_id(encoding) {
        "utf-16" | "utf-16le" | "utf-16be" => "UTF-16",
        "latin-1" => "Latin-1",
        _ => "UTF-8",
    }
}

/// Normalize line endings, leading BOM, and encoding-specific artifacts (`UTF-8` / `UTF-16*` / `Latin-1`).
#[must_use]
pub fn normalize_text_for_encoding(raw: &str, encoding: &str) -> String {
    let stripped = raw.strip_prefix('\u{FEFF}').unwrap_or(raw);
    let mut text = if stripped.contains('\r') { stripped.replace("\r\n", "\n").replace('\r', "\n") } else { stripped.to_owned() };
    if let Some(after_bom) = text.strip_prefix('\u{FEFF}') {
        text = after_bom.to_owned();
    }
    match canonical_encoding_id(encoding) {
        "utf-16" | "utf-16le" | "utf-16be" => {
            text.retain(|c| c != '\0' && c != '\u{FFFD}' && c != '\u{FEFF}');
        }
        "latin-1" => {
            text = text
                .replace('\u{00A0}', " ")
                .replace(['\u{2018}', '\u{2019}'], "'")
                .replace(['\u{201C}', '\u{201D}'], "\"")
                .replace(['\u{2013}', '\u{2014}'], "-");
        }
        _ => {}
    }
    text
}

/// Ordering of distinct group columns produced by [`unstack_cell_grid`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnstackGroupOrder {
    /// Preserve the order in which each distinct group first appears.
    FirstSeen,
    /// Sort group names lexicographically.
    Lexicographic,
}

/// Parameterized options controlling long-to-wide [`unstack_cell_grid`] pivoting (`CB-363`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnstackGridOptions {
    pub group_col: usize,
    pub value_col: Option<usize>,
    pub skip_header_row: bool,
    pub trim_and_skip_empty_keys: bool,
    pub fill_missing_value_with_empty: bool,
    pub group_order: UnstackGroupOrder,
    pub max_groups: Option<usize>,
    pub max_cells: usize,
    pub include_header_row_in_cell_budget: bool,
}

/// Result of long-to-wide [`unstack_cell_grid`] pivoting.
#[derive(Debug, Clone, PartialEq)]
pub struct UnstackedCellGrid {
    pub headers: Vec<String>,
    pub body_rows: Vec<Vec<Cell>>,
    pub omitted_columns_warning: Option<String>,
}

/// Resolve the default value column index for long-to-wide unstacking when `explicit` is absent or equals `group_col`.
#[must_use]
pub fn resolve_unstack_value_col(group_col: usize, explicit: Option<usize>) -> usize {
    explicit.filter(|&c| c != group_col).unwrap_or(if group_col == 0 { 1 } else { 0 })
}

type UnstackBuckets = (Vec<String>, std::collections::BTreeMap<String, Vec<Cell>>);

fn collect_unstack_buckets(
    data_rows: &[Vec<Cell>],
    val_col: usize,
    opts: UnstackGridOptions,
    preset: &LocalePreset,
) -> Result<UnstackBuckets, String> {
    let mut first_seen: Vec<String> = Vec::new();
    let mut buckets: std::collections::BTreeMap<String, Vec<Cell>> = std::collections::BTreeMap::new();
    for row in data_rows {
        let key = if opts.trim_and_skip_empty_keys {
            let Some(g_cell) = row.get(opts.group_col) else {
                continue;
            };
            let trimmed = format_cell_display(g_cell, preset).trim().to_owned();
            if trimmed.is_empty() {
                continue;
            }
            trimmed
        } else {
            row.get(opts.group_col).map(|c| format_cell_display(c, preset)).unwrap_or_default()
        };
        let val_cell = if opts.fill_missing_value_with_empty {
            row.get(val_col).cloned().unwrap_or_else(Cell::empty)
        } else {
            let Some(cell) = row.get(val_col) else {
                continue;
            };
            cell.clone()
        };
        if !buckets.contains_key(&key) {
            if let Some(limit) = opts.max_groups
                && buckets.len() >= limit
            {
                return Err(format!("unstack produced more than {limit} distinct groups"));
            }
            if opts.group_order == UnstackGroupOrder::FirstSeen {
                first_seen.push(key.clone());
            }
        }
        buckets.entry(key).or_default().push(val_cell);
    }
    Ok((first_seen, buckets))
}

/// Pivot a long-format cell grid into wide group columns with explicit caller semantics (`CB-363`).
///
/// # Errors
/// Returns a descriptive error string when group count or materialized cell budget is exceeded.
pub fn unstack_cell_grid(grid: &[Vec<Cell>], opts: UnstackGridOptions, preset: &LocalePreset) -> Result<UnstackedCellGrid, String> {
    if grid.is_empty() {
        return Ok(UnstackedCellGrid { headers: Vec::new(), body_rows: Vec::new(), omitted_columns_warning: None });
    }
    let max_cols = grid.iter().map(Vec::len).max().unwrap_or(0);
    let val_col = resolve_unstack_value_col(opts.group_col, opts.value_col);
    let omitted_columns_warning = (max_cols > 2).then(|| {
        format!(
            "Unstack pivots Group C{} and Value C{}; {} other column(s) are omitted from the output.",
            opts.group_col + 1,
            val_col + 1,
            max_cols - 2
        )
    });
    let data_rows = if opts.skip_header_row { grid.get(1..).unwrap_or(&[]) } else { grid };
    let (first_seen, buckets) = collect_unstack_buckets(data_rows, val_col, opts, preset)?;
    if buckets.is_empty() {
        return Ok(UnstackedCellGrid { headers: Vec::new(), body_rows: Vec::new(), omitted_columns_warning });
    }
    let headers: Vec<String> = match opts.group_order {
        UnstackGroupOrder::FirstSeen => first_seen,
        UnstackGroupOrder::Lexicographic => buckets.keys().cloned().collect(),
    };
    let max_rows = buckets.values().map(Vec::len).max().unwrap_or(0);
    let cols = headers.len();
    let budget_rows = if opts.include_header_row_in_cell_budget { max_rows.saturating_add(1) } else { max_rows };
    let total_cells = budget_rows.checked_mul(cols);
    if total_cells.is_none_or(|c| c > opts.max_cells) {
        return Err(format!(
            "Unstack output ({cols} groups x {budget_rows} rows) exceeds the safe limit of {} cells; narrow Row Window or pick a categorical group column.",
            opts.max_cells
        ));
    }
    let mut body_rows = vec![vec![Cell::empty(); cols]; max_rows];
    for (c, key) in headers.iter().enumerate() {
        if let Some(vals) = buckets.get(key) {
            for (r, cell) in vals.iter().enumerate() {
                if let Some(slot) = body_rows.get_mut(r).and_then(|row| row.get_mut(c)) {
                    *slot = cell.clone();
                }
            }
        }
    }
    Ok(UnstackedCellGrid { headers, body_rows, omitted_columns_warning })
}

struct PreviewPrefixState {
    in_quotes: bool,
    at_field_start: bool,
    cols_in_record: usize,
    total_fields: usize,
    record_has_non_ws: bool,
    non_empty_records: usize,
    raw_records: usize,
    last_record_end: usize,
    line_num: usize,
}

impl PreviewPrefixState {
    fn new() -> Self {
        Self {
            in_quotes: false,
            at_field_start: true,
            cols_in_record: 1,
            total_fields: 1,
            record_has_non_ws: false,
            non_empty_records: 0,
            raw_records: 0,
            last_record_end: 0,
            line_num: 1,
        }
    }

    fn finish_record(&mut self, end_byte: usize, max_non_empty: usize, max_raw: usize) -> bool {
        self.last_record_end = end_byte;
        self.raw_records = self.raw_records.saturating_add(1);
        if self.record_has_non_ws {
            self.non_empty_records = self.non_empty_records.saturating_add(1);
        }
        self.line_num = self.line_num.saturating_add(1);
        self.cols_in_record = 1;
        self.at_field_start = true;
        self.record_has_non_ws = false;
        self.non_empty_records >= max_non_empty || self.raw_records >= max_raw
    }
}

/// Slice a bounded RFC-4180 record prefix from `src` without scanning or splitting huge buffers (`CB-301`).
///
/// Enforces per-record column limits, total field limits, and `max_bytes` so adversarial single-row
/// delimiter floods or 64 MiB inputs fail fast with a clear budget error.
///
/// # Errors
/// Returns a descriptive error string when column, field, or single-row byte budgets are exceeded.
pub fn slice_delimited_preview_prefix(
    src: &str,
    delim: char,
    quote_char: char,
    max_non_empty_records: usize,
    max_bytes: usize,
) -> Result<&str, String> {
    let src = src.strip_prefix('\u{FEFF}').unwrap_or(src);
    if src.is_empty() || max_non_empty_records == 0 {
        return Ok("");
    }
    let max_cols = curvebook_doc::MAX_DATA_SETS.saturating_mul(curvebook_doc::MAX_SUBCOLUMNS).saturating_add(4);
    let max_raw_records = max_non_empty_records.saturating_mul(4).max(max_non_empty_records);
    let mut st = PreviewPrefixState::new();
    let mut chars = src.char_indices().peekable();
    while let Some((idx, ch)) = chars.next() {
        if idx >= max_bytes {
            return if st.last_record_end > 0 {
                Ok(src.get(..st.last_record_end).unwrap_or(""))
            } else {
                Err(format!("CSV parse error on line {}: preview record exceeds {max_bytes}-byte limit", st.line_num))
            };
        }
        if st.in_quotes {
            if ch == quote_char {
                if chars.peek().is_some_and(|&(_, next_ch)| next_ch == quote_char) {
                    let _ = chars.next();
                    st.record_has_non_ws = true;
                } else {
                    st.in_quotes = false;
                }
            } else {
                if ch == '\n' {
                    st.line_num = st.line_num.saturating_add(1);
                }
                if !ch.is_whitespace() {
                    st.record_has_non_ws = true;
                }
            }
            continue;
        }
        if st.at_field_start && ch == quote_char {
            st.in_quotes = true;
            st.at_field_start = false;
            st.record_has_non_ws = true;
        } else if ch == delim {
            st.cols_in_record = st.cols_in_record.saturating_add(1);
            st.total_fields = st.total_fields.saturating_add(1);
            if st.cols_in_record > max_cols {
                return Err(format!("CSV parse error on line {}: column count exceeds limit {max_cols}", st.line_num));
            }
            if st.total_fields > MAX_PREVIEW_PARSE_FIELDS {
                return Err(format!("CSV parse error on line {}: delimited field count exceeds limit {MAX_PREVIEW_PARSE_FIELDS}", st.line_num));
            }
            st.at_field_start = true;
        } else if ch == '\n' || ch == '\r' {
            let mut end_byte = idx + ch.len_utf8();
            if ch == '\r' && chars.peek().is_some_and(|&(_, next_ch)| next_ch == '\n') {
                let _ = chars.next();
                end_byte += 1;
            }
            if st.finish_record(end_byte, max_non_empty_records, max_raw_records) {
                return Ok(src.get(..st.last_record_end).unwrap_or(""));
            }
            st.total_fields = st.total_fields.saturating_add(1);
            if st.total_fields > MAX_PREVIEW_PARSE_FIELDS {
                return Err(format!("CSV parse error on line {}: delimited field count exceeds limit {MAX_PREVIEW_PARSE_FIELDS}", st.line_num));
            }
        } else {
            st.at_field_start = false;
            if !ch.is_whitespace() {
                st.record_has_non_ws = true;
            }
        }
    }
    Ok(src)
}

/// Normalize and parse delimited text strictly through `curvebook_format::parse_delimited_records`
/// without any unbounded `split('\n')` fallback (`CB-301`).
///
/// When `preview_max_rows` is `Some(n)`, only a bounded prefix (`<= n` non-empty records and
/// `<= MAX_PREVIEW_PARSE_BYTES`) is scanned and normalized.
///
/// # Errors
/// Returns a descriptive error string when byte, row, column, field, or syntax limits fail.
pub fn parse_delimited_records_bounded(
    src: &str,
    encoding: &str,
    opts: &CsvOptions,
    preview_max_rows: Option<usize>,
) -> Result<Vec<Vec<String>>, String> {
    let slice = match preview_max_rows {
        Some(max_rows) => slice_delimited_preview_prefix(src, opts.delimiter, opts.quote_char, max_rows, MAX_PREVIEW_PARSE_BYTES)?,
        None => {
            if src.len() > MAX_CSV_FILE_BYTES {
                return Err(format!("delimited input ({} bytes) exceeds {MAX_CSV_FILE_BYTES} byte limit", src.len()));
            }
            src
        }
    };
    let normalized = normalize_text_for_encoding(slice, encoding);
    parse_delimited_records(&normalized, opts).map_err(|err| err.to_string())
}
