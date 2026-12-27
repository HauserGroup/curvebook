use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    ConstantValue, DataSheet, InfoConstant, InfoSheet, LinkSource, ProjectDocument, SheetId, SubcolumnMode, TableKind, ValidationMode,
};

use crate::schema::has_ext_ci;
use curvebook_format_core::archive::{BoundedJsonOutcome, parse_bounded_json_outcome, validate_project_document_with_mode};
use curvebook_format_core::csv::{CsvOptions, import_csv_to_datasheet_with_budget, parse_delimited_records};
use curvebook_format_core::error::{FormatError, ImportReport, ImportWarning, ImportWarningKind};
use curvebook_format_core::zip::ZipIndex;
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title, import_pzfx_bytes_with_used_cells};

use super::meta_index::{
    classify_and_register_json_value, classify_unsupported_json_dir, is_info_json_path, is_sqlite_path, merge_manifest_fallback,
    normalize_rel_csv_key, parent_dir, parse_external_project_meta, parse_info_meta_value,
};
use super::{MAX_PROJECT_CELLS, find_archive_path_ci, strip_root_prefix};

// ============================================================================
// Legacy Generic `manifest.json` / Plain CSV / Embedded `.pzfx` Path
// ============================================================================

/// Optional metadata sidecar describing a tabular CSV sheet inside a generic `.prism` ZIP archive.
#[derive(Debug, Clone, Default, serde::Deserialize)]
pub(super) struct PrismTableMeta {
    #[serde(alias = "sheet_id", alias = "sheetId")]
    pub(super) id: Option<String>,
    #[serde(alias = "name")]
    pub(super) title: Option<String>,
    #[serde(alias = "table_type", alias = "tableType", alias = "archetype")]
    pub(super) kind: Option<String>,
    #[serde(alias = "subcolumnMode", alias = "y_format", alias = "yFormat", alias = "error_format")]
    pub(super) subcolumn_mode: Option<String>,
    #[serde(alias = "replicate_count", alias = "replicateCount")]
    pub(super) replicates: Option<usize>,
    pub(super) delimiter: Option<char>,
    #[serde(alias = "decimalSeparator")]
    pub(super) decimal_separator: Option<char>,
    #[serde(alias = "hasRowTitles")]
    pub(super) has_row_titles: Option<bool>,
    #[serde(alias = "csvPath", alias = "path", alias = "data_path", alias = "dataPath", alias = "file")]
    pub(super) csv_path: Option<String>,
}

/// Optional top-level generic `.prism` manifest JSON.
#[derive(Debug, Clone, Default)]
pub(super) struct PrismManifest {
    pub(super) title: Option<String>,
    pub(super) sheets: Vec<(String, PrismTableMeta)>,
    pub(super) info_sheets: Vec<PrismInfoMeta>,
    pub(super) unsupported_sections: Vec<(ImportWarningKind, String, String)>,
}

/// Optional info metadata JSON inside a generic `.prism` ZIP archive.
#[derive(Debug, Clone, Default)]
pub(super) struct PrismInfoMeta {
    pub(super) id: Option<String>,
    pub(super) title: Option<String>,
    pub(super) notes: Option<String>,
    pub(super) constants: Vec<ParsedInfoConstantEntry>,
}

