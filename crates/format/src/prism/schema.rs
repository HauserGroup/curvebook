//! External ID-indexed `.prism` JSON models, whole-segment archive path resolution,
//! polymorphic rich-text conversion, strict ISO-8601 dates, and color parsing.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use std::sync::Arc;

use curvebook_doc::MAX_ROWS;
use curvebook_palette::Rgba8;

use crate::error::FormatError;
use crate::richtext::{escape_inline_markup_text, escape_literal_curvebook_tags, parse_color_with_palette, parse_iso8601_calendar_date};
use crate::zip::ZipIndex;

/// Maximum cumulative `(start, end)` row-index intervals accepted from `cellAttributes` within a
/// single `.prism` dataset JSON when parsed standalone via [`ExternalDataSetJson::from_json`].
const MAX_DATASET_CELL_ATTR_RANGES: usize = 65_536;

/// Maximum cumulative `(start, end)` row-index intervals accepted across all `.prism` datasets in
/// a single archive import via [`ExternalDataSetJson::from_json_bounded`].
pub(crate) const MAX_ARCHIVE_CELL_ATTR_RANGES: usize = 262_144;

/// Maximum formatting runs processed per `.prism` rich-text value so adversarial JSON cannot force
/// excessive work.
const MAX_RICH_TEXT_FORMATTING_RUNS: usize = 65_536;

/// Maximum raw UTF-8 byte length eligible for per-character rich-text markup reconstruction.
const MAX_RICH_TEXT_STYLING_BYTES: usize = 262_144;

/// Compact set of 0-based row indices stored as sorted, disjoint, inclusive `(start, end)`
/// intervals clamped to `0..MAX_ROWS`.
///
/// Represents huge contiguous ranges (such as `"0~999999"` across 512 replicates) in `O(1)` memory
/// rather than materializing millions of `BTreeSet` entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RowIndexSet {
    ranges: Vec<(usize, usize)>,
}

impl RowIndexSet {
    /// Construct a normalized [`RowIndexSet`] from arbitrary inclusive `(start, end)` intervals.
    #[must_use]
    pub fn from_ranges(mut ranges: Vec<(usize, usize)>) -> Self {
        if ranges.is_empty() {
            return Self { ranges };
        }
        ranges.sort_unstable();
        let mut merged: Vec<(usize, usize)> = Vec::with_capacity(ranges.len());
        for (start, end) in ranges {
            if let Some(last) = merged.last_mut()
                && start <= last.1.saturating_add(1)
            {
                last.1 = last.1.max(end);
                continue;
            }
            merged.push((start, end));
        }
        Self { ranges: merged }
    }

    /// Return `true` when no row indices are present.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ranges.is_empty()
    }

    /// Return `true` when `row` is contained in any interval (`O(log R)` binary search).
    #[must_use]
    pub fn contains(&self, row: &usize) -> bool {
        let target = *row;
        let idx = self.ranges.partition_point(|&(start, _)| start <= target);
        if idx == 0 {
            return false;
        }
        self.ranges.get(idx - 1).is_some_and(|&(start, end)| target >= start && target <= end)
    }

    /// Iterate over all contained row indices strictly below `exclusive_end` in ascending order.
    pub fn iter_up_to(&self, exclusive_end: usize) -> impl Iterator<Item = usize> + '_ {
        self.ranges.iter().take_while(move |&&(start, _)| start < exclusive_end).flat_map(move |&(start, end)| {
            let capped = end.min(exclusive_end.saturating_sub(1));
            start..=capped
        })
    }
}

/// Routing dialect detected from `document.json` inside a `.prism` archive.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExternalDocumentDialect {
    /// CurveBook-native embedded `document.json` carrying `data_sheets`.
    NativeEmbedded,
    /// External ID-indexed `.prism` carrying `sheets.{data,analyses,...}` and/or `sheetAttributesMap`.
    ExternalIndexed,
    /// Legacy generic manifest / plain CSV container without an external index.
    GenericManifestOrCsv,
}

/// Outcome of resolving an external sheet, table, or dataset UID against archive paths.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum IdLookup {
    /// Exactly one archive path matched the UID on a whole path segment or file stem.
    Found(String),
    /// Zero archive paths matched the UID.
    Missing,
    /// Multiple distinct archive paths matched the UID; callers must skip rather than guess.
    Ambiguous(Vec<String>),
}

/// Whole-segment and whole-stem archive path index built from [`ZipIndex::entry_names`] without
/// decompressing any payloads.
#[derive(Debug, Default)]
pub struct ArchiveIdIndex {
    paths: Vec<String>,
    by_segment: BTreeMap<String, Vec<usize>>,
    by_stem: BTreeMap<String, Vec<usize>>,
}

impl ArchiveIdIndex {
    /// Index all non-`__MACOSX/` normalized entry paths from `zip_index`.
    #[must_use]
    pub fn from_zip_index(zip_index: &ZipIndex<'_>) -> Self {
        let mut paths = Vec::new();
        let mut by_segment: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        let mut by_stem: BTreeMap<String, Vec<usize>> = BTreeMap::new();

        for raw_path in zip_index.entry_names() {
            if raw_path.starts_with("__MACOSX/") {
                continue;
            }
            let idx = paths.len();
            paths.push(raw_path.to_owned());

            let mut segs_seen = BTreeSet::new();
            for seg in raw_path.split('/') {
                if !seg.is_empty() && segs_seen.insert(seg) {
                    by_segment.entry(seg.to_owned()).or_default().push(idx);
                }
            }
            if let Some(base) = raw_path.rsplit('/').next() {
                let stem = base.rsplit_once('.').map_or(base, |(s, _)| s);
                if !stem.is_empty() {
                    by_stem.entry(stem.to_owned()).or_default().push(idx);
                }
            }
        }
        Self { paths, by_segment, by_stem }
    }

    fn resolve_from_indices(&self, indices: &[usize], predicate: impl Fn(&str) -> bool) -> IdLookup {
        let mut matches = Vec::new();
        for &idx in indices {
            if let Some(p) = self.paths.get(idx)
                && predicate(p)
            {
                matches.push(p.clone());
            }
        }
        match matches.len() {
            0 => IdLookup::Missing,
            1 => IdLookup::Found(matches.into_iter().next().unwrap_or_default()),
            _ => IdLookup::Ambiguous(matches),
        }
    }

