//! Structural observations for `.pzfx` XML and `.prism` ZIP archives (zero content leakage).

use std::collections::{BTreeMap, BTreeSet};
use std::io::Read;
use std::path::Path;

use flate2::read::DeflateDecoder;
use serde_json::{Map, Value, json};

use crate::scan_util::lower_ext;
use crate::text_decode::{decode_utf16, detect_bomless_utf16};
use crate::zip_read::{find_eocd, read_u16_le, read_u32_le};

use super::{
    MAX_XML_DEPTH, MAX_ZIP_CSV_PROBE_BYTES, MAX_ZIP_ENTRIES, MAX_ZIP_JSON_BYTES, MAX_ZIP_TOTAL_READ_BYTES, bump_count, bump_key, merge_counts,
};

/// Aggregate numeric distribution percentiles (min, p50, p95, max).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SizeDistribution {
    pub count: usize,
    pub min: u64,
    pub p50: u64,
    pub p95: u64,
    pub max: u64,
    pub total: u64,
}

impl SizeDistribution {
    #[must_use]
    pub fn from_samples(samples: &mut [u64]) -> Self {
        if samples.is_empty() {
            return Self::default();
        }
        samples.sort_unstable();
        let n = samples.len();
        let p50_idx = (n - 1) / 2;
        let p95_idx = ((n - 1) * 95) / 100;
        let total = samples.iter().copied().fold(0u64, u64::saturating_add);
        Self {
            count: n,
            min: samples.first().copied().unwrap_or(0),
            p50: samples.get(p50_idx).copied().unwrap_or(0),
            p95: samples.get(p95_idx).copied().unwrap_or(0),
            max: samples.last().copied().unwrap_or(0),
            total,
        }
    }

    pub(super) fn to_json(&self) -> Value {
        json!({
            "count": self.count,
            "min": self.min,
            "p50": self.p50,
            "p95": self.p95,
            "max": self.max,
            "total": self.total,
        })
    }
}

/// Structural CV 2-subcolumn diagnostic summary computed purely from aggregate statistics (never
/// stores raw cell values).
#[derive(Debug, Clone, Default)]
pub struct CvDiagnosticStats {
    pub cv_tables: usize,
    pub cv_y_columns: usize,
    pub declared_subcolumns_hist: BTreeMap<String, usize>,
    pub actual_subcolumns_hist: BTreeMap<usize, usize>,
    pub table_type_hist: BTreeMap<String, usize>,
    pub ev_format_hist: BTreeMap<String, usize>,
    pub numeric_pairs: usize,
    pub s1_gt_abs_s0_count: usize,
    pub s1_le_100_when_abs_s0_lt_0_1: usize,
    pub s1_gt_100_when_abs_s0_gt_1000: usize,
    pub s1_values_in_0_to_100: usize,
    pub log10_abs_s0_sum: f64,
    pub log10_s1_sum: f64,
    pub log10_s0_sq_sum: f64,
    pub log10_s1_sq_sum: f64,
    pub log10_cross_sum: f64,
    pub log10_pairs: usize,
    pub ratios_s1_over_abs_s0: Vec<f64>,
    pub abs_s0_samples: Vec<f64>,
    pub s1_samples: Vec<f64>,
}

impl CvDiagnosticStats {
    fn record_pair(&mut self, s0: f64, s1: f64) {
        if !s0.is_finite() || !s1.is_finite() {
            return;
        }
        self.numeric_pairs += 1;
        let a0 = s0.abs();
        self.abs_s0_samples.push(a0);
        self.s1_samples.push(s1);
        if s1 > a0 {
            self.s1_gt_abs_s0_count += 1;
        }
        if (0.0..=100.0).contains(&s1) {
            self.s1_values_in_0_to_100 += 1;
        }
        if a0 > 0.0 && a0 < 0.1 && s1 > 0.0 && s1 <= 100.0 {
            self.s1_le_100_when_abs_s0_lt_0_1 += 1;
        }
        if a0 > 1000.0 && s1 > 100.0 {
            self.s1_gt_100_when_abs_s0_gt_1000 += 1;
        }
        if a0 > 0.0 {
            self.ratios_s1_over_abs_s0.push(s1 / a0);
            if s1 > 0.0 {
                let lx = a0.log10();
                let ly = s1.log10();
                self.log10_abs_s0_sum += lx;
                self.log10_s1_sum += ly;
                self.log10_s0_sq_sum += lx * lx;
                self.log10_s1_sq_sum += ly * ly;
                self.log10_cross_sum += lx * ly;
                self.log10_pairs += 1;
            }
        }
    }

    pub(super) fn merge(&mut self, other: &Self) {
        self.cv_tables += other.cv_tables;
        self.cv_y_columns += other.cv_y_columns;
        merge_counts(&mut self.declared_subcolumns_hist, &other.declared_subcolumns_hist);
        merge_counts(&mut self.actual_subcolumns_hist, &other.actual_subcolumns_hist);
        merge_counts(&mut self.table_type_hist, &other.table_type_hist);
        merge_counts(&mut self.ev_format_hist, &other.ev_format_hist);
        self.numeric_pairs += other.numeric_pairs;
        self.s1_gt_abs_s0_count += other.s1_gt_abs_s0_count;
        self.s1_le_100_when_abs_s0_lt_0_1 += other.s1_le_100_when_abs_s0_lt_0_1;
        self.s1_gt_100_when_abs_s0_gt_1000 += other.s1_gt_100_when_abs_s0_gt_1000;
        self.s1_values_in_0_to_100 += other.s1_values_in_0_to_100;
        self.log10_abs_s0_sum += other.log10_abs_s0_sum;
        self.log10_s1_sum += other.log10_s1_sum;
        self.log10_s0_sq_sum += other.log10_s0_sq_sum;
        self.log10_s1_sq_sum += other.log10_s1_sq_sum;
        self.log10_cross_sum += other.log10_cross_sum;
        self.log10_pairs += other.log10_pairs;
        self.ratios_s1_over_abs_s0.extend_from_slice(&other.ratios_s1_over_abs_s0);
        self.abs_s0_samples.extend_from_slice(&other.abs_s0_samples);
        self.s1_samples.extend_from_slice(&other.s1_samples);
    }

    pub(super) fn log_log_slope_and_r(&self) -> (Option<f64>, Option<f64>) {
        if self.log10_pairs < 3 {
            return (None, None);
        }
        let n = self.log10_pairs as f64;
        let sxx = self.log10_s0_sq_sum - (self.log10_abs_s0_sum * self.log10_abs_s0_sum) / n;
        let syy = self.log10_s1_sq_sum - (self.log10_s1_sum * self.log10_s1_sum) / n;
        let sxy = self.log10_cross_sum - (self.log10_abs_s0_sum * self.log10_s1_sum) / n;
        let slope = if sxx > 1e-12 { Some(sxy / sxx) } else { None };
        let r = if sxx > 1e-12 && syy > 1e-12 { Some(sxy / (sxx * syy).sqrt()) } else { None };
        (slope, r)
    }

