//! Extended `.prism` metadata parsers: analysis/data floating notes, `cellAttributes`
//! (`SCI_NOTATION`, `SECTION_TITLE`), `cellAlignments`, `dateTimeConversion.zeroDate`,
//! and `ExternalInfoSheetJson` (`alertText`).

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    CellHorizontalAlignment, FloatingNote, MAX_DATA_SETS, MAX_FLOATING_NOTE_BODY_BYTES, MAX_FLOATING_NOTES_PER_SHEET, MAX_ROWS, MAX_SUBCOLUMNS,
    MAX_TITLE_BYTES, RectPt, truncate_utf8_to_bytes,
};
use serde_json::Value;

use crate::schema::{
    ArchiveIdIndex, ExternalReplicate, IdLookup, RowIndexSet, has_ext_ci, has_segment_ci, parse_archive_color, parse_bounded_index_intervals,
    parse_rich_text_value,
};
use crate::schema_richtext::{FLOATING_NOTE_COLORS, parse_note_position};
use curvebook_format_core::archive::{BoundedJsonOutcome, parse_bounded_json_outcome};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportWarning, ImportWarningKind};
use curvebook_format_core::zip::ZipIndex;

impl ArchiveIdIndex {
    /// Resolve an analysis floating-note JSON (`analyses/<analysis_uid>/floating_notes/<note_uid>.json`)
    /// matching `note_uid` as an exact file stem scoped to `analysis_uid`.
    #[must_use]
    pub fn find_analysis_floating_note_json(&self, analysis_uid: &str, note_uid: &str) -> IdLookup {
        let Some(indices) = self.by_stem.get(note_uid) else {
            return IdLookup::Missing;
        };
        let scoped = self.resolve_from_indices(indices, |p| {
            has_ext_ci(p, ".json") && has_segment_ci(p, "analyses") && has_segment_ci(p, analysis_uid) && has_segment_ci(p, "floating_notes")
        });
        if !matches!(scoped, IdLookup::Missing) {
            return scoped;
        }
        self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, "analyses") && has_segment_ci(p, analysis_uid))
    }

    /// List all `.json` entries under `analyses/<analysis_uid>/floating_notes/` in deterministic
    /// sorted order as `(note_uid_stem, entry_path)` pairs.
    #[must_use]
    pub(crate) fn list_analysis_floating_note_paths(&self, analysis_uid: &str) -> Vec<(String, String)> {
        let Some(indices) = self.by_segment.get(analysis_uid) else {
            return Vec::new();
        };
        let mut matches: Vec<(String, String)> = Vec::new();
        for &idx in indices {
            let Some(path) = self.paths.get(idx) else {
                continue;
            };
            if !has_ext_ci(path, ".json") || !has_segment_ci(path, "analyses") || !has_segment_ci(path, "floating_notes") {
                continue;
            }
            if let Some(base) = path.rsplit('/').next() {
                let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
                if !stem.is_empty() {
                    matches.push((stem.to_owned(), path.clone()));
                }
            }
        }
        matches.sort_unstable();
        matches
    }
}