    /// Resolve a data sheet's `sheet.json` matching `sheet_uid` as a whole path segment.
    #[must_use]
    pub fn find_data_sheet_json(&self, sheet_uid: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(sheet_uid) else {
            return IdLookup::Missing;
        };
        let preferred =
            self.resolve_from_indices(indices, |p| has_basename_ci(p, "sheet.json") && has_segment_ci(p, "data") && has_segment_ci(p, "sheets"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| {
            has_basename_ci(p, "sheet.json")
                && !has_segment_ci(p, "analyses")
                && !has_segment_ci(p, "graphs")
                && !has_segment_ci(p, "info")
                && !has_segment_ci(p, "layouts")
        })
    }

    /// Resolve a table's headerless `data.csv` matching `table_uid` as a whole path segment.
    #[must_use]
    pub fn find_table_csv(&self, table_uid: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(table_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_basename_ci(p, "data.csv") && has_segment_ci(p, "tables"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_basename_ci(p, "data.csv"))
    }

    /// Resolve a table's `content.json` matching `table_uid` as a whole path segment.
    #[must_use]
    pub fn find_table_content_json(&self, table_uid: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(table_uid) else {
            return IdLookup::Missing;
        };
        self.resolve_from_indices(indices, |p| has_basename_ci(p, "content.json"))
    }

    /// Resolve a dataset JSON (`data/sets/<set_uid>.json`) matching `set_uid` as an exact file stem.
    #[must_use]
    pub fn find_dataset_json(&self, set_uid: &str) -> IdLookup {
        let Some(indices) = self.by_stem.get(set_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, "sets"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json"))
    }

    /// Resolve an info sheet's `sheet.json` matching `info_uid` as a whole path segment.
    #[must_use]
    pub fn find_info_sheet_json(&self, info_uid: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(info_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_basename_ci(p, "sheet.json") && has_segment_ci(p, "info"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_basename_ci(p, "sheet.json"))
    }

    /// Resolve a named file (`sheet.json`, `parameters.json`, `results.json`, `constants.json`)
    /// inside an analysis directory matching `analysis_uid` as a whole path segment.
    #[must_use]
    pub fn find_analysis_entry(&self, analysis_uid: &str, filename: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(analysis_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_basename_ci(p, filename) && has_segment_ci(p, "analyses"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_basename_ci(p, filename))
    }

    /// Resolve an analysis result-sheet JSON (`analyses/<aUid>/result_sheets/<rsUid>.json`)
    /// matching `rs_uid` as an exact file stem.
    #[must_use]
    pub fn find_analysis_result_sheet_json(&self, analysis_uid: &str, rs_uid: &str) -> IdLookup {
        let Some(indices) = self.by_stem.get(rs_uid) else {
            return IdLookup::Missing;
        };
        let scoped =
            self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, analysis_uid) && has_segment_ci(p, "result_sheets"));
        if !matches!(scoped, IdLookup::Missing) {
            return scoped;
        }
        let by_analysis = self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, analysis_uid));
        if !matches!(by_analysis, IdLookup::Missing) {
            return by_analysis;
        }
        self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, "result_sheets"))
    }

    /// Resolve an entry (`sheet.json`, `preview.png`, `data.bin`) under `graphs/<graph_uid>/`.
    #[must_use]
    pub fn find_graph_entry(&self, graph_uid: &str, filename: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(graph_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_basename_ci(p, filename) && has_segment_ci(p, "graphs"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_basename_ci(p, filename))
    }

    /// Resolve a graph floating-note JSON (`graphs/<graph_uid>/floating_notes/<note_uid>.json`)
    /// matching `note_uid` as an exact file stem scoped to `graph_uid`.
    #[must_use]
    pub fn find_graph_floating_note_json(&self, graph_uid: &str, note_uid: &str) -> IdLookup {
        let Some(indices) = self.by_stem.get(note_uid) else {
            return IdLookup::Missing;
        };
        let scoped = self.resolve_from_indices(indices, |p| {
            has_ext_ci(p, ".json") && has_segment_ci(p, "graphs") && has_segment_ci(p, graph_uid) && has_segment_ci(p, "floating_notes")
        });
        if !matches!(scoped, IdLookup::Missing) {
            return scoped;
        }
        self.resolve_from_indices(indices, |p| has_ext_ci(p, ".json") && has_segment_ci(p, "graphs") && has_segment_ci(p, graph_uid))
    }

    /// Resolve a floating-note JSON in the same data-sheet directory as `sheet_path`.
    pub(crate) fn find_data_floating_note_json(&self, sheet_path: &str, note_uid: &str) -> IdLookup {
        let Some((sheet_dir, _)) = sheet_path.rsplit_once('/') else {
            return IdLookup::Missing;
        };
        let Some(indices) = self.by_stem.get(note_uid) else {
            return IdLookup::Missing;
        };
        self.resolve_from_indices(indices, |path| {
            path.strip_prefix(sheet_dir)
                .and_then(|suffix| suffix.strip_prefix('/'))
                .and_then(|suffix| suffix.split_once('/'))
                .is_some_and(|(folder, file)| folder.eq_ignore_ascii_case("floating_notes") && !file.contains('/') && has_ext_ci(file, ".json"))
        })
    }

    /// Resolve an entry (`sheet.json`, `preview.png`, `data.bin`) under `layouts/<layout_uid>/`.
    #[must_use]
    pub fn find_layout_entry(&self, layout_uid: &str, filename: &str) -> IdLookup {
        let Some(indices) = self.by_segment.get(layout_uid) else {
            return IdLookup::Missing;
        };
        let preferred = self.resolve_from_indices(indices, |p| has_basename_ci(p, filename) && has_segment_ci(p, "layouts"));
        if !matches!(preferred, IdLookup::Missing) {
            return preferred;
        }
        self.resolve_from_indices(indices, |p| has_basename_ci(p, filename))
    }

    /// Resolve a media asset matching `media_uid` as an exact file stem under `media/`.
    #[must_use]
    pub fn find_media_entry(&self, media_uid: &str, preferred_ext: Option<&str>) -> IdLookup {
        let Some(indices) = self.by_stem.get(media_uid) else {
            return IdLookup::Missing;
        };
        if let Some(ext) = preferred_ext {
            let dot_ext = format!(".{}", ext.trim_start_matches('.'));
            let exact = self.resolve_from_indices(indices, |p| has_ext_ci(p, &dot_ext) && has_segment_ci(p, "media"));
            if !matches!(exact, IdLookup::Missing) {
                return exact;
            }
            let any_dir = self.resolve_from_indices(indices, |p| has_ext_ci(p, &dot_ext));
            if !matches!(any_dir, IdLookup::Missing) {
                return any_dir;
            }
        }
        self.resolve_from_indices(indices, |p| has_segment_ci(p, "media"))
    }
}

/// Return `true` when `val` matches the external ID-indexed `document.json` shape (`sheets` object
/// with folder arrays or `sheetAttributesMap`).
#[must_use]
pub fn is_external_indexed_document(val: &serde_json::Value) -> bool {
    let Some(obj) = val.as_object() else {
        return false;
    };
    if obj.contains_key("sheetAttributesMap") {
        return true;
    }
    obj.get("sheets").and_then(serde_json::Value::as_object).is_some_and(|sheets| {
        ["data", "analyses", "graphs", "info", "layouts"].iter().any(|k| sheets.get(*k).is_some_and(serde_json::Value::is_array))
    })
}

