//! Lazy ZIP64 + JSON/CSV structural observer for `.prism` containers.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;
use rawzip::{ZipArchive as RawZipArchive, ZipArchiveEntryWayfinder};
use serde_json::{Map, Value, json};

use super::CvDiagnosticStats;
use super::pzfx::parse_lenient_f64;
use crate::interop_corpus::{MAX_ZIP_CSV_PROBE_BYTES, MAX_ZIP_ENTRIES, MAX_ZIP_JSON_BYTES, MAX_ZIP_TOTAL_READ_BYTES, bump_count, bump_key};
use crate::scan_util::lower_ext;

// ================================================================================================
// Lazy ZIP64 + JSON Structural Observer for `.prism` containers
// ================================================================================================

#[derive(Debug, Clone)]
pub(in crate::interop_corpus) struct LazyZipEntry {
    normalized_name: String,
    method: u16,
    expected_crc: u32,
    pub(in crate::interop_corpus) uncomp_size: u64,
    wayfinder: ZipArchiveEntryWayfinder,
    is_dir: bool,
}

#[derive(Debug)]
pub(in crate::interop_corpus) struct LazyZipMeta {
    pub(in crate::interop_corpus) entries: Vec<LazyZipEntry>,
    uses_zip64: bool,
    has_backslash_paths: bool,
    has_non_utf8_names: bool,
    compression_methods: BTreeSet<u16>,
}

/// Decoded JSON and CSV payloads captured during structural observation so `.prism` fidelity
/// checks can reuse them without decompressing and re-parsing the archive a second time (`CB-564`).
#[derive(Debug, Default)]
pub(in crate::interop_corpus) struct ObservedArchiveCache {
    pub(in crate::interop_corpus) document_json: Option<Value>,
    pub(in crate::interop_corpus) json_entries: HashMap<String, Value>,
    pub(in crate::interop_corpus) csv_entries: HashMap<String, String>,
}

/// Structural observation of a single `.prism` ZIP container (zero content/titles/filenames).
#[derive(Debug, Clone, Default)]
pub struct ArchiveObservation {
    pub file_id: String,
    pub observed_at: String,
    pub source: String,
    pub record_id: String,
    pub licence: String,
    pub bytes: u64,
    pub parse_error_class: Option<String>,
    pub entry_count: usize,
    pub total_uncompressed_bytes: u64,
    pub max_entry_uncompressed_bytes: u64,
    pub uses_zip64: bool,
    pub has_backslash_paths: bool,
    pub has_non_utf8_names: bool,
    pub compression_methods: BTreeSet<u16>,
    pub csv_entries: usize,
    pub json_entries: usize,
    pub image_entries: usize,
    pub xml_entries: usize,
    pub opaque_entries: usize,
    pub opaque_extensions: BTreeMap<String, usize>,
    pub path_templates: BTreeMap<String, usize>,
    pub dialect: String,
    pub version_keys: BTreeMap<String, String>,
    pub app_version: Option<String>,
    pub major_version: Option<u32>,
    pub document_json_keys: BTreeMap<String, String>,
    pub sheets_subkeys: BTreeMap<String, usize>,
    pub sheet_attrs_map_keys: BTreeSet<String>,
    pub role_json_keys: BTreeMap<String, BTreeSet<String>>,
    pub data_formats: BTreeMap<String, usize>,
    pub table_types: BTreeMap<String, usize>,
    pub analysis_classes: BTreeMap<String, usize>,
    pub csv_header_probe: BTreeMap<String, usize>,
    pub x_vs_row_titles_probe: BTreeMap<String, usize>,
    pub analysis_result_shapes: BTreeMap<String, usize>,
    pub has_analysis_params_json: bool,
    pub has_graph_previews: bool,
    pub has_exclusions_key: bool,
    pub has_info_sheets: bool,
    pub high_low_probe: HighLowOffsetProbe,
    pub zip_cv_probe: CvDiagnosticStats,
}

/// Aggregate probe checking whether `y_high_low` stores offsets or absolute bounds and subcol order.
#[derive(Debug, Clone, Default)]
pub struct HighLowOffsetProbe {
    pub tables: usize,
    pub numeric_triples: usize,
    pub both_non_negative: usize,
    pub c1_lt_mean_and_c2_gt_mean: usize,
    pub c1_gt_c2: usize,
    pub c1_lt_c2: usize,
    pub c1_eq_c2: usize,
    pub c1_gt_mean: usize,
    pub c2_lt_mean: usize,
}

