//! Document structural validation, finite-float enforcement, checkpoint validation,
//! dependency cycle detection, and circular hook sanitization.

use std::collections::HashSet;

use curvebook_doc::{
    AnalysisKind, AxisSpec, BracketLabelMode, CURRENT_SCHEMA_VERSION, DataSheet, GraphAnnotation, HookSource, LayoutItem, MAX_TITLE_BYTES,
    NamedCheckpoint, NormalizeAnchor, ParameterScope, ProjectDocument, SheetId, SimulationMode, TransformAnalysisSpec, ValidationMode,
    error::MAX_SHEET_ID_BYTES, extract_template_hooks, sha256_bytes, truncate_utf8_to_bytes, validate_title, validate_title_with_mode,
};

use crate::error::FormatError;
use crate::image_asset::check_stored_image_asset;

use super::streaming::decode_and_validate_document_inner;
use super::{
    ArchiveKind, MAX_ARCHIVE_FILE_BYTES, MAX_TEMPLATE_CATEGORY_BYTES, MAX_TEMPLATE_DESCRIPTION_BYTES, MAX_TEMPLATE_HELP_TOPIC_BYTES,
    MAX_TEMPLATE_INSTRUCTIONS_BYTES, TemplateMetadata,
};

pub(super) const MAX_CHECKPOINTS_PER_PROJECT: usize = 64;

fn is_disallowed_multiline_control(ch: char) -> bool {
    ch.is_control() && !matches!(ch, '\n' | '\r' | '\t')
}

fn has_disallowed_help_topic_scheme(raw: &str) -> bool {
    let trimmed = raw.trim();
    if trimmed.starts_with("//") {
        return true;
    }
    let lower = trimmed.to_ascii_lowercase();
    ["http://", "https://", "ftp://", "ftps://", "file://", "ws://", "wss://", "mailto:", "javascript:", "data:"]
        .iter()
        .any(|prefix| lower.starts_with(prefix))
}

fn validate_single_line_template_field(
    value: &mut String,
    field: &str,
    max_bytes: usize,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    if value.chars().any(char::is_control) {
        if mode == ValidationMode::Strict {
            return Err(FormatError::Json(format!("template_metadata.{field} must not contain control characters")));
        }
        let cleaned: String = value
            .chars()
            .filter_map(|ch| {
                if matches!(ch, '\n' | '\r' | '\t') {
                    Some(' ')
                } else if ch.is_control() {
                    None
                } else {
                    Some(ch)
                }
            })
            .collect();
        *value = cleaned;
        warnings.push(format!("stripped control characters from template_metadata.{field}"));
    }
    if value.len() > max_bytes {
        if mode == ValidationMode::Strict {
            if max_bytes == MAX_TITLE_BYTES && field == "title" {
                return Err(FormatError::Doc(curvebook_doc::DocError::TitleTooLong { byte_len: value.len(), max: max_bytes }));
            }
            return Err(FormatError::Json(format!("template_metadata.{field} length {} bytes exceeds maximum {max_bytes}", value.len())));
        }
        let len = truncate_utf8_to_bytes(value, max_bytes).len();
        value.truncate(len);
        warnings.push(format!("truncated oversized template_metadata.{field} to {max_bytes} UTF-8 bytes"));
    }
    Ok(())
}

fn validate_multiline_template_field(
    value: &mut String,
    field: &str,
    max_bytes: usize,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    if value.chars().any(is_disallowed_multiline_control) {
        if mode == ValidationMode::Strict {
            return Err(FormatError::Json(format!("template_metadata.{field} must not contain control characters")));
        }
        value.retain(|ch| !is_disallowed_multiline_control(ch));
        warnings.push(format!("stripped control characters from template_metadata.{field}"));
    }
    if value.len() > max_bytes {
        if mode == ValidationMode::Strict {
            return Err(FormatError::Json(format!("template_metadata.{field} length {} bytes exceeds maximum {max_bytes}", value.len())));
        }
        let len = truncate_utf8_to_bytes(value, max_bytes).len();
        value.truncate(len);
        warnings.push(format!("truncated oversized template_metadata.{field} to {max_bytes} UTF-8 bytes"));
    }
    Ok(())
}

/// Strictly validate [`TemplateMetadata`] bounds, control characters, and zero-egress `help_topic`
/// constraints before saving a `.cbtemplate` archive (`R40.61` / `CE-B01`).
pub fn validate_template_metadata(metadata: &TemplateMetadata) -> Result<(), FormatError> {
    let mut copy = metadata.clone();
    let mut warnings = Vec::new();
    validate_template_metadata_with_mode(&mut copy, ValidationMode::Strict, &mut warnings)
}

