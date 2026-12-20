//! Shared synthetic external `.prism` ZIP archive test builder (`CB-1346`).
//!
//! Compiled only under `#[cfg(any(test, feature = "test-support"))]`.

use curvebook_format_core::ZipWriter;
use serde_json::{Map, Value, json};

fn json_bytes(v: &Value) -> Vec<u8> {
    serde_json::to_vec(v).unwrap_or_default()
}

fn build_zip_entries_local(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut writer = ZipWriter::new();
    for (name, bytes) in entries {
        let _ = writer.add_file(name, bytes.to_vec());
    }
    writer.finish().unwrap_or_default()
}

/// Declarative builder for synthetic external `.prism` ZIP archives.
#[derive(Default)]
pub struct ExternalArchiveZipBuilder {
    title: Option<String>,
    format_version: Option<String>,
    doc_id: Option<String>,
    doc_class: Option<String>,
    data_uids: Vec<String>,
    info_uids: Vec<String>,
    analysis_uids: Vec<String>,
    graph_uids: Vec<String>,
    layout_uids: Vec<String>,
    sheet_attrs: Map<String, Value>,
    current_sheets: Option<Value>,
    entries: Vec<(String, Vec<u8>)>,
}

impl ExternalArchiveZipBuilder {
    #[must_use]
    pub fn new(title: &str) -> Self {
        Self { title: Some(title.into()), ..Self::default() }
    }
    #[must_use]
    pub fn untitled() -> Self {
        Self::default()
    }
    #[must_use]
    pub fn format_version(mut self, v: &str) -> Self {
        self.format_version = Some(v.into());
        self
    }
    #[must_use]
    pub fn doc_meta(mut self, id: &str, cls: &str) -> Self {
        self.doc_id = Some(id.into());
        self.doc_class = Some(cls.into());
        self
    }
    #[must_use]
    pub fn current_sheets(mut self, uids: &[&str]) -> Self {
        self.current_sheets = Some(json!(uids));
        self
    }
    #[must_use]
    pub fn sheet_attr(mut self, uid: &str, attr: Value) -> Self {
        self.sheet_attrs.insert(uid.into(), attr);
        self
    }
    #[must_use]
    pub fn sheet_title(self, uid: &str, title: &str) -> Self {
        self.sheet_attr(uid, json!({ "title": title }))
    }
    #[must_use]
    pub fn sheet_titles(mut self, pairs: &[(&str, &str)]) -> Self {
        for &(u, t) in pairs {
            self.sheet_attrs.insert(u.into(), json!({ "title": t }));
        }
        self
    }
    #[must_use]
    pub fn register_data_uid(mut self, uid: &str) -> Self {
        self.data_uids.push(uid.into());
        self
    }
    #[must_use]
    pub fn register_analysis_uid(mut self, uid: &str) -> Self {
        self.analysis_uids.push(uid.into());
        self
    }
    #[must_use]
    pub fn entry(mut self, path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        self.entries.push((path.into(), bytes.into()));
        self
    }
    #[must_use]
    pub fn json_entry(self, path: impl Into<String>, val: Value) -> Self {
        self.entry(path, json_bytes(&val))
    }

    #[must_use]
    pub fn data_sheet(mut self, uid: &str, table: Value, csv: impl AsRef<[u8]>) -> Self {
        let tid = table.get("uid").and_then(Value::as_str).unwrap_or_default().to_owned();
        self.data_uids.push(uid.into());
        self.json_entry(format!("data/sheets/{uid}/sheet.json"), json!({ "uid": uid, "title": uid, "table": table }))
            .entry(format!("data/tables/{tid}/data.csv"), csv.as_ref().to_vec())
    }

    #[must_use]
    pub fn data_sheet_custom(mut self, uid: &str, sheet_json: Value, csv: Option<(&str, &[u8])>) -> Self {
        self.data_uids.push(uid.into());
        self = self.json_entry(format!("data/sheets/{uid}/sheet.json"), sheet_json);
        if let Some((tid, b)) = csv {
            self = self.entry(format!("data/tables/{tid}/data.csv"), b);
        }
        self
    }

    #[must_use]
    pub fn xy_sheet(self, uid: &str, tid: &str, df: &str, x: &str, ys: &[&str], csv: &str) -> Self {
        self.data_sheet(uid, json!({"uid": tid, "format": "xy", "dataFormat": df, "xDataSet": x, "dataSets": ys}), csv)
    }

