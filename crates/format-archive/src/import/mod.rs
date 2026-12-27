//! Lazy `.prism` ZIP container importer routing across CurveBook-native embedded projects,
//! external ID-indexed `.prism` archives (§5.1–§5.3), and legacy generic `manifest.json`/CSV
//! containers.

use std::collections::{BTreeMap, HashSet};

use curvebook_doc::{
    MAX_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSET_BYTES, MAX_PROJECT_IMAGE_ASSETS, ProjectDocument, SheetId, ValidationMode, is_valid_asset_id,
    remap_document_sheet_references,
};

use crate::analyses::{AnalysisImportContext, ExternalDataSetPositions, import_external_analyses};
use crate::graphs::{GraphImportContext, import_external_graphs};
use crate::layouts::import_external_layouts;
use crate::schema::{
    ArchiveIdIndex, ExternalDocumentIndex, MAX_ARCHIVE_CELL_ATTR_RANGES, is_external_indexed_document, looks_like_external_indexed_document_bytes,
};
use curvebook_format_core::archive::{
    ArchiveDocumentRef, BoundedJsonOutcome, MAX_ARCHIVE_ENTRY_BYTES, MAX_ARCHIVE_UNCOMPRESSED_BYTES, MAX_EXTERNAL_ARCHIVE_FILE_BYTES,
    StreamedDocumentOutcome, clamp_peek_schema_version, count_legacy_waffle_layouts_in_json, finalize_and_migrate_streamed_document,
    migrate_document_json, parse_bounded_json_outcome, parse_streamed_document_outcome, validate_archive_save_limits,
    validate_project_document_with_mode,
};
use curvebook_format_core::error::{BoundedImportWarnings, FormatError, ImportReport, ImportWarning, ImportWarningKind};
use curvebook_format_core::image_asset::check_stored_image_asset;
use curvebook_format_core::zip::{BoundedByteCounter, ZipEntryClass, ZipIndex, ZipLimits, ZipReadOptions};
use curvebook_format_pzfx::{allocate_valid_unique_sheet_id, clamp_title};

mod external;
mod format_meta;
mod layout_checks;
mod legacy;
mod meta_index;

pub use external::is_supported_external_table_plan;

use external::{ExternalImportCtx, import_external_data_sheet, import_external_info_sheets};
use legacy::{accumulate_project_cells, import_generic_archive, inspect_manifest_bounded};
use meta_index::{is_sqlite_path, starts_with_dir_ci};

/// Maximum cumulative dense `Cell` entries allocated across all tables of a `.prism` import.
pub const MAX_PROJECT_CELLS: usize = curvebook_format_core::csv::MAX_IMPORT_CELLS;

pub use curvebook_format_core::zip::{MAX_ARCHIVE_ZIP_ENTRIES, external_archive_zip_limits};

/// Import a `.prism` ZIP container from raw bytes using [`external_archive_zip_limits`].
pub fn import_prism_bytes(bytes: &[u8]) -> Result<ImportReport, FormatError> {
    import_prism_bytes_with_limits(bytes, external_archive_zip_limits())
}

/// Import a `.prism` ZIP container enforcing explicit [`ZipLimits`].
pub fn import_prism_bytes_with_limits(bytes: &[u8], limits: ZipLimits) -> Result<ImportReport, FormatError> {
    if bytes.len() > MAX_EXTERNAL_ARCHIVE_FILE_BYTES {
        return Err(FormatError::FileTooLarge {
            path: String::from(".prism"),
            actual_bytes: Some(bytes.len() as u64),
            limit_bytes: MAX_EXTERNAL_ARCHIVE_FILE_BYTES,
        });
    }
    if curvebook_format_pzfx::is_binary_pzf_bytes(bytes) {
        return Err(curvebook_format_pzfx::binary_pzf_unsupported_error());
    }
    let mut zip_index = ZipIndex::from_bytes_with_options(bytes, limits, ZipReadOptions::external_interop())?;
    let root_prefix = detect_archive_root_prefix(&zip_index);
    let mut warnings = Vec::new();

    let report = match route_document_json(&mut zip_index, &root_prefix, &mut warnings)? {
        DocumentRoute::NativeEmbedded(report) => *report,
        DocumentRoute::ExternalIndexed { doc_val } => import_external_indexed_archive(&mut zip_index, &doc_val, warnings)?,
        DocumentRoute::Generic { doc_meta, handled_doc_path } => {
            import_generic_archive(&mut zip_index, &root_prefix, doc_meta, handled_doc_path, warnings)?
        }
    };
    validate_archive_save_limits(&report.document)?;
    validate_promoted_fallback_save_budget(&report)?;
    Ok(report)
}