impl HighLowOffsetProbe {
    fn record(&mut self, mean: f64, c1: f64, c2: f64) {
        if !mean.is_finite() || !c1.is_finite() || !c2.is_finite() {
            return;
        }
        self.numeric_triples += 1;
        if c1 >= 0.0 && c2 >= 0.0 {
            self.both_non_negative += 1;
        }
        if c1 <= mean && c2 >= mean {
            self.c1_lt_mean_and_c2_gt_mean += 1;
        }
        if c1 > c2 {
            self.c1_gt_c2 += 1;
        } else if c1 < c2 {
            self.c1_lt_c2 += 1;
        } else {
            self.c1_eq_c2 += 1;
        }
        if c1 > mean {
            self.c1_gt_mean += 1;
        }
        if c2 < mean {
            self.c2_lt_mean += 1;
        }
    }

    pub(in crate::interop_corpus) fn merge(&mut self, other: &Self) {
        self.tables += other.tables;
        self.numeric_triples += other.numeric_triples;
        self.both_non_negative += other.both_non_negative;
        self.c1_lt_mean_and_c2_gt_mean += other.c1_lt_mean_and_c2_gt_mean;
        self.c1_gt_c2 += other.c1_gt_c2;
        self.c1_lt_c2 += other.c1_lt_c2;
        self.c1_eq_c2 += other.c1_eq_c2;
        self.c1_gt_mean += other.c1_gt_mean;
        self.c2_lt_mean += other.c2_lt_mean;
    }

    pub(in crate::interop_corpus) fn to_json(&self) -> Value {
        json!({
            "tables": self.tables,
            "numeric_triples": self.numeric_triples,
            "both_non_negative": self.both_non_negative,
            "c1_le_mean_and_c2_ge_mean": self.c1_lt_mean_and_c2_gt_mean,
            "c1_gt_c2": self.c1_gt_c2,
            "c1_lt_c2": self.c1_lt_c2,
            "c1_eq_c2": self.c1_eq_c2,
            "c1_gt_mean": self.c1_gt_mean,
            "c2_lt_mean": self.c2_lt_mean,
        })
    }
}

impl ArchiveObservation {
    pub(in crate::interop_corpus) fn to_ledger_json(&self) -> Value {
        json!({
            "file_id": self.file_id,
            "observed_at": self.observed_at,
            "source": self.source,
            "record_id": self.record_id,
            "licence": self.licence,
            "bytes": self.bytes,
            "parse_error_class": self.parse_error_class,
            "entry_count": self.entry_count,
            "total_uncompressed_bytes": self.total_uncompressed_bytes,
            "max_entry_uncompressed_bytes": self.max_entry_uncompressed_bytes,
            "uses_zip64": self.uses_zip64,
            "has_backslash_paths": self.has_backslash_paths,
            "has_non_utf8_names": self.has_non_utf8_names,
            "compression_methods": self.compression_methods,
            "csv_entries": self.csv_entries,
            "json_entries": self.json_entries,
            "image_entries": self.image_entries,
            "xml_entries": self.xml_entries,
            "opaque_entries": self.opaque_entries,
            "opaque_extensions": self.opaque_extensions,
            "dialect": self.dialect,
            "version_keys": self.version_keys,
            "major_version": self.major_version,
            "document_json_keys": self.document_json_keys,
            "sheets_subkeys": self.sheets_subkeys,
            "sheet_attrs_map_keys": self.sheet_attrs_map_keys,
            "data_formats": self.data_formats,
            "table_types": self.table_types,
            "csv_header_probe": self.csv_header_probe,
            "x_vs_row_titles_probe": self.x_vs_row_titles_probe,
            "analysis_result_shapes": self.analysis_result_shapes,
            "has_analysis_params_json": self.has_analysis_params_json,
            "has_graph_previews": self.has_graph_previews,
            "has_exclusions_key": self.has_exclusions_key,
            "has_info_sheets": self.has_info_sheets,
        })
    }
}

/// Inspect a `.prism` ZIP container structurally (handles ZIP64, backslashes, lazy reads).
#[must_use]
pub fn observe_archive_bytes(bytes: &[u8], file_id: &str, observed_at: &str, source: &str, record_id: &str, licence: &str) -> ArchiveObservation {
    observe_archive_bytes_with_cache(bytes, file_id, observed_at, source, record_id, licence).0
}