/// Return `true` when malformed `document.json` bytes or archive paths indicate an external
/// ID-indexed `.prism` archive (which must fail with a typed JSON error rather than falling back
/// to generic CSV import).
#[must_use]
pub fn looks_like_external_indexed_document_bytes(doc_bytes: &[u8], zip_index: &ZipIndex<'_>) -> bool {
    if bytes_contain_subslice(doc_bytes, b"\"sheetAttributesMap\"") {
        return true;
    }
    if bytes_contain_subslice(doc_bytes, b"\"sheets\"")
        && (bytes_contain_subslice(doc_bytes, b"\"data\"") || bytes_contain_subslice(doc_bytes, b"\"analyses\""))
    {
        return true;
    }
    zip_index.entry_names().any(|path| {
        !path.starts_with("__MACOSX/") && has_basename_ci(path, "sheet.json") && (has_segment_ci(path, "sheets") || has_segment_ci(path, "analyses"))
    })
}

fn bytes_contain_subslice(haystack: &[u8], needle: &[u8]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

pub(crate) fn has_basename_ci(path: &str, expected: &str) -> bool {
    path.rsplit('/').next().is_some_and(|name| name.eq_ignore_ascii_case(expected))
}

pub(crate) fn has_segment_ci(path: &str, segment: &str) -> bool {
    path.split('/').any(|s| s.eq_ignore_ascii_case(segment))
}

pub(crate) fn has_ext_ci(path: &str, ext_with_dot: &str) -> bool {
    path.len() >= ext_with_dot.len()
        && path.get(path.len().saturating_sub(ext_with_dot.len())..).is_some_and(|tail| tail.eq_ignore_ascii_case(ext_with_dot))
}

/// Maximum aggregate sheet references across `sheets.{data,info,analyses,graphs,layouts}`
/// in an external ID-indexed `.prism` `document.json` (4x `MAX_SHEETS_PER_PROJECT`).
pub const MAX_EXTERNAL_INDEX_SHEET_REFS: usize = 2_000;

/// Maximum entries permitted in `sheetAttributesMap` in an external `.prism` `document.json`.
pub const MAX_EXTERNAL_INDEX_SHEET_ATTRS: usize = MAX_EXTERNAL_INDEX_SHEET_REFS;

/// Parsed per-sheet attribute overrides from `document.json` `sheetAttributesMap`.
#[derive(Debug, Clone, Default)]
pub struct SheetAttrEntry {
    pub title: Option<String>,
    pub highlight_color: Option<Rgba8>,
    pub is_frozen: bool,
}

/// Parsed external ID-indexed `document.json`.
#[derive(Debug, Clone, Default)]
pub struct ExternalDocumentIndex {
    pub title: Option<String>,
    pub format_version: Option<String>,
    pub data_sheet_ids: Vec<String>,
    pub info_sheet_ids: Vec<String>,
    pub analysis_sheet_ids: Vec<String>,
    pub graph_sheet_ids: Vec<String>,
    pub layout_sheet_ids: Vec<String>,
    pub sheet_attrs: BTreeMap<String, SheetAttrEntry>,
    pub selected_sheet_uid: Option<String>,
}

impl ExternalDocumentIndex {
    /// Extract structured folder lists, sheet attributes, and selection state from `document.json`,
    /// rejecting indices whose aggregate sheet references exceed [`MAX_EXTERNAL_INDEX_SHEET_REFS`]
    /// or whose `sheetAttributesMap` exceeds [`MAX_EXTERNAL_INDEX_SHEET_ATTRS`] before cloning
    /// any IDs or populating maps.
    pub fn from_json_bounded(val: &serde_json::Value) -> Result<Self, crate::error::FormatError> {
        let Some(obj) = val.as_object() else {
            return Ok(Self::default());
        };
        if let Some(sheets) = obj.get("sheets").and_then(serde_json::Value::as_object) {
            let mut total_refs: usize = 0;
            for key in ["data", "info", "analyses", "graphs", "layouts"] {
                if let Some(arr) = sheets.get(key).and_then(serde_json::Value::as_array) {
                    total_refs = total_refs.saturating_add(arr.len());
                }
            }
            if total_refs > MAX_EXTERNAL_INDEX_SHEET_REFS {
                return Err(crate::error::FormatError::ZipBomb {
                    reason: format!(
                        "external `.prism` document index lists {total_refs} sheet references, exceeding limit {MAX_EXTERNAL_INDEX_SHEET_REFS}"
                    ),
                });
            }
        }
        if let Some(map) = obj.get("sheetAttributesMap").and_then(serde_json::Value::as_object)
            && map.len() > MAX_EXTERNAL_INDEX_SHEET_ATTRS
        {
            return Err(crate::error::FormatError::ZipBomb {
                reason: format!(
                    "external `.prism` document index lists {} `sheetAttributesMap` entries, exceeding limit {MAX_EXTERNAL_INDEX_SHEET_ATTRS}",
                    map.len()
                ),
            });
        }
        Ok(Self::from_json(val))
    }

    /// Extract structured folder lists, sheet attributes, and selection state from `document.json`.
    #[must_use]
    pub fn from_json(val: &serde_json::Value) -> Self {
        let Some(obj) = val.as_object() else {
            return Self::default();
        };
        let title = obj.get("title").and_then(serde_json::Value::as_str).map(str::to_owned);
        let format_version = obj.get("formatVersion").and_then(serde_json::Value::as_str).map(str::to_owned);

        let extract_id_list = |key: &str| -> Vec<String> {
            obj.get("sheets")
                .and_then(|s| s.get(key))
                .and_then(serde_json::Value::as_array)
                .map(|arr| arr.iter().filter_map(serde_json::Value::as_str).map(str::to_owned).collect())
                .unwrap_or_default()
        };

        let mut sheet_attrs = BTreeMap::new();
        if let Some(map) = obj.get("sheetAttributesMap").and_then(serde_json::Value::as_object) {
            for (uid, raw_entry) in map {
                if let Some(entry_obj) = raw_entry.as_object() {
                    let entry_title = entry_obj.get("title").and_then(serde_json::Value::as_str).map(str::to_owned);
                    let highlight_color = entry_obj.get("highlightColor").and_then(serde_json::Value::as_str).and_then(parse_archive_color);
                    let is_frozen = entry_obj.get("isFrozen").and_then(serde_json::Value::as_bool).unwrap_or(false);
                    sheet_attrs.insert(uid.clone(), SheetAttrEntry { title: entry_title, highlight_color, is_frozen });
                }
            }
        }

        let selected_sheet_uid = extract_selected_sheet_uid(obj);

        Self {
            title,
            format_version,
            data_sheet_ids: extract_id_list("data"),
            info_sheet_ids: extract_id_list("info"),
            analysis_sheet_ids: extract_id_list("analyses"),
            graph_sheet_ids: extract_id_list("graphs"),
            layout_sheet_ids: extract_id_list("layouts"),
            sheet_attrs,
            selected_sheet_uid,
        }
    }
}

fn extract_selected_sheet_uid(doc_obj: &serde_json::Map<String, serde_json::Value>) -> Option<String> {
    let ui = doc_obj.get("uiSettings")?.as_object()?;
    let current = ui.get("currentSheets")?;
    if let Some(arr) = current.as_array() {
        for item in arr {
            if let Some(uid) = item.as_str().filter(|s| !s.trim().is_empty()) {
                return Some(uid.to_owned());
            }
        }
    }
    if let Some(map) = current.as_object() {
        let current_type = ui.get("currentSheetType").and_then(serde_json::Value::as_str);
        if let Some(raw_key) = current_type {
            let mapped = match raw_key.to_ascii_lowercase().as_str() {
                "data" => Some("data"),
                "info" => Some("info"),
                "analysis" | "analyses" => Some("analysis"),
                "graph" | "graphs" => Some("graph"),
                "layout" | "layouts" => Some("layout"),
                _ => None,
            };
            for candidate in [Some(raw_key), mapped].into_iter().flatten() {
                if let Some(uid) = map.get(candidate).and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) {
                    return Some(uid.to_owned());
                }
            }
        }
        for key in ["data", "analysis", "analyses", "info", "graph", "graphs", "layout", "layouts"] {
            if let Some(uid) = map.get(key).and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) {
                return Some(uid.to_owned());
            }
        }
    }
    None
}