fn validate_promoted_fallback_save_budget(report: &ImportReport) -> Result<(), FormatError> {
    if report.promoted_analyses.is_empty() {
        return Ok(());
    }

    let assets_bytes: u64 = report.document.image_assets.iter().map(|a| a.bytes.len() as u64).sum();
    let doc_cap = MAX_ARCHIVE_ENTRY_BYTES.min(MAX_ARCHIVE_UNCOMPRESSED_BYTES.saturating_sub(assets_bytes));
    let mut counter = BoundedByteCounter::new(doc_cap);
    let doc_view = ArchiveDocumentRef::from_doc(&report.document);
    if let Err(err) = serde_json::to_writer(&mut counter, &doc_view) {
        if counter.exceeded() {
            return Err(FormatError::ZipBomb { reason: format!("archive document + promoted fallback exceeds save entry budget ({doc_cap} bytes)") });
        }
        return Err(FormatError::from(err));
    }
    for pref in &report.promoted_analyses {
        if let Err(err) = serde_json::to_writer(&mut counter, &(&pref.fallback.tabs, &pref.fallback.scalars)) {
            if counter.exceeded() {
                return Err(FormatError::ZipBomb {
                    reason: format!("archive document + promoted fallback exceeds save entry budget ({doc_cap} bytes)"),
                });
            }
            return Err(FormatError::from(err));
        }
    }
    Ok(())
}

enum DocumentRoute {
    NativeEmbedded(Box<ImportReport>),
    ExternalIndexed { doc_val: serde_json::Value },
    Generic { doc_meta: Option<(String, serde_json::Value)>, handled_doc_path: Option<String> },
}