    pub(super) fn to_json(&self) -> Value {
        let (slope, corr) = self.log_log_slope_and_r();
        json!({
            "cv_tables": self.cv_tables,
            "cv_y_columns": self.cv_y_columns,
            "declared_subcolumns": self.declared_subcolumns_hist,
            "actual_subcolumns": self.actual_subcolumns_hist,
            "table_types": self.table_type_hist,
            "ev_formats": self.ev_format_hist,
            "numeric_pairs": self.numeric_pairs,
            "s1_gt_abs_s0_count": self.s1_gt_abs_s0_count,
            "s1_in_0_100_count": self.s1_values_in_0_to_100,
            "s1_le_100_when_abs_s0_lt_0_1": self.s1_le_100_when_abs_s0_lt_0_1,
            "s1_gt_100_when_abs_s0_gt_1000": self.s1_gt_100_when_abs_s0_gt_1000,
            "abs_s0_quantiles": f64_quantiles_json(&self.abs_s0_samples),
            "s1_quantiles": f64_quantiles_json(&self.s1_samples),
            "ratio_s1_over_abs_s0_quantiles": f64_quantiles_json(&self.ratios_s1_over_abs_s0),
            "log10_slope_s1_vs_abs_s0": slope,
            "log10_pearson_r": corr,
        })
    }
}

fn f64_quantiles_json(values: &[f64]) -> Value {
    if values.is_empty() {
        return json!(null);
    }
    let mut sorted: Vec<f64> = values.iter().copied().filter(|v| v.is_finite()).collect();
    if sorted.is_empty() {
        return json!(null);
    }
    sorted.sort_by(f64::total_cmp);
    let n = sorted.len();
    let at = |pct: usize| sorted.get(((n - 1) * pct) / 100).copied().unwrap_or(0.0);
    json!({
        "min": at(0),
        "p25": at(25),
        "p50": at(50),
        "p75": at(75),
        "max": at(100),
    })
}

/// Structural observation of a single `.pzfx` XML file (zero content/titles/filenames).
#[derive(Debug, Clone, Default)]
pub struct PzfxObservation {
    pub file_id: String,
    pub observed_at: String,
    pub source: String,
    pub record_id: String,
    pub licence: String,
    pub bytes: u64,
    pub encoding: String,
    pub root_shape: String,
    pub xml_schema_version: Option<String>,
    pub parse_error_class: Option<String>,
    pub has_doctype: bool,
    pub trailing_raw_bytes: usize,
    pub trailing_non_ws_bytes: usize,
    pub trailing_class: String,
    pub template_elements: usize,
    pub template_total_bytes: usize,
    pub template_body_classes: BTreeMap<String, usize>,
    pub top_level_children: Vec<String>,
    pub element_counts: BTreeMap<String, usize>,
    pub parent_child_pairs: BTreeSet<(String, String)>,
    pub element_attrs: BTreeMap<String, BTreeSet<String>>,
    pub parent_child_orders: BTreeMap<String, Vec<String>>,
    pub table_count: usize,
    pub huge_table_count: usize,
    pub table_type_hist: BTreeMap<String, usize>,
    pub y_format_hist: BTreeMap<String, usize>,
    pub y_format_subcols_hist: BTreeMap<String, usize>,
    pub x_format_hist: BTreeMap<String, usize>,
    pub x_ev_format_hist: BTreeMap<String, usize>,
    pub x_ev_subcols_hist: BTreeMap<String, usize>,
    pub replicates_hist: BTreeMap<String, usize>,
    pub color_attr_names: BTreeMap<String, usize>,
    pub x_progression_attr_names: BTreeMap<String, usize>,
    pub excluded_attr_values: BTreeMap<String, usize>,
    pub rich_text_tags: BTreeMap<String, usize>,
    pub has_symbol_font: bool,
    pub has_subcolumn_titles: bool,
    pub has_decimals_attr: bool,
    pub table_seq_ref_count: usize,
    pub table_seq_direct_table_count: usize,
    pub table_seq_selected_values: BTreeMap<String, usize>,
    pub info_seq_ref_count: usize,
    pub info_seq_direct_info_count: usize,
    pub info_seq_selected_values: BTreeMap<String, usize>,
    pub info_constant_shapes: BTreeMap<String, usize>,
    pub huge_table_dims: Vec<(usize, usize, usize, String)>,
    pub max_regular_table_ycols: usize,
    pub max_regular_table_subcols: usize,
    pub cv_diagnostics: CvDiagnosticStats,
}

impl PzfxObservation {
    pub(super) fn to_ledger_json(&self) -> Value {
        json!({
            "file_id": self.file_id,
            "observed_at": self.observed_at,
            "source": self.source,
            "record_id": self.record_id,
            "licence": self.licence,
            "bytes": self.bytes,
            "encoding": self.encoding,
            "root_shape": self.root_shape,
            "xml_schema_version": self.xml_schema_version,
            "parse_error_class": self.parse_error_class,
            "has_doctype": self.has_doctype,
            "trailing_raw_bytes": self.trailing_raw_bytes,
            "trailing_non_ws_bytes": self.trailing_non_ws_bytes,
            "trailing_class": self.trailing_class,
            "template_elements": self.template_elements,
            "template_total_bytes": self.template_total_bytes,
            "template_body_classes": self.template_body_classes,
            "top_level_children": self.top_level_children,
            "table_count": self.table_count,
            "huge_table_count": self.huge_table_count,
            "table_types": self.table_type_hist,
            "y_formats": self.y_format_hist,
            "y_format_subcols": self.y_format_subcols_hist,
            "x_formats": self.x_format_hist,
            "x_ev_formats": self.x_ev_format_hist,
            "table_seq_refs": self.table_seq_ref_count,
            "table_seq_direct_tables": self.table_seq_direct_table_count,
            "table_seq_selected": self.table_seq_selected_values,
            "info_seq_refs": self.info_seq_ref_count,
            "info_seq_direct_infos": self.info_seq_direct_info_count,
            "has_symbol_font": self.has_symbol_font,
            "has_subcolumn_titles": self.has_subcolumn_titles,
            "has_decimals_attr": self.has_decimals_attr,
            "excluded_attr_values": self.excluded_attr_values,
            "rich_text_tags": self.rich_text_tags,
            "info_constant_shapes": self.info_constant_shapes,
        })
    }
}