/// Parsed `data/sheets/<uid>/sheet.json` table descriptor.
#[derive(Debug, Clone, Default)]
pub struct ExternalTableJson {
    pub uid: Option<String>,
    pub class_name: Option<String>,
    pub format: Option<String>,
    pub data_format: Option<String>,
    pub x_data_set: Option<String>,
    pub x_data_set_format: Option<String>,
    pub row_titles_data_set: Option<String>,
    pub subcolumn_titles_data_set: Option<String>,
    pub replicates_count: Option<usize>,
    pub data_sets: Vec<String>,
}

/// Parsed `data/sheets/<uid>/sheet.json`.
#[derive(Debug, Clone, Default)]
pub struct ExternalDataSheetJson {
    pub uid: Option<String>,
    pub title: Option<String>,
    pub flags: Vec<String>,
    pub highlight_color: Option<Rgba8>,
    pub date_time_units: Option<String>,
    pub table: ExternalTableJson,
}

impl ExternalDataSheetJson {
    #[must_use]
    pub fn from_json(val: &serde_json::Value) -> Option<Self> {
        let obj = val.as_object()?;
        let uid = obj.get("uid").and_then(serde_json::Value::as_str).map(str::to_owned);
        let title = obj.get("title").map(|v| parse_rich_text_value(v).0).filter(|s| !s.trim().is_empty());
        let flags = obj
            .get("flags")
            .and_then(serde_json::Value::as_array)
            .map(|a| a.iter().filter_map(serde_json::Value::as_str).map(str::to_owned).collect())
            .unwrap_or_default();
        let highlight_color = obj.get("highlightColor").and_then(serde_json::Value::as_str).and_then(parse_archive_color);
        let date_time_units = obj.get("dateTimeConversion").and_then(|d| d.get("units")).and_then(serde_json::Value::as_str).map(str::to_owned);

        let table = if let Some(t) = obj.get("table").and_then(serde_json::Value::as_object) {
            ExternalTableJson {
                uid: t.get("uid").and_then(serde_json::Value::as_str).map(str::to_owned),
                class_name: t.get("@class").and_then(serde_json::Value::as_str).map(str::to_owned),
                format: t.get("format").and_then(serde_json::Value::as_str).map(str::to_owned),
                data_format: t.get("dataFormat").and_then(serde_json::Value::as_str).map(str::to_owned),
                x_data_set: t.get("xDataSet").and_then(serde_json::Value::as_str).map(str::to_owned),
                x_data_set_format: t.get("xDataSetFormat").and_then(serde_json::Value::as_str).map(str::to_owned),
                row_titles_data_set: t.get("rowTitlesDataSet").and_then(serde_json::Value::as_str).map(str::to_owned),
                subcolumn_titles_data_set: t.get("subcolumnTitlesDataSet").and_then(serde_json::Value::as_str).map(str::to_owned),
                replicates_count: t.get("replicatesCount").and_then(serde_json::Value::as_u64).and_then(|n| usize::try_from(n).ok()),
                data_sets: t
                    .get("dataSets")
                    .and_then(serde_json::Value::as_array)
                    .map(|a| a.iter().filter_map(serde_json::Value::as_str).map(str::to_owned).collect())
                    .unwrap_or_default(),
            }
        } else {
            ExternalTableJson::default()
        };

        Some(Self { uid, title, flags, highlight_color, date_time_units, table })
    }

    #[must_use]
    pub fn is_analysis_view(&self) -> bool {
        self.table.format.as_deref().is_some_and(|f| f.eq_ignore_ascii_case("view"))
            || self.flags.iter().any(|f| f.eq_ignore_ascii_case("ANALYSIS_VIEW"))
    }
}

/// Parsed per-replicate metadata from `data/sets/<uid>.json`.
#[derive(Debug, Clone, Default)]
pub struct ExternalReplicate {
    pub value_type: Option<String>,
    pub decimals_length: Option<u8>,
    pub start_value: Option<f64>,
    pub interval: Option<f64>,
    pub excluded_rows: RowIndexSet,
    pub censored_rows: RowIndexSet,
    pub text_rows: RowIndexSet,
}

/// Parsed `data/sets/<uid>.json` (`@class="DataSet"` or `"VariableDataSet"`).
#[derive(Debug, Clone, Default)]
pub struct ExternalDataSetJson {
    pub title_markup: Option<String>,
    pub title_plain: Option<String>,
    pub format: Option<String>,
    pub current_type: Option<String>,
    pub date_time_units: Option<String>,
    pub replicates: Vec<Arc<ExternalReplicate>>,
}

impl ExternalDataSetJson {
    #[must_use]
    pub fn from_json(val: &serde_json::Value) -> Option<Self> {
        let mut remaining = MAX_DATASET_CELL_ATTR_RANGES;
        Self::from_json_inner(val, &mut remaining, false).ok().flatten()
    }