fn route_document_json(zip_index: &mut ZipIndex<'_>, root_prefix: &str, warnings: &mut Vec<ImportWarning>) -> Result<DocumentRoute, FormatError> {
    let Some(doc_path) = find_document_json_path(zip_index, root_prefix) else {
        return Ok(DocumentRoute::Generic { doc_meta: None, handled_doc_path: None });
    };
    let Some(raw_doc_bytes) = zip_index.read_entry(&doc_path)? else {
        return Ok(DocumentRoute::Generic { doc_meta: None, handled_doc_path: None });
    };
    let doc_bytes = raw_doc_bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(&raw_doc_bytes);

    let streamed = match parse_streamed_document_outcome(doc_bytes) {
        StreamedDocumentOutcome::Parsed(doc) => *doc,
        StreamedDocumentOutcome::BudgetExceeded(err) | StreamedDocumentOutcome::DataError(err) => return Err(err),
        StreamedDocumentOutcome::NonObject | StreamedDocumentOutcome::SyntaxOrType(_) => {
            return match parse_bounded_json_outcome(doc_bytes) {
                BoundedJsonOutcome::Value(value) => {
                    if is_external_indexed_document(&value) {
                        Ok(DocumentRoute::ExternalIndexed { doc_val: value })
                    } else {
                        Ok(DocumentRoute::Generic { doc_meta: Some((doc_path.clone(), value)), handled_doc_path: Some(doc_path) })
                    }
                }
                BoundedJsonOutcome::BudgetExceeded(err) => Err(err),
                BoundedJsonOutcome::SyntaxOrType(err) => {
                    if looks_like_external_indexed_document_bytes(doc_bytes, zip_index) {
                        return Err(FormatError::Json(format!("malformed external `.prism` index `{doc_path}`: {err}")));
                    }
                    warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, &doc_path, format!("could not parse `{doc_path}`: {err}")));
                    Ok(DocumentRoute::Generic { doc_meta: None, handled_doc_path: Some(doc_path) })
                }
            };
        }
    };

    if !streamed.has_data_sheets_key {
        let value = match parse_bounded_json_outcome(doc_bytes) {
            BoundedJsonOutcome::Value(v) => v,
            BoundedJsonOutcome::BudgetExceeded(err) => return Err(err),
            BoundedJsonOutcome::SyntaxOrType(err) => {
                if looks_like_external_indexed_document_bytes(doc_bytes, zip_index) {
                    return Err(FormatError::Json(format!("malformed external `.prism` index `{doc_path}`: {err}")));
                }
                serde_json::Value::Object(serde_json::Map::new())
            }
        };
        if is_external_indexed_document(&value) {
            return Ok(DocumentRoute::ExternalIndexed { doc_val: value });
        }
        return Ok(DocumentRoute::Generic { doc_meta: Some((doc_path.clone(), value)), handled_doc_path: Some(doc_path) });
    }

    // Native CurveBook embedded `document.json`: check legacy LumenCraft manifest first.
    if let Some(manifest_path) = find_archive_path_ci(zip_index, "manifest.json", root_prefix)
        && let Some(manifest_bytes) = zip_index.read_entry(&manifest_path)?
    {
        let _ = inspect_manifest_bounded(Some((manifest_path, manifest_bytes)))?;
    }

    let version = match streamed.meta_doc.get("schema_version") {
        None | Some(serde_json::Value::Null) => 0,
        Some(v) => match v.as_u64() {
            Some(n) => clamp_peek_schema_version(n),
            None => {
                return Err(FormatError::Json(String::from("invalid `schema_version` in embedded `document.json`: expected unsigned integer")));
            }
        },
    };
    let mut doc_warnings = streamed.warnings;
    let waffle_count = count_legacy_waffle_layouts_in_json(&streamed.meta_doc);
    if waffle_count > 0 {
        doc_warnings.push(format!("normalized {waffle_count} legacy `Waffle10x10` Parts-of-Whole series to `Donut` layout"));
    }
    let migrated = migrate_document_json(streamed.meta_doc, version)?;
    precheck_migrated_image_assets(&migrated)?;
    let mut doc = finalize_and_migrate_streamed_document(migrated, streamed.heavy, version, ValidationMode::Normalize, &mut doc_warnings)?;
    doc.data_sheets.iter().try_fold(0_usize, accumulate_project_cells)?;
    hydrate_embedded_image_assets(zip_index, root_prefix, &mut doc)?;
    sanitize_invalid_document_sheet_ids(&mut doc, warnings);
    validate_project_document_with_mode(&mut doc, ValidationMode::Normalize, &mut doc_warnings)?;
    for msg in doc_warnings {
        warnings.push(ImportWarning::new(ImportWarningKind::TruncatedMetadata, ".prism", msg));
    }

    let all_names: Vec<String> = zip_index.entry_names().map(str::to_owned).collect();
    for path in all_names {
        let rel = strip_root_prefix(&path, root_prefix);
        if !rel.eq_ignore_ascii_case("document.json")
            && !rel.eq_ignore_ascii_case("manifest.json")
            && !starts_with_dir_ci(rel, &["sheets/", "assets/"])
        {
            let msg = if is_sqlite_path(&path) {
                format!("embedded SQLite database `{path}` was ignored because `document.json` provided full project state")
            } else {
                format!("auxiliary `.prism` chunk `{path}` was ignored because `document.json` provided full project state")
            };
            warnings.push(ImportWarning::new(ImportWarningKind::UnsupportedChunk, path, msg));
        }
    }
    Ok(DocumentRoute::NativeEmbedded(Box::new(ImportReport::new(doc, std::mem::take(warnings)))))
}