#[derive(Debug, Clone)]
pub(super) struct ParsedInfoConstantEntry {
    pub(super) name: String,
    pub(super) value: ConstantValue,
    pub(super) units: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct ReferencedCsvPath {
    pub(super) lookup_key: String,
    pub(super) raw_display: String,
}

pub(super) struct TableMetaIndex {
    pub(super) by_csv: BTreeMap<String, PrismTableMeta>,
    pub(super) by_stem: BTreeMap<String, PrismTableMeta>,
    pub(super) by_dir: BTreeMap<String, PrismTableMeta>,
    pub(super) expected_csv_refs: Vec<ReferencedCsvPath>,
}

impl TableMetaIndex {
    fn new() -> Self {
        Self { by_csv: BTreeMap::new(), by_stem: BTreeMap::new(), by_dir: BTreeMap::new(), expected_csv_refs: Vec::new() }
    }
}

pub(super) fn import_generic_archive(
    zip_index: &mut ZipIndex<'_>,
    root_prefix: &str,
    doc_meta: Option<(String, serde_json::Value)>,
    handled_doc_path: Option<String>,
    mut warnings: Vec<ImportWarning>,
) -> Result<ImportReport, FormatError> {
    let manifest_entry = match find_archive_path_ci(zip_index, "manifest.json", root_prefix) {
        Some(p) => zip_index.read_entry(&p)?.map(|b| (p, b)),
        None => None,
    };
    let manifest_state = inspect_manifest_bounded(manifest_entry)?;
    let mut handled_paths: HashSet<String> = HashSet::new();
    if let Some(p) = handled_doc_path {
        handled_paths.insert(p);
    }

    let mut parsed_manifest = doc_meta.map(|(path, value)| parse_external_project_meta(&value, &path, &mut warnings));
    if let Some(manifest_from_file) = apply_manifest_parse_state(manifest_state, &mut handled_paths, &mut warnings) {
        match parsed_manifest {
            Some(doc_fallback) => {
                let mut merged = manifest_from_file;
                merge_manifest_fallback(&mut merged, doc_fallback);
                parsed_manifest = Some(merged);
            }
            None => parsed_manifest = Some(manifest_from_file),
        }
    }

    let raw_proj_title =
        parsed_manifest.as_ref().and_then(|m| m.title.clone()).filter(|s| !s.trim().is_empty()).unwrap_or_else(|| String::from("Imported Project"));
    let proj_title = clamp_title(&raw_proj_title, "project", &mut warnings);
    let mut doc = ProjectDocument::new(proj_title)?;
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut meta_index = TableMetaIndex::new();

    if let Some(manifest) = &parsed_manifest {
        register_manifest_entries(manifest, &mut doc, &mut used_ids, &mut warnings, &mut meta_index)?;
    }

    import_json_pass(zip_index, root_prefix, &mut handled_paths, &mut doc, &mut used_ids, &mut warnings, &mut meta_index)?;
    let mut used_cells = import_csv_pass(zip_index, root_prefix, &mut handled_paths, &mut doc, &mut used_ids, &mut warnings, &meta_index)?;
    import_pzfx_and_tail_passes(zip_index, &mut handled_paths, &mut doc, &mut used_ids, &mut warnings, &mut used_cells)?;

    if let Some(primary_info) = doc.info_sheets.first().map(|s| s.id.clone()) {
        for ds in &mut doc.data_sheets {
            if ds.info_sheet_id.is_none() {
                ds.info_sheet_id = Some(primary_info.clone());
            }
        }
    }

    let mut doc_warnings = Vec::new();
    validate_project_document_with_mode(&mut doc, ValidationMode::Normalize, &mut doc_warnings)?;
    for msg in doc_warnings {
        warnings.push(ImportWarning::new(ImportWarningKind::TruncatedMetadata, ".prism", msg));
    }
    Ok(ImportReport::new(doc, warnings))
}

pub(super) enum ManifestParseState {
    Absent,
    ValidValue(String, serde_json::Value),
    InvalidSyntax(String, FormatError),
}

pub(super) fn inspect_manifest_bounded(entry: Option<(String, Vec<u8>)>) -> Result<ManifestParseState, FormatError> {
    let Some((path, manifest_bytes)) = entry else {
        return Ok(ManifestParseState::Absent);
    };
    match parse_bounded_json_outcome(&manifest_bytes) {
        BoundedJsonOutcome::Value(manifest_val) => {
            if let Some(format) = manifest_val.get("format").and_then(serde_json::Value::as_str)
                && (format == curvebook_format_core::archive::LEGACY_FORMAT_MAGIC || format == "lumencraft")
            {
                return Err(FormatError::UnsupportedFormat {
                    reason: format!("legacy LumenCraft archive (`{format}`) cannot be imported as a `.prism` project"),
                });
            }
            Ok(ManifestParseState::ValidValue(path, manifest_val))
        }
        BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => Ok(ManifestParseState::InvalidSyntax(path, err)),
    }
}

fn apply_manifest_parse_state(
    manifest_state: ManifestParseState,
    handled_paths: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Option<PrismManifest> {
    match manifest_state {
        ManifestParseState::Absent => None,
        ManifestParseState::ValidValue(entry_path, val) => {
            handled_paths.insert(entry_path.clone());
            Some(parse_external_project_meta(&val, &entry_path, warnings))
        }
        ManifestParseState::InvalidSyntax(entry_path, err) => {
            handled_paths.insert(entry_path);
            warnings.push(ImportWarning::new(ImportWarningKind::MissingMetadata, "manifest.json", format!("could not parse manifest.json: {err}")));
            None
        }
    }
}

fn register_manifest_entries(
    manifest: &PrismManifest,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    meta_index: &mut TableMetaIndex,
) -> Result<(), FormatError> {
    for (_, item) in &manifest.sheets {
        if let Some(csv_path) = &item.csv_path {
            let norm = normalize_rel_csv_key(csv_path, "");
            if !norm.is_empty() {
                meta_index.by_csv.insert(norm.clone(), item.clone());
                meta_index.expected_csv_refs.push(ReferencedCsvPath { lookup_key: norm, raw_display: csv_path.clone() });
            }
        } else if let Some(id_or_title) = item.id.as_deref().or(item.title.as_deref()) {
            let norm = stem_without_ext(id_or_title).to_ascii_lowercase();
            if !norm.is_empty() {
                meta_index.by_stem.insert(norm, item.clone());
            }
        }
    }
    for info_meta in &manifest.info_sheets {
        import_info_meta(info_meta, doc, used_ids, warnings)?;
    }
    for (kind, source, msg) in &manifest.unsupported_sections {
        warnings.push(ImportWarning::new(*kind, source, msg));
    }
    Ok(())
}

fn import_json_pass(
    zip_index: &mut ZipIndex<'_>,
    root_prefix: &str,
    handled_paths: &mut HashSet<String>,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    meta_index: &mut TableMetaIndex,
) -> Result<(), FormatError> {
    let json_paths: Vec<String> =
        zip_index.entry_names().filter(|p| !handled_paths.contains(*p) && has_ext_ci(p, ".json")).map(str::to_owned).collect();

    for path in json_paths {
        let rel = strip_root_prefix(&path, root_prefix).to_owned();
        handled_paths.insert(path.clone());

        if let Some((kind, desc)) = classify_unsupported_json_dir(&rel) {
            warnings.push(ImportWarning::new(
                kind,
                &path,
                format!("{desc} entry `{path}` is not imported automatically; data tables and info constants were preserved"),
            ));
            continue;
        }
        let Some(payload) = zip_index.read_entry(&path)? else {
            continue;
        };
        if is_info_json_path(&rel) {
            import_info_json(&path, &payload, doc, used_ids, warnings)?;
            continue;
        }

        let val = match parse_bounded_json_outcome(&payload) {
            BoundedJsonOutcome::Value(v) => v,
            BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
            BoundedJsonOutcome::SyntaxOrType(err) => {
                warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, &path, format!("could not parse JSON entry `{path}`: {err}")));
                continue;
            }
        };

        classify_and_register_json_value(&rel, &path, &val, doc, used_ids, warnings, meta_index)?;
    }
    Ok(())
}