/// Validate or normalize [`TemplateMetadata`] according to `mode`.
///
/// - [`ValidationMode::Strict`] rejects over-length fields, control characters, empty `help_topic`
///   values, and external URL/URI schemes in `help_topic`.
/// - [`ValidationMode::Normalize`] strips disallowed control characters, truncates oversized
///   fields on valid UTF-8 boundaries, and clears disallowed `help_topic` schemes with warnings.
pub fn validate_template_metadata_with_mode(
    metadata: &mut TemplateMetadata,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    validate_single_line_template_field(&mut metadata.title, "title", MAX_TITLE_BYTES, mode, warnings)?;
    validate_single_line_template_field(&mut metadata.category, "category", MAX_TEMPLATE_CATEGORY_BYTES, mode, warnings)?;
    validate_multiline_template_field(&mut metadata.description, "description", MAX_TEMPLATE_DESCRIPTION_BYTES, mode, warnings)?;
    if let Some(instructions) = &mut metadata.instructions {
        validate_multiline_template_field(instructions, "instructions", MAX_TEMPLATE_INSTRUCTIONS_BYTES, mode, warnings)?;
    }
    if let Some(help_topic) = &mut metadata.help_topic {
        validate_single_line_template_field(help_topic, "help_topic", MAX_TEMPLATE_HELP_TOPIC_BYTES, mode, warnings)?;
        let trimmed = help_topic.trim();
        if trimmed.is_empty() {
            if mode == ValidationMode::Strict {
                return Err(FormatError::Json(String::from("template_metadata.help_topic must not be empty when present")));
            }
            metadata.help_topic = None;
            warnings.push(String::from("cleared empty template_metadata.help_topic"));
        } else if has_disallowed_help_topic_scheme(trimmed) {
            if mode == ValidationMode::Strict {
                return Err(FormatError::Json(String::from(
                    "template_metadata.help_topic must be an internal manual anchor or plain-language reference, not an external URL",
                )));
            }
            metadata.help_topic = None;
            warnings.push(String::from("cleared disallowed external URL scheme in template_metadata.help_topic"));
        } else if trimmed != help_topic.as_str() {
            if mode == ValidationMode::Strict {
                return Err(FormatError::Json(String::from("template_metadata.help_topic must not have leading or trailing whitespace")));
            }
            *help_topic = trimmed.to_owned();
            warnings.push(String::from("trimmed surrounding whitespace from template_metadata.help_topic"));
        }
    }
    Ok(())
}

pub(super) fn validate_manifest_template_metadata_with_mode(
    kind: ArchiveKind,
    template_metadata: &mut Option<TemplateMetadata>,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    if kind != ArchiveKind::Template {
        if template_metadata.is_some() {
            if mode == ValidationMode::Strict {
                return Err(FormatError::Json(String::from(
                    "template_metadata is only permitted on Template (.cbtemplate) archives, not Project (.curvebook) archives",
                )));
            }
            *template_metadata = None;
            warnings.push(String::from("stripped unexpected template_metadata from non-template Project archive manifest"));
        }
        return Ok(());
    }
    if let Some(meta) = template_metadata.as_mut() {
        validate_template_metadata_with_mode(meta, mode, warnings)?;
    }
    Ok(())
}

/// Enforce all `curvebook-doc` structural bounds, finite-float invariants, and DAG cycle absence.
pub fn validate_project_document(doc: &ProjectDocument) -> Result<(), FormatError> {
    validate_project_document_inner(doc, true, true)
}

/// Enforce all `curvebook-doc` structural bounds, finite-float invariants, and DAG cycle absence
/// while skipping redundant `checkpoint.snapshot_json` re-deserialization when callers guarantee
/// `doc.checkpoints` is unchanged since an earlier full validation.
pub fn validate_project_document_skip_checkpoints(doc: &ProjectDocument) -> Result<(), FormatError> {
    validate_project_document_inner(doc, false, true)
}

/// Enforce all `curvebook-doc` structural bounds, finite-float invariants, and DAG cycle absence
/// while skipping redundant `checkpoint.snapshot_json` re-deserialization and `image_assets`
/// SHA-256/header re-validation when callers guarantee both collections are unchanged since an
/// earlier full validation.
pub fn validate_project_document_skip_checkpoints_and_image_assets(doc: &ProjectDocument) -> Result<(), FormatError> {
    validate_project_document_inner(doc, false, false)
}