// ============================================================================
// External ID-Indexed `.prism` Importer (§5.1, §5.2, §5.3)
// ============================================================================

fn import_external_indexed_archive(
    zip_index: &mut ZipIndex<'_>,
    doc_val: &serde_json::Value,
    warnings: Vec<ImportWarning>,
) -> Result<ImportReport, FormatError> {
    let doc_index = ExternalDocumentIndex::from_json_bounded(doc_val)?;
    let id_index = ArchiveIdIndex::from_zip_index(zip_index);
    let mut warnings = BoundedImportWarnings::from_vec(warnings);

    let raw_proj_title = doc_index.title.clone().filter(|s| !s.trim().is_empty()).unwrap_or_else(|| String::from("Imported Project"));
    let proj_title = warnings.with_scratch(|buf| clamp_title(&raw_proj_title, "project", buf));
    let mut doc = ProjectDocument::new(proj_title)?;
    let mut used_ids: HashSet<String> = HashSet::new();
    let mut used_cells: usize = 0;
    let mut remaining_attr_ranges: usize = MAX_ARCHIVE_CELL_ATTR_RANGES;
    let mut data_uid_to_sheet_id: BTreeMap<String, SheetId> = BTreeMap::new();
    let mut data_set_positions = ExternalDataSetPositions::new();
    let mut uid_to_sheet_id: BTreeMap<String, SheetId> = BTreeMap::new();

    // 1. Data sheets (listed in `sheets.data`, skipping `view` / `ANALYSIS_VIEW` sheets).
    {
        let mut import_ctx = ExternalImportCtx {
            zip_index,
            id_index: &id_index,
            doc_index: &doc_index,
            used_ids: &mut used_ids,
            used_cells: &mut used_cells,
            remaining_attr_ranges: &mut remaining_attr_ranges,
            warnings: &mut warnings,
        };
        for (idx, sheet_uid) in doc_index.data_sheet_ids.iter().enumerate() {
            let Some((ds, data_set_uids)) = import_external_data_sheet(&mut import_ctx, sheet_uid, idx)? else {
                continue;
            };
            for (pos, ds_uid) in data_set_uids.into_iter().enumerate() {
                data_set_positions.insert(ds_uid, (sheet_uid.clone(), pos));
            }
            data_uid_to_sheet_id.insert(sheet_uid.clone(), ds.id.clone());
            uid_to_sheet_id.insert(sheet_uid.clone(), ds.id.clone());
            doc.add_data_sheet(ds)?;
        }
    }

    // 2. Info sheets (`info/<uid>/sheet.json`).
    {
        let mut import_ctx = ExternalImportCtx {
            zip_index,
            id_index: &id_index,
            doc_index: &doc_index,
            used_ids: &mut used_ids,
            used_cells: &mut used_cells,
            remaining_attr_ranges: &mut remaining_attr_ranges,
            warnings: &mut warnings,
        };
        import_external_info_sheets(&mut import_ctx, &data_uid_to_sheet_id, &mut uid_to_sheet_id, &mut doc)?;
    }

    // 3. Analyses (`analyses/<uid>/` via 3-hop `preferredResultSheet` chain).
    let mut promoted_analyses = Vec::new();
    let mut analysis_ctx = AnalysisImportContext {
        id_index: &id_index,
        doc_index: &doc_index,
        data_uid_to_sheet_id: &data_uid_to_sheet_id,
        data_set_positions: &data_set_positions,
        uid_to_sheet_id: &mut uid_to_sheet_id,
        used_ids: &mut used_ids,
        warnings: &mut warnings,
        promoted_analyses: &mut promoted_analyses,
    };
    import_external_analyses(zip_index, &mut doc, &mut analysis_ctx)?;

    // 4. Graphs & layouts (basic editable graph reconstruction from `inputDataSets` +
    // `floatingNotes` text annotations, raster preview/media ingestion, and opaque binary warnings).
    let mut graph_ctx = GraphImportContext {
        id_index: &id_index,
        doc_index: &doc_index,
        data_uid_to_sheet_id: &data_uid_to_sheet_id,
        data_set_positions: &data_set_positions,
        uid_to_sheet_id: &mut uid_to_sheet_id,
        used_ids: &mut used_ids,
        warnings: &mut warnings,
    };
    import_external_graphs(zip_index, &mut doc, &mut graph_ctx)?;
    import_external_layouts(zip_index, &id_index, &doc_index, &mut doc, &mut uid_to_sheet_id, &mut used_ids, &mut warnings)?;

    // 5. Restore navigator selection if `uiSettings.currentSheets` resolves to an imported sheet,
    // otherwise fall back to the first imported sheet across data/info/result/graph/layout folders.
    if let Some(ref selected_uid) = doc_index.selected_sheet_uid
        && let Some(mapped_id) = uid_to_sheet_id.get(selected_uid)
    {
        let _ = doc.select_in_navigator(mapped_id);
    }
    if doc.active_sheet_id.is_none() {
        let fallback_id = doc
            .data_sheets
            .first()
            .map(|s| s.id.clone())
            .or_else(|| doc.info_sheets.first().map(|s| s.id.clone()))
            .or_else(|| doc.result_sheets.first().map(|s| s.id.clone()))
            .or_else(|| doc.graph_sheets.first().map(|s| s.id.clone()))
            .or_else(|| doc.layout_sheets.first().map(|s| s.id.clone()));
        if let Some(id) = fallback_id {
            let _ = doc.select_in_navigator(&id);
        }
    }

    // 6. Report unread/opaque entries (e.g. `.dt`, `.bin`, `.cache`, `misc/*`) via `ZipIndex`
    // without decompressing them.
    warnings.with_scratch(|buf| report_unread_opaque_entries(zip_index, buf));

    let remap = warnings.with_scratch(|buf| sanitize_invalid_document_sheet_ids(&mut doc, buf));
    if !remap.is_empty() {
        for pref in &mut promoted_analyses {
            if let Some(new_id) = remap.get(&pref.sheet_id) {
                pref.sheet_id = new_id.clone();
            }
        }
    }
    let mut doc_warnings = Vec::new();
    validate_project_document_with_mode(&mut doc, ValidationMode::Normalize, &mut doc_warnings)?;
    for msg in doc_warnings {
        warnings.push_with(|| ImportWarning::new(ImportWarningKind::TruncatedMetadata, ".prism", msg));
    }
    Ok(ImportReport::with_promoted_analyses(doc, warnings.into_vec(), promoted_analyses))
}