fn import_csv_pass(
    zip_index: &mut ZipIndex<'_>,
    root_prefix: &str,
    handled_paths: &mut HashSet<String>,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    meta_index: &TableMetaIndex,
) -> Result<usize, FormatError> {
    let csv_paths: Vec<String> = zip_index
        .entry_names()
        .filter(|p| !handled_paths.contains(*p) && (has_ext_ci(p, ".csv") || has_ext_ci(p, ".tsv")))
        .map(str::to_owned)
        .collect();

    let mut used_cells: usize = 0;
    let mut data_idx = 1_usize;
    let mut matched_csv_keys: HashSet<String> = HashSet::new();

    for path in csv_paths {
        handled_paths.insert(path.clone());
        let Some(payload) = zip_index.read_entry(&path)? else {
            continue;
        };
        let text = match std::str::from_utf8(&payload) {
            Ok(s) => s,
            Err(err) => {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::UnsupportedChunk,
                    &path,
                    format!("CSV/TSV entry is not valid UTF-8 and was skipped: {err}"),
                ));
                continue;
            }
        };
        let rel = strip_root_prefix(&path, root_prefix);
        let rel_lower = rel.to_ascii_lowercase();
        let rel_stem = stem_without_ext(rel).to_ascii_lowercase();
        let rel_dir = parent_dir(rel).to_ascii_lowercase();
        let base_stem = rel.rsplit('/').next().map(stem_without_ext).unwrap_or("").to_ascii_lowercase();

        let meta = if let Some(m) = meta_index.by_csv.get(&rel_lower) {
            matched_csv_keys.insert(rel_lower);
            m.clone()
        } else if let Some(m) = meta_index.by_dir.get(&rel_dir) {
            m.clone()
        } else if let Some(m) = meta_index.by_stem.get(&rel_stem).or_else(|| meta_index.by_stem.get(&base_stem)) {
            m.clone()
        } else {
            PrismTableMeta::default()
        };

        let remaining_cells = MAX_PROJECT_CELLS.saturating_sub(used_cells);
        let ds = import_csv_entry(&path, text, &meta, data_idx, used_ids, warnings, remaining_cells)?;
        used_cells = accumulate_project_cells(used_cells, &ds)?;
        doc.add_data_sheet(ds)?;
        data_idx += 1;
    }

    let mut reported_missing: HashSet<String> = HashSet::new();
    for expected in &meta_index.expected_csv_refs {
        if !matched_csv_keys.contains(&expected.lookup_key) && reported_missing.insert(expected.lookup_key.clone()) {
            warnings.push(ImportWarning::new(
                ImportWarningKind::MissingMetadata,
                expected.raw_display.clone(),
                format!("referenced table CSV/TSV `{}` was not found in the `.prism` archive", expected.raw_display),
            ));
        }
    }
    Ok(used_cells)
}