    pub(crate) fn from_json_bounded(val: &serde_json::Value, remaining_attr_ranges: &mut usize) -> Result<Option<Self>, FormatError> {
        let mut local_remaining = (*remaining_attr_ranges).min(MAX_DATASET_CELL_ATTR_RANGES);
        let initial_local = local_remaining;
        let res = Self::from_json_inner(val, &mut local_remaining, true);
        let consumed = initial_local.saturating_sub(local_remaining);
        *remaining_attr_ranges = remaining_attr_ranges.saturating_sub(consumed);
        res
    }

    fn from_json_inner(val: &serde_json::Value, remaining_attr_ranges: &mut usize, strict_budget: bool) -> Result<Option<Self>, FormatError> {
        let Some(obj) = val.as_object() else {
            return Ok(None);
        };
        let (title_markup, title_plain) = match obj.get("title") {
            Some(tv) => {
                let (m, p) = parse_rich_text_value(tv);
                let m_opt = (!m.is_empty()).then_some(m);
                let p_opt = (!p.is_empty()).then_some(p);
                (m_opt, p_opt)
            }
            None => (None, None),
        };
        let format = obj.get("format").and_then(serde_json::Value::as_str).map(str::to_owned);
        let current_type = obj.get("currentType").and_then(serde_json::Value::as_str).map(str::to_owned);
        let date_time_units = obj.get("dateTimeConversion").and_then(|d| d.get("units")).and_then(serde_json::Value::as_str).map(str::to_owned);

        let is_variable = obj.get("@class").and_then(serde_json::Value::as_str).is_some_and(|name| name.eq_ignore_ascii_case("VariableDataSet"));
        let mut rep_by_idx: BTreeMap<usize, Arc<ExternalReplicate>> = BTreeMap::new();
        if let Some(arr) = obj.get("replicates").and_then(serde_json::Value::as_array) {
            for (idx, item) in arr.iter().take(curvebook_doc::MAX_SUBCOLUMNS).enumerate() {
                if let Some(rep) = parse_external_replicate(item, remaining_attr_ranges, strict_budget, is_variable)? {
                    rep_by_idx.insert(idx, Arc::new(rep));
                }
            }
        }
        if let Some(ranges) = obj.get("replicate ranges").and_then(serde_json::Value::as_array) {
            let mut range_tokens_remaining = curvebook_doc::MAX_SUBCOLUMNS.saturating_mul(4);
            for item in ranges {
                let Some(item_obj) = item.as_object() else {
                    continue;
                };
                let Some(range_str) = item_obj.get("range").and_then(serde_json::Value::as_str) else {
                    continue;
                };
                let Some(rep_val) = item_obj.get("replicate") else {
                    continue;
                };
                let subcol_spans = parse_bounded_index_intervals(range_str, curvebook_doc::MAX_SUBCOLUMNS, &mut range_tokens_remaining, false)?;
                if subcol_spans.is_empty() {
                    continue;
                }
                let Some(rep) = parse_external_replicate(rep_val, remaining_attr_ranges, strict_budget, is_variable)? else {
                    continue;
                };
                let shared_rep = Arc::new(rep);
                for (start, end) in subcol_spans {
                    for idx in start..=end {
                        rep_by_idx.insert(idx, Arc::clone(&shared_rep));
                    }
                }
            }
        }

        let replicates = if let Some((&max_idx, _)) = rep_by_idx.last_key_value() {
            let count = max_idx.saturating_add(1).min(curvebook_doc::MAX_SUBCOLUMNS);
            let default_rep = Arc::new(ExternalReplicate::default());
            (0..count).map(|i| rep_by_idx.remove(&i).unwrap_or_else(|| Arc::clone(&default_rep))).collect()
        } else {
            Vec::new()
        };

        Ok(Some(Self { title_markup, title_plain, format, current_type, date_time_units, replicates }))
    }
}

/// Convert an elapsed-time unit label (`"Milliseconds"`, `"Seconds"`, `"Minutes"`, `"Hours"`,
/// `"Days"`, `"Weeks"`, plus common abbreviations) into seconds per unit.
#[must_use]
pub(crate) fn elapsed_unit_seconds_factor(unit_label: &str) -> f64 {
    match unit_label.trim().to_ascii_lowercase().as_str() {
        "ms" | "msec" | "millisecond" | "milliseconds" => 0.001,
        "s" | "sec" | "secs" | "second" | "seconds" => 1.0,
        "m" | "min" | "mins" | "minute" | "minutes" => 60.0,
        "h" | "hr" | "hrs" | "hour" | "hours" => 3_600.0,
        "d" | "day" | "days" => 86_400.0,
        "wk" | "wks" | "week" | "weeks" => 604_800.0,
        _ => 3_600.0,
    }
}

/// Parse an external `.prism` `timeSpan` `hh:mm:ss(.fff)` string into a finite elapsed quantity
/// expressed in `unit_label`.
#[must_use]
pub(crate) fn parse_elapsed_hms_to_unit(raw: &str, unit_label: &str) -> Option<f64> {
    let trimmed = raw.trim();
    let (neg, body) = match trimmed.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, trimmed.strip_prefix('+').unwrap_or(trimmed)),
    };
    let mut parts = body.split(':');
    let h_str = parts.next()?;
    let m_str = parts.next()?;
    let s_str = parts.next()?;
    if parts.next().is_some() {
        return None;
    }
    let hours: u64 = h_str.parse().ok()?;
    let mins: u64 = m_str.parse().ok()?;
    let secs: f64 = s_str.parse().ok()?;
    if mins >= 60 || !secs.is_finite() || !(0.0..60.0).contains(&secs) {
        return None;
    }
    #[allow(clippy::cast_precision_loss)]
    let total_secs = (hours as f64) * 3_600.0 + (mins as f64) * 60.0 + secs;
    let signed = if neg { -total_secs } else { total_secs };
    let val = signed / elapsed_unit_seconds_factor(unit_label);
    val.is_finite().then_some(val)
}