/// Parse one `.prism` floating-note JSON payload into a validated [`FloatingNote`], clamping
/// oversized bodies safely instead of failing or dropping valid notes.
pub(crate) fn parse_floating_note_json(
    uid: &str,
    path: &str,
    payload: &[u8],
    warnings: &mut BoundedImportWarnings,
) -> Result<Option<FloatingNote>, FormatError> {
    let value = match parse_bounded_json_outcome(payload) {
        BoundedJsonOutcome::Value(value) => value,
        BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push_with(|| ImportWarning::new(ImportWarningKind::MissingMetadata, path, format!("could not parse floating note: {err}")));
            return Ok(None);
        }
    };
    let Some(text) = value.get("text") else {
        warnings.push_with(|| ImportWarning::new(ImportWarningKind::MissingMetadata, path, "floating note is missing text"));
        return Ok(None);
    };
    let (mut body, _) = parse_rich_text_value(text);
    if body.len() > MAX_FLOATING_NOTE_BODY_BYTES {
        let orig_len = body.len();
        body = truncate_utf8_to_bytes(&body, MAX_FLOATING_NOTE_BODY_BYTES).to_owned();
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::CoercedValue,
                path,
                format!("floating note `{uid}` body ({orig_len} bytes) exceeded {MAX_FLOATING_NOTE_BODY_BYTES} bytes and was truncated"),
            )
        });
    }
    let note_id = {
        let trimmed = uid.trim();
        let raw = if trimmed.is_empty() { "note" } else { trimmed };
        truncate_utf8_to_bytes(raw, MAX_TITLE_BYTES).to_owned()
    };
    let (x, y) = parse_note_position(value.get("position")).unwrap_or_default();
    let size = value.get("size");
    let width = size.and_then(|v| v.get("width")).and_then(Value::as_f64).unwrap_or(160.0);
    let height = size.and_then(|v| v.get("height")).and_then(Value::as_f64).unwrap_or(90.0);
    let mut note = FloatingNote::new(note_id, RectPt::new(x, y, width, height), body);
    if let Some(color) = value.get("color").and_then(Value::as_str) {
        note.fill_color = FLOATING_NOTE_COLORS
            .iter()
            .find_map(|&(name, rgba)| name.eq_ignore_ascii_case(color.trim()).then_some(rgba))
            .or_else(|| parse_archive_color(color))
            .unwrap_or(FloatingNote::DEFAULT_FILL);
    }
    note.minimized = value.get("isCollapsed").and_then(Value::as_bool).unwrap_or(false);
    match note.validate() {
        Ok(()) => Ok(Some(note)),
        Err(err) => {
            warnings.push_with(|| ImportWarning::new(ImportWarningKind::IgnoredSection, path, format!("skipped invalid floating note: {err}")));
            Ok(None)
        }
    }
}

/// Import `analyses/<analysis_uid>/floating_notes/*.json` into [`curvebook_doc::ResultSheet::floating_notes`].
///
/// Honors explicit `floatingNotes` UID references in `analyses/<analysis_uid>/sheet.json` when
/// present and non-empty, and falls back to scanning `analyses/<analysis_uid>/floating_notes/*.json`
/// when `floatingNotes` is omitted or empty.
pub(crate) fn import_analysis_floating_notes(
    zip_index: &mut ZipIndex<'_>,
    id_index: &ArchiveIdIndex,
    analysis_uid: &str,
    sheet_obj: &serde_json::Map<String, Value>,
    warnings: &mut BoundedImportWarnings,
) -> Result<Vec<FloatingNote>, FormatError> {
    let explicit_uids: Vec<&str> = sheet_obj
        .get("floatingNotes")
        .and_then(Value::as_array)
        .map(|arr| arr.iter().filter_map(|v| v.as_str().or_else(|| v.get("uid").and_then(Value::as_str))).filter(|s| !s.trim().is_empty()).collect())
        .unwrap_or_default();

    let sheet_loc = format!("analyses/{analysis_uid}/sheet.json");
    let mut notes = Vec::new();
    let mut seen: HashSet<String> = HashSet::new();

    if !explicit_uids.is_empty() {
        if explicit_uids.len() > MAX_FLOATING_NOTES_PER_SHEET {
            warnings.push_with(|| {
                ImportWarning::new(
                    ImportWarningKind::IgnoredSection,
                    &sheet_loc,
                    format!("reading the first {MAX_FLOATING_NOTES_PER_SHEET} of {} analysis floating note references", explicit_uids.len()),
                )
            });
        }
        for uid in explicit_uids.into_iter().take(MAX_FLOATING_NOTES_PER_SHEET) {
            if !seen.insert(uid.to_owned()) {
                continue;
            }
            let path = match id_index.find_analysis_floating_note_json(analysis_uid, uid) {
                IdLookup::Found(p) => p,
                IdLookup::Missing | IdLookup::Ambiguous(_) => {
                    warnings.push_with(|| {
                        ImportWarning::new(
                            ImportWarningKind::MissingMetadata,
                            &sheet_loc,
                            format!("could not resolve a unique analysis floating note for `{uid}`"),
                        )
                    });
                    continue;
                }
            };
            let Some(payload) = zip_index.read_entry(&path)? else {
                continue;
            };
            if let Some(note) = parse_floating_note_json(uid, &path, &payload, warnings)? {
                notes.push(note);
            }
        }
        return Ok(notes);
    }

    let discovered = id_index.list_analysis_floating_note_paths(analysis_uid);
    if discovered.len() > MAX_FLOATING_NOTES_PER_SHEET {
        warnings.push_with(|| {
            ImportWarning::new(
                ImportWarningKind::IgnoredSection,
                &sheet_loc,
                format!("reading the first {MAX_FLOATING_NOTES_PER_SHEET} of {} analysis floating notes", discovered.len()),
            )
        });
    }
    for (uid, path) in discovered.into_iter().take(MAX_FLOATING_NOTES_PER_SHEET) {
        if !seen.insert(uid.clone()) {
            continue;
        }
        let Some(payload) = zip_index.read_entry(&path)? else {
            continue;
        };
        if let Some(note) = parse_floating_note_json(&uid, &path, &payload, warnings)? {
            notes.push(note);
        }
    }
    Ok(notes)
}