fn import_pzfx_and_tail_passes(
    zip_index: &mut ZipIndex<'_>,
    handled_paths: &mut HashSet<String>,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    used_cells: &mut usize,
) -> Result<(), FormatError> {
    let pzfx_paths: Vec<String> =
        zip_index.entry_names().filter(|p| !handled_paths.contains(*p) && has_ext_ci(p, ".pzfx")).map(str::to_owned).collect();
    for path in pzfx_paths {
        handled_paths.insert(path.clone());
        if let Some(payload) = zip_index.read_entry(&path)? {
            merge_embedded_pzfx(&payload, doc, used_ids, warnings, used_cells)?;
        }
    }

    let remaining_paths: Vec<String> = zip_index.entry_names().filter(|p| !handled_paths.contains(*p)).map(str::to_owned).collect();
    for path in remaining_paths {
        let is_sqlite = is_sqlite_path(&path)
            || zip_index.entry_info(&path).is_some_and(|info| {
                info.uncompressed_size <= 64 * 1024 && zip_index.read_entry(&path).ok().flatten().is_some_and(|b| b.starts_with(b"SQLite format 3\0"))
            });
        let msg = if is_sqlite {
            format!("embedded SQLite database `{path}` cannot be imported natively without tabular CSV/JSON/PZFX chunks")
        } else {
            format!("unsupported or binary `.prism` chunk `{path}` was skipped")
        };
        warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, path, msg));
    }
    Ok(())
}

// ============================================================================
// Shared Helpers
// ============================================================================

pub(super) fn stem_without_ext(path: &str) -> &str {
    path.rsplit_once('.').map_or(path, |(stem, _)| stem)
}

pub(super) fn accumulate_project_cells(used_cells: usize, ds: &DataSheet) -> Result<usize, FormatError> {
    let actual_cells = ds.archetype.allocated_cell_slots();
    let next_total = used_cells.checked_add(actual_cells).ok_or_else(|| FormatError::InvalidPipeline {
        reason: format!("sheet `{}` cell allocation overflows project budget cap ({MAX_PROJECT_CELLS})", ds.id),
    })?;
    if next_total > MAX_PROJECT_CELLS {
        let remaining = MAX_PROJECT_CELLS.saturating_sub(used_cells);
        return Err(FormatError::InvalidPipeline {
            reason: format!(
                "sheet `{}` cell allocation ({actual_cells}) exceeds remaining project import budget ({remaining}, cap {MAX_PROJECT_CELLS})",
                ds.id
            ),
        });
    }
    Ok(next_total)
}

