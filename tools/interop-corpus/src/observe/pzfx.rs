//! Structural XML observer for `.pzfx` files.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{Value, json};

use super::CvDiagnosticStats;
use crate::{MAX_XML_DEPTH, bump_count, bump_key};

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
    pub(crate) fn to_ledger_json(&self) -> Value {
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
    if let Some((label, text)) = xtask::text_decode::decode_utf_with_label(bytes) {
        return (String::from(label), text);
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

pub(crate) fn decode_cp1252_for_observation(bytes: &[u8]) -> String {
    curvebook_format::xml::decode_windows_1252_lossy(bytes)
}

fn xml_tag_end(s: &str) -> Option<usize> {
    curvebook_format::xml::find_xml_tag_end(s)
}

fn xml_decl_end(s: &str) -> Option<usize> {
    let bytes = s.as_bytes();
    let mut quote: Option<u8> = None;
    let mut bracket_depth: usize = 0;
    let mut i = 0;
    while i < bytes.len() {
        let Some(&b) = bytes.get(i) else {
            break;
        };
        if let Some(q) = quote {
            if b == q {
                quote = None;
            }
            i += 1;
            continue;
        }
        if bracket_depth > 0 && bytes.get(i..).is_some_and(|rest| rest.starts_with(b"<!--")) {
            let rel = s.get(i + 4..)?.find("-->")?;
            i = i + 4 + rel + 3;
            continue;
        }
        match b {
            b'"' | b'\'' => quote = Some(b),
            b'[' => bracket_depth = bracket_depth.saturating_add(1),
            b']' => bracket_depth = bracket_depth.saturating_sub(1),
            b'>' if bracket_depth == 0 => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn xml_tag_header(header: &str) -> (String, Vec<(String, String)>) {
    let bytes = header.as_bytes();
    let skip_ws = |idx: &mut usize| {
        while bytes.get(*idx).is_some_and(u8::is_ascii_whitespace) {
            *idx += 1;
        }
    };
    let mut i = 0_usize;
    skip_ws(&mut i);
    let name_start = i;
    while bytes.get(i).is_some_and(|&b| !b.is_ascii_whitespace() && b != b'/') {
        i += 1;
    }
    let name = header.get(name_start..i).unwrap_or("").to_owned();
    let mut attrs = Vec::new();
    while i < bytes.len() {
        skip_ws(&mut i);
        if i >= bytes.len() {
            break;
        }
        let k_start = i;
        while bytes.get(i).is_some_and(|&b| !b.is_ascii_whitespace() && b != b'=') {
            i += 1;
        }
        let key = header.get(k_start..i).unwrap_or("");
        skip_ws(&mut i);
        if bytes.get(i) != Some(&b'=') {
            break;
        }
        i += 1;
        skip_ws(&mut i);
        let Some(&q) = bytes.get(i).filter(|&&b| b == b'"' || b == b'\'') else {
            break;
        };
        i += 1;
        let v_start = i;
        while bytes.get(i).is_some_and(|&b| b != q) {
            i += 1;
        }
        let val = header.get(v_start..i).unwrap_or("");
        if i < bytes.len() {
            i += 1;
        }
        if !key.is_empty() {
            attrs.push((key.to_owned(), val.to_owned()));
        }
    }
    (name, attrs)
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
            let Some(gt_rel) = xml_decl_end(tail) else {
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

pub(super) fn parse_lenient_f64(s: &str) -> Option<f64> {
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