/// Inspect a `.pzfx` payload structurally (pure Rust, zero content leakage).
/// Returns `None` if `bytes` begins with `PCFF` (legacy binary `.pzf`, unsupported by design).
#[must_use]
pub fn observe_pzfx_bytes(bytes: &[u8], file_id: &str, observed_at: &str, source: &str, record_id: &str, licence: &str) -> Option<PzfxObservation> {
    if bytes.starts_with(b"PCFF") {
        return None;
    }
    let mut obs = PzfxObservation {
        file_id: file_id.to_owned(),
        observed_at: observed_at.to_owned(),
        source: source.to_owned(),
        record_id: record_id.to_owned(),
        licence: licence.to_owned(),
        bytes: bytes.len() as u64,
        trailing_class: String::from("none"),
        ..PzfxObservation::default()
    };
    let (encoding, text) = decode_xml_for_observation(bytes);
    obs.encoding = encoding;
    scan_pzfx_xml_structure(&text, &mut obs);
    Some(obs)
}

fn decode_xml_for_observation(bytes: &[u8]) -> (String, String) {
    if let Some(rest) = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF])
        && let Ok(s) = std::str::from_utf8(rest)
    {
        return (String::from("utf-8-bom"), s.to_owned());
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        return (String::from("utf-16-le-bom"), decode_utf16(rest, true));
    }
    if let Some(rest) = bytes.strip_prefix(&[0xFE, 0xFF]) {
        return (String::from("utf-16-be-bom"), decode_utf16(rest, false));
    }
    if let Some(le) = detect_bomless_utf16(bytes) {
        let label = if le { "utf-16-le-nobom" } else { "utf-16-be-nobom" };
        return (String::from(label), decode_utf16(bytes, le));
    }
    if let Ok(s) = std::str::from_utf8(bytes) {
        let label = xml_declared_encoding(bytes).unwrap_or_else(|| String::from("utf-8"));
        return (label, s.to_owned());
    }
    let declared = xml_declared_encoding(bytes).unwrap_or_else(|| String::from("non-utf8-unknown"));
    let decoded = match declared.as_str() {
        "windows-1252" | "cp1252" => decode_cp1252_for_observation(bytes),
        _ => bytes.iter().map(|&b| char::from(b)).collect(),
    };
    (declared, decoded)
}

fn xml_declared_encoding(bytes: &[u8]) -> Option<String> {
    let trimmed = bytes.trim_ascii_start();
    curvebook_format::xml::extract_xml_decl_encoding(trimmed).map(|s| s.trim().to_ascii_lowercase()).filter(|s| !s.is_empty())
}

pub(super) fn decode_cp1252_for_observation(bytes: &[u8]) -> String {
    curvebook_format::xml::decode_windows_1252_lossy(bytes)
}

fn xml_tag_end(s: &str) -> Option<usize> {
    curvebook_format::xml::find_xml_tag_end(s)
}

fn xml_tag_header(header: &str) -> (String, Vec<(String, String)>) {
    curvebook_format::xml::parse_xml_tag_header(header)
}

fn local_xml_name(raw: &str) -> &str {
    curvebook_format::xml::local_name(raw)
}
#[derive(Debug, Default)]
struct ActiveTableState {
    is_huge: bool,
    table_type: String,
    ev_format: String,
    subcolumns_attr: String,
    x_ev_format: String,
    y_col_count: usize,
    in_y_col: bool,
    in_x_col: bool,
    cur_y_subcols: usize,
    cur_x_subcols: usize,
    max_subcols: usize,
    max_rows: usize,
    cur_subcol_rows: usize,
    is_cv_table: bool,
    cur_y_col_subcol_nums: Vec<Vec<Option<f64>>>,
    cur_subcol_idx: Option<usize>,
    in_d_cell: bool,
    d_buf: String,
}

#[derive(Debug, Default)]
struct ActiveConstantState {
    in_constant: bool,
    in_value: bool,
    value_buf: String,
    attr_value: Option<String>,
}

struct PzfxScanState<'a> {
    obs: &'a mut PzfxObservation,
    stack: Vec<String>,
    root_raw_name: Option<String>,
    table: Option<ActiveTableState>,
    constant: ActiveConstantState,
    in_title_or_note: usize,
}

impl PzfxScanState<'_> {
    fn push_text(&mut self, chunk: &str) {
        if let Some(t) = self.table.as_mut()
            && t.in_d_cell
        {
            t.d_buf.push_str(chunk);
        }
        if self.constant.in_value {
            self.constant.value_buf.push_str(chunk);
        }
    }
}

fn scan_pzfx_xml_structure(text: &str, obs: &mut PzfxObservation) {
    let bytes = text.as_bytes();
    let mut state =
        PzfxScanState { obs, stack: Vec::new(), root_raw_name: None, table: None, constant: ActiveConstantState::default(), in_title_or_note: 0 };
    let mut pos = 0usize;
    let mut root_closed_at: Option<usize> = None;

    while pos < bytes.len() {
        let Some(rel_lt) = text.get(pos..).and_then(|s| s.find('<')) else {
            state.push_text(text.get(pos..).unwrap_or(""));
            break;
        };
        let lt = pos + rel_lt;
        if lt > pos {
            state.push_text(text.get(pos..lt).unwrap_or(""));
        }
        let tail = text.get(lt..).unwrap_or("");
        if tail.starts_with("<!--") {
            let Some(end_rel) = tail.find("-->") else {
                state.obs.parse_error_class = Some(String::from("unclosed_comment"));
                return;
            };
            pos = lt + end_rel + 3;
            continue;
        }
        if tail.starts_with("<![CDATA[") {
            let Some(end_rel) = tail.find("]]>") else {
                state.obs.parse_error_class = Some(String::from("unclosed_cdata"));
                return;
            };
            state.push_text(tail.get(9..end_rel).unwrap_or(""));
            pos = lt + end_rel + 3;
            continue;
        }
        if tail.starts_with("<?") {
            let Some(end_rel) = tail.find("?>") else {
                state.obs.parse_error_class = Some(String::from("unclosed_pi"));
                return;
            };
            pos = lt + end_rel + 2;
            continue;
        }
        if tail.starts_with("<!") {
            let head_upper = tail.get(..tail.len().min(16)).unwrap_or("").to_ascii_uppercase();
            if head_upper.starts_with("<!DOCTYPE") || head_upper.starts_with("<!ENTITY") {
                state.obs.has_doctype = true;
            }
            let Some(gt_rel) = xml_tag_end(tail) else {
                state.obs.parse_error_class = Some(String::from("unclosed_decl"));
                return;
            };
            pos = lt + gt_rel + 1;
            continue;
        }
        let Some(gt_rel) = xml_tag_end(tail) else {
            state.obs.parse_error_class = Some(String::from("unclosed_tag"));
            return;
        };
        let tag_inner = tail.get(1..gt_rel).unwrap_or("").trim();
        let next_pos = lt + gt_rel + 1;
        if let Some(close_name_raw) = tag_inner.strip_prefix('/') {
            handle_end_tag(&mut state, close_name_raw.trim());
            pos = next_pos;
            if state.root_raw_name.is_some() && state.stack.is_empty() {
                root_closed_at = Some(pos);
                break;
            }
            continue;
        }
        let self_closing = tag_inner.ends_with('/');
        let header = if self_closing { tag_inner.trim_end_matches('/').trim_end() } else { tag_inner };
        let (raw_name, attrs) = xml_tag_header(header);
        if raw_name.is_empty() {
            state.obs.parse_error_class = Some(String::from("empty_tag_name"));
            return;
        }
        if state.stack.len() >= MAX_XML_DEPTH {
            state.obs.parse_error_class = Some(String::from("max_depth_exceeded"));
            return;
        }
        let local = local_xml_name(&raw_name);
        let skip_template = local == "Template" && !self_closing;
        handle_start_tag(&mut state, &raw_name, local, &attrs, self_closing);
        if skip_template {
            if let Some((after_close, body_len, body_class)) = skip_opaque_template_body(text, next_pos, &raw_name) {
                state.obs.template_elements += 1;
                state.obs.template_total_bytes = state.obs.template_total_bytes.saturating_add(body_len);
                bump_count(&mut state.obs.template_body_classes, body_class);
                handle_end_tag(&mut state, &raw_name);
                pos = after_close;
            } else {
                state.obs.parse_error_class = Some(String::from("unclosed_template"));
                return;
            }
        } else {
            pos = next_pos;
        }
        if state.root_raw_name.is_some() && state.stack.is_empty() {
            root_closed_at = Some(pos);
            break;
        }
    }

    let missing_root = state.root_raw_name.is_none();
    drop(state);

    match root_closed_at {
        Some(end_pos) => {
            let trailing = text.get(end_pos..).unwrap_or("");
            obs.trailing_raw_bytes = trailing.len();
            let non_ws = trailing.bytes().filter(|b| !b.is_ascii_whitespace()).count();
            obs.trailing_non_ws_bytes = non_ws;
            obs.trailing_class = classify_trailing_slice(trailing.as_bytes(), non_ws);
        }
        None => {
            if obs.parse_error_class.is_none() {
                obs.parse_error_class = Some(if missing_root { String::from("missing_root_element") } else { String::from("unclosed_root_element") });
            }
        }
    }
}