fn is_benign_table_content_json(path: &str) -> bool {
    let mut rev = path.split('/').filter(|s| !s.is_empty()).rev();
    let Some(file) = rev.next() else {
        return false;
    };
    let Some(uid) = rev.next() else {
        return false;
    };
    let Some(tables) = rev.next() else {
        return false;
    };
    let Some(data) = rev.next() else {
        return false;
    };
    file.eq_ignore_ascii_case("content.json") && !uid.is_empty() && tables.eq_ignore_ascii_case("tables") && data.eq_ignore_ascii_case("data")
}

fn report_unread_opaque_entries(zip_index: &ZipIndex<'_>, warnings: &mut Vec<ImportWarning>) {
    let mut counts: BTreeMap<ZipEntryClass, usize> = BTreeMap::new();
    for path in zip_index.unread_entry_names() {
        if path.starts_with("__MACOSX/") || is_benign_table_content_json(path) {
            continue;
        }
        let class = curvebook_format_core::zip::classify_zip_entry_name(path);
        *counts.entry(class).or_insert(0) += 1;
    }
    for (class, count) in counts {
        if count == 0 {
            continue;
        }
        let label = match class {
            ZipEntryClass::Preview => "preview",
            ZipEntryClass::Cache => "cache",
            ZipEntryClass::Database => "database",
            ZipEntryClass::Other => "opaque/auxiliary",
        };
        warnings.push(ImportWarning::new(
            ImportWarningKind::UnsupportedChunk,
            format!("archive/{label}"),
            format!("skipped {count} unread {label} `.prism` archive entr{} without decompressing", if count == 1 { "y" } else { "ies" }),
        ));
    }
}