fn merge_embedded_pzfx(
    payload: &[u8],
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    used_cells: &mut usize,
) -> Result<(), FormatError> {
    let sub = import_pzfx_bytes_with_used_cells(payload, used_cells)?;
    warnings.extend(sub.warnings);

    let mut info_id_remap: BTreeMap<SheetId, SheetId> = BTreeMap::new();
    let mut infos_to_add = Vec::with_capacity(sub.document.info_sheets.len());
    for mut info in sub.document.info_sheets {
        let old_id = info.id.clone();
        let idx = doc.info_sheets.len() + infos_to_add.len() + 1;
        let new_id = allocate_valid_unique_sheet_id(Some(old_id.as_str()), "info", idx, used_ids, warnings);
        if new_id != old_id {
            info_id_remap.insert(old_id, new_id.clone());
        }
        info.id = new_id;
        infos_to_add.push(info);
    }

    let mut data_id_remap: BTreeMap<SheetId, SheetId> = BTreeMap::new();
    let mut datas_to_add = Vec::with_capacity(sub.document.data_sheets.len());
    for mut ds in sub.document.data_sheets {
        let old_id = ds.id.clone();
        let idx = doc.data_sheets.len() + datas_to_add.len() + 1;
        let new_id = allocate_valid_unique_sheet_id(Some(old_id.as_str()), "data", idx, used_ids, warnings);
        if new_id != old_id {
            data_id_remap.insert(old_id, new_id.clone());
        }
        ds.id = new_id;
        if let Some(ref mut info_id) = ds.info_sheet_id
            && let Some(remapped) = info_id_remap.get(info_id)
        {
            *info_id = remapped.clone();
        }
        datas_to_add.push(ds);
    }

    for mut info in infos_to_add {
        for linked in &mut info.linked_data_sheets {
            if let Some(remapped) = data_id_remap.get(linked) {
                *linked = remapped.clone();
            }
        }
        doc.add_info_sheet(info)?;
    }
    for mut ds in datas_to_add {
        for region in &mut ds.linked_regions {
            if let LinkSource::InternalSheet { ref mut sheet_id, .. } = region.spec.source
                && let Some(remapped) = data_id_remap.get(sheet_id)
            {
                *sheet_id = remapped.clone();
            }
        }
        doc.add_data_sheet(ds)?;
    }
    Ok(())
}

fn import_info_json(
    path: &str,
    payload: &[u8],
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Result<(), FormatError> {
    let val = match parse_bounded_json_outcome(payload) {
        BoundedJsonOutcome::Value(v) => v,
        BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
        BoundedJsonOutcome::SyntaxOrType(err) => {
            warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, path, format!("could not parse info JSON `{path}`: {err}")));
            return Ok(());
        }
    };
    let Some(meta) = parse_info_meta_value(&val) else {
        warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, path, format!("could not parse info JSON `{path}`")));
        return Ok(());
    };
    import_info_meta(&meta, doc, used_ids, warnings)
}

pub(super) fn import_info_meta(
    meta: &PrismInfoMeta,
    doc: &mut ProjectDocument,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
) -> Result<(), FormatError> {
    let idx = doc.info_sheets.len() + 1;
    let id = allocate_valid_unique_sheet_id(meta.id.as_deref(), "info", idx, used_ids, warnings);
    let raw_title = meta.title.as_deref().map(str::trim).filter(|s| !s.is_empty()).map_or_else(|| format!("Info {idx}"), str::to_owned);
    let title = clamp_title(&raw_title, id.as_str(), warnings);
    let mut sheet = InfoSheet::new_preseeded(id.as_str().to_owned(), title)?;
    sheet.constants.clear();
    for entry in &meta.constants {
        let name = clamp_title(&entry.name, id.as_str(), warnings);
        let units = entry.units.as_deref().map(|u| clamp_title(u, "units", warnings)).filter(|u| !u.is_empty());
        sheet.constants.push(InfoConstant::new(name, entry.value.clone(), units)?);
    }
    if let Some(notes) = &meta.notes {
        sheet.notes_markdown = notes.clone();
    }
    doc.add_info_sheet(sheet)?;
    Ok(())
}