pub(in crate::interop_corpus) fn observe_archive_bytes_with_cache(
    bytes: &[u8],
    file_id: &str,
    observed_at: &str,
    source: &str,
    record_id: &str,
    licence: &str,
) -> (ArchiveObservation, Option<ObservedArchiveCache>) {
    let mut obs = ArchiveObservation {
        file_id: file_id.to_owned(),
        observed_at: observed_at.to_owned(),
        source: source.to_owned(),
        record_id: record_id.to_owned(),
        licence: licence.to_owned(),
        bytes: bytes.len() as u64,
        dialect: String::from("unparsed"),
        ..ArchiveObservation::default()
    };
    let meta = match parse_lazy_zip_cd(bytes) {
        Ok(m) => m,
        Err(class) => {
            obs.parse_error_class = Some(class);
            return (obs, None);
        }
    };
    obs.uses_zip64 = meta.uses_zip64;
    obs.has_backslash_paths = meta.has_backslash_paths;
    obs.has_non_utf8_names = meta.has_non_utf8_names;
    obs.compression_methods = meta.compression_methods;

    let file_entries: Vec<&LazyZipEntry> = meta.entries.iter().filter(|e| !e.is_dir).collect();
    obs.entry_count = file_entries.len();
    for entry in &file_entries {
        obs.total_uncompressed_bytes = obs.total_uncompressed_bytes.saturating_add(entry.uncomp_size);
        obs.max_entry_uncompressed_bytes = obs.max_entry_uncompressed_bytes.max(entry.uncomp_size);
        classify_archive_entry(entry, &mut obs);
    }

    let mut read_budget = MAX_ZIP_TOTAL_READ_BYTES;
    let mut cache = ObservedArchiveCache::default();
    inspect_archive_json_and_csv(bytes, &file_entries, &mut read_budget, &mut obs, &mut cache);
    (obs, Some(cache))
}

fn classify_archive_entry(entry: &LazyZipEntry, obs: &mut ArchiveObservation) {
    let ext = lower_ext(&entry.normalized_name);
    match ext.as_str() {
        "csv" | "tsv" => obs.csv_entries += 1,
        "json" => obs.json_entries += 1,
        "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tif" | "tiff" | "webp" | "svg" | "ico" | "avif" | "heic" => {
            obs.image_entries += 1;
            let low = entry.normalized_name.to_ascii_lowercase();
            if low.contains("graph") || low.contains("preview") || low.contains("thumb") {
                obs.has_graph_previews = true;
            }
        }
        "xml" | "pzfx" => obs.xml_entries += 1,
        _ => {
            obs.opaque_entries += 1;
            let key = if ext.is_empty() { String::from("<no-ext>") } else { format!(".{ext}") };
            bump_count(&mut obs.opaque_extensions, key);
        }
    }
    bump_count(&mut obs.path_templates, normalize_structural_path_template(&entry.normalized_name));
}

fn normalize_structural_path_template(path: &str) -> String {
    const KNOWN_DIRS: &[&str] = &[
        "data",
        "sheets",
        "tables",
        "datasets",
        "analyses",
        "analysis",
        "results",
        "graphs",
        "layouts",
        "info",
        "notes",
        "assets",
        "images",
        "previews",
        "thumbnails",
        "metadata",
        "styles",
        "resources",
        "content",
        "project",
        "columns",
        "rows",
        "sets",
        "files",
        "objects",
        "cache",
        "caches",
        "templates",
        "fonts",
    ];
    const KNOWN_FILES: &[&str] = &[
        "document.json",
        "manifest.json",
        "sheet.json",
        "data.csv",
        "parameters.json",
        "results.json",
        "metadata.json",
        "info.json",
        "graph.json",
        "layout.json",
        "table.json",
        "index.json",
        "settings.json",
        "properties.json",
        "version.json",
        "schema.json",
        "dataset.json",
        "analysis.json",
        "result.json",
    ];

    let segs: Vec<&str> = path.split('/').filter(|s| !s.is_empty()).collect();
    let last_idx = segs.len().saturating_sub(1);
    let mut out = Vec::with_capacity(segs.len());
    for (idx, seg) in segs.iter().enumerate() {
        let low = seg.to_ascii_lowercase();
        if idx == last_idx {
            if KNOWN_FILES.contains(&low.as_str()) {
                out.push(low);
            } else {
                let ext = lower_ext(seg);
                let stem = seg.strip_suffix(&format!(".{ext}")).unwrap_or(seg);
                let stem_tpl = if looks_like_uid(stem) {
                    "<uid>"
                } else if stem.bytes().all(|b| b.is_ascii_digit()) && !stem.is_empty() {
                    "<num>"
                } else {
                    "<file>"
                };
                if ext.is_empty() {
                    out.push(stem_tpl.to_owned());
                } else {
                    out.push(format!("{stem_tpl}.{ext}"));
                }
            }
        } else if KNOWN_DIRS.contains(&low.as_str()) {
            out.push(low);
        } else if looks_like_uid(seg) {
            out.push(String::from("<uid>"));
        } else if seg.bytes().all(|b| b.is_ascii_digit()) && !seg.is_empty() {
            out.push(String::from("<num>"));
        } else {
            out.push(String::from("<dir>"));
        }
    }
    out.join("/")
}