    #[must_use]
    pub fn column_sheet(self, uid: &str, tid: &str, df: &str, ys: &[&str], csv: &str) -> Self {
        self.data_sheet(uid, json!({"uid": tid, "format": "column", "dataFormat": df, "dataSets": ys}), csv)
    }

    #[must_use]
    pub fn typed_sheet(self, ids: (&str, &str), fmt: &str, df: &str, extra: Value, ys: &[&str], csv: &str) -> Self {
        let (uid, tid) = ids;
        let mut table = json!({"uid": tid, "format": fmt, "dataFormat": df, "dataSets": ys});
        if let (Some(dst), Some(src)) = (table.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        self.data_sheet(uid, table, csv)
    }

    #[must_use]
    pub fn dataset(self, uid: &str, title: &str, reps: &[&str]) -> Self {
        let r: Vec<Value> = reps.iter().map(|t| json!({"valueType": t})).collect();
        self.json_entry(format!("data/sets/{uid}.json"), json!({"title": title, "replicates": r}))
    }

    #[must_use]
    pub fn dataset_json(self, uid: &str, val: Value) -> Self {
        self.json_entry(format!("data/sets/{uid}.json"), val)
    }
    #[must_use]
    pub fn str_dataset(self, uid: &str, title: &str) -> Self {
        self.dataset(uid, title, &["string"])
    }
    #[must_use]
    pub fn real_datasets(mut self, items: &[(&str, &str)]) -> Self {
        for &(u, t) in items {
            self = self.dataset(u, t, &["real"]);
        }
        self
    }
    #[must_use]
    pub fn int_datasets(mut self, items: &[(&str, &str)]) -> Self {
        for &(u, t) in items {
            self = self.dataset(u, t, &["int"]);
        }
        self
    }

    #[must_use]
    pub fn info_sheet(mut self, uid: &str, val: Value) -> Self {
        self.info_uids.push(uid.into());
        self.json_entry(format!("info/{uid}/sheet.json"), val)
    }

    #[must_use]
    pub fn analysis(mut self, uid: &str, sheet: Value, params: Option<Value>, results: Option<Value>) -> Self {
        self.analysis_uids.push(uid.into());
        self = self.json_entry(format!("analyses/{uid}/sheet.json"), sheet);
        if let Some(p) = params {
            self = self.json_entry(format!("analyses/{uid}/parameters.json"), p);
        }
        if let Some(r) = results {
            self = self.json_entry(format!("analyses/{uid}/results.json"), r);
        }
        self
    }

    #[must_use]
    pub fn analysis_result_sheet(self, an_uid: &str, rs_uid: &str, val: Value) -> Self {
        self.json_entry(format!("analyses/{an_uid}/result_sheets/{rs_uid}.json"), val)
    }

    #[must_use]
    pub fn analysis_view(mut self, vid: &str, tid: &str, rt: Option<(&str, &str)>, y: (&str, &str), csv: &str) -> Self {
        let mut table = Map::new();
        table.insert(String::from("uid"), json!(tid));
        table.insert(String::from("format"), json!("view"));
        table.insert(String::from("dataFormat"), json!("text"));
        table.insert(String::from("dataSets"), json!([y.0]));
        if let Some((u, t)) = rt {
            table.insert(String::from("rowTitlesDataSet"), json!(u));
            self = self.str_dataset(u, t);
        }
        self.str_dataset(y.0, y.1)
            .json_entry(format!("data/sheets/{vid}/sheet.json"), json!({"uid": vid, "flags": ["ANALYSIS_VIEW"], "table": Value::Object(table)}))
            .entry(format!("data/tables/{tid}/data.csv"), csv.as_bytes())
    }

    #[must_use]
    pub fn graph(mut self, uid: &str, sheet: Value) -> Self {
        self.graph_uids.push(uid.into());
        self.json_entry(format!("graphs/{uid}/sheet.json"), sheet)
    }

    #[must_use]
    pub fn graph_with_inputs(mut self, uid: &str, title: &str, inputs: &[&str], bin: Option<&[u8]>) -> Self {
        self = self.graph(uid, json!({"uid": uid, "title": title, "inputDataSets": inputs}));
        if let Some(b) = bin {
            self = self.entry(format!("graphs/{uid}/data.bin"), b);
        }
        self
    }

    #[must_use]
    pub fn graph_note(self, gid: &str, nid: &str, val: Value) -> Self {
        self.json_entry(format!("graphs/{gid}/floating_notes/{nid}.json"), val)
    }

    #[must_use]
    pub fn layout(mut self, uid: &str, sheet: Value, png: Option<Vec<u8>>) -> Self {
        self.layout_uids.push(uid.into());
        self = self.json_entry(format!("layouts/{uid}/sheet.json"), sheet);
        if let Some(p) = png {
            self = self.entry(format!("layouts/{uid}/preview.png"), p);
        }
        self
    }

    #[must_use]
    pub fn into_entries(self) -> Vec<(String, Vec<u8>)> {
        let mut doc = Map::new();
        for (k, v) in [("$id", self.doc_id), ("@class", self.doc_class), ("formatVersion", self.format_version), ("title", self.title)] {
            if let Some(s) = v {
                doc.insert(k.into(), json!(s));
            }
        }
        doc.insert(
            "sheets".into(),
            json!({"data": self.data_uids, "info": self.info_uids, "analyses": self.analysis_uids, "graphs": self.graph_uids, "layouts": self.layout_uids}),
        );
        if !self.sheet_attrs.is_empty() {
            doc.insert("sheetAttributesMap".into(), Value::Object(self.sheet_attrs));
        }
        if let Some(cur) = self.current_sheets {
            doc.insert("uiSettings".into(), json!({"currentSheets": cur}));
        }
        let mut out = Vec::with_capacity(self.entries.len() + 1);
        out.push(("document.json".into(), json_bytes(&Value::Object(doc))));
        out.extend(self.entries);
        out
    }

    #[must_use]
    pub fn build(self) -> Vec<u8> {
        let entries = self.into_entries();
        let refs: Vec<(&str, &[u8])> = entries.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
        build_zip_entries_local(&refs)
    }
}

#[must_use]
pub fn archive_post_test_params(design: &str, md: Option<&str>, pairwise_design: Value, mc: Value) -> Value {
    let mut pw = Map::new();
    pw.insert(String::from("pairwiseDesign"), pairwise_design);
    pw.insert(String::from("multipleComparisons"), mc);
    if let Some(m) = md {
        pw.insert(String::from("meansDesignType"), json!(m));
    }
    json!({"content": {"experimentalDesign": design, "postTests": {"type": "PAIRWISE_TESTS", "pairwiseTests": Value::Object(pw)}}})
}

#[must_use]
pub fn archive_stat_mc(test: &str, alpha: Option<f64>, adj: Option<bool>) -> Value {
    let mut st = Map::new();
    st.insert(String::from("test"), json!(test));
    if let Some(a) = alpha {
        st.insert(String::from("options"), json!({"significanceLevel": a}));
    }
    if let Some(b) = adj {
        st.insert(String::from("report"), json!({"adjustedPValues": b}));
    }
    json!({"type": "STATISTICAL", "statistical": Value::Object(st)})
}

#[must_use]
pub fn archive_fdr_mc(test: &str, q: Option<f64>, dl: Option<f64>) -> Value {
    let mut fdr = Map::new();
    fdr.insert(String::from("test"), json!(test));
    let mut opts = Map::new();
    if let Some(v) = q {
        opts.insert("q".into(), json!(v));
    }
    if let Some(v) = dl {
        opts.insert("discoveryLevel".into(), json!(v));
    }
    if !opts.is_empty() {
        fdr.insert(String::from("options"), Value::Object(opts));
    }
    json!({"type": "FDR", "fdr": Value::Object(fdr)})
}

#[must_use]
pub fn archive_mc(mc_type: &str, test: &str) -> Value {
    match mc_type {
        "NO_CORRECTION" => json!({"type": "NO_CORRECTION"}),
        "FDR" => archive_fdr_mc(test, None, None),
        _ => archive_stat_mc(test, None, None),
    }
}

#[must_use]
pub fn archive_pairwise_result(model_key: &str, outer: usize, inner: usize, val: Value) -> Value {
    json!({"content": {model_key: {"multipleComparisons": {"tests": {"u0": {"id": {"col": {"idx": outer}}, "value": {"u1": {"id": {"col": {"idx": inner}}, "value": val}}}}}}}})
}