/// Parse a `.prism` horizontal cell alignment token into [`CellHorizontalAlignment`].
#[must_use]
pub(crate) fn parse_cell_alignment_value(raw: &str) -> Option<CellHorizontalAlignment> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "auto" | "automatic" | "general" | "default" => Some(CellHorizontalAlignment::Auto),
        "left" | "align_left" | "alignleft" | "start" => Some(CellHorizontalAlignment::Left),
        "center" | "centre" | "centered" | "align_center" | "aligncenter" | "middle" => Some(CellHorizontalAlignment::Center),
        "right" | "align_right" | "alignright" | "end" => Some(CellHorizontalAlignment::Right),
        "decimal" | "decimal_point" | "decimalpoint" | "align_decimal" | "aligndecimal" => Some(CellHorizontalAlignment::Decimal),
        _ => None,
    }
}

/// Extract a non-empty string representation of `dateTimeConversion.zeroDate` (accepts string,
/// finite number, or polymorphic rich-text object).
#[must_use]
pub(crate) fn parse_zero_date_value(obj: &serde_json::Map<String, Value>) -> Option<String> {
    let zd = obj.get("dateTimeConversion")?.get("zeroDate")?;
    if let Some(s) = zd.as_str() {
        let trimmed = s.trim();
        return (!trimmed.is_empty()).then(|| trimmed.to_owned());
    }
    if let Some(n) = zd.as_f64()
        && n.is_finite()
    {
        return Some(n.to_string());
    }
    if let Some(inner) = zd.as_object() {
        for key in ["string", "value", "date", "iso"] {
            if let Some(s) = inner.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()) {
                return Some(s.to_owned());
            }
        }
    }
    None
}

/// Target slot parsed from a sheet-level `cellAlignments` entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RawSheetAlignTarget {
    RowTitles,
    X { subcol: usize },
    Data { col: usize, subcol: usize },
    AllData,
}

/// Sheet/table-level `cellAlignments` entry parsed with DoS bounds.
#[derive(Debug, Clone)]
pub(crate) struct RawSheetAlignment {
    pub target: RawSheetAlignTarget,
    pub rows: RowIndexSet,
    pub alignment: CellHorizontalAlignment,
}