fn parse_external_replicate(
    val: &serde_json::Value,
    remaining_attr_ranges: &mut usize,
    strict_budget: bool,
    is_variable: bool,
) -> Result<Option<ExternalReplicate>, FormatError> {
    let Some(obj) = val.as_object() else {
        return Ok(None);
    };
    let value_type = obj.get("valueType").and_then(serde_json::Value::as_str).map(str::to_owned);
    let decimals_length = obj.get("decimalsLength").and_then(serde_json::Value::as_u64).and_then(|d| u8::try_from(d).ok()).filter(|&d| d <= 15);
    let start_value = obj.get("startValue").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite());
    let interval = obj.get("interval").and_then(serde_json::Value::as_f64).filter(|v| v.is_finite());

    let numeric_by_default =
        is_variable && obj.get("commonAttributes").and_then(serde_json::Value::as_array).is_some_and(|attrs| has_cell_attribute(attrs, "NUMERIC"));
    let mut text_intervals = Vec::new();
    let mut excluded_intervals: Vec<(usize, usize)> = Vec::new();
    let mut censored_intervals: Vec<(usize, usize)> = Vec::new();
    if let Some(cell_attrs) = obj.get("cellAttributes").and_then(serde_json::Value::as_array) {
        for entry in cell_attrs {
            let Some(eobj) = entry.as_object() else {
                continue;
            };
            let Some(rows_str) = eobj.get("rows").and_then(serde_json::Value::as_str) else {
                continue;
            };
            let Some(attrs) = eobj.get("attributes").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let is_excluded = has_cell_attribute(attrs, "EXCLUDED");
            let is_censored = has_cell_attribute(attrs, "CENSORED");
            let is_text = numeric_by_default && !has_cell_attribute(attrs, "NUMERIC");
            if is_excluded || is_censored || is_text {
                let parsed = parse_bounded_index_intervals(rows_str, MAX_ROWS, remaining_attr_ranges, strict_budget)?;
                if is_excluded {
                    excluded_intervals.extend_from_slice(&parsed);
                }
                if is_censored {
                    censored_intervals.extend_from_slice(&parsed);
                }
                if is_text {
                    text_intervals.extend(parsed);
                }
            }
        }
    }

    Ok(Some(ExternalReplicate {
        value_type,
        decimals_length,
        start_value,
        interval,
        excluded_rows: RowIndexSet::from_ranges(excluded_intervals),
        censored_rows: RowIndexSet::from_ranges(censored_intervals),
        text_rows: RowIndexSet::from_ranges(text_intervals),
    }))
}

fn has_cell_attribute(attrs: &[serde_json::Value], name: &str) -> bool {
    attrs.iter().any(|attribute| attribute.as_str().is_some_and(|value| value.eq_ignore_ascii_case(name)))
}

fn parse_bounded_index_intervals(
    spec: &str,
    exclusive_max_index: usize,
    remaining_ranges: &mut usize,
    strict_budget: bool,
) -> Result<Vec<(usize, usize)>, FormatError> {
    if exclusive_max_index == 0 {
        return Ok(Vec::new());
    }
    let max_idx = exclusive_max_index - 1;
    let mut out = Vec::new();
    for part in spec.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        let span = if let Some((start_s, end_s)) = trimmed.split_once('~') {
            let Ok(start) = start_s.trim().parse::<usize>() else {
                continue;
            };
            let Ok(end) = end_s.trim().parse::<usize>() else {
                continue;
            };
            if start > end || start > max_idx {
                continue;
            }
            (start, end.min(max_idx))
        } else if let Ok(single) = trimmed.parse::<usize>() {
            if single > max_idx {
                continue;
            }
            (single, single)
        } else {
            continue;
        };

        if *remaining_ranges == 0 {
            if strict_budget {
                return Err(FormatError::ZipBomb {
                    reason: format!("`.prism` cellAttributes range entry count exceeds limit {MAX_DATASET_CELL_ATTR_RANGES}"),
                });
            }
            break;
        }
        *remaining_ranges -= 1;
        out.push(span);
    }
    Ok(out)
}

/// Parsed `SubColumnTitlesDataSet` JSON (`data/sets/<uid>.json`).
#[derive(Debug, Clone, Default)]
pub struct ExternalSubColumnTitlesJson {
    pub by_column: BTreeMap<usize, BTreeMap<usize, String>>,
}

impl ExternalSubColumnTitlesJson {
    #[must_use]
    pub fn from_json(val: &serde_json::Value) -> Option<Self> {
        let obj = val.as_object()?;
        let titles = obj.get("titles").and_then(serde_json::Value::as_array)?;
        let mut by_column: BTreeMap<usize, BTreeMap<usize, String>> = BTreeMap::new();
        for col_entry in titles {
            let Some(cobj) = col_entry.as_object() else {
                continue;
            };
            let Some(col_idx) = cobj.get("column").and_then(serde_json::Value::as_u64).and_then(|n| usize::try_from(n).ok()) else {
                continue;
            };
            let Some(reps) = cobj.get("replicates").and_then(serde_json::Value::as_array) else {
                continue;
            };
            let col_map = by_column.entry(col_idx).or_default();
            for rep_entry in reps {
                if let Some(robj) = rep_entry.as_object()
                    && let Some(rep_idx) = robj.get("replicate").and_then(serde_json::Value::as_u64).and_then(|n| usize::try_from(n).ok())
                    && let Some(name_val) = robj.get("name")
                {
                    let (markup, _) = parse_rich_text_value(name_val);
                    col_map.insert(rep_idx, markup);
                }
            }
        }
        Some(Self { by_column })
    }

    /// Resolve subcolumn titles for dataset `col_idx` (falling back to shared column `0` when
    /// `col_idx` has no own titles) padded to `subcol_count`.
    #[must_use]
    pub fn titles_for_column(&self, col_idx: usize, subcol_count: usize) -> Option<Vec<String>> {
        let map = self.by_column.get(&col_idx).or_else(|| self.by_column.get(&0))?;
        if map.is_empty() || subcol_count == 0 {
            return None;
        }
        let mut out = Vec::with_capacity(subcol_count);
        let mut any_non_empty = false;
        for sub in 0..subcol_count {
            let label = map.get(&sub).cloned().unwrap_or_default();
            if !label.trim().is_empty() {
                any_non_empty = true;
            }
            out.push(label);
        }
        any_non_empty.then_some(out)
    }
}

/// Parsed `info/<uid>/sheet.json`.
#[derive(Debug, Clone, Default)]
pub struct ExternalInfoSheetJson {
    pub title: Option<String>,
    pub experiment_date: Option<String>,
    pub notes_text: Option<String>,
    pub constants: Vec<(String, String)>,
    pub linked_data_sheet_id: Option<String>,
    pub highlight_color: Option<Rgba8>,
}

impl ExternalInfoSheetJson {
    #[must_use]
    pub fn from_json(val: &serde_json::Value) -> Option<Self> {
        let obj = val.as_object()?;
        let title = obj.get("title").map(|v| parse_rich_text_value(v).0).filter(|s| !s.trim().is_empty());
        let experiment_date =
            obj.get("experimentDate").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let notes_text = obj.get("notesText").map(|v| parse_rich_text_value(v).0).filter(|s| !s.is_empty());
        let linked_data_sheet_id =
            obj.get("linkedDataSheetID").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        let highlight_color = obj.get("highlightColor").and_then(serde_json::Value::as_str).and_then(parse_archive_color);

        let mut constants = Vec::new();
        if let Some(arr) = obj.get("constants").and_then(serde_json::Value::as_array) {
            for item in arr {
                let Some(cobj) = item.as_object() else {
                    continue;
                };
                let name = cobj.get("name").map(|v| parse_rich_text_value(v).1).unwrap_or_default();
                let trimmed = name.trim();
                if trimmed.is_empty() {
                    continue;
                }
                let value = cobj.get("value").map(|v| parse_rich_text_value(v).1).unwrap_or_default();
                constants.push((trimmed.to_owned(), value));
            }
        }
        Some(Self { title, experiment_date, notes_text, constants, linked_data_sheet_id, highlight_color })
    }
}