fn classify_trailing_slice(trailing: &[u8], non_ws: usize) -> String {
    if trailing.is_empty() {
        return String::from("none");
    }
    if non_ws == 0 {
        return String::from("whitespace_only");
    }
    if trailing.iter().any(|&b| b == 0 || (b < 0x20 && !b.is_ascii_whitespace())) { String::from("binary") } else { String::from("text") }
}

fn skip_opaque_template_body(text: &str, body_start: usize, raw_open_name: &str) -> Option<(usize, usize, String)> {
    let rest = text.get(body_start..)?;
    let close_prefix = format!("</{raw_open_name}");
    let mut scan = 0usize;
    let (close_idx, close_end) = loop {
        let rel = rest.get(scan..)?.find(&close_prefix)?;
        let candidate = scan + rel;
        let after_name = candidate + close_prefix.len();
        let tail = rest.get(after_name..)?;
        let ws_len = tail.len() - tail.trim_start_matches([' ', '\t', '\r', '\n']).len();
        if tail.as_bytes().get(ws_len) == Some(&b'>') {
            break (candidate, after_name + ws_len + 1);
        }
        scan = after_name;
    };
    let body = rest.get(..close_idx)?;
    let trimmed = body.trim();
    let class = if trimmed.is_empty() {
        "empty"
    } else if trimmed.starts_with('<') {
        "xml_markup"
    } else if trimmed.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=' | b'\r' | b'\n' | b' ' | b'\t')) {
        "base64_or_ascii_token"
    } else if body.bytes().any(|b| b == 0 || b >= 0x80) {
        "binary_or_non_ascii"
    } else {
        "other_text"
    };
    Some((body_start + close_end, body.len(), String::from(class)))
}

/// Inline mixed-content rich-text parents whose child tag order reflects user prose rather than
/// XML container schema order (for example `H<SUB>2</SUB>O <I>in vitro</I>` vs `<I>V</I><SUB>max</SUB>`).
fn is_mixed_content_rich_text_parent(parent: &str) -> bool {
    matches!(
        parent,
        "Title"
            | "d"
            | "FloatingNote"
            | "Font"
            | "Notes"
            | "Note"
            | "Value"
            | "Description"
            | "B"
            | "I"
            | "U"
            | "SUP"
            | "SUB"
            | "b"
            | "i"
            | "u"
            | "sup"
            | "sub"
    )
}

fn attr_val<'a>(attrs: &'a [(String, String)], key: &str) -> Option<&'a str> {
    attrs.iter().find(|(k, _)| local_xml_name(k) == key).map(|(_, v)| v.as_str())
}

fn xml_schema_version_attr(attrs: &[(String, String)]) -> Option<String> {
    attr_val(attrs, "PrismXMLVersion")
        .or_else(|| attr_val(attrs, "SchemaVersion"))
        .or_else(|| attr_val(attrs, "Version"))
        .map(|ver| ver.trim().to_owned())
}

fn handle_start_tag(state: &mut PzfxScanState<'_>, raw_name: &str, local: &str, attrs: &[(String, String)], self_closing: bool) {
    let is_root = state.root_raw_name.is_none();
    let canonical_tag = if is_root {
        state.root_raw_name = Some(raw_name.to_owned());
        state.obs.root_shape = if local == "PrismFile" {
            String::from("bare_root")
        } else if local.ends_with("PrismFile") {
            String::from("prefixed_standard_root")
        } else if local.eq_ignore_ascii_case("stylesheet") {
            String::from("xslt_wrapped_root")
        } else {
            String::from("other_root")
        };
        if let Some(ver) = xml_schema_version_attr(attrs) {
            state.obs.xml_schema_version = Some(ver);
        }
        String::from("<Root>")
    } else if local.ends_with("PrismFile") {
        if state.obs.xml_schema_version.is_none()
            && let Some(ver) = xml_schema_version_attr(attrs)
        {
            state.obs.xml_schema_version = Some(ver);
        }
        String::from("<InnerRoot>")
    } else {
        local.to_owned()
    };

    if let Some(parent) = state.stack.last() {
        if state.stack.len() == 1 {
            state.obs.top_level_children.push(canonical_tag.clone());
        }
        state.obs.parent_child_pairs.insert((parent.clone(), canonical_tag.clone()));
        if !is_mixed_content_rich_text_parent(parent) {
            let order = state.obs.parent_child_orders.entry(parent.clone()).or_default();
            if !order.contains(&canonical_tag) {
                order.push(canonical_tag.clone());
            }
        }
    }
    bump_count(&mut state.obs.element_counts, canonical_tag.clone());
    let attr_set = state.obs.element_attrs.entry(canonical_tag.clone()).or_default();
    for (k, _) in attrs {
        attr_set.insert(local_xml_name(k).to_owned());
    }

    if local == "Template" && self_closing {
        state.obs.template_elements += 1;
        bump_key(&mut state.obs.template_body_classes, "empty");
    }

    observe_sequence_start(state, local, attrs);
    observe_table_start(state, local, attrs, self_closing);
    observe_rich_text_and_info_start(state, local, attrs, self_closing);

    if !self_closing {
        state.stack.push(canonical_tag);
    }
}