/// Parse one replicate descriptor from `data/sets/<uid>.json`, capturing exclusions, censoring,
/// text overrides, `SCI_NOTATION`, `SECTION_TITLE`, and `cellAlignments` under a shared range budget.
pub(crate) fn parse_external_replicate(
    val: &Value,
    remaining_attr_ranges: &mut usize,
    strict_budget: bool,
    is_variable: bool,
) -> Result<Option<ExternalReplicate>, FormatError> {
    let Some(obj) = val.as_object() else {
        return Ok(None);
    };
    let value_type = obj.get("valueType").and_then(Value::as_str).map(str::to_owned);
    let decimals_length = obj.get("decimalsLength").and_then(Value::as_u64).and_then(|d| u8::try_from(d).ok()).filter(|&d| d <= 15);
    let start_value = obj.get("startValue").and_then(Value::as_f64).filter(|v| v.is_finite());
    let interval = obj.get("interval").and_then(Value::as_f64).filter(|v| v.is_finite());

    let common_attrs = obj.get("commonAttributes").and_then(Value::as_array);
    let numeric_by_default = is_variable && common_attrs.is_some_and(|attrs| has_cell_attribute(attrs, "NUMERIC"));
    let common_sci_notation = common_attrs.is_some_and(|attrs| has_cell_attribute(attrs, "SCI_NOTATION"));
    let common_section_title = common_attrs.is_some_and(|attrs| has_cell_attribute(attrs, "SECTION_TITLE"));

    let mut numeric_override_events: Vec<(usize, bool, usize, bool)> = Vec::new();
    let mut excluded_intervals: Vec<(usize, usize)> = Vec::new();
    let mut censored_intervals: Vec<(usize, usize)> = Vec::new();
    let mut sci_intervals: Vec<(usize, usize)> = Vec::new();
    let mut section_title_intervals: Vec<(usize, usize)> = Vec::new();

    if let Some(cell_attrs) = obj.get("cellAttributes").and_then(Value::as_array) {
        for (order, entry) in cell_attrs.iter().enumerate() {
            let Some(eobj) = entry.as_object() else {
                continue;
            };
            let Some(rows_str) = eobj.get("rows").and_then(Value::as_str) else {
                continue;
            };
            let Some(attrs) = eobj.get("attributes").and_then(Value::as_array) else {
                continue;
            };
            let is_excluded = has_cell_attribute(attrs, "EXCLUDED");
            let is_censored = has_cell_attribute(attrs, "CENSORED");
            let has_numeric = has_cell_attribute(attrs, "NUMERIC");
            let is_sci = has_cell_attribute(attrs, "SCI_NOTATION");
            let is_section_title = has_cell_attribute(attrs, "SECTION_TITLE");
            if is_excluded || is_censored || numeric_by_default || is_sci || is_section_title {
                let parsed = parse_bounded_index_intervals(rows_str, MAX_ROWS, remaining_attr_ranges, strict_budget)?;
                if is_excluded {
                    excluded_intervals.extend_from_slice(&parsed);
                }
                if is_censored {
                    censored_intervals.extend_from_slice(&parsed);
                }
                if numeric_by_default {
                    for &(start, end) in &parsed {
                        numeric_override_events.push((start, true, order, has_numeric));
                        numeric_override_events.push((end.saturating_add(1), false, order, has_numeric));
                    }
                }
                if is_sci {
                    sci_intervals.extend_from_slice(&parsed);
                }
                if is_section_title {
                    section_title_intervals.extend(parsed);
                }
            }
        }
    }

    let text_rows = resolve_last_write_wins_text_rows(numeric_override_events);

    let cell_alignments = parse_replicate_cell_alignments(obj.get("cellAlignments"), remaining_attr_ranges, strict_budget)?;

    Ok(Some(ExternalReplicate {
        value_type,
        decimals_length,
        start_value,
        interval,
        excluded_rows: RowIndexSet::from_ranges(excluded_intervals),
        censored_rows: RowIndexSet::from_ranges(censored_intervals),
        text_rows,
        common_sci_notation,
        common_section_title,
        sci_notation_rows: RowIndexSet::from_ranges(sci_intervals),
        section_title_rows: RowIndexSet::from_ranges(section_title_intervals),
        cell_alignments,
    }))
}

fn has_cell_attribute(attrs: &[Value], name: &str) -> bool {
    attrs.iter().any(|attribute| attribute.as_str().is_some_and(|value| value.eq_ignore_ascii_case(name)))
}

/// Resolve per-row text overrides for a `VariableDataSet` numeric-default replicate in `O(R log R)`
/// time using entry-order last-write-wins: rows whose latest active `cellAttributes` entry lacks
/// `"NUMERIC"` are marked as text overrides.
fn resolve_last_write_wins_text_rows(mut events: Vec<(usize, bool, usize, bool)>) -> RowIndexSet {
    if events.is_empty() {
        return RowIndexSet::default();
    }
    events.sort_unstable_by_key(|&(pos, is_start, order, _)| (pos, is_start, order));
    let mut active: BTreeMap<usize, (bool, usize)> = BTreeMap::new();
    let mut text_intervals: Vec<(usize, usize)> = Vec::new();
    let mut prev_pos = 0_usize;
    let mut idx = 0_usize;
    while let Some(&(pos, _, _, _)) = events.get(idx) {
        if prev_pos < pos && active.last_key_value().is_some_and(|(_, &(is_num, _))| !is_num) {
            text_intervals.push((prev_pos, pos - 1));
        }
        while let Some(&(ev_pos, is_start, order, is_num)) = events.get(idx) {
            if ev_pos != pos {
                break;
            }
            if is_start {
                let entry = active.entry(order).or_insert((is_num, 0));
                entry.0 = is_num;
                entry.1 = entry.1.saturating_add(1);
            } else if let Some(entry) = active.get_mut(&order) {
                entry.1 = entry.1.saturating_sub(1);
                if entry.1 == 0 {
                    active.remove(&order);
                }
            }
            idx += 1;
        }
        prev_pos = pos;
    }
    RowIndexSet::from_ranges(text_intervals)
}