fn looks_like_uid(s: &str) -> bool {
    if s.len() < 8 {
        return false;
    }
    let hex_chars = s.bytes().filter(u8::is_ascii_hexdigit).count();
    let sep_chars = s.bytes().filter(|&b| matches!(b, b'-' | b'_')).count();
    hex_chars >= 8 && hex_chars + sep_chars == s.len()
}

fn inspect_archive_json_and_csv(
    bytes: &[u8],
    entries: &[&LazyZipEntry],
    read_budget: &mut usize,
    obs: &mut ArchiveObservation,
    cache: &mut ObservedArchiveCache,
) {
    let doc_entry = entries.iter().copied().find(|e| file_name_ci(&e.normalized_name, "document.json"));
    let manifest_entry = entries.iter().copied().find(|e| file_name_ci(&e.normalized_name, "manifest.json"));

    let mut role_ids: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut analysis_preferred_results: HashSet<String> = HashSet::new();

    if let Some(de) = doc_entry {
        match read_lazy_entry(bytes, de, MAX_ZIP_JSON_BYTES, read_budget) {
            Ok(raw) => {
                let clean = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw);
                match serde_json::from_slice::<Value>(clean) {
                    Ok(val) => {
                        obs.dialect = classify_document_json_dialect(&val);
                        inspect_document_json(&val, obs, &mut role_ids);
                        cache.document_json = Some(val);
                    }
                    Err(_) => {
                        obs.dialect = String::from("invalid_document_json");
                    }
                }
            }
            Err(class) => {
                obs.dialect = format!("unreadable_document_json:{class}");
            }
        }
    } else if manifest_entry.is_some() {
        obs.dialect = String::from("manifest_json_generic");
    } else {
        obs.dialect = String::from("no_document_json");
    }

    // Pre-index role IDs (`id -> role`) and CSV entries (`segment/stem -> entry`) for O(1) lookups (`CB-565`).
    let mut id_to_role: HashMap<&str, &str> = HashMap::new();
    for (role, ids) in &role_ids {
        for id in ids {
            id_to_role.entry(id.as_str()).or_insert(role.as_str());
        }
    }

    // Inspect remaining JSON entries (capped by read_budget).
    let mut data_table_probes: Vec<ArchiveTableProbe> = Vec::new();
    for &entry in entries {
        if !entry.normalized_name.to_ascii_lowercase().ends_with(".json") {
            continue;
        }
        if file_name_ci(&entry.normalized_name, "document.json") {
            continue;
        }
        let Ok(raw) = read_lazy_entry(bytes, entry, MAX_ZIP_JSON_BYTES, read_budget) else {
            continue;
        };
        let Ok(val) = serde_json::from_slice::<Value>(&raw) else {
            continue;
        };
        extract_version_fields(&entry.normalized_name, &val, obs);
        let role = classify_json_entry_role(&entry.normalized_name, &val, &id_to_role, &analysis_preferred_results);
        let key_set = obs.role_json_keys.entry(role.clone()).or_default();
        collect_json_key_paths(&val, "", 0, 3, key_set);
        if key_set.iter().any(|k| k.to_ascii_lowercase().contains("exclu")) {
            obs.has_exclusions_key = true;
        }
        if let Some(obj) = val.as_object() {
            if let Some(pref) = obj.get("preferredResultSheet").and_then(Value::as_str) {
                analysis_preferred_results.insert(pref.to_owned());
                bump_key(&mut obs.analysis_result_shapes, "has_preferredResultSheet");
            }
            if obj.get("parameters").is_some() || obj.get("analysisParameters").is_some() || file_name_ci(&entry.normalized_name, "parameters.json") {
                obs.has_analysis_params_json = true;
            }
            if obj.get("results").is_some() || file_name_ci(&entry.normalized_name, "results.json") {
                bump_key(&mut obs.analysis_result_shapes, "has_results_json");
            }
            if let Some(ac) = obj.get("analysisClass").and_then(Value::as_str)
                && !ac.is_empty()
                && file_name_ci(&entry.normalized_name, "sheet.json")
            {
                bump_key(&mut obs.analysis_classes, ac);
            }
            if let Some(table) = obj.get("table").and_then(Value::as_object) {
                observe_archive_table_obj(table, obs, &mut data_table_probes);
            } else if obj.contains_key("dataFormat") {
                observe_archive_table_obj(obj, obs, &mut data_table_probes);
            }
        }
        cache.json_entries.insert(entry.normalized_name.clone(), val);
    }

    let mut csv_by_id: HashMap<&str, &LazyZipEntry> = HashMap::new();
    for &entry in entries {
        if entry.normalized_name.len() >= 4 && entry.normalized_name.as_bytes()[entry.normalized_name.len() - 4..].eq_ignore_ascii_case(b".csv") {
            for seg in entry.normalized_name.split('/') {
                if !seg.is_empty() {
                    csv_by_id.entry(seg).or_insert(entry);
                    if let Some(stem) = Path::new(seg).file_stem().and_then(|s| s.to_str())
                        && !stem.is_empty()
                    {
                        csv_by_id.entry(stem).or_insert(entry);
                    }
                }
            }
        }
    }

    // Probe CSVs linked to observed data tables for headerless vs headered, X vs row-title order,
    // and high_low / cv storage diagnostics.
    for probe in data_table_probes {
        let Some(&ce) = csv_by_id.get(probe.uid.as_str()) else {
            continue;
        };
        let Ok(raw_csv) = read_lazy_entry(bytes, ce, MAX_ZIP_CSV_PROBE_BYTES, read_budget) else {
            continue;
        };
        let Ok(csv_text) = String::from_utf8(raw_csv) else {
            continue;
        };
        probe_archive_csv(&csv_text, &probe.data_format, probe.has_x, probe.has_row_titles, obs);
        cache.csv_entries.insert(ce.normalized_name.clone(), csv_text);
    }
}