/// Enforce all `curvebook-doc` structural bounds, finite-float invariants, and DAG cycle absence
/// with independent control over checkpoint and image-asset re-validation.
pub fn validate_project_document_with_flags(
    doc: &ProjectDocument,
    validate_checkpoint_entries: bool,
    validate_image_assets: bool,
) -> Result<(), FormatError> {
    validate_project_document_inner(doc, validate_checkpoint_entries, validate_image_assets)
}

pub fn validate_project_document_with_mode(doc: &mut ProjectDocument, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), FormatError> {
    if mode == ValidationMode::Normalize {
        validate_post_parse_document(doc, true, false, mode, warnings)
    } else {
        validate_project_document_inner(doc, true, true)
    }
}

pub(super) fn validate_post_parse_document(
    doc: &mut ProjectDocument,
    validate_checkpoint_entries: bool,
    sheets_already_validated: bool,
    mode: ValidationMode,
    warnings: &mut Vec<String>,
) -> Result<(), FormatError> {
    if let Some(location) = doc.first_non_finite_float() {
        return Err(FormatError::NonFiniteFloat { location });
    }
    warnings.extend(doc.clear_dangling_selection_ids());
    if mode == ValidationMode::Normalize {
        prune_dangling_layout_panel_settings(doc, warnings);
    }

    if !sheets_already_validated {
        if mode == ValidationMode::Normalize {
            validate_title_with_mode(&mut doc.title, "project title", mode, warnings)?;
            for ds in &mut doc.data_sheets {
                ds.validate_with_mode(mode, warnings)?;
                ds.validate_finite_metadata_with_mode(mode, warnings)?;
            }
            for info in &mut doc.info_sheets {
                info.validate_with_mode(mode, warnings)?;
            }
            for res in &mut doc.result_sheets {
                res.validate_with_mode(mode, warnings)?;
            }
            for graph in &mut doc.graph_sheets {
                graph.validate_with_mode(mode, warnings)?;
            }
            for layout in &mut doc.layout_sheets {
                layout.validate_with_mode(mode, warnings)?;
            }
        } else {
            for ds in &doc.data_sheets {
                ds.validate()?;
                ds.validate_finite_metadata()?;
            }
            for info in &doc.info_sheets {
                info.validate()?;
            }
            for res in &doc.result_sheets {
                res.validate()?;
            }
            for graph in &doc.graph_sheets {
                graph.validate()?;
            }
            for layout in &doc.layout_sheets {
                layout.validate()?;
            }
        }
        doc.validate_structural_limits()?;
        if let Some(style) = &doc.figure_style {
            style.validate()?;
        }
        if mode == ValidationMode::Normalize {
            doc.prune_dangling_axis_link_members_with_warnings(warnings)?;
        }
        doc.validate_axis_link_groups()?;
    }

    doc.validate_selection_ids()?;
    for ds in &doc.data_sheets {
        validate_exclusion_notes(ds)?;
    }
    for res in &doc.result_sheets {
        validate_title(res.title())?;
        if let Some(data) = &res.analyzable_data {
            validate_exclusion_notes(data)?;
        }
    }

    let mut seen_asset_ids = HashSet::with_capacity(doc.image_assets.len());
    for asset in &doc.image_assets {
        if !seen_asset_ids.insert(asset.asset_id.as_str()) {
            return Err(FormatError::DuplicateEntry { path: asset.asset_id.clone() });
        }
        warnings.extend(check_stored_image_asset(&asset.asset_id, asset.media_type, asset.pixel_size, &asset.bytes)?);
    }

    if validate_checkpoint_entries {
        validate_checkpoints_with_mode(doc, mode, warnings)?;
    } else {
        validate_checkpoints_structural(&doc.checkpoints)?;
    }
    detect_dependency_cycles(doc)
}