fn observe_sequence_start(state: &mut PzfxScanState<'_>, local: &str, attrs: &[(String, String)]) {
    let parent = state.stack.last().map(String::as_str);
    match (parent, local) {
        (Some("TableSequence" | "HugeTableSequence"), "Ref") => {
            state.obs.table_seq_ref_count += 1;
            if let Some(sel) = attr_val(attrs, "Selected") {
                bump_key(&mut state.obs.table_seq_selected_values, sel.trim());
            }
        }
        (Some("TableSequence" | "HugeTableSequence"), "Table" | "HugeTable") => {
            state.obs.table_seq_direct_table_count += 1;
        }
        (Some("InfoSequence"), "Ref") => {
            state.obs.info_seq_ref_count += 1;
            if let Some(sel) = attr_val(attrs, "Selected") {
                bump_key(&mut state.obs.info_seq_selected_values, sel.trim());
            }
        }
        (Some("InfoSequence"), "Info") => {
            state.obs.info_seq_direct_info_count += 1;
        }
        _ => {}
    }
}

fn observe_table_start(state: &mut PzfxScanState<'_>, local: &str, attrs: &[(String, String)], self_closing: bool) {
    if matches!(local, "Table" | "HugeTable" | "Table1024") {
        begin_table_observation(state, local, attrs, self_closing);
        return;
    }
    observe_table_child_start(state, local, attrs, self_closing);
}

fn record_table_meta_attrs(obs: &mut PzfxObservation, elem_prefix: Option<&str>, attrs: &[(String, String)]) {
    let key_for = |lk: &str| match elem_prefix {
        Some(prefix) => format!("{prefix}@{lk}"),
        None => lk.to_owned(),
    };
    for (k, _) in attrs {
        let lk = local_xml_name(k);
        if lk == "Decimals" {
            obs.has_decimals_attr = true;
        }
        if lk.to_ascii_lowercase().contains("color") {
            bump_count(&mut obs.color_attr_names, key_for(lk));
        }
        if matches!(lk, "XStart" | "XInterval" | "XStep" | "XIncrement" | "XAdvanced" | "XUnits" | "Units") {
            bump_count(&mut obs.x_progression_attr_names, key_for(lk));
        }
    }
}

fn begin_table_observation(state: &mut PzfxScanState<'_>, local: &str, attrs: &[(String, String)], self_closing: bool) {
    let is_huge = matches!(local, "HugeTable" | "Table1024");
    if is_huge {
        state.obs.huge_table_count += 1;
    } else {
        state.obs.table_count += 1;
    }
    let base_table_type = attr_val(attrs, "TableType").unwrap_or("<missing>").trim();
    let table_type = match attr_val(attrs, "ExtTableType").map(str::trim).filter(|s| !s.is_empty()) {
        Some(ext) => format!("{base_table_type}|Ext={ext}"),
        None => base_table_type.to_owned(),
    };
    let attr_or_missing = |key: &str| attr_val(attrs, key).unwrap_or("<missing>").trim().to_owned();
    let y_format = attr_or_missing("YFormat");
    let ev_format = attr_or_missing("EVFormat");
    let x_format = attr_or_missing("XFormat");
    let x_ev_format = attr_or_missing("XEVFormat");
    let subcols = attr_or_missing("Subcolumns");
    let reps = attr_or_missing("Replicates");

    bump_count(&mut state.obs.table_type_hist, table_type.clone());
    bump_count(&mut state.obs.y_format_hist, y_format.clone());
    bump_count(&mut state.obs.y_format_subcols_hist, format!("{y_format}|Subcolumns={subcols}|Replicates={reps}"));
    if x_format != "<missing>" {
        bump_count(&mut state.obs.x_format_hist, x_format);
    }
    if x_ev_format != "<missing>" {
        bump_count(&mut state.obs.x_ev_format_hist, x_ev_format.clone());
    }
    if reps != "<missing>" {
        bump_count(&mut state.obs.replicates_hist, reps);
    }
    record_table_meta_attrs(state.obs, None, attrs);
    let is_cv = y_format.eq_ignore_ascii_case("CV") || y_format.eq_ignore_ascii_case("CVN");
    let tbl =
        ActiveTableState { is_huge, table_type, ev_format, subcolumns_attr: subcols, x_ev_format, is_cv_table: is_cv, ..ActiveTableState::default() };
    if !self_closing {
        state.table = Some(tbl);
    }
}

fn observe_table_child_start(state: &mut PzfxScanState<'_>, local: &str, attrs: &[(String, String)], self_closing: bool) {
    let Some(t) = state.table.as_mut() else {
        return;
    };
    record_table_meta_attrs(state.obs, Some(local), attrs);
    match local {
        "YColumn" => {
            t.y_col_count += 1;
            if !self_closing {
                t.in_y_col = true;
                t.cur_y_subcols = 0;
                t.cur_y_col_subcol_nums.clear();
            }
        }
        "XColumn" | "XAdvancedColumn" => {
            if !self_closing {
                t.in_x_col = true;
                t.cur_x_subcols = 0;
            }
        }
        "Subcolumn" => {
            if t.in_y_col {
                t.cur_y_subcols += 1;
                t.cur_subcol_rows = 0;
                if t.is_cv_table && !self_closing {
                    let idx = t.cur_y_col_subcol_nums.len();
                    t.cur_y_col_subcol_nums.push(Vec::new());
                    t.cur_subcol_idx = Some(idx);
                }
            } else if t.in_x_col {
                t.cur_x_subcols += 1;
                t.cur_subcol_rows = 0;
            }
        }
        "SubColumnTitles" => {
            state.obs.has_subcolumn_titles = true;
        }
        "Title" if state.stack.last().map(String::as_str) == Some("Subcolumn") => {
            state.obs.has_subcolumn_titles = true;
        }
        "d" => {
            t.cur_subcol_rows += 1;
            if t.cur_subcol_rows > t.max_rows {
                t.max_rows = t.cur_subcol_rows;
            }
            if let Some(ex) = attr_val(attrs, "Excluded") {
                bump_key(&mut state.obs.excluded_attr_values, ex.trim());
            }
            if t.is_cv_table && t.cur_subcol_idx.is_some() {
                if self_closing {
                    if let Some(idx) = t.cur_subcol_idx
                        && let Some(vec) = t.cur_y_col_subcol_nums.get_mut(idx)
                    {
                        vec.push(None);
                    }
                } else {
                    t.in_d_cell = true;
                    t.d_buf.clear();
                }
            }
        }
        _ => {}
    }
}