struct ArchiveTableProbe {
    uid: String,
    data_format: String,
    has_x: bool,
    has_row_titles: bool,
}

fn observe_archive_table_obj(table: &Map<String, Value>, obs: &mut ArchiveObservation, probes: &mut Vec<ArchiveTableProbe>) {
    let data_format = table.get("dataFormat").and_then(Value::as_str).unwrap_or("<missing>").to_owned();
    bump_key(&mut obs.data_formats, &data_format);
    for k in ["format", "xDataSetFormat", "tableType", "type", "kind", "tableKind", "archetype"] {
        if let Some(s) = table.get(k).and_then(Value::as_str) {
            bump_count(&mut obs.table_types, format!("{k}={s}"));
        }
    }
    let has_x = table.get("xDataSet").is_some_and(|v| !v.is_null() && v.as_str() != Some(""));
    let has_row_titles = table.get("rowTitlesDataSet").is_some_and(|v| !v.is_null() && v.as_str() != Some(""));
    if let Some(uid) = table.get("uid").and_then(Value::as_str)
        && !uid.is_empty()
    {
        probes.push(ArchiveTableProbe { uid: uid.to_owned(), data_format, has_x, has_row_titles });
    }
}

pub(in crate::interop_corpus) fn split_csv_probe_fields(line: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        match ch {
            '"' => {
                if in_quotes && chars.peek() == Some(&'"') {
                    cur.push('"');
                    chars.next();
                } else {
                    in_quotes = !in_quotes;
                }
            }
            ',' if !in_quotes => {
                out.push(cur.trim().to_owned());
                cur.clear();
            }
            _ => cur.push(ch),
        }
    }
    out.push(cur.trim().to_owned());
    out
}