fn prune_dangling_layout_panel_settings(doc: &mut ProjectDocument, warnings: &mut Vec<String>) {
    for layout in &mut doc.layout_sheets {
        let live_ids: HashSet<&str> = layout.spec.items.iter().map(LayoutItem::id).collect();
        let before_keep = layout.spec.keep_own_axis_label_panel_ids.len();
        layout.spec.keep_own_axis_label_panel_ids.retain(|pid| live_ids.contains(pid.as_str()));
        let dropped_keep = before_keep.saturating_sub(layout.spec.keep_own_axis_label_panel_ids.len());
        let before_place = layout.spec.protrusion_grid.placements.len();
        layout.spec.protrusion_grid.placements.retain(|p| live_ids.contains(p.item_id.as_str()));
        let dropped_place = before_place.saturating_sub(layout.spec.protrusion_grid.placements.len());
        if dropped_keep > 0 || dropped_place > 0 {
            warnings.push(format!(
                "layout `{}`: pruned {dropped_keep} stale axis-label override(s) and {dropped_place} stale grid placement(s) referencing removed panel(s)",
                layout.id
            ));
        }
    }
}

pub(super) fn validate_project_document_inner(
    doc: &ProjectDocument,
    validate_checkpoint_entries: bool,
    validate_image_assets: bool,
) -> Result<(), FormatError> {
    doc.validate_structural_limits()?;
    doc.validate_selection_ids()?;
    if let Some(location) = doc.first_non_finite_float() {
        return Err(FormatError::NonFiniteFloat { location });
    }
    for ds in &doc.data_sheets {
        ds.validate()?;
        ds.validate_finite_metadata()?;
        validate_exclusion_notes(ds)?;
    }
    for info in &doc.info_sheets {
        info.validate()?;
    }
    for res in &doc.result_sheets {
        validate_title(res.title())?;
        res.validate()?;
        if let Some(data) = &res.analyzable_data {
            validate_exclusion_notes(data)?;
        }
    }
    for graph in &doc.graph_sheets {
        graph.validate()?;
    }
    for layout in &doc.layout_sheets {
        layout.validate()?;
    }

    if validate_image_assets {
        let mut seen_asset_ids = HashSet::with_capacity(doc.image_assets.len());
        for asset in &doc.image_assets {
            if !seen_asset_ids.insert(asset.asset_id.as_str()) {
                return Err(FormatError::DuplicateEntry { path: asset.asset_id.clone() });
            }
            check_stored_image_asset(&asset.asset_id, asset.media_type, asset.pixel_size, &asset.bytes)?;
        }
    }

    // Document-level fields `ProjectDocument::validate` also checks (`CB-855`).
    if let Some(style) = &doc.figure_style {
        style.validate()?;
    }
    doc.validate_axis_link_groups()?;

    if validate_checkpoint_entries {
        validate_checkpoints(doc)?;
    } else {
        validate_checkpoints_structural(&doc.checkpoints)?;
    }
    detect_dependency_cycles(doc)
}

pub fn validate_data_sheet_floats(ds: &DataSheet) -> Result<(), FormatError> {
    ds.validate()?;
    ds.validate_finite_metadata()?;
    if let Some(location) = ProjectDocument::first_non_finite_data_sheet_float(ds) {
        return Err(FormatError::NonFiniteFloat { location });
    }
    validate_exclusion_notes(ds)
}

fn shorten_checkpoint_id(id: &str) -> String {
    let digest = sha256_bytes(id.as_bytes());
    let tag = format!(
        "{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}{:02x}",
        digest[0], digest[1], digest[2], digest[3], digest[4], digest[5], digest[6], digest[7]
    );
    let prefix_max = MAX_SHEET_ID_BYTES.saturating_sub(tag.len().saturating_add(1));
    let prefix = truncate_utf8_to_bytes(id, prefix_max).trim_end();
    if prefix.is_empty() { format!("cp-{tag}") } else { format!("{prefix}-{tag}") }
}

fn validate_checkpoints(doc: &ProjectDocument) -> Result<(), FormatError> {
    validate_checkpoints_strict(&doc.checkpoints)
}