fn consume_alignment_range(remaining_attr_ranges: &mut usize, strict_budget: bool, span: (usize, usize)) -> Result<Vec<(usize, usize)>, FormatError> {
    if *remaining_attr_ranges == 0 {
        if strict_budget {
            return Err(FormatError::ZipBomb { reason: String::from("`.prism` cellAlignments range entry count exceeds limit") });
        }
        return Ok(Vec::new());
    }
    *remaining_attr_ranges -= 1;
    Ok(vec![span])
}

fn parse_row_spec_or_wildcard(
    val: Option<&Value>,
    remaining_attr_ranges: &mut usize,
    strict_budget: bool,
) -> Result<Vec<(usize, usize)>, FormatError> {
    match val {
        None => consume_alignment_range(remaining_attr_ranges, strict_budget, (0, MAX_ROWS.saturating_sub(1))),
        Some(Value::String(s)) => {
            let trimmed = s.trim();
            if trimmed == "*" || trimmed.eq_ignore_ascii_case("all") {
                consume_alignment_range(remaining_attr_ranges, strict_budget, (0, MAX_ROWS.saturating_sub(1)))
            } else {
                parse_bounded_index_intervals(trimmed, MAX_ROWS, remaining_attr_ranges, strict_budget)
            }
        }
        Some(Value::Number(n)) => {
            if let Some(row) = n.as_u64().and_then(|u| usize::try_from(u).ok())
                && row < MAX_ROWS
            {
                consume_alignment_range(remaining_attr_ranges, strict_budget, (row, row))
            } else {
                Ok(Vec::new())
            }
        }
        _ => Ok(Vec::new()),
    }
}

fn extract_alignment_from_obj(obj: &serde_json::Map<String, Value>) -> Option<CellHorizontalAlignment> {
    for key in ["alignment", "horizontalAlignment", "align", "value"] {
        if let Some(s) = obj.get(key).and_then(Value::as_str)
            && let Some(align) = parse_cell_alignment_value(s)
        {
            return Some(align);
        }
    }
    None
}

/// Parse replicate-level `cellAlignments` in array or object-map form under the shared range budget.
pub(crate) fn parse_replicate_cell_alignments(
    val: Option<&Value>,
    remaining_attr_ranges: &mut usize,
    strict_budget: bool,
) -> Result<Vec<(CellHorizontalAlignment, RowIndexSet)>, FormatError> {
    let Some(val) = val else {
        return Ok(Vec::new());
    };
    let mut by_align: BTreeMap<CellHorizontalAlignment, Vec<(usize, usize)>> = BTreeMap::new();
    match val {
        Value::Array(arr) => {
            for entry in arr {
                let Some(eobj) = entry.as_object() else {
                    continue;
                };
                let Some(align) = extract_alignment_from_obj(eobj) else {
                    continue;
                };
                let rows_val = eobj.get("rows").or_else(|| eobj.get("row"));
                let spans = parse_row_spec_or_wildcard(rows_val, remaining_attr_ranges, strict_budget)?;
                if !spans.is_empty() {
                    by_align.entry(align).or_default().extend(spans);
                }
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                if let Some(align) = parse_cell_alignment_value(k) {
                    let spans = parse_row_spec_or_wildcard(Some(v), remaining_attr_ranges, strict_budget)?;
                    if !spans.is_empty() {
                        by_align.entry(align).or_default().extend(spans);
                    }
                } else if let Some(s) = v.as_str()
                    && let Some(align) = parse_cell_alignment_value(s)
                {
                    let spans = parse_row_spec_or_wildcard(Some(&Value::String(k.clone())), remaining_attr_ranges, strict_budget)?;
                    if !spans.is_empty() {
                        by_align.entry(align).or_default().extend(spans);
                    }
                }
            }
        }
        Value::String(s) => {
            if let Some(align) = parse_cell_alignment_value(s) {
                let spans = parse_row_spec_or_wildcard(None, remaining_attr_ranges, strict_budget)?;
                if !spans.is_empty() {
                    by_align.entry(align).or_default().extend(spans);
                }
            }
        }
        _ => {}
    }
    Ok(by_align.into_iter().map(|(align, spans)| (align, RowIndexSet::from_ranges(spans))).collect())
}