fn probe_archive_csv(csv_text: &str, data_fmt: &str, has_x: bool, has_row_titles: bool, obs: &mut ArchiveObservation) {
    let rows: Vec<Vec<String>> = csv_text.lines().take(32).filter(|l| !l.trim().is_empty()).map(split_csv_probe_fields).collect();
    let Some(first_row) = rows.first() else {
        return;
    };
    let prefix_cols = usize::from(has_x) + usize::from(has_row_titles);
    let data_cells = first_row.get(prefix_cols..).unwrap_or(&[]);
    let non_empty: Vec<&String> = data_cells.iter().filter(|c| !c.is_empty()).collect();
    if !non_empty.is_empty() {
        let numeric = non_empty.iter().filter(|c| parse_lenient_f64(c).is_some()).count();
        let class = if numeric == non_empty.len() {
            "row0_all_numeric_headerless"
        } else if numeric == 0 {
            "row0_non_numeric_possible_header"
        } else {
            "row0_mixed"
        };
        bump_key(&mut obs.csv_header_probe, class);
    }

    if has_x && has_row_titles {
        let count_col = |idx: usize| -> (usize, usize) {
            let (mut num, mut txt) = (0usize, 0usize);
            for row in &rows {
                if let Some(val) = row.get(idx).map(String::as_str).filter(|s| !s.is_empty()) {
                    if parse_lenient_f64(val).is_some() { num += 1 } else { txt += 1 }
                }
            }
            (num, txt)
        };
        let (c0_num, c0_txt) = count_col(0);
        let (c1_num, c1_txt) = count_col(1);
        let order = if c0_num > 0 && c0_txt == 0 && c1_txt > 0 {
            "col0_x_numeric_col1_row_titles_text"
        } else if c1_num > 0 && c1_txt == 0 && c0_txt > 0 {
            "col0_row_titles_text_col1_x_numeric"
        } else {
            "ambiguous_both_numeric_or_empty"
        };
        bump_key(&mut obs.x_vs_row_titles_probe, order);
    }

    if data_fmt == "y_high_low" {
        obs.high_low_probe.tables += 1;
        for row in &rows {
            let mut idx = prefix_cols;
            while idx + 2 < row.len() {
                if let (Some(m), Some(a), Some(b)) = (
                    row.get(idx).and_then(|s| parse_lenient_f64(s)),
                    row.get(idx + 1).and_then(|s| parse_lenient_f64(s)),
                    row.get(idx + 2).and_then(|s| parse_lenient_f64(s)),
                ) {
                    obs.high_low_probe.record(m, a, b);
                }
                idx += 3;
            }
        }
    } else if matches!(data_fmt, "y_cv" | "y_cv_n") {
        let stride = if data_fmt == "y_cv_n" { 3 } else { 2 };
        obs.zip_cv_probe.cv_tables += 1;
        for row in &rows {
            let mut idx = prefix_cols;
            while idx + 1 < row.len() {
                if let (Some(m), Some(err)) = (row.get(idx).and_then(|s| parse_lenient_f64(s)), row.get(idx + 1).and_then(|s| parse_lenient_f64(s))) {
                    obs.zip_cv_probe.record_pair(m, err);
                }
                idx += stride;
            }
        }
    }
}

fn classify_document_json_dialect(val: &Value) -> String {
    let Some(obj) = val.as_object() else {
        return String::from("non_object_document_json");
    };
    if obj.contains_key("data_sheets") {
        return String::from("curvebook_native");
    }
    let has_sheets = obj
        .get("sheets")
        .and_then(Value::as_object)
        .is_some_and(|s| s.get("data").is_some_and(Value::is_array) || s.get("analyses").is_some_and(Value::is_array));
    if has_sheets || obj.contains_key("sheetAttributesMap") {
        return String::from("external_id_indexed");
    }
    String::from("other_document_json")
}

fn inspect_document_json(val: &Value, obs: &mut ArchiveObservation, role_ids: &mut BTreeMap<String, BTreeSet<String>>) {
    let Some(obj) = val.as_object() else {
        return;
    };
    for (k, v) in obj {
        obs.document_json_keys.insert(k.clone(), json_type_name(v).to_owned());
        if matches!(k.as_str(), "createdBy" | "modifiedBy")
            && let Some(sub) = v.as_object()
        {
            for (sk, sv) in sub {
                obs.document_json_keys.insert(format!("{k}.{}", sanitize_key_label(sk)), json_type_name(sv).to_owned());
            }
        }
    }
    extract_version_fields("document.json", val, obs);
    if let Some(sheets) = obj.get("sheets").and_then(Value::as_object) {
        for (sk, sv) in sheets {
            if let Some(arr) = sv.as_array() {
                obs.sheets_subkeys.insert(sk.clone(), arr.len());
                if sk.to_ascii_lowercase().contains("info") && !arr.is_empty() {
                    obs.has_info_sheets = true;
                }
                let set = role_ids.entry(sk.clone()).or_default();
                for item in arr {
                    if let Some(id) = item.as_str() {
                        set.insert(id.to_owned());
                    }
                }
            } else {
                obs.sheets_subkeys.insert(format!("{sk}({})", json_type_name(sv)), 1);
            }
        }
    }
    if let Some(attr_map) = obj.get("sheetAttributesMap").and_then(Value::as_object) {
        for entry_val in attr_map.values() {
            if let Some(entry_obj) = entry_val.as_object() {
                for ek in entry_obj.keys() {
                    obs.sheet_attrs_map_keys.insert(ek.clone());
                }
            }
        }
    }
}