fn observe_rich_text_and_info_start(state: &mut PzfxScanState<'_>, local: &str, attrs: &[(String, String)], self_closing: bool) {
    if matches!(local, "Title" | "Note" | "Notes" | "Description") && !self_closing {
        state.in_title_or_note += 1;
    } else if state.in_title_or_note > 0 && matches!(local, "b" | "i" | "u" | "sup" | "sub" | "Font" | "br" | "B" | "I" | "U" | "Sup" | "Sub") {
        bump_key(&mut state.obs.rich_text_tags, local);
        if local == "Font"
            && let Some(face) = attr_val(attrs, "Face")
            && face.trim().eq_ignore_ascii_case("symbol")
        {
            state.obs.has_symbol_font = true;
        }
    }

    if local == "Constant" {
        let attr_v = attr_val(attrs, "Value").map(str::to_owned);
        if self_closing {
            if let Some(v) = attr_v {
                record_info_constant_shape(state.obs, &v);
            }
        } else {
            state.constant = ActiveConstantState { in_constant: true, in_value: false, value_buf: String::new(), attr_value: attr_v };
        }
    } else if state.constant.in_constant && local == "Value" && !self_closing {
        state.constant.in_value = true;
        state.constant.value_buf.clear();
    }
}

fn handle_end_tag(state: &mut PzfxScanState<'_>, close_raw: &str) {
    let local = local_xml_name(close_raw);
    if matches!(local, "Title" | "Note" | "Notes" | "Description") {
        state.in_title_or_note = state.in_title_or_note.saturating_sub(1);
    }

    if local == "Value" && state.constant.in_value {
        state.constant.in_value = false;
        let v = std::mem::take(&mut state.constant.value_buf);
        record_info_constant_shape(state.obs, &v);
        state.constant.attr_value = None;
    } else if local == "Constant" && state.constant.in_constant {
        if let Some(v) = state.constant.attr_value.take() {
            record_info_constant_shape(state.obs, &v);
        }
        state.constant.in_constant = false;
    }

    if let Some(t) = state.table.as_mut() {
        match local {
            "d" if t.in_d_cell => {
                t.in_d_cell = false;
                let parsed = parse_lenient_f64(t.d_buf.trim());
                if let Some(idx) = t.cur_subcol_idx
                    && let Some(vec) = t.cur_y_col_subcol_nums.get_mut(idx)
                {
                    vec.push(parsed);
                }
                t.d_buf.clear();
            }
            "Subcolumn" => {
                t.cur_subcol_idx = None;
            }
            "YColumn" if t.in_y_col => {
                t.in_y_col = false;
                if t.cur_y_subcols > t.max_subcols {
                    t.max_subcols = t.cur_y_subcols;
                }
                if t.is_cv_table {
                    state.obs.cv_diagnostics.cv_y_columns += 1;
                    bump_count(&mut state.obs.cv_diagnostics.actual_subcolumns_hist, t.cur_y_subcols);
                    if let (Some(c0), Some(c1)) = (t.cur_y_col_subcol_nums.first(), t.cur_y_col_subcol_nums.get(1)) {
                        for (a, b) in c0.iter().zip(c1.iter()) {
                            if let (Some(v0), Some(v1)) = (*a, *b) {
                                state.obs.cv_diagnostics.record_pair(v0, v1);
                            }
                        }
                    }
                    t.cur_y_col_subcol_nums.clear();
                }
            }
            "XColumn" | "XAdvancedColumn" if t.in_x_col => {
                t.in_x_col = false;
                if t.x_ev_format != "<missing>" {
                    bump_count(&mut state.obs.x_ev_subcols_hist, format!("{}|actual_subcols={}", t.x_ev_format, t.cur_x_subcols));
                }
            }
            "Table" | "HugeTable" | "Table1024" => {
                if let Some(finished) = state.table.take() {
                    if finished.is_cv_table {
                        state.obs.cv_diagnostics.cv_tables += 1;
                        bump_count(&mut state.obs.cv_diagnostics.declared_subcolumns_hist, finished.subcolumns_attr);
                        bump_key(&mut state.obs.cv_diagnostics.table_type_hist, &finished.table_type);
                        bump_count(&mut state.obs.cv_diagnostics.ev_format_hist, finished.ev_format);
                    }
                    if finished.is_huge {
                        state.obs.huge_table_dims.push((finished.y_col_count, finished.max_subcols, finished.max_rows, finished.table_type));
                    } else {
                        state.obs.max_regular_table_ycols = state.obs.max_regular_table_ycols.max(finished.y_col_count);
                        state.obs.max_regular_table_subcols = state.obs.max_regular_table_subcols.max(finished.max_subcols);
                    }
                }
            }
            _ => {}
        }
    }

    if state.stack.len() == 1 {
        if state.root_raw_name.as_deref().is_some_and(|r| local_xml_name(r) == local) {
            state.stack.pop();
        }
    } else if state.stack.last().is_some_and(|top| top == local || (local.ends_with("PrismFile") && top == "<InnerRoot>")) {
        state.stack.pop();
    } else if let Some(pos) = state.stack.iter().rposition(|top| top == local) {
        state.stack.truncate(pos);
    }
}

fn record_info_constant_shape(obs: &mut PzfxObservation, raw: &str) {
    let trimmed = raw.trim();
    let shape = if trimmed.is_empty() {
        "empty"
    } else if is_strict_iso_date(trimmed) {
        "iso_date"
    } else if parse_lenient_f64(trimmed).is_some() {
        "number"
    } else {
        "other_text"
    };
    bump_key(&mut obs.info_constant_shapes, shape);
}

fn is_strict_iso_date(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 10 && b.get(4) == Some(&b'-') && b.get(7) == Some(&b'-') && b.iter().enumerate().all(|(i, c)| matches!(i, 4 | 7) || c.is_ascii_digit())
}

fn parse_lenient_f64(s: &str) -> Option<f64> {
    if s.is_empty() {
        return None;
    }
    if let Ok(v) = s.parse::<f64>()
        && v.is_finite()
    {
        return Some(v);
    }
    if s.contains(',') && !s.contains('.') {
        let normalized = s.replace(',', ".");
        if let Ok(v) = normalized.parse::<f64>()
            && v.is_finite()
        {
            return Some(v);
        }
    }
    None
}

// ================================================================================================
// Lazy ZIP64 + JSON Structural Observer for `.prism` containers
// ================================================================================================