pub(super) fn parse_generic_constant_value(v: &serde_json::Value) -> (ConstantValue, Option<String>) {
    if let Some(obj) = v.as_object()
        && let Some(inner) = obj.get("value")
    {
        let units = obj.get("units").and_then(serde_json::Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned);
        return (scalar_json_to_constant(inner), units);
    }
    (scalar_json_to_constant(v), None)
}

pub(super) fn scalar_json_to_constant(v: &serde_json::Value) -> ConstantValue {
    match v {
        serde_json::Value::Null => ConstantValue::Empty,
        serde_json::Value::Number(n) => match n.as_f64().filter(|x| x.is_finite()) {
            Some(f) => ConstantValue::Number(f),
            None => ConstantValue::Text(n.to_string()),
        },
        serde_json::Value::String(s) => ConstantValue::Text(s.clone()),
        serde_json::Value::Bool(b) => ConstantValue::Text(b.to_string()),
        other => ConstantValue::Text(other.to_string()),
    }
}

fn import_csv_entry(
    path: &str,
    raw_text: &str,
    meta: &PrismTableMeta,
    idx: usize,
    used_ids: &mut HashSet<String>,
    warnings: &mut Vec<ImportWarning>,
    remaining_cells: usize,
) -> Result<DataSheet, FormatError> {
    let text = raw_text.strip_prefix('\u{FEFF}').unwrap_or(raw_text);
    let fallback_title = path.rsplit('/').next().map(stem_without_ext).filter(|s| !s.is_empty()).unwrap_or("Table");
    let id = allocate_valid_unique_sheet_id(meta.id.as_deref(), "data", idx, used_ids, warnings);
    let raw_title = meta.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| fallback_title.to_owned());
    let title = clamp_title(&raw_title, id.as_str(), warnings);

    let kind = parse_table_kind(meta.kind.as_deref(), path, warnings);
    let replicates = match meta.replicates {
        Some(0) => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                path,
                format!("`.prism` table `{path}` specified replicates=0; defaulted to 1"),
            ));
            1
        }
        Some(n) => n,
        None => 1,
    };
    let subcolumn_mode = parse_subcolumn_mode(kind, meta.subcolumn_mode.as_deref(), replicates, path, warnings);

    let mut opts = if has_ext_ci(path, ".tsv") { CsvOptions::tsv() } else { CsvOptions::detect(text) };
    if let Some(d) = meta.delimiter {
        opts.delimiter = d;
    }
    if let Some(dec) = meta.decimal_separator {
        opts.decimal_separator = dec;
    }
    if let Some(has_rt) = meta.has_row_titles {
        opts.has_row_titles = has_rt;
    } else if csv_has_explicit_row_title_header(text, kind, &opts) {
        opts.has_row_titles = true;
    }

    import_csv_to_datasheet_with_budget(id, title, text, kind, subcolumn_mode, &opts, remaining_cells)
}

fn csv_has_explicit_row_title_header(text: &str, kind: TableKind, opts: &CsvOptions) -> bool {
    let prefix: String = text.strip_prefix('\u{FEFF}').unwrap_or(text).lines().take(16).collect::<Vec<_>>().join("\n");
    let Ok(records) = parse_delimited_records(&prefix, opts) else {
        return false;
    };
    let Some(first_row) = records.first() else {
        return false;
    };
    let Some(first_hdr) = first_row.first().map(|h| h.trim()) else {
        return false;
    };
    if first_row.len() < 2 {
        return false;
    }
    let first_line = first_hdr.split('\n').next().map(str::trim).unwrap_or("");
    let header_matches =
        |expected: &str| first_hdr.eq_ignore_ascii_case(expected) || (first_hdr.contains('\n') && first_line.eq_ignore_ascii_case(expected));
    header_matches("Row Title")
        || (kind == TableKind::Contingency && header_matches("Outcome / Exposure"))
        || (kind == TableKind::Grouped && header_matches("Row Factor"))
}