fn extract_version_fields(source_path: &str, val: &Value, obs: &mut ArchiveObservation) {
    let Some(obj) = val.as_object() else {
        return;
    };
    let file_tag = Path::new(source_path).file_name().and_then(|n| n.to_str()).unwrap_or("json");
    let is_doc_json = file_tag.eq_ignore_ascii_case("document.json");

    if is_doc_json {
        // Prefer creator/modifier application version over formatVersion/min*Version.
        for actor_key in ["modifiedBy", "createdBy"] {
            if let Some(actor_obj) = obj.get(actor_key).and_then(Value::as_object) {
                for (ak, av) in actor_obj {
                    let akl = ak.to_ascii_lowercase();
                    if akl.contains("version")
                        && let Some(sanitized) = sanitize_version_value(av)
                    {
                        let key_name = format!("document.json:{actor_key}.{}", sanitize_key_label(ak));
                        obs.version_keys.insert(key_name, sanitized.clone());
                        if obs.app_version.is_none() {
                            obs.major_version = parse_major_version_u32(&sanitized);
                            obs.app_version = Some(sanitized);
                        }
                    }
                }
            }
        }
    }

    for (k, v) in obj {
        let kl = k.to_ascii_lowercase();
        if !kl.contains("version") && kl != "format" {
            continue;
        }
        let Some(sanitized) = sanitize_version_value(v) else {
            continue;
        };
        let key_name = format!("{file_tag}:{}", sanitize_key_label(k));
        if is_doc_json && !matches!(kl.as_str(), "formatversion" | "minformatversion" | "format") && obs.app_version.is_none() {
            obs.major_version = parse_major_version_u32(&sanitized);
            obs.app_version = Some(sanitized.clone());
        }
        obs.version_keys.insert(key_name, sanitized);
    }
}

fn sanitize_key_label(key: &str) -> String {
    if crate::brands::contains_vendor_brand_word(key) { String::from("<vendor_key>") } else { key.to_owned() }
}

/// Extract numeric version tokens (e.g. `10.2.3`) from a JSON scalar, stripping any alphabetic words
/// so vendor/product names are never emitted.
fn sanitize_version_value(val: &Value) -> Option<String> {
    match val {
        Value::Number(n) => Some(n.to_string()),
        Value::String(s) => {
            let mut best: Option<String> = None;
            for tok in s.split(|c: char| !c.is_ascii_digit() && c != '.') {
                let t = tok.trim_matches('.');
                if t.is_empty() || !t.bytes().any(|b| b.is_ascii_digit()) {
                    continue;
                }
                if best.as_ref().is_none_or(|b| t.len() > b.len()) {
                    best = Some(t.to_owned());
                }
            }
            best
        }
        Value::Object(map) => {
            let major = map.get("major").and_then(Value::as_u64)?;
            let minor = map.get("minor").and_then(Value::as_u64);
            let patch = map.get("patch").and_then(Value::as_u64);
            Some(match (minor, patch) {
                (Some(mi), Some(pa)) => format!("{major}.{mi}.{pa}"),
                (Some(mi), None) => format!("{major}.{mi}"),
                _ => major.to_string(),
            })
        }
        _ => None,
    }
}

fn parse_major_version_u32(sanitized: &str) -> Option<u32> {
    sanitized.split('.').next()?.parse::<u32>().ok()
}

fn classify_json_entry_role(path: &str, val: &Value, id_to_role: &HashMap<&str, &str>, preferred_results: &HashSet<String>) -> String {
    for seg in path.split('/') {
        let stem = Path::new(seg).file_stem().and_then(|s| s.to_str());
        if preferred_results.contains(seg) || stem.is_some_and(|st| preferred_results.contains(st)) {
            return String::from("preferred_result_json");
        }
    }
    for seg in path.split('/') {
        let role =
            id_to_role.get(seg).copied().or_else(|| Path::new(seg).file_stem().and_then(|s| s.to_str()).and_then(|st| id_to_role.get(st).copied()));
        if let Some(role) = role {
            let fname = Path::new(path).file_name().and_then(|n| n.to_str()).unwrap_or("other.json");
            let suffix = if fname.eq_ignore_ascii_case("sheet.json") { "sheet.json" } else { "other.json" };
            return format!("{role}:{suffix}");
        }
    }
    if let Some(obj) = val.as_object() {
        if obj.contains_key("table") || obj.contains_key("dataFormat") {
            return String::from("table_or_sheet_json");
        }
        if obj.contains_key("title") && obj.len() <= 6 {
            return String::from("dataset_or_meta_json");
        }
    }
    String::from("other_json")
}

fn collect_json_key_paths(val: &Value, prefix: &str, depth: usize, max_depth: usize, out: &mut BTreeSet<String>) {
    if depth >= max_depth {
        return;
    }
    match val {
        Value::Object(map) => {
            for (k, v) in map {
                let seg = if looks_like_uid(k) { "<uid>" } else { k.as_str() };
                let safe_seg = sanitize_key_label(seg);
                let path = if prefix.is_empty() { safe_seg } else { format!("{prefix}.{safe_seg}") };
                out.insert(format!("{path}:{}", json_type_name(v)));
                collect_json_key_paths(v, &path, depth + 1, max_depth, out);
            }
        }
        Value::Array(arr) => {
            if let Some(first) = arr.first() {
                let path = format!("{prefix}[]");
                collect_json_key_paths(first, &path, depth + 1, max_depth, out);
            }
        }
        _ => {}
    }
}