/// Cheap O(checkpoints) structural check (count, total snapshot byte cap, unique/valid IDs and
/// metadata titles) without re-parsing each immutable `snapshot_json` (`CB-1191`).
pub(super) fn validate_checkpoints_structural(checkpoints: &[NamedCheckpoint]) -> Result<(), FormatError> {
    if checkpoints.len() > MAX_CHECKPOINTS_PER_PROJECT {
        return Err(FormatError::Json(format!("checkpoint count {} exceeds maximum {MAX_CHECKPOINTS_PER_PROJECT}", checkpoints.len())));
    }
    let max_total_bytes = MAX_ARCHIVE_FILE_BYTES;
    let mut total_snapshot_bytes = 0_usize;
    let mut seen_ids = HashSet::with_capacity(checkpoints.len());
    for cp in checkpoints {
        if cp.id.trim().is_empty() {
            return Err(FormatError::Doc(curvebook_doc::DocError::EmptyIdentifier));
        }
        validate_title(&cp.id)?;
        if cp.id.len() > MAX_SHEET_ID_BYTES {
            return Err(FormatError::Doc(curvebook_doc::DocError::InvalidIdentifier { reason: "checkpoint id must be at most 256 UTF-8 bytes" }));
        }
        validate_title(&cp.name)?;
        validate_title(&cp.note)?;
        validate_title(&cp.created_utc)?;
        if !seen_ids.insert(cp.id.as_str()) {
            return Err(FormatError::Json(format!("duplicate checkpoint id `{}`", cp.id)));
        }
        total_snapshot_bytes = total_snapshot_bytes.saturating_add(cp.snapshot_json.len());
        if total_snapshot_bytes > max_total_bytes {
            return Err(FormatError::ZipBomb { reason: format!("checkpoint snapshot_json total size exceeds limit {max_total_bytes}") });
        }
    }
    Ok(())
}

pub(super) fn validate_checkpoints_strict(checkpoints: &[NamedCheckpoint]) -> Result<(), FormatError> {
    validate_checkpoints_structural(checkpoints)?;
    for cp in checkpoints {
        let (snapshot_doc, _) =
            decode_and_validate_document_inner(cp.snapshot_json.as_bytes(), CURRENT_SCHEMA_VERSION, false, ValidationMode::Strict)?;
        if !snapshot_doc.checkpoints.is_empty() {
            return Err(FormatError::Json(format!("checkpoint `{}` snapshot_json must not contain nested checkpoints", cp.id)));
        }
    }
    Ok(())
}

fn validate_checkpoints_with_mode(doc: &mut ProjectDocument, mode: ValidationMode, warnings: &mut Vec<String>) -> Result<(), FormatError> {
    if mode == ValidationMode::Strict {
        validate_checkpoints_strict(&doc.checkpoints)
    } else {
        validate_checkpoints_slice_normalize(&mut doc.checkpoints, warnings)
    }
}

fn validate_checkpoints_slice_normalize(checkpoints: &mut [NamedCheckpoint], warnings: &mut Vec<String>) -> Result<(), FormatError> {
    if checkpoints.len() > MAX_CHECKPOINTS_PER_PROJECT {
        return Err(FormatError::Json(format!("checkpoint count {} exceeds maximum {MAX_CHECKPOINTS_PER_PROJECT}", checkpoints.len())));
    }
    let max_total_bytes = MAX_ARCHIVE_FILE_BYTES;
    let mut total_snapshot_bytes = 0_usize;
    let mut seen_ids = HashSet::with_capacity(checkpoints.len());
    for cp in checkpoints {
        if cp.id.trim().is_empty() {
            return Err(FormatError::Doc(curvebook_doc::DocError::EmptyIdentifier));
        }
        validate_title(&cp.id)?;
        let trimmed = cp.id.trim();
        if trimmed != cp.id.as_str() {
            warnings.push(format!("normalized checkpoint id `{trimmed}` by trimming surrounding whitespace"));
            cp.id = trimmed.to_owned();
        }
        if cp.id.len() > MAX_SHEET_ID_BYTES {
            let orig_len = cp.id.len();
            let shortened = shorten_checkpoint_id(&cp.id);
            warnings.push(format!("shortened oversized checkpoint id ({orig_len} bytes) to `{shortened}` (<= {MAX_SHEET_ID_BYTES} UTF-8 bytes)"));
            cp.id = shortened;
        }
        validate_title_with_mode(&mut cp.name, "checkpoint name", ValidationMode::Normalize, warnings)?;
        validate_title_with_mode(&mut cp.note, "checkpoint note", ValidationMode::Normalize, warnings)?;
        validate_title_with_mode(&mut cp.created_utc, "checkpoint timestamp", ValidationMode::Normalize, warnings)?;
        if !seen_ids.insert(cp.id.clone()) {
            let original = cp.id.clone();
            let mut suffix = 2_usize;
            let unique = loop {
                let suf = format!("-{suffix}");
                let max_base = MAX_SHEET_ID_BYTES.saturating_sub(suf.len());
                let base = truncate_utf8_to_bytes(&original, max_base).trim_end();
                let candidate = if base.is_empty() { format!("cp{suf}") } else { format!("{base}{suf}") };
                if seen_ids.insert(candidate.clone()) {
                    break candidate;
                }
                suffix += 1;
            };
            warnings.push(format!("deduplicated duplicate checkpoint id `{original}` to `{unique}`"));
            cp.id = unique;
        }
        let prev_len = cp.snapshot_json.len();
        total_snapshot_bytes = total_snapshot_bytes.saturating_add(prev_len);
        if total_snapshot_bytes > max_total_bytes {
            return Err(FormatError::ZipBomb { reason: format!("checkpoint snapshot_json total size exceeds limit {max_total_bytes}") });
        }
        let (snapshot_doc, snap_warnings) =
            decode_and_validate_document_inner(cp.snapshot_json.as_bytes(), CURRENT_SCHEMA_VERSION, false, ValidationMode::Normalize)?;
        if !snapshot_doc.checkpoints.is_empty() {
            return Err(FormatError::Json(format!("checkpoint `{}` snapshot_json must not contain nested checkpoints", cp.id)));
        }
        if !snap_warnings.is_empty() {
            let reserialized = serde_json::to_string(&snapshot_doc)?;
            total_snapshot_bytes = total_snapshot_bytes.saturating_sub(prev_len).saturating_add(reserialized.len());
            if total_snapshot_bytes > max_total_bytes {
                return Err(FormatError::ZipBomb { reason: format!("checkpoint snapshot_json total size exceeds limit {max_total_bytes}") });
            }
            cp.snapshot_json = reserialized;
            warnings.extend(snap_warnings.into_iter().map(|w| format!("checkpoint `{}` snapshot: {w}", cp.id)));
        }
    }
    Ok(())
}