fn parse_table_kind(raw: Option<&str>, source: &str, warnings: &mut Vec<ImportWarning>) -> TableKind {
    let trimmed = raw.map(str::trim).unwrap_or("");
    match trimmed.to_ascii_lowercase().as_str() {
        "" | "column" | "oneway" => TableKind::Column,
        "xy" => TableKind::Xy,
        "grouped" | "twoway" => TableKind::Grouped,
        "contingency" => TableKind::Contingency,
        "survival" => TableKind::Survival,
        "partsofwhole" | "parts_of_whole" | "parts-of-whole" => TableKind::PartsOfWhole,
        "multiplevariables" | "multiple_variables" | "multiple-variables" | "huge" => {
            if trimmed.eq_ignore_ascii_case("huge") {
                warnings.push(ImportWarning::new(
                    ImportWarningKind::UnsupportedTableType,
                    source,
                    format!("`.prism` table kind `Huge` on `{source}` mapped to MultipleVariables"),
                ));
            }
            TableKind::MultipleVariables
        }
        "nested" => TableKind::Nested,
        _ => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::UnsupportedTableType,
                source,
                format!("unrecognized `.prism` table kind `{trimmed}`, defaulting to Column"),
            ));
            TableKind::Column
        }
    }
}

fn parse_subcolumn_mode(kind: TableKind, raw: Option<&str>, replicates: usize, source: &str, warnings: &mut Vec<ImportWarning>) -> SubcolumnMode {
    let trimmed = raw.map(str::trim).unwrap_or("");
    let candidate = match trimmed.to_ascii_lowercase().as_str() {
        "" | "single" | "none" => {
            if matches!(kind, TableKind::Grouped | TableKind::Nested) {
                SubcolumnMode::RawReplicates(replicates.max(1))
            } else {
                if replicates > 1
                    && matches!(
                        kind,
                        TableKind::Column | TableKind::Contingency | TableKind::Survival | TableKind::PartsOfWhole | TableKind::MultipleVariables
                    )
                {
                    warnings.push(ImportWarning::new(
                        ImportWarningKind::CoercedValue,
                        source,
                        format!("replicates={replicates} is not supported for `{kind:?}` without a summary mode; using Single"),
                    ));
                } else if replicates > 1 && kind == TableKind::Xy {
                    return SubcolumnMode::RawReplicates(replicates);
                }
                SubcolumnMode::Single
            }
        }
        "rawreplicates" | "replicates" | "raw" | "raw-replicates" => SubcolumnMode::RawReplicates(replicates.max(1)),
        "meansdn" | "sd" | "sdn" => SubcolumnMode::MeanSdN,
        "meansemn" | "sem" | "semn" | "sen" | "se" => SubcolumnMode::MeanSemN,
        "meancvn" | "cv" | "cvn" => SubcolumnMode::MeanCvN,
        "meansd" => SubcolumnMode::MeanSd,
        "meansem" => SubcolumnMode::MeanSem,
        "meanlowhigh" | "low-high" | "lowhigh" | "plus-minus" | "plusminus" => SubcolumnMode::MeanLowHigh,
        "upperlowerlimits" | "upper-lower" | "upper-lower-limits" | "upperlower" | "limits" => SubcolumnMode::UpperLowerLimits,
        "medianiqr" | "median-iqr" | "iqr" => SubcolumnMode::MedianIqr,
        _ => {
            warnings.push(ImportWarning::new(
                ImportWarningKind::CoercedValue,
                source,
                format!("unrecognized `.prism` subcolumn mode `{trimmed}`, using default"),
            ));
            if matches!(kind, TableKind::Grouped | TableKind::Nested) {
                SubcolumnMode::RawReplicates(replicates.max(1))
            } else {
                SubcolumnMode::Single
            }
        }
    };
    if kind.allows_subcolumn_mode(candidate) {
        candidate
    } else if matches!(kind, TableKind::Grouped | TableKind::Nested) {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            source,
            format!("subcolumn mode {candidate:?} is not valid for {kind:?} on `{source}`; using RawReplicates"),
        ));
        SubcolumnMode::RawReplicates(replicates.max(1))
    } else {
        warnings.push(ImportWarning::new(
            ImportWarningKind::CoercedValue,
            source,
            format!("subcolumn mode {candidate:?} is not valid for {kind:?} on `{source}`; using Single"),
        ));
        SubcolumnMode::Single
    }
}
