use std::collections::HashSet;

use curvebook_doc::ProjectDocument;
use curvebook_format_core::error::{FormatError, ImportWarning, ImportWarningKind};

use crate::schema::has_ext_ci;

use super::legacy::{
    ParsedInfoConstantEntry, PrismInfoMeta, PrismManifest, PrismTableMeta, ReferencedCsvPath, TableMetaIndex, import_info_meta,
    parse_generic_constant_value, scalar_json_to_constant, stem_without_ext,
};

pub(super) fn starts_with_dir_ci(rel_path: &str, prefixes: &[&str]) -> bool {
    prefixes.iter().any(|prefix| rel_path.len() >= prefix.len() && rel_path.get(..prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(prefix)))
}

pub(super) fn parent_dir(path: &str) -> &str {
    path.rsplit_once('/').map_or("", |(dir, _)| dir)
}

pub(super) fn normalize_rel_csv_key(raw: &str, base_dir: &str) -> String {
    let mut trimmed = raw.trim().replace('\\', "/");
    while let Some(rest) = trimmed.strip_prefix("./") {
        trimmed = rest.to_owned();
    }
    let trimmed = trimmed.trim_start_matches('/');
    if trimmed.is_empty() {
        return String::new();
    }
    if !trimmed.contains('/') && !base_dir.is_empty() { format!("{}/{trimmed}", base_dir.to_ascii_lowercase()) } else { trimmed.to_ascii_lowercase() }
}

pub(super) fn is_sqlite_path(path: &str) -> bool {
    has_ext_ci(path, ".sqlite") || has_ext_ci(path, ".sqlite3") || has_ext_ci(path, ".db")
}

pub(super) fn is_info_json_path(rel_path: &str) -> bool {
    let lower = rel_path.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);
    lower.starts_with("info/") || lower == "info.json" || lower.ends_with("/info.json") || basename.starts_with("info_")
}

pub(super) fn classify_unsupported_json_dir(rel_path: &str) -> Option<(ImportWarningKind, &'static str)> {
    let lower = rel_path.to_ascii_lowercase();
    let basename = lower.rsplit('/').next().unwrap_or(&lower);
    if starts_with_dir_ci(&lower, &["analyses/", "analysis/", "results/"]) || matches!(basename, "analyses.json" | "analysis.json" | "results.json") {
        Some((ImportWarningKind::UnsupportedAnalysis, "analysis definition"))
    } else if starts_with_dir_ci(&lower, &["graphs/", "graph/", "layouts/", "layout/"]) || matches!(basename, "graphs.json" | "layouts.json") {
        Some((ImportWarningKind::UnsupportedGraphOrLayout, "graph/layout definition"))
    } else if starts_with_dir_ci(&lower, &["equations/", "equation/"]) || matches!(basename, "equations.json" | "user_equations.json") {
        Some((ImportWarningKind::UnsupportedEquation, "user equation definition"))
    } else if starts_with_dir_ci(&lower, &["scripts/", "script/"]) || matches!(basename, "scripts.json" | "script.json") {
        Some((ImportWarningKind::UnsupportedScript, "script definition"))
    } else {
        None
    }
}

pub(super) fn parse_external_project_meta(val: &serde_json::Value, source_path: &str, warnings: &mut Vec<ImportWarning>) -> PrismManifest {
    let Some(obj) = val.as_object() else {
        warnings.push(ImportWarning::new(ImportWarningKind::MissingMetadata, source_path, format!("expected JSON object in `{source_path}`")));
        return PrismManifest::default();
    };
    let mut out = PrismManifest {
        title: obj
            .get("title")
            .or_else(|| obj.get("name"))
            .or_else(|| obj.get("project_title"))
            .or_else(|| obj.get("projectTitle"))
            .and_then(serde_json::Value::as_str)
            .map(str::to_owned),
        ..PrismManifest::default()
    };

    for key in ["sheets", "tables", "data_tables", "dataTables", "data_sheets", "data"] {
        if let Some(raw_sheets) = obj.get(key) {
            parse_manifest_sheets_value(raw_sheets, source_path, &mut out.sheets, warnings);
        }
    }
    for key in ["info_sheets", "infoSheets", "info_tables", "infoTables", "info", "infos"] {
        if let Some(raw_infos) = obj.get(key) {
            parse_manifest_infos_value(raw_infos, source_path, &mut out.info_sheets, warnings);
        }
    }

    for (key, kind, desc) in [
        ("analyses", ImportWarningKind::UnsupportedAnalysis, "analyses"),
        ("results", ImportWarningKind::UnsupportedAnalysis, "cached analysis results"),
        ("graphs", ImportWarningKind::UnsupportedGraphOrLayout, "graphs"),
        ("layouts", ImportWarningKind::UnsupportedGraphOrLayout, "layouts"),
        ("equations", ImportWarningKind::UnsupportedEquation, "equations"),
        ("user_equations", ImportWarningKind::UnsupportedEquation, "user equations"),
        ("scripts", ImportWarningKind::UnsupportedScript, "scripts"),
    ] {
        if let Some(section) = obj.get(key) {
            let non_empty = match section {
                serde_json::Value::Array(arr) => !arr.is_empty(),
                serde_json::Value::Object(map) => !map.is_empty(),
                serde_json::Value::Bool(b) => *b,
                serde_json::Value::String(s) => !s.trim().is_empty(),
                serde_json::Value::Number(_) => true,
                serde_json::Value::Null => false,
            };
            if non_empty {
                out.unsupported_sections.push((
                    kind,
                    source_path.to_owned(),
                    format!("`{source_path}` section `{key}` ({desc}) is not imported automatically; tabular data was preserved"),
                ));
            }
        }
    }
    out
}