/// Media representation reference inside `graphs/<uid>/sheet.json` or `layouts/<uid>/sheet.json`.
#[derive(Debug, Clone)]
pub struct MediaRepresentationRef {
    pub rep_type: String,
    pub format: String,
    pub uid: String,
}

/// Extract all `mediaCollection[].representations[]` entries from a graph or layout `sheet.json`.
#[must_use]
pub fn extract_media_representations(val: &serde_json::Value) -> Vec<MediaRepresentationRef> {
    let mut out = Vec::new();
    let Some(collection) = val.get("mediaCollection").and_then(serde_json::Value::as_array) else {
        return out;
    };
    for entry in collection {
        let Some(reps) = entry.get("representations").and_then(serde_json::Value::as_array) else {
            continue;
        };
        for rep in reps {
            let Some(robj) = rep.as_object() else {
                continue;
            };
            let Some(uid) = robj.get("uid").and_then(serde_json::Value::as_str).filter(|s| !s.trim().is_empty()) else {
                continue;
            };
            let rep_type = robj.get("type").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
            let format = robj.get("format").and_then(serde_json::Value::as_str).unwrap_or("").to_owned();
            out.push(MediaRepresentationRef { rep_type, format, uid: uid.to_owned() });
        }
    }
    out
}

/// Parse external `.prism` 0-based inclusive index range syntax (`"3"`, `"0~4"`, `"1,3~5"`),
/// bounded to at most `max_items` indices to prevent memory exhaustion on adversarial input.
#[must_use]
pub fn parse_row_index_ranges(spec: &str, max_items: usize) -> Vec<usize> {
    let mut out = Vec::new();
    for part in spec.split(',') {
        let trimmed = part.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some((start_s, end_s)) = trimmed.split_once('~') {
            let Ok(start) = start_s.trim().parse::<usize>() else {
                continue;
            };
            let Ok(end) = end_s.trim().parse::<usize>() else {
                continue;
            };
            if start > end {
                continue;
            }
            let capped_end = end.min(start.saturating_add(max_items.saturating_sub(out.len()).saturating_sub(1)));
            for idx in start..=capped_end {
                if out.len() >= max_items {
                    return out;
                }
                out.push(idx);
            }
        } else if let Ok(single) = trimmed.parse::<usize>() {
            if out.len() >= max_items {
                return out;
            }
            out.push(single);
        }
    }
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct RichStyle {
    bold: bool,
    italic: bool,
    underline: bool,
    superscript: bool,
    subscript: bool,
    color: Option<Rgba8>,
}

/// Convert a polymorphic `.prism` text value (`string` or `{ string, version, formatting: [...] }`)
/// into `(curvebook_markup, plain_text)`.
#[must_use]
pub fn parse_rich_text_value(val: &serde_json::Value) -> (String, String) {
    if let Some(s) = val.as_str() {
        return (escape_literal_curvebook_tags(s), s.to_owned());
    }
    let Some(obj) = val.as_object() else {
        return (String::new(), String::new());
    };
    let plain = obj.get("string").and_then(serde_json::Value::as_str).unwrap_or("");
    let Some(formatting) = obj.get("formatting").and_then(serde_json::Value::as_array) else {
        return (escape_literal_curvebook_tags(plain), plain.to_owned());
    };
    if plain.is_empty() || formatting.is_empty() || plain.len() > MAX_RICH_TEXT_STYLING_BYTES {
        return (escape_literal_curvebook_tags(plain), plain.to_owned());
    }

    let chars: Vec<char> = plain.chars().collect();
    let char_len = chars.len();
    // Difference array for `[bold, italic, underline, superscript, subscript]` so overlapping runs
    // execute in `O(|string| + min(|formatting|, MAX_RICH_TEXT_FORMATTING_RUNS))` instead of quadratic time.
    let mut diffs = vec![[0_i32; 5]; char_len.saturating_add(1)];
    let mut color_events: Vec<(usize, bool, usize, Rgba8)> = Vec::new();
    let mut any_style = false;

    for (run_idx, run) in formatting.iter().take(MAX_RICH_TEXT_FORMATTING_RUNS).enumerate() {
        let Some(robj) = run.as_object() else {
            continue;
        };
        let Some(range_str) = robj.get("range").and_then(serde_json::Value::as_str) else {
            continue;
        };
        let Some(attrs) = robj.get("attributes").and_then(serde_json::Value::as_object) else {
            continue;
        };
        let bold = attrs.get("fontWeight").and_then(serde_json::Value::as_str).is_some_and(|w| w.eq_ignore_ascii_case("bold"))
            || attrs.get("bold").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let italic = attrs.get("italic").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let underline = attrs.get("underline").and_then(serde_json::Value::as_bool).unwrap_or(false)
            || attrs
                .get("underline")
                .and_then(serde_json::Value::as_str)
                .is_some_and(|u| u.eq_ignore_ascii_case("single") || u.eq_ignore_ascii_case("true"))
            || attrs.get("textDecoration").and_then(serde_json::Value::as_str).is_some_and(|d| d.eq_ignore_ascii_case("underline"));
        let baseline = attrs.get("baseline").and_then(serde_json::Value::as_str).unwrap_or("");
        let superscript = baseline.eq_ignore_ascii_case("superscript") || baseline.eq_ignore_ascii_case("super");
        let subscript = baseline.eq_ignore_ascii_case("subscript") || baseline.eq_ignore_ascii_case("sub");
        let color = attrs.get("color").and_then(serde_json::Value::as_str).and_then(parse_archive_color);
        if !(bold || italic || underline || superscript || subscript || color.is_some()) {
            continue;
        }

        let Some((start, end_excl)) = parse_rich_text_span(range_str, char_len) else {
            continue;
        };
        let flags = [bold, italic, underline, superscript, subscript];
        if let Some(start_slot) = diffs.get_mut(start) {
            for (slot, &flag) in start_slot.iter_mut().zip(&flags) {
                if flag {
                    *slot = slot.saturating_add(1);
                }
            }
        }
        if let Some(end_slot) = diffs.get_mut(end_excl) {
            for (slot, &flag) in end_slot.iter_mut().zip(&flags) {
                if flag {
                    *slot = slot.saturating_sub(1);
                }
            }
        }
        if let Some(rgba) = color {
            color_events.push((start, true, run_idx, rgba));
            color_events.push((end_excl, false, run_idx, rgba));
        }
        any_style = true;
    }

    if !any_style {
        return (escape_literal_curvebook_tags(plain), plain.to_owned());
    }

    color_events.sort_unstable_by_key(|&(pos, is_start, run_idx, _)| (pos, is_start, run_idx));
    let mut active_colors: BTreeMap<usize, Rgba8> = BTreeMap::new();
    let mut ev_idx = 0_usize;

    let mut styles = Vec::with_capacity(char_len);
    let mut active = [0_i32; 5];
    for (char_idx, delta) in diffs.iter().take(char_len).enumerate() {
        for (acc, &d) in active.iter_mut().zip(delta) {
            *acc = acc.saturating_add(d);
        }
        while let Some(&(pos, is_start, run_idx, rgba)) = color_events.get(ev_idx) {
            if pos > char_idx {
                break;
            }
            if is_start {
                active_colors.insert(run_idx, rgba);
            } else {
                active_colors.remove(&run_idx);
            }
            ev_idx += 1;
        }
        styles.push(RichStyle {
            bold: active[0] > 0,
            italic: active[1] > 0,
            underline: active[2] > 0,
            superscript: active[3] > 0,
            subscript: active[4] > 0,
            color: active_colors.last_key_value().map(|(_, &c)| c),
        });
    }

    let escape_stars = chars.iter().filter(|&&c| c == '*').count() >= 2;
    let escape_dollars = chars.iter().filter(|&&c| c == '$').count() >= 2;

    let mut out = String::with_capacity(plain.len().saturating_add(16));
    let mut i = 0_usize;
    while i < chars.len() {
        let style = styles.get(i).copied().unwrap_or_default();
        let start = i;
        while i < chars.len() && styles.get(i).copied().unwrap_or_default() == style {
            i += 1;
        }
        let has_following = i < chars.len();
        let segment: String = chars.get(start..i).unwrap_or(&[]).iter().collect();
        let escaped = escape_inline_markup_text(&segment, escape_stars, escape_dollars, has_following);
        push_styled_rich_text_segment(&mut out, style, &escaped);
    }
    (out, plain.to_owned())
}

fn push_styled_rich_text_segment(out: &mut String, style: RichStyle, escaped: &str) {
    if let Some(c) = style.color {
        if c.a == 255 {
            let _ = write!(out, "<color=#{:02X}{:02X}{:02X}>", c.r, c.g, c.b);
        } else {
            let _ = write!(out, "<color=#{:02X}{:02X}{:02X}{:02X}>", c.r, c.g, c.b, c.a);
        }
    }
    if style.bold {
        out.push_str("<b>");
    }
    if style.italic {
        out.push_str("<i>");
    }
    if style.underline {
        out.push_str("<u>");
    }
    if style.superscript {
        out.push_str("<sup>");
    } else if style.subscript {
        out.push_str("<sub>");
    }
    out.push_str(escaped);
    if style.superscript {
        out.push_str("</sup>");
    } else if style.subscript {
        out.push_str("</sub>");
    }
    if style.underline {
        out.push_str("</u>");
    }
    if style.italic {
        out.push_str("</i>");
    }
    if style.bold {
        out.push_str("</b>");
    }
    if style.color.is_some() {
        out.push_str("</color>");
    }
}

fn parse_rich_text_span(range_str: &str, char_len: usize) -> Option<(usize, usize)> {
    let trimmed = range_str.trim();
    if let Some((a, b)) = trimmed.split_once('~') {
        if let (Ok(start), Ok(end)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>())
            && start <= end
            && start < char_len
        {
            return Some((start, end.min(char_len.saturating_sub(1)).saturating_add(1)));
        }
        return None;
    }
    if let Some((a, b)) = trimmed.split_once(',') {
        if let (Ok(start), Ok(len)) = (a.trim().parse::<usize>(), b.trim().parse::<usize>())
            && start < char_len
            && len > 0
        {
            return Some((start, start.saturating_add(len).min(char_len)));
        }
        return None;
    }
    if let Ok(single) = trimmed.parse::<usize>()
        && single < char_len
    {
        return Some((single, single.saturating_add(1)));
    }
    None
}

/// Strict ISO-8601 `YYYY-MM-DD` (or leading `YYYY-MM-DD` from an ISO-8601 timestamp) validator
/// using static per-month day bounds (`Feb <= 29`) with zero `chrono` or calendar arithmetic.
#[must_use]
pub fn parse_strict_iso8601_date(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    let date_part = if trimmed.len() == 10 {
        trimmed
    } else if trimmed.len() > 10 && matches!(trimmed.as_bytes().get(10), Some(b'T' | b't' | b' ')) {
        trimmed.get(..10)?
    } else {
        return None;
    };
    parse_iso8601_calendar_date(date_part)
}

pub(crate) const FLOATING_NOTE_COLORS: [(&str, Rgba8); 4] = [
    ("yellow", Rgba8::rgb(255, 244, 179)),
    ("blue", Rgba8::rgb(198, 226, 255)),
    ("red", Rgba8::rgb(255, 205, 205)),
    ("gray", Rgba8::rgb(224, 224, 224)),
];

pub(crate) fn parse_note_position(val: Option<&serde_json::Value>) -> Option<(f64, f64)> {
    let (xs, ys) = val?.as_str()?.split_once(';')?;
    let x: f64 = xs.trim().parse().ok()?;
    let y: f64 = ys.trim().parse().ok()?;
    (x.is_finite() && y.is_finite()).then_some((x, y))
}

/// Parse neutral hex, `rgb(...)`, `rgba(...)`, or W3C named color tags into [`Rgba8`].
#[must_use]
pub fn parse_archive_color(raw: &str) -> Option<Rgba8> {
    parse_color_with_palette(raw, true, |key| match key {
        "red" => Some(Rgba8::rgb(220, 38, 38)),
        "orange" => Some(Rgba8::rgb(234, 88, 12)),
        "yellow" => Some(Rgba8::rgb(234, 179, 8)),
        "green" => Some(Rgba8::rgb(22, 163, 74)),
        "blue" => Some(Rgba8::rgb(37, 99, 235)),
        "purple" | "violet" => Some(Rgba8::rgb(147, 51, 234)),
        "pink" | "magenta" => Some(Rgba8::rgb(219, 39, 119)),
        "cyan" | "teal" => Some(Rgba8::rgb(8, 145, 178)),
        "gray" | "grey" => Some(Rgba8::rgb(107, 114, 128)),
        "black" => Some(Rgba8::rgb(0, 0, 0)),
        "white" => Some(Rgba8::rgb(255, 255, 255)),
        _ => None,
    })
}
