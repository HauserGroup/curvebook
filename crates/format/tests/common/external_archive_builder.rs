#![allow(dead_code, clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::indexing_slicing, clippy::too_many_arguments)]

use serde_json::{Map, Value, json};

use super::build_zip_entries;

fn json_bytes(v: Value) -> Vec<u8> {
    serde_json::to_vec(&v).unwrap()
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
    pub fn new(title: &str) -> Self {
        Self { title: Some(title.into()), ..Self::default() }
    }
    pub fn untitled() -> Self {
        Self::default()
    }
    pub fn format_version(mut self, v: &str) -> Self {
        self.format_version = Some(v.into());
        self
    }
    pub fn doc_meta(mut self, id: &str, cls: &str) -> Self {
        self.doc_id = Some(id.into());
        self.doc_class = Some(cls.into());
        self
    }
    pub fn current_sheets(mut self, uids: &[&str]) -> Self {
        self.current_sheets = Some(json!(uids));
        self
    }
    pub fn sheet_attr(mut self, uid: &str, attr: Value) -> Self {
        self.sheet_attrs.insert(uid.into(), attr);
        self
    }
    pub fn sheet_title(self, uid: &str, title: &str) -> Self {
        self.sheet_attr(uid, json!({ "title": title }))
    }
    pub fn sheet_titles(mut self, pairs: &[(&str, &str)]) -> Self {
        for &(u, t) in pairs {
            self.sheet_attrs.insert(u.into(), json!({ "title": t }));
        }
        self
    }
    pub fn register_data_uid(mut self, uid: &str) -> Self {
        self.data_uids.push(uid.into());
        self
    }
    pub fn register_analysis_uid(mut self, uid: &str) -> Self {
        self.analysis_uids.push(uid.into());
        self
    }
    pub fn entry(mut self, path: impl Into<String>, bytes: impl Into<Vec<u8>>) -> Self {
        self.entries.push((path.into(), bytes.into()));
        self
    }
    pub fn json_entry(self, path: impl Into<String>, val: Value) -> Self {
        self.entry(path, json_bytes(val))
    }

    pub fn data_sheet(mut self, uid: &str, table: Value, csv: impl AsRef<[u8]>) -> Self {
        let tid = table["uid"].as_str().unwrap().to_owned();
        self.data_uids.push(uid.into());
        self.json_entry(format!("data/sheets/{uid}/sheet.json"), json!({ "uid": uid, "title": uid, "table": table }))
            .entry(format!("data/tables/{tid}/data.csv"), csv.as_ref().to_vec())
    }

    pub fn data_sheet_custom(mut self, uid: &str, sheet_json: Value, csv: Option<(&str, &[u8])>) -> Self {
        self.data_uids.push(uid.into());
        self = self.json_entry(format!("data/sheets/{uid}/sheet.json"), sheet_json);
        if let Some((tid, b)) = csv {
            self = self.entry(format!("data/tables/{tid}/data.csv"), b);
        }
        self
    }

    pub fn xy_sheet(self, uid: &str, tid: &str, df: &str, x: &str, ys: &[&str], csv: &str) -> Self {
        self.data_sheet(uid, json!({"uid": tid, "format": "xy", "dataFormat": df, "xDataSet": x, "dataSets": ys}), csv)
    }

    pub fn column_sheet(self, uid: &str, tid: &str, df: &str, ys: &[&str], csv: &str) -> Self {
        self.data_sheet(uid, json!({"uid": tid, "format": "column", "dataFormat": df, "dataSets": ys}), csv)
    }

    pub fn typed_sheet(self, uid: &str, tid: &str, fmt: &str, df: &str, extra: Value, ys: &[&str], csv: &str) -> Self {
        let mut table = json!({"uid": tid, "format": fmt, "dataFormat": df, "dataSets": ys});
        if let (Some(dst), Some(src)) = (table.as_object_mut(), extra.as_object()) {
            for (k, v) in src {
                dst.insert(k.clone(), v.clone());
            }
        }
        self.data_sheet(uid, table, csv)
    }

    pub fn dataset(self, uid: &str, title: &str, reps: &[&str]) -> Self {
        let r: Vec<Value> = reps.iter().map(|t| json!({"valueType": t})).collect();
        self.json_entry(format!("data/sets/{uid}.json"), json!({"title": title, "replicates": r}))
    }

    pub fn dataset_json(self, uid: &str, val: Value) -> Self {
        self.json_entry(format!("data/sets/{uid}.json"), val)
    }
    pub fn str_dataset(self, uid: &str, title: &str) -> Self {
        self.dataset(uid, title, &["string"])
    }
    pub fn real_datasets(mut self, items: &[(&str, &str)]) -> Self {
        for &(u, t) in items {
            self = self.dataset(u, t, &["real"]);
        }
        self
    }
    pub fn int_datasets(mut self, items: &[(&str, &str)]) -> Self {
        for &(u, t) in items {
            self = self.dataset(u, t, &["int"]);
        }
        self
    }

    pub fn info_sheet(mut self, uid: &str, val: Value) -> Self {
        self.info_uids.push(uid.into());
        self.json_entry(format!("info/{uid}/sheet.json"), val)
    }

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

    pub fn analysis_result_sheet(self, an_uid: &str, rs_uid: &str, val: Value) -> Self {
        self.json_entry(format!("analyses/{an_uid}/result_sheets/{rs_uid}.json"), val)
    }

    pub fn analysis_view(mut self, vid: &str, tid: &str, rt: Option<(&str, &str)>, y: (&str, &str), csv: &str) -> Self {
        let mut table = json!({"uid": tid, "format": "view", "dataFormat": "text", "dataSets": [y.0]});
        if let Some((u, t)) = rt {
            table["rowTitlesDataSet"] = json!(u);
            self = self.str_dataset(u, t);
        }
        self.str_dataset(y.0, y.1)
            .json_entry(format!("data/sheets/{vid}/sheet.json"), json!({"uid": vid, "flags": ["ANALYSIS_VIEW"], "table": table}))
            .entry(format!("data/tables/{tid}/data.csv"), csv.as_bytes())
    }

    pub fn graph(mut self, uid: &str, sheet: Value) -> Self {
        self.graph_uids.push(uid.into());
        self.json_entry(format!("graphs/{uid}/sheet.json"), sheet)
    }

    pub fn graph_with_inputs(mut self, uid: &str, title: &str, inputs: &[&str], bin: Option<&[u8]>) -> Self {
        self = self.graph(uid, json!({"uid": uid, "title": title, "inputDataSets": inputs}));
        if let Some(b) = bin {
            self = self.entry(format!("graphs/{uid}/data.bin"), b);
        }
        self
    }

    pub fn graph_note(self, gid: &str, nid: &str, val: Value) -> Self {
        self.json_entry(format!("graphs/{gid}/floating_notes/{nid}.json"), val)
    }

    pub fn layout(mut self, uid: &str, sheet: Value, png: Option<Vec<u8>>) -> Self {
        self.layout_uids.push(uid.into());
        self = self.json_entry(format!("layouts/{uid}/sheet.json"), sheet);
        if let Some(p) = png {
            self = self.entry(format!("layouts/{uid}/preview.png"), p);
        }
        self
    }

    pub fn into_entries(self) -> Vec<(String, Vec<u8>)> {
        let mut doc = Map::new();
        for (k, v) in [("$id", self.doc_id), ("@class", self.doc_class), ("formatVersion", self.format_version), ("title", self.title)] {
            if let Some(s) = v {
                doc.insert(k.into(), json!(s));
            }
        }
        doc.insert("sheets".into(), json!({"data": self.data_uids, "info": self.info_uids, "analyses": self.analysis_uids, "graphs": self.graph_uids, "layouts": self.layout_uids}));
        if !self.sheet_attrs.is_empty() {
            doc.insert("sheetAttributesMap".into(), Value::Object(self.sheet_attrs));
        }
        if let Some(cur) = self.current_sheets {
            doc.insert("uiSettings".into(), json!({"currentSheets": cur}));
        }
        let mut out = Vec::with_capacity(self.entries.len() + 1);
        out.push(("document.json".into(), json_bytes(Value::Object(doc))));
        out.extend(self.entries);
        out
    }

    pub fn build(self) -> Vec<u8> {
        let entries = self.into_entries();
        let refs: Vec<(&str, &[u8])> = entries.iter().map(|(k, v)| (k.as_str(), v.as_slice())).collect();
        build_zip_entries(&refs)
    }
}