fn precheck_migrated_image_assets(migrated: &serde_json::Value) -> Result<(), FormatError> {
    let Some(raw_assets) = migrated.get("image_assets").and_then(serde_json::Value::as_array) else {
        return Ok(());
    };
    if raw_assets.len() > MAX_PROJECT_IMAGE_ASSETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyImageAssets { count: raw_assets.len(), max: MAX_PROJECT_IMAGE_ASSETS }));
    }
    let mut seen_ids = HashSet::with_capacity(raw_assets.len());
    let mut total_inline_bytes = 0_usize;
    for entry in raw_assets {
        if let Some(asset_id) = entry.get("asset_id").and_then(serde_json::Value::as_str)
            && !seen_ids.insert(asset_id)
        {
            return Err(FormatError::DuplicateEntry { path: asset_id.to_owned() });
        }
        if let Some(encoded) = entry.get("bytes").and_then(serde_json::Value::as_str) {
            let clean = encoded.trim();
            if !clean.is_empty() && clean.len().is_multiple_of(4) {
                let pad = if clean.ends_with("==") {
                    2
                } else if clean.ends_with('=') {
                    1
                } else {
                    0
                };
                let decoded_len = (clean.len() / 4).saturating_mul(3).saturating_sub(pad);
                if decoded_len > MAX_IMAGE_ASSET_BYTES {
                    let asset_id = entry.get("asset_id").and_then(serde_json::Value::as_str).unwrap_or("<image>");
                    return Err(FormatError::FileTooLarge {
                        path: format!("assets/{asset_id}"),
                        actual_bytes: Some(decoded_len as u64),
                        limit_bytes: MAX_IMAGE_ASSET_BYTES,
                    });
                }
                total_inline_bytes = total_inline_bytes.saturating_add(decoded_len);
                if total_inline_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
                    return Err(FormatError::Doc(curvebook_doc::DocError::ImageAssetsTooLarge {
                        total_bytes: total_inline_bytes,
                        max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES,
                    }));
                }
            }
        }
    }
    Ok(())
}