fn parse_sheet_align_target(obj: &serde_json::Map<String, Value>) -> Option<RawSheetAlignTarget> {
    let subcol = obj
        .get("replicate")
        .or_else(|| obj.get("subcolumn"))
        .or_else(|| obj.get("subColumn"))
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0);
    if subcol >= MAX_SUBCOLUMNS {
        return None;
    }
    if let Some(target_str) = obj.get("target").or_else(|| obj.get("kind")).and_then(Value::as_str) {
        let lower = target_str.trim().to_ascii_lowercase();
        if lower == "rowtitles" || lower == "row_titles" {
            return Some(RawSheetAlignTarget::RowTitles);
        }
        if lower == "x" {
            return Some(RawSheetAlignTarget::X { subcol });
        }
    }
    if let Some(col_val) = obj.get("column").or_else(|| obj.get("col")).or_else(|| obj.get("dataSet")) {
        if let Some(s) = col_val.as_str() {
            let lower = s.trim().to_ascii_lowercase();
            if lower == "rowtitles" || lower == "row_titles" {
                return Some(RawSheetAlignTarget::RowTitles);
            }
            if lower == "x" {
                return Some(RawSheetAlignTarget::X { subcol });
            }
            if let Ok(col) = lower.parse::<usize>() {
                return (col < MAX_DATA_SETS).then_some(RawSheetAlignTarget::Data { col, subcol });
            }
            return None;
        }
        if let Some(col) = col_val.as_u64().and_then(|n| usize::try_from(n).ok()) {
            return (col < MAX_DATA_SETS).then_some(RawSheetAlignTarget::Data { col, subcol });
        }
        return None;
    }
    Some(RawSheetAlignTarget::AllData)
}