pub fn prism_post_test_params(design: &str, md: Option<&str>, pairwise_design: Value, mc: Value) -> Value {
    let mut pw = json!({"pairwiseDesign": pairwise_design, "multipleComparisons": mc});
    if let Some(m) = md {
        pw["meansDesignType"] = json!(m);
    }
    json!({"content": {"experimentalDesign": design, "postTests": {"type": "PAIRWISE_TESTS", "pairwiseTests": pw}}})
}

pub fn prism_stat_mc(test: &str, alpha: Option<f64>, adj: Option<bool>) -> Value {
    let mut st = json!({"test": test});
    if let Some(a) = alpha {
        st["options"] = json!({"significanceLevel": a});
    }
    if let Some(b) = adj {
        st["report"] = json!({"adjustedPValues": b});
    }
    json!({"type": "STATISTICAL", "statistical": st})
}

pub fn prism_fdr_mc(test: &str, q: Option<f64>, dl: Option<f64>) -> Value {
    let mut fdr = json!({"test": test});
    let mut opts = Map::new();
    if let Some(v) = q {
        opts.insert("q".into(), json!(v));
    }
    if let Some(v) = dl {
        opts.insert("discoveryLevel".into(), json!(v));
    }
    if !opts.is_empty() {
        fdr["options"] = Value::Object(opts);
    }
    json!({"type": "FDR", "fdr": fdr})
}

pub fn prism_mc(mc_type: &str, test: &str) -> Value {
    match mc_type {
        "NO_CORRECTION" => json!({"type": "NO_CORRECTION"}),
        "FDR" => prism_fdr_mc(test, None, None),
        _ => prism_stat_mc(test, None, None),
    }
}

pub fn prism_pairwise_result(model_key: &str, outer: usize, inner: usize, val: Value) -> Value {
    json!({"content": {model_key: {"multipleComparisons": {"tests": {"u0": {"id": {"col": {"idx": outer}}, "value": {"u1": {"id": {"col": {"idx": inner}}, "value": val}}}}}}}})
}