fn hydrate_embedded_image_assets(zip_index: &mut ZipIndex<'_>, root_prefix: &str, doc: &mut ProjectDocument) -> Result<(), FormatError> {
    if doc.image_assets.len() > MAX_PROJECT_IMAGE_ASSETS {
        return Err(FormatError::Doc(curvebook_doc::DocError::TooManyImageAssets { count: doc.image_assets.len(), max: MAX_PROJECT_IMAGE_ASSETS }));
    }
    let mut seen_ids = HashSet::with_capacity(doc.image_assets.len());
    let mut total_asset_bytes = 0_usize;
    for asset in &mut doc.image_assets {
        if !is_valid_asset_id(&asset.asset_id) {
            return Err(FormatError::UnsupportedFormat { reason: format!("invalid image asset identifier `{}`", asset.asset_id) });
        }
        if !seen_ids.insert(asset.asset_id.clone()) {
            return Err(FormatError::DuplicateEntry { path: asset.asset_id.clone() });
        }
        let expected_path = format!("assets/{}.{}", asset.asset_id, asset.media_type.extension());
        let found_path = find_archive_path_ci(zip_index, &expected_path, root_prefix);
        let entry_bytes = match found_path {
            Some(p) => zip_index.read_entry(&p)?,
            None => None,
        };
        if asset.bytes.is_empty() {
            let Some(bytes) = entry_bytes else {
                return Err(FormatError::MissingArchiveEntry { path: expected_path });
            };
            if bytes.len() > MAX_IMAGE_ASSET_BYTES {
                return Err(FormatError::FileTooLarge {
                    path: expected_path,
                    actual_bytes: Some(bytes.len() as u64),
                    limit_bytes: MAX_IMAGE_ASSET_BYTES,
                });
            }
            total_asset_bytes = total_asset_bytes.saturating_add(bytes.len());
            if total_asset_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
                return Err(FormatError::Doc(curvebook_doc::DocError::ImageAssetsTooLarge {
                    total_bytes: total_asset_bytes,
                    max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES,
                }));
            }
            check_stored_image_asset(&asset.asset_id, asset.media_type, asset.pixel_size, &bytes)?;
            asset.bytes = bytes;
        } else {
            total_asset_bytes = total_asset_bytes.saturating_add(asset.bytes.len());
            if total_asset_bytes > MAX_PROJECT_IMAGE_ASSET_BYTES {
                return Err(FormatError::Doc(curvebook_doc::DocError::ImageAssetsTooLarge {
                    total_bytes: total_asset_bytes,
                    max_bytes: MAX_PROJECT_IMAGE_ASSET_BYTES,
                }));
            }
            check_stored_image_asset(&asset.asset_id, asset.media_type, asset.pixel_size, &asset.bytes)?;
            if let Some(archived) = entry_bytes
                && archived != asset.bytes
            {
                return Err(FormatError::Json(format!(
                    "image asset `{}` inline bytes in document.json disagree with archive payload",
                    asset.asset_id
                )));
            }
        }
    }
    Ok(())
}

fn detect_archive_root_prefix(zip_index: &ZipIndex<'_>) -> String {
    if find_archive_path_top_ci(zip_index, "manifest.json").is_some() || find_archive_path_top_ci(zip_index, "document.json").is_some() {
        return String::new();
    }
    let mut common_dir: Option<String> = None;
    for path in zip_index.entry_names() {
        if path.starts_with("__MACOSX/") {
            continue;
        }
        let Some((first_seg, _)) = path.split_once('/') else {
            return String::new();
        };
        let candidate = format!("{first_seg}/");
        match &common_dir {
            None => common_dir = Some(candidate),
            Some(prev) if prev.eq_ignore_ascii_case(&candidate) => {}
            Some(_) => return String::new(),
        }
    }
    let Some(dir) = common_dir else {
        return String::new();
    };
    let lower = dir.to_ascii_lowercase();
    if matches!(
        lower.as_str(),
        "sheets/" | "info/" | "assets/" | "scripts/" | "analyses/" | "analysis/" | "graphs/" | "layouts/" | "equations/" | "tables/" | "data/"
    ) {
        String::new()
    } else {
        dir
    }
}

fn find_archive_path_top_ci(zip_index: &ZipIndex<'_>, target: &str) -> Option<String> {
    if zip_index.contains(target) {
        return Some(target.to_owned());
    }
    zip_index.entry_names().find(|p| p.eq_ignore_ascii_case(target)).map(str::to_owned)
}

fn find_archive_path_ci(zip_index: &ZipIndex<'_>, rel_target: &str, root_prefix: &str) -> Option<String> {
    if zip_index.contains(rel_target) {
        return Some(rel_target.to_owned());
    }
    if !root_prefix.is_empty() {
        let prefixed = format!("{root_prefix}{rel_target}");
        if zip_index.contains(&prefixed) {
            return Some(prefixed);
        }
        if let Some(hit) = zip_index.entry_names().find(|p| p.eq_ignore_ascii_case(&prefixed)) {
            return Some(hit.to_owned());
        }
    }
    zip_index.entry_names().find(|p| strip_root_prefix(p, root_prefix).eq_ignore_ascii_case(rel_target)).map(str::to_owned)
}