fn json_type_name(v: &Value) -> &'static str {
    match v {
        Value::Null => "null",
        Value::Bool(_) => "bool",
        Value::Number(_) => "number",
        Value::String(_) => "string",
        Value::Array(_) => "array",
        Value::Object(_) => "object",
    }
}

pub(in crate::interop_corpus) fn file_name_ci(path: &str, target: &str) -> bool {
    Path::new(path).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(target))
}

pub(in crate::interop_corpus) fn parse_lazy_zip_cd(bytes: &[u8]) -> Result<LazyZipMeta, String> {
    let archive = RawZipArchive::from_slice(bytes).map_err(|_| String::from("zip_invalid_archive"))?;
    let hint = usize::try_from(archive.entries_hint()).map_err(|_| String::from("zip_entry_count_overflow"))?;
    if hint > MAX_ZIP_ENTRIES {
        return Err(String::from("zip_entry_limit_exceeded"));
    }
    let mut entries = Vec::with_capacity(hint.min(1024));
    let mut uses_zip64 = archive.entries_hint() >= u64::from(u16::MAX);
    let mut has_backslash_paths = false;
    let mut has_non_utf8_names = false;
    let mut compression_methods = BTreeSet::new();

    let mut iter = archive.entries();
    while let Some(header) = iter.next_entry().map_err(|_| String::from("zip_cd_corrupt_header"))? {
        if entries.len() >= MAX_ZIP_ENTRIES {
            return Err(String::from("zip_entry_limit_exceeded"));
        }
        let raw_name_bytes = header.file_path().as_bytes();
        let raw_name = match std::str::from_utf8(raw_name_bytes) {
            Ok(s) => s.to_owned(),
            Err(_) => {
                has_non_utf8_names = true;
                String::from_utf8_lossy(raw_name_bytes).into_owned()
            }
        };
        if raw_name.contains('\\') {
            has_backslash_paths = true;
        }
        let normalized_name = raw_name.replace('\\', "/");
        let is_dir = header.is_dir() || normalized_name.ends_with('/');
        let method = header.compression_method().as_u16();
        let comp_size = header.compressed_size_hint();
        let uncomp_size = header.uncompressed_size_hint();
        if comp_size >= u64::from(u32::MAX) || uncomp_size >= u64::from(u32::MAX) {
            uses_zip64 = true;
        }
        if !is_dir {
            compression_methods.insert(method);
        }
        entries.push(LazyZipEntry { normalized_name, method, expected_crc: header.crc32(), uncomp_size, wayfinder: header.wayfinder(), is_dir });
    }

    Ok(LazyZipMeta { entries, uses_zip64, has_backslash_paths, has_non_utf8_names, compression_methods })
}

pub(in crate::interop_corpus) fn read_lazy_entry(
    bytes: &[u8],
    entry: &LazyZipEntry,
    max_entry: usize,
    budget: &mut usize,
) -> Result<Vec<u8>, String> {
    let uncomp = usize::try_from(entry.uncomp_size).map_err(|_| String::from("entry_size_overflow"))?;
    if uncomp > max_entry || uncomp > *budget {
        return Err(String::from("entry_budget_exceeded"));
    }
    let archive = RawZipArchive::from_slice(bytes).map_err(|_| String::from("zip_invalid_archive"))?;
    let local = archive.get_entry(entry.wayfinder).map_err(|_| String::from("invalid_lfh"))?;
    let compressed = local.data();

    let out = match entry.method {
        0 => {
            if compressed.len() != uncomp {
                return Err(String::from("entry_size_mismatch_or_budget_exceeded"));
            }
            compressed.to_vec()
        }
        8 => {
            let cap = u64::try_from(uncomp.saturating_add(1)).unwrap_or(u64::MAX);
            let mut dec = DeflateDecoder::new(compressed).take(cap);
            let mut buf = Vec::with_capacity(uncomp.min(1024 * 1024));
            dec.read_to_end(&mut buf).map_err(|_| String::from("deflate_error"))?;
            buf
        }
        _ => return Err(String::from("unsupported_compression")),
    };
    if out.len() > max_entry || out.len() > *budget || out.len() != uncomp {
        return Err(String::from("entry_size_mismatch_or_budget_exceeded"));
    }
    if crc32fast::hash(&out) != entry.expected_crc {
        return Err(String::from("crc_mismatch"));
    }
    *budget = budget.saturating_sub(out.len());
    Ok(out)
}