fn validate_exclusion_notes(ds: &DataSheet) -> Result<(), FormatError> {
    let ctx = ds.id.as_str();
    let max_notes = ds.archetype.allocated_cell_slots();
    if ds.exclusion_notes.len() > max_notes {
        return Err(FormatError::Json(format!("{ctx}.exclusion_notes count {} exceeds allocated cell slots {max_notes}", ds.exclusion_notes.len())));
    }
    let mut seen_coords = HashSet::with_capacity(ds.exclusion_notes.len());
    for entry in &ds.exclusion_notes {
        validate_title(&entry.reason_tag)?;
        validate_title(&entry.note)?;
        validate_title(&entry.timestamp_utc)?;
        if !seen_coords.insert(entry.coord) {
            return Err(FormatError::Json(format!(
                "{ctx}.exclusion_notes contains duplicate entry for coordinate ({}, {}, {})",
                entry.coord.row, entry.coord.col, entry.coord.subcol
            )));
        }
        let Some(cell) = ds.archetype.data_cell(entry.coord) else {
            return Err(FormatError::Doc(curvebook_doc::DocError::CellOutOfBounds {
                row: entry.coord.row,
                col: entry.coord.col,
                subcol: entry.coord.subcol,
            }));
        };
        if !cell.excluded {
            return Err(FormatError::Json(format!(
                "{ctx}.exclusion_notes references unexcluded cell at ({}, {}, {})",
                entry.coord.row, entry.coord.col, entry.coord.subcol
            )));
        }
    }
    Ok(())
}

/// Detect circular `HookSource`, `ImportLinkSpec`, and transform/analysis DAG dependencies across
/// all sheets in `doc` (including self-referential loops).
pub fn detect_dependency_cycles(doc: &ProjectDocument) -> Result<(), FormatError> {
    match doc.find_dependency_cycle() {
        Some(cycle) => Err(FormatError::DependencyCycle { cycle }),
        None => Ok(()),
    }
}

fn resolve_hook_target(hook: &HookSource, fallback_info: Option<&SheetId>) -> Option<SheetId> {
    match hook {
        HookSource::InfoConstant { info_sheet_id: Some(id), .. } => Some(id.clone()),
        HookSource::InfoConstant { info_sheet_id: None, .. } => fallback_info.cloned(),
        HookSource::ResultScalar { result_sheet_id, .. } => Some(result_sheet_id.clone()),
        HookSource::ColumnTitleValue { data_sheet_id, .. } => Some(data_sheet_id.clone()),
        HookSource::FileConstant(_) => None,
    }
}