fn find_document_json_path(zip_index: &ZipIndex<'_>, root_prefix: &str) -> Option<String> {
    if let Some(hit) = find_archive_path_ci(zip_index, "document.json", root_prefix) {
        return Some(hit);
    }
    zip_index
        .entry_names()
        .find(|p| !p.starts_with("__MACOSX/") && p.rsplit('/').next().is_some_and(|name| name.eq_ignore_ascii_case("document.json")))
        .map(str::to_owned)
}

fn strip_root_prefix<'a>(path: &'a str, root_prefix: &str) -> &'a str {
    if root_prefix.is_empty() {
        return path;
    }
    if path.len() >= root_prefix.len() && path.get(..root_prefix.len()).is_some_and(|head| head.eq_ignore_ascii_case(root_prefix)) {
        path.get(root_prefix.len()..).unwrap_or(path)
    } else {
        path
    }
}

fn sanitize_invalid_document_sheet_ids(doc: &mut ProjectDocument, warnings: &mut Vec<ImportWarning>) -> BTreeMap<SheetId, SheetId> {
    let mut used_ids = collect_valid_sheet_ids(doc);
    let mut remap: BTreeMap<SheetId, SheetId> = BTreeMap::new();

    for (idx, info) in doc.info_sheets.iter_mut().enumerate() {
        maybe_sanitize_sheet_id(&mut info.id, "info", idx + 1, &mut used_ids, &mut remap, warnings);
    }
    for (idx, ds) in doc.data_sheets.iter_mut().enumerate() {
        maybe_sanitize_sheet_id(&mut ds.id, "data", idx + 1, &mut used_ids, &mut remap, warnings);
    }
    for (idx, rs) in doc.result_sheets.iter_mut().enumerate() {
        let old_id = rs.id.clone();
        if maybe_sanitize_sheet_id(&mut rs.id, "result", idx + 1, &mut used_ids, &mut remap, warnings) {
            rs.analysis.id = rs.id.clone();
            if let Some(ref mut derived) = rs.analyzable_data
                && derived.id == old_id
            {
                derived.id = rs.id.clone();
            }
        }
    }
    for (idx, gs) in doc.graph_sheets.iter_mut().enumerate() {
        maybe_sanitize_sheet_id(&mut gs.id, "graph", idx + 1, &mut used_ids, &mut remap, warnings);
    }
    for (idx, ls) in doc.layout_sheets.iter_mut().enumerate() {
        maybe_sanitize_sheet_id(&mut ls.id, "layout", idx + 1, &mut used_ids, &mut remap, warnings);
    }

    if !remap.is_empty() {
        remap_document_sheet_references(doc, &remap);
    }
    remap
}

fn collect_valid_sheet_ids(doc: &ProjectDocument) -> HashSet<String> {
    let all_ids = doc
        .info_sheets
        .iter()
        .map(|s| s.id.as_str())
        .chain(doc.data_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.result_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.graph_sheets.iter().map(|s| s.id.as_str()))
        .chain(doc.layout_sheets.iter().map(|s| s.id.as_str()));
    all_ids.filter(|id| SheetId::try_new(*id).is_ok()).map(str::to_owned).collect()
}

fn maybe_sanitize_sheet_id(
    slot: &mut SheetId,
    prefix: &str,
    idx: usize,
    used_ids: &mut HashSet<String>,
    remap: &mut BTreeMap<SheetId, SheetId>,
    warnings: &mut Vec<ImportWarning>,
) -> bool {
    if SheetId::try_new(slot.as_str()).is_ok() {
        return false;
    }
    let old_id = slot.clone();
    let new_id = allocate_valid_unique_sheet_id(Some(old_id.as_str()), prefix, idx, used_ids, warnings);
    remap.insert(old_id, new_id.clone());
    *slot = new_id;
    true
}