pub(super) fn merge_manifest_fallback(target: &mut PrismManifest, fallback: PrismManifest) {
    if target.title.as_deref().map(str::trim).unwrap_or("").is_empty() {
        target.title = fallback.title;
    }
    target.sheets.extend(fallback.sheets);
    target.info_sheets.extend(fallback.info_sheets);
    target.unsupported_sections.extend(fallback.unsupported_sections);
}

fn parse_manifest_sheets_value(
    raw: &serde_json::Value,
    source_path: &str,
    out: &mut Vec<(String, PrismTableMeta)>,
    warnings: &mut Vec<ImportWarning>,
) {
    match raw {
        serde_json::Value::Array(items) => {
            for item in items {
                match serde_json::from_value::<PrismTableMeta>(item.clone()) {
                    Ok(meta) => out.push((source_path.to_owned(), meta)),
                    Err(err) => warnings.push(ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        source_path,
                        format!("could not parse sheet entry in `{source_path}`: {err}"),
                    )),
                }
            }
        }
        serde_json::Value::Object(map) => {
            for (key, item) in map {
                match serde_json::from_value::<PrismTableMeta>(item.clone()) {
                    Ok(mut meta) => {
                        if meta.id.as_deref().map(str::trim).unwrap_or("").is_empty() {
                            meta.id = Some(key.clone());
                        }
                        out.push((source_path.to_owned(), meta));
                    }
                    Err(err) => warnings.push(ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        source_path,
                        format!("could not parse sheet entry `{key}` in `{source_path}`: {err}"),
                    )),
                }
            }
        }
        serde_json::Value::Null => {}
        _ => warnings.push(ImportWarning::new(
            ImportWarningKind::MissingMetadata,
            source_path,
            format!("unexpected sheet list type in `{source_path}`"),
        )),
    }
}

fn parse_manifest_infos_value(raw: &serde_json::Value, source_path: &str, out: &mut Vec<PrismInfoMeta>, warnings: &mut Vec<ImportWarning>) {
    match raw {
        serde_json::Value::Array(items) => {
            for item in items {
                match parse_info_meta_value(item) {
                    Some(meta) => out.push(meta),
                    None => warnings.push(ImportWarning::new(
                        ImportWarningKind::MissingMetadata,
                        source_path,
                        format!("could not parse info entry in `{source_path}`"),
                    )),
                }
            }
        }
        serde_json::Value::Object(map) => {
            if map.contains_key("constants") || map.contains_key("notes") || map.contains_key("notes_markdown") || map.contains_key("title") {
                if let Some(meta) = parse_info_meta_value(raw) {
                    out.push(meta);
                }
            } else {
                for (key, item) in map {
                    if let Some(mut meta) = parse_info_meta_value(item) {
                        if meta.id.as_deref().map(str::trim).unwrap_or("").is_empty() {
                            meta.id = Some(key.clone());
                        }
                        out.push(meta);
                    }
                }
            }
        }
        serde_json::Value::Null => {}
        _ => {}
    }
}

pub(super) fn parse_info_meta_value(val: &serde_json::Value) -> Option<PrismInfoMeta> {
    let obj = val.as_object()?;
    let id = obj.get("id").or_else(|| obj.get("sheet_id")).and_then(serde_json::Value::as_str).map(str::to_owned);
    let title = obj.get("title").or_else(|| obj.get("name")).and_then(serde_json::Value::as_str).map(str::to_owned);
    let notes = obj
        .get("notes")
        .or_else(|| obj.get("notes_markdown"))
        .or_else(|| obj.get("description"))
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    let mut constants = Vec::new();
    if let Some(raw_consts) = obj.get("constants") {
        match raw_consts {
            serde_json::Value::Object(map) => {
                for (k, v) in map {
                    let trimmed = k.trim();
                    if !trimmed.is_empty() {
                        let (cval, units) = parse_generic_constant_value(v);
                        constants.push(ParsedInfoConstantEntry { name: trimmed.to_owned(), value: cval, units });
                    }
                }
            }
            serde_json::Value::Array(items) => {
                for item in items {
                    if let Some(entry_obj) = item.as_object()
                        && let Some(name) = entry_obj.get("name").or_else(|| entry_obj.get("key")).and_then(serde_json::Value::as_str)
                    {
                        let trimmed = name.trim();
                        if !trimmed.is_empty() {
                            let val_node = entry_obj.get("value").unwrap_or(&serde_json::Value::Null);
                            let units = entry_obj
                                .get("units")
                                .and_then(serde_json::Value::as_str)
                                .map(str::trim)
                                .filter(|s| !s.is_empty())
                                .map(str::to_owned);
                            constants.push(ParsedInfoConstantEntry { name: trimmed.to_owned(), value: scalar_json_to_constant(val_node), units });
                        }
                    }
                }
            }
            _ => {}
        }
    }
    Some(PrismInfoMeta { id, title, notes, constants })
}