/// Recovery helper that detects circular [`HookSource`] references inside `doc`, breaks the
/// offending hook edges cleanly so the dependency graph becomes acyclic, and returns human-readable
/// diagnostic descriptions of each sanitized hook.
pub fn sanitize_circular_hooks(doc: &mut ProjectDocument) -> Vec<String> {
    let mut diagnostics = Vec::new();
    let max_iterations = doc.total_sheet_count().saturating_mul(8).saturating_add(16);

    for _ in 0..max_iterations {
        let Err(FormatError::DependencyCycle { cycle }) = detect_dependency_cycles(doc) else {
            break;
        };
        if cycle.len() < 2 {
            break;
        }
        let default_info = doc.info_sheets.first().map(|s| s.id.clone());
        let mut broke_edge = false;

        for edge in cycle.windows(2) {
            let [src_id, dst_id] = edge else {
                continue;
            };
            if let Some(msg) = break_hook_edge_in_result_sheets(doc, src_id, dst_id, default_info.as_ref()) {
                diagnostics.push(msg);
                broke_edge = true;
                break;
            }
            if let Some(msg) = break_hook_edge_in_graph_sheets(doc, src_id, dst_id, default_info.as_ref()) {
                diagnostics.push(msg);
                broke_edge = true;
                break;
            }
            if let Some(msg) = break_hook_edge_in_layout_sheets(doc, src_id, dst_id, default_info.as_ref()) {
                diagnostics.push(msg);
                broke_edge = true;
                break;
            }
        }

        if !broke_edge {
            break;
        }
    }

    diagnostics
}

fn paired_info_for_result(doc: &ProjectDocument, source_sheet_id: Option<&SheetId>, default_info: Option<&SheetId>) -> Option<SheetId> {
    source_sheet_id.and_then(|src| doc.data_sheet(src)).and_then(|d| d.info_sheet_id.clone()).or_else(|| default_info.cloned())
}

fn break_hook_edge_in_result_sheets(doc: &mut ProjectDocument, src_id: &SheetId, dst_id: &SheetId, default_info: Option<&SheetId>) -> Option<String> {
    let paired_info = {
        let res = doc.result_sheets.iter().find(|r| &r.id == src_id)?;
        paired_info_for_result(doc, res.analysis.source_sheet_id.as_ref(), default_info)
    };
    let res = doc.result_sheets.iter_mut().find(|r| &r.id == src_id)?;
    match &mut res.analysis.kind {
        AnalysisKind::Transform(TransformAnalysisSpec::Normalize { zero_anchor, hundred_anchor, .. }) => {
            if let NormalizeAnchor::Hooked(hook) = zero_anchor
                && resolve_hook_target(hook, paired_info.as_ref()).as_ref() == Some(dst_id)
            {
                *zero_anchor = NormalizeAnchor::FixedValue(0.0);
                return Some(format!("broke circular Normalize zero_anchor HookSource from `{src_id}` to `{dst_id}`"));
            }
            if let NormalizeAnchor::Hooked(hook) = hundred_anchor
                && resolve_hook_target(hook, paired_info.as_ref()).as_ref() == Some(dst_id)
            {
                *hundred_anchor = NormalizeAnchor::FixedValue(100.0);
                return Some(format!("broke circular Normalize hundred_anchor HookSource from `{src_id}` to `{dst_id}`"));
            }
            None
        }
        AnalysisKind::Transform(TransformAnalysisSpec::Simulate { simulation_mode: Some(SimulationMode::Column(col_sim)), .. }) => {
            for (idx, slot) in col_sim.hooked_means.iter_mut().enumerate() {
                if let Some(hook) = slot.as_ref()
                    && resolve_hook_target(hook, paired_info.as_ref()).as_ref() == Some(dst_id)
                {
                    *slot = None;
                    return Some(format!("broke circular ColumnSimulationSpec::hooked_means[{idx}] HookSource from `{src_id}` to `{dst_id}`"));
                }
            }
            None
        }
        AnalysisKind::NonlinearRegression(fit) => {
            for rule in &mut fit.parameter_rules {
                if let ParameterScope::HookedConstant(hook) = &rule.scope
                    && resolve_hook_target(hook, paired_info.as_ref()).as_ref() == Some(dst_id)
                {
                    let param_name = rule.name.clone();
                    rule.scope = ParameterScope::Local;
                    return Some(format!("broke circular ParameterScope::HookedConstant(`{param_name}`) HookSource from `{src_id}` to `{dst_id}`"));
                }
            }
            if let Some(dist) = &mut fit.plot_distribution {
                for (idx, slot) in dist.parameter_hooks.iter_mut().enumerate() {
                    if let Some(hook) = slot.as_ref()
                        && resolve_hook_target(hook, paired_info.as_ref()).as_ref() == Some(dst_id)
                    {
                        *slot = None;
                        return Some(format!(
                            "broke circular TheoreticalDistributionSpec::parameter_hooks[{idx}] HookSource from `{src_id}` to `{dst_id}`"
                        ));
                    }
                }
            }
            None
        }
        _ => None,
    }
}