const ZIP_CD_SIG: [u8; 4] = [0x50, 0x4b, 0x01, 0x02];
const ZIP_LFH_SIG: [u8; 4] = [0x50, 0x4b, 0x03, 0x04];
const ZIP64_LOCATOR_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x07];
const ZIP64_EOCD_SIG: [u8; 4] = [0x50, 0x4b, 0x06, 0x06];

#[derive(Debug, Clone)]
pub(super) struct LazyZipEntry {
    normalized_name: String,
    method: u16,
    expected_crc: u32,
    comp_size: u64,
    pub(super) uncomp_size: u64,
    lfh_offset: u64,
    is_dir: bool,
}

#[derive(Debug)]
pub(super) struct LazyZipMeta {
    pub(super) entries: Vec<LazyZipEntry>,
    uses_zip64: bool,
    has_backslash_paths: bool,
    has_non_utf8_names: bool,
    compression_methods: BTreeSet<u16>,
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

    pub(super) fn merge(&mut self, other: &Self) {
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

    pub(super) fn to_json(&self) -> Value {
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
    pub(super) fn to_ledger_json(&self) -> Value {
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
            return obs;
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
    inspect_archive_json_and_csv(bytes, &file_entries, &mut read_budget, &mut obs);
    obs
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

fn inspect_archive_json_and_csv(bytes: &[u8], entries: &[&LazyZipEntry], read_budget: &mut usize, obs: &mut ArchiveObservation) {
    let doc_entry = entries.iter().copied().find(|e| file_name_ci(&e.normalized_name, "document.json"));
    let manifest_entry = entries.iter().copied().find(|e| file_name_ci(&e.normalized_name, "manifest.json"));

    let mut role_ids: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
    let mut analysis_preferred_results: BTreeSet<String> = BTreeSet::new();

    if let Some(de) = doc_entry {
        match read_lazy_entry(bytes, de, MAX_ZIP_JSON_BYTES, read_budget) {
            Ok(raw) => match serde_json::from_slice::<Value>(&raw) {
                Ok(val) => {
                    obs.dialect = classify_document_json_dialect(&val);
                    inspect_document_json(&val, obs, &mut role_ids);
                }
                Err(_) => {
                    obs.dialect = String::from("invalid_document_json");
                }
            },
            Err(class) => {
                obs.dialect = format!("unreadable_document_json:{class}");
            }
        }
    } else if manifest_entry.is_some() {
        obs.dialect = String::from("manifest_json_generic");
    } else {
        obs.dialect = String::from("no_document_json");
    }

    // Inspect remaining JSON entries (capped by read_budget).
    let mut data_table_probes: Vec<ArchiveTableProbe> = Vec::new();
    for &entry in entries {
        if lower_ext(&entry.normalized_name) != "json" {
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
        let role = classify_json_entry_role(&entry.normalized_name, &val, &role_ids, &analysis_preferred_results);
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
    }

    // Probe CSVs linked to observed data tables for headerless vs headered, X vs row-title order,
    // and high_low / cv storage diagnostics.
    for probe in data_table_probes {
        let csv_entry =
            entries.iter().copied().find(|e| lower_ext(&e.normalized_name) == "csv" && path_has_segment_or_stem(&e.normalized_name, &probe.uid));
        let Some(ce) = csv_entry else {
            continue;
        };
        let Ok(raw_csv) = read_lazy_entry(bytes, ce, MAX_ZIP_CSV_PROBE_BYTES, read_budget) else {
            continue;
        };
        let Ok(csv_text) = std::str::from_utf8(&raw_csv) else {
            continue;
        };
        probe_archive_csv(csv_text, &probe.data_format, probe.has_x, probe.has_row_titles, obs);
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

pub(super) fn split_csv_probe_fields(line: &str) -> Vec<String> {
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

fn classify_json_entry_role(path: &str, val: &Value, role_ids: &BTreeMap<String, BTreeSet<String>>, preferred_results: &BTreeSet<String>) -> String {
    for id in preferred_results {
        if path_has_segment_or_stem(path, id) {
            return String::from("preferred_result_json");
        }
    }
    for (role, ids) in role_ids {
        if ids.iter().any(|id| path_has_segment_or_stem(path, id)) {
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

pub(super) fn file_name_ci(path: &str, target: &str) -> bool {
    Path::new(path).file_name().and_then(|n| n.to_str()).is_some_and(|n| n.eq_ignore_ascii_case(target))
}

fn path_has_segment_or_stem(path: &str, id: &str) -> bool {
    if id.is_empty() {
        return false;
    }
    for seg in path.split('/') {
        if seg == id {
            return true;
        }
        if let Some(stem) = Path::new(seg).file_stem().and_then(|s| s.to_str())
            && stem == id
        {
            return true;
        }
    }
    false
}

pub(super) fn parse_lazy_zip_cd(bytes: &[u8]) -> Result<LazyZipMeta, String> {
    let eocd = find_eocd(bytes)?;
    let mut total_entries = u64::from(read_u16_le(bytes, eocd + 10)?);
    let mut cd_size = u64::from(read_u32_le(bytes, eocd + 12)?);
    let mut cd_offset = u64::from(read_u32_le(bytes, eocd + 16)?);
    let mut uses_zip64 = false;

    if total_entries == u64::from(u16::MAX) || cd_size == u64::from(u32::MAX) || cd_offset == u64::from(u32::MAX) {
        uses_zip64 = true;
        if eocd < 20 {
            return Err(String::from("zip64_missing_locator"));
        }
        let loc = eocd - 20;
        if bytes.get(loc..loc + 4) != Some(ZIP64_LOCATOR_SIG.as_slice()) {
            return Err(String::from("zip64_invalid_locator"));
        }
        let z64_off = usize::try_from(zip_u64(bytes, loc + 8)?).map_err(|_| String::from("zip64_offset_overflow"))?;
        if bytes.get(z64_off..z64_off + 4) != Some(ZIP64_EOCD_SIG.as_slice()) {
            return Err(String::from("zip64_invalid_eocd"));
        }
        total_entries = zip_u64(bytes, z64_off + 32)?;
        cd_size = zip_u64(bytes, z64_off + 40)?;
        cd_offset = zip_u64(bytes, z64_off + 48)?;
    }

    let entry_count = usize::try_from(total_entries).map_err(|_| String::from("zip_entry_count_overflow"))?;
    if entry_count > MAX_ZIP_ENTRIES {
        return Err(String::from("zip_entry_limit_exceeded"));
    }
    let cd_start = usize::try_from(cd_offset).map_err(|_| String::from("zip_cd_offset_overflow"))?;
    let cd_len = usize::try_from(cd_size).map_err(|_| String::from("zip_cd_size_overflow"))?;
    let cd_end = cd_start.checked_add(cd_len).ok_or_else(|| String::from("zip_cd_bounds_overflow"))?;
    if cd_end > bytes.len() {
        return Err(String::from("zip_cd_out_of_bounds"));
    }

    let mut cursor = cd_start;
    let mut entries = Vec::with_capacity(entry_count.min(1024));
    let mut has_backslash_paths = false;
    let mut has_non_utf8_names = false;
    let mut compression_methods = BTreeSet::new();

    for _ in 0..entry_count {
        if cursor.checked_add(46).is_none_or(|e| e > cd_end) || bytes.get(cursor..cursor + 4) != Some(ZIP_CD_SIG.as_slice()) {
            return Err(String::from("zip_cd_corrupt_header"));
        }
        let flags = read_u16_le(bytes, cursor + 8)?;
        let method = read_u16_le(bytes, cursor + 10)?;
        let expected_crc = read_u32_le(bytes, cursor + 16)?;
        let mut comp_size = u64::from(read_u32_le(bytes, cursor + 20)?);
        let mut uncomp_size = u64::from(read_u32_le(bytes, cursor + 24)?);
        let name_len = usize::from(read_u16_le(bytes, cursor + 28)?);
        let extra_len = usize::from(read_u16_le(bytes, cursor + 30)?);
        let comment_len = usize::from(read_u16_le(bytes, cursor + 32)?);
        let mut lfh_offset = u64::from(read_u32_le(bytes, cursor + 42)?);

        let name_start = cursor + 46;
        let name_end = name_start.checked_add(name_len).ok_or_else(|| String::from("zip_name_overflow"))?;
        let extra_end = name_end.checked_add(extra_len).ok_or_else(|| String::from("zip_extra_overflow"))?;
        let next_cursor = extra_end.checked_add(comment_len).ok_or_else(|| String::from("zip_record_overflow"))?;
        if next_cursor > cd_end {
            return Err(String::from("zip_cd_entry_oob"));
        }

        let extra_bytes = bytes.get(name_end..extra_end).unwrap_or(&[]);
        if uncomp_size == u64::from(u32::MAX) || comp_size == u64::from(u32::MAX) || lfh_offset == u64::from(u32::MAX) {
            uses_zip64 = true;
            apply_zip64_extra_field(extra_bytes, &mut uncomp_size, &mut comp_size, &mut lfh_offset)?;
        }

        let raw_name_bytes = bytes.get(name_start..name_end).unwrap_or(&[]);
        let raw_name = if (flags & 0x0800) != 0 {
            std::str::from_utf8(raw_name_bytes).map_or_else(
                |_| {
                    has_non_utf8_names = true;
                    String::from_utf8_lossy(raw_name_bytes).into_owned()
                },
                str::to_owned,
            )
        } else {
            match std::str::from_utf8(raw_name_bytes) {
                Ok(s) => s.to_owned(),
                Err(_) => {
                    has_non_utf8_names = true;
                    raw_name_bytes.iter().map(|&b| char::from(b)).collect()
                }
            }
        };
        if raw_name.contains('\\') {
            has_backslash_paths = true;
        }
        let normalized_name = raw_name.replace('\\', "/");
        let is_dir = normalized_name.ends_with('/');
        if !is_dir {
            compression_methods.insert(method);
        }
        entries.push(LazyZipEntry { normalized_name, method, expected_crc, comp_size, uncomp_size, lfh_offset, is_dir });
        cursor = next_cursor;
    }

    Ok(LazyZipMeta { entries, uses_zip64, has_backslash_paths, has_non_utf8_names, compression_methods })
}

pub(super) fn apply_zip64_extra_field(extra: &[u8], uncomp: &mut u64, comp: &mut u64, lfh_off: &mut u64) -> Result<(), String> {
    let mut pos = 0usize;
    while pos + 4 <= extra.len() {
        let header_id = read_u16_le(extra, pos)?;
        let data_size = usize::from(read_u16_le(extra, pos + 2)?);
        let data_start = pos + 4;
        let data_end = data_start.checked_add(data_size).ok_or_else(|| String::from("zip64_extra_overflow"))?;
        if data_end > extra.len() {
            return Err(String::from("zip64_extra_truncated"));
        }
        if header_id == 0x0001 {
            let mut cur = data_start;
            for (sentinel_needed, slot) in
                [(*uncomp == u64::from(u32::MAX), uncomp), (*comp == u64::from(u32::MAX), comp), (*lfh_off == u64::from(u32::MAX), lfh_off)]
            {
                if sentinel_needed {
                    if cur + 8 > data_end {
                        return Err(String::from("zip64_extra_truncated"));
                    }
                    *slot = zip_u64(extra, cur)?;
                    cur += 8;
                }
            }
            return Ok(());
        }
        pos = data_end;
    }
    Err(String::from("zip64_extra_missing"))
}

pub(super) fn read_lazy_entry(bytes: &[u8], entry: &LazyZipEntry, max_entry: usize, budget: &mut usize) -> Result<Vec<u8>, String> {
    let uncomp = usize::try_from(entry.uncomp_size).map_err(|_| String::from("entry_size_overflow"))?;
    if uncomp > max_entry || uncomp > *budget {
        return Err(String::from("entry_budget_exceeded"));
    }
    let lfh = usize::try_from(entry.lfh_offset).map_err(|_| String::from("lfh_offset_overflow"))?;
    if lfh.checked_add(30).is_none_or(|e| e > bytes.len()) || bytes.get(lfh..lfh + 4) != Some(ZIP_LFH_SIG.as_slice()) {
        return Err(String::from("invalid_lfh"));
    }
    let lfh_name_len = usize::from(read_u16_le(bytes, lfh + 26)?);
    let lfh_extra_len = usize::from(read_u16_le(bytes, lfh + 28)?);
    let data_start = lfh
        .checked_add(30)
        .and_then(|v| v.checked_add(lfh_name_len))
        .and_then(|v| v.checked_add(lfh_extra_len))
        .ok_or_else(|| String::from("lfh_data_overflow"))?;
    let comp_len = usize::try_from(entry.comp_size).map_err(|_| String::from("comp_size_overflow"))?;
    let data_end = data_start.checked_add(comp_len).ok_or_else(|| String::from("data_end_overflow"))?;
    let compressed = bytes.get(data_start..data_end).ok_or_else(|| String::from("payload_truncated"))?;

    let out = match entry.method {
        0 => compressed.to_vec(),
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

fn zip_u64(bytes: &[u8], off: usize) -> Result<u64, String> {
    let slice = bytes.get(off..off.checked_add(8).ok_or_else(|| String::from("zip_u64_overflow"))?).ok_or_else(|| String::from("zip_eof"))?;
    let arr: [u8; 8] = slice.try_into().map_err(|_| String::from("zip_u64_slice"))?;
    Ok(u64::from_le_bytes(arr))
}

// ================================================================================================
// §6.3 Conformance Profile Machinery (Dialect Profile, Exclusion List, Outcomes, Table Sync)
// ================================================================================================