pub(super) fn classify_and_register_json_value(
    rel_path: &str,
    full_path: &str,
    val: &serde_json::Value,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    meta_index: &mut TableMetaIndex,
) -> Result<(), FormatError> {
    let Some(obj) = val.as_object() else {
        warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, full_path, format!("non-object JSON chunk `{full_path}` was skipped")));
        return Ok(());
    };

    let has_info_shape = obj.contains_key("constants")
        || (obj.contains_key("notes_markdown") && !obj.contains_key("csv_path") && !obj.contains_key("csvPath") && !obj.contains_key("kind"));
    if has_info_shape && let Some(info_meta) = parse_info_meta_value(val) {
        return import_info_meta(&info_meta, doc, used_ids, warnings);
    }

    if let Some((kind, desc)) = detect_unsupported_json_payload_keys(obj) {
        warnings.push(ImportWarning::new(
            kind,
            full_path,
            format!("{desc} JSON `{full_path}` is not imported automatically; data tables and info constants were preserved"),
        ));
        return Ok(());
    }

    let is_table_sidecar_dir = starts_with_dir_ci(rel_path, &["sheets/", "tables/", "data/"]);
    let has_table_keys = obj.contains_key("csv_path")
        || obj.contains_key("csvPath")
        || obj.contains_key("data_path")
        || obj.contains_key("dataPath")
        || obj.contains_key("kind")
        || obj.contains_key("table_type")
        || obj.contains_key("tableType")
        || obj.contains_key("archetype")
        || obj.contains_key("subcolumn_mode")
        || obj.contains_key("subcolumnMode")
        || obj.contains_key("replicates")
        || obj.contains_key("delimiter")
        || obj.contains_key("decimal_separator")
        || obj.contains_key("decimalSeparator")
        || obj.contains_key("has_row_titles")
        || obj.contains_key("hasRowTitles")
        || (is_table_sidecar_dir && obj.contains_key("title"));

    if has_table_keys && let Ok(meta) = serde_json::from_value::<PrismTableMeta>(val.clone()) {
        let json_dir = parent_dir(rel_path);
        if let Some(csv_p) = &meta.csv_path {
            let root_key = normalize_rel_csv_key(csv_p, "");
            let rel_key = normalize_rel_csv_key(csv_p, json_dir);
            meta_index.by_csv.insert(root_key, meta.clone());
            if !rel_key.is_empty() {
                meta_index.by_csv.insert(rel_key.clone(), meta.clone());
                meta_index.expected_csv_refs.push(ReferencedCsvPath { lookup_key: rel_key, raw_display: csv_p.clone() });
            }
        }
        let stem_lower = stem_without_ext(rel_path).to_ascii_lowercase();
        let file_stem = rel_path.rsplit('/').next().map(stem_without_ext).unwrap_or("").to_ascii_lowercase();
        if matches!(file_stem.as_str(), "meta" | "sheet" | "table") && !json_dir.is_empty() {
            meta_index.by_dir.insert(json_dir.to_ascii_lowercase(), meta);
        } else {
            meta_index.by_stem.insert(stem_lower, meta);
        }
        return Ok(());
    }

    warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, full_path, format!("unrecognized JSON chunk `{full_path}` was skipped")));
    Ok(())
}

fn detect_unsupported_json_payload_keys(obj: &serde_json::Map<String, serde_json::Value>) -> Option<(ImportWarningKind, &'static str)> {
    if obj.contains_key("equation") || obj.contains_key("formula") || obj.contains_key("user_equation") {
        Some((ImportWarningKind::UnsupportedEquation, "equation"))
    } else if obj.contains_key("analysis")
        || obj.contains_key("analysis_spec")
        || obj.contains_key("fit_results")
        || obj.contains_key("fitted_curves")
    {
        Some((ImportWarningKind::UnsupportedAnalysis, "analysis"))
    } else if obj.contains_key("axes") || obj.contains_key("series") || obj.contains_key("layout_items") || obj.contains_key("graph_spec") {
        Some((ImportWarningKind::UnsupportedGraphOrLayout, "graph/layout"))
    } else if obj.contains_key("script") || obj.contains_key("code") {
        Some((ImportWarningKind::UnsupportedScript, "script"))
    } else {
        None
    }
}