fn strip_axis_hooks_targeting(axis: &mut AxisSpec, target_id: &SheetId, info_id: Option<&SheetId>) -> usize {
    let mut removed = strip_template_hooks_targeting(&mut axis.title, target_id, info_id);
    for tick in &mut axis.additional_ticks {
        if let Some(label) = &mut tick.label {
            removed += strip_template_hooks_targeting(label, target_id, info_id);
        }
    }
    for thr in &mut axis.thresholds {
        if let Some(label) = &mut thr.label {
            removed += strip_template_hooks_targeting(label, target_id, info_id);
        }
    }
    removed
}

fn break_hook_edge_in_graph_sheets(doc: &mut ProjectDocument, src_id: &SheetId, dst_id: &SheetId, default_info: Option<&SheetId>) -> Option<String> {
    let paired_info = {
        let gs = doc.graph_sheets.iter().find(|g| &g.id == src_id)?;
        paired_info_for_result(doc, Some(&gs.spec.primary_source_sheet_id), default_info)
    };
    let gs = doc.graph_sheets.iter_mut().find(|g| &g.id == src_id)?;
    let info_ref = paired_info.as_ref();
    let mut removed = 0usize;
    removed += strip_template_hooks_targeting(&mut gs.spec.title, dst_id, info_ref);
    removed += strip_axis_hooks_targeting(&mut gs.spec.x_axis, dst_id, info_ref);
    removed += strip_axis_hooks_targeting(&mut gs.spec.y_axis, dst_id, info_ref);
    if let Some(y2) = &mut gs.spec.y2_axis {
        removed += strip_axis_hooks_targeting(y2, dst_id, info_ref);
    }
    for series in &mut gs.spec.series {
        if let Some(label) = &mut series.legend_label {
            removed += strip_template_hooks_targeting(label, dst_id, info_ref);
        }
    }
    for cmp in &mut gs.spec.comparisons {
        if let BracketLabelMode::Custom(label) = &mut cmp.label_mode {
            removed += strip_template_hooks_targeting(label, dst_id, info_ref);
        }
    }
    for ann in &mut gs.spec.annotations {
        if let GraphAnnotation::TextBox { markdown, .. } = ann {
            removed += strip_template_hooks_targeting(markdown, dst_id, info_ref);
        }
    }
    if removed > 0 { Some(format!("removed {removed} circular inline HookSource token(s) in graph `{src_id}` targeting `{dst_id}`")) } else { None }
}

fn break_hook_edge_in_layout_sheets(doc: &mut ProjectDocument, src_id: &SheetId, dst_id: &SheetId, default_info: Option<&SheetId>) -> Option<String> {
    let ls = doc.layout_sheets.iter_mut().find(|l| &l.id == src_id)?;
    let mut removed = 0usize;
    for item in &mut ls.spec.items {
        if let LayoutItem::TextCallout { markdown, .. } = item {
            removed += strip_template_hooks_targeting(markdown, dst_id, default_info);
        }
    }
    if removed > 0 { Some(format!("removed {removed} circular inline HookSource token(s) in layout `{src_id}` targeting `{dst_id}`")) } else { None }
}

fn strip_template_hooks_targeting(text: &mut String, target_id: &SheetId, default_info: Option<&SheetId>) -> usize {
    if !text.contains("{{") {
        return 0;
    }
    let mut out = String::with_capacity(text.len());
    let mut rest = text.as_str();
    let mut removed = 0usize;

    while let Some((before, after_open)) = rest.split_once("{{") {
        out.push_str(before);
        let Some((inner, after_close)) = after_open.split_once("}}") else {
            out.push_str("{{");
            out.push_str(after_open);
            rest = "";
            break;
        };
        let token = format!("{{{{{inner}}}}}");
        let hits_target = extract_template_hooks(&token)
            .first()
            .and_then(|hook| resolve_hook_target(hook, default_info))
            .is_some_and(|resolved| &resolved == target_id);
        if hits_target {
            removed = removed.saturating_add(1);
        } else {
            out.push_str(&token);
        }
        rest = after_close;
    }
    out.push_str(rest);
    if removed > 0 {
        *text = out;
    }
    removed
}