/// Parse sheet- or table-level `cellAlignments` from `data/sheets/<uid>/sheet.json` under the
/// shared range budget.
pub(crate) fn parse_sheet_cell_alignments(
    sheet_val: &Value,
    remaining_attr_ranges: &mut usize,
    strict_budget: bool,
) -> Result<Vec<RawSheetAlignment>, FormatError> {
    let mut out = Vec::new();
    let sources = [sheet_val.get("cellAlignments"), sheet_val.get("table").and_then(|t| t.get("cellAlignments"))];
    for source in sources.into_iter().flatten() {
        match source {
            Value::Array(arr) => {
                for entry in arr {
                    let Some(eobj) = entry.as_object() else {
                        continue;
                    };
                    let Some(align) = extract_alignment_from_obj(eobj) else {
                        continue;
                    };
                    let Some(target) = parse_sheet_align_target(eobj) else {
                        continue;
                    };
                    let rows_val = eobj.get("rows").or_else(|| eobj.get("row"));
                    let spans = parse_row_spec_or_wildcard(rows_val, remaining_attr_ranges, strict_budget)?;
                    if !spans.is_empty() {
                        out.push(RawSheetAlignment { target, rows: RowIndexSet::from_ranges(spans), alignment: align });
                    }
                }
            }
            Value::Object(map) => {
                for (key, val) in map {
                    let key_lower = key.trim().to_ascii_lowercase();
                    if let Some(align) = parse_cell_alignment_value(&key_lower) {
                        let spans = parse_row_spec_or_wildcard(Some(val), remaining_attr_ranges, strict_budget)?;
                        if !spans.is_empty() {
                            out.push(RawSheetAlignment {
                                target: RawSheetAlignTarget::AllData,
                                rows: RowIndexSet::from_ranges(spans),
                                alignment: align,
                            });
                        }
                        continue;
                    }
                    let target = if key_lower == "rowtitles" || key_lower == "row_titles" {
                        Some(RawSheetAlignTarget::RowTitles)
                    } else if key_lower == "x" {
                        Some(RawSheetAlignTarget::X { subcol: 0 })
                    } else if let Ok(col) = key_lower.parse::<usize>() {
                        (col < MAX_DATA_SETS).then_some(RawSheetAlignTarget::Data { col, subcol: 0 })
                    } else {
                        None
                    };
                    let Some(target) = target else {
                        continue;
                    };
                    for (align, rows) in parse_replicate_cell_alignments(Some(val), remaining_attr_ranges, strict_budget)? {
                        if !rows.is_empty() {
                            out.push(RawSheetAlignment { target, rows, alignment: align });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn omitted_rows_cell_alignments_charge_range_budget_and_fail_strict() {
        let rep = json!([
            { "alignment": "center" },
            { "alignment": "left" },
            { "alignment": "right" }
        ]);
        let mut remaining = 2;
        let err = parse_replicate_cell_alignments(Some(&rep), &mut remaining, true).unwrap_err();
        assert!(matches!(err, FormatError::ZipBomb { .. }));
        assert_eq!(remaining, 0);

        let sheet = json!({
            "cellAlignments": [
                { "column": 0, "alignment": "center" },
                { "column": 0, "alignment": "left" }
            ]
        });
        let mut sheet_remaining = 1;
        let sheet_err = parse_sheet_cell_alignments(&sheet, &mut sheet_remaining, true).unwrap_err();
        assert!(matches!(sheet_err, FormatError::ZipBomb { .. }));
        assert_eq!(sheet_remaining, 0);

        // Non-strict mode stops gracefully instead of failing when budget hits zero.
        let mut non_strict = 1;
        let partial = parse_replicate_cell_alignments(Some(&rep), &mut non_strict, false).unwrap();
        assert_eq!(partial.len(), 1);
        assert_eq!(non_strict, 0);
    }

    #[test]
    fn variable_numeric_default_excludes_rows_explicitly_marked_numeric_in_another_entry() {
        let rep_json = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "1,3", "attributes": ["EXCLUDED"] },
                { "rows": "0~1,3~4", "attributes": ["NUMERIC"] },
                { "rows": "2", "attributes": ["BOLD"] }
            ]
        });
        let mut remaining = 64;
        let rep = parse_external_replicate(&rep_json, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep.excluded_rows.ranges(), &[(1, 1), (3, 3)]);
        assert_eq!(rep.text_rows.ranges(), &[(2, 2)]);
        // Disjoint non-NUMERIC entries (CurveBook exporter convention) stay text.
        let disjoint = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "0~1", "attributes": [] },
                { "rows": "2", "attributes": ["EXCLUDED"] },
                { "rows": "3", "attributes": ["NUMERIC", "EXCLUDED"] }
            ]
        });
        let rep_d = parse_external_replicate(&disjoint, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep_d.text_rows.ranges(), &[(0, 2)]);
        assert_eq!(rep_d.excluded_rows.ranges(), &[(2, 3)]);
        // Later empty-attribute override beats an earlier NUMERIC span (F15 regression).
        let later_text = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "0~4", "attributes": ["NUMERIC"] },
                { "rows": "2", "attributes": [] }
            ]
        });
        let rep_l = parse_external_replicate(&later_text, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep_l.text_rows.ranges(), &[(2, 2)]);
    }

    #[test]
    fn overlapping_comma_separated_spans_in_same_cell_attributes_entry_preserve_outer_override() {
        let mut remaining = 64;
        // Overlapping non-NUMERIC spans in a single entry must keep rows 0..=4 as text.
        let text_overlap = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "0~4, 2", "attributes": [] }
            ]
        });
        let rep_text = parse_external_replicate(&text_overlap, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep_text.text_rows.ranges(), &[(0, 4)]);

        // Reverse: later overlapping NUMERIC entry must override all of rows 0..=4 back to numeric.
        let numeric_overlap = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "0~4", "attributes": [] },
                { "rows": "0~4, 2", "attributes": ["NUMERIC"] }
            ]
        });
        let rep_num = parse_external_replicate(&numeric_overlap, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep_num.text_rows.ranges(), &[]);

        // Triple overlap / exact duplicate span in same entry.
        let duplicate_span = json!({
            "valueType": "real",
            "commonAttributes": ["NUMERIC"],
            "cellAttributes": [
                { "rows": "0~6, 2~4, 2", "attributes": [] },
                { "rows": "3, 3", "attributes": ["NUMERIC"] }
            ]
        });
        let rep_dup = parse_external_replicate(&duplicate_span, &mut remaining, true, true).unwrap().unwrap();
        assert_eq!(rep_dup.text_rows.ranges(), &[(0, 2), (4, 6)]);
    }
}
