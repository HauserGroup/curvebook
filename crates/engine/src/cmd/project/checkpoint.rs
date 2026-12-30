//! Named project checkpoint creation, listing, restoration, and deletion commands.

use std::collections::HashSet;

use curvebook_doc::{ErrorCode, NamedCheckpoint, ProjectDocument, validate_title};
use curvebook_format::archive::open_project_json_bytes_with_warnings;
use curvebook_format::{MAX_ARCHIVE_FILE_BYTES, sanitize_circular_hooks, validate_project_document, validate_project_document_skip_checkpoints};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::Ctx;
use crate::cmd::helpers::{bad_input, bad_input_ptr, resolve_optional_utc_timestamp};
use crate::services::normalize_loaded_document;
use crate::{CommandOutcome, EngineError};

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CreateCheckpointParams {
    /// Human-readable checkpoint name.
    #[schemars(length(min = 1))]
    pub name: String,
    /// Optional unique checkpoint ID (auto-generated if omitted).
    #[schemars(length(min = 1))]
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Optional checkpoint description or note.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    /// Optional explicit ISO-8601 UTC timestamp.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_utc: Option<String>,
}

fn next_checkpoint_id(doc: &ProjectDocument) -> String {
    let existing: HashSet<&str> = doc.checkpoints.iter().map(|cp| cp.id.as_str()).collect();
    let mut seq = doc.checkpoints.len().saturating_add(1).max(1);
    loop {
        let candidate = format!("cp-{seq}");
        if !existing.contains(candidate.as_str()) {
            return candidate;
        }
        seq = seq.saturating_add(1);
    }
}

const MAX_CHECKPOINTS_PER_PROJECT: usize = 32;
const MAX_TOTAL_CHECKPOINT_BYTES: usize = MAX_ARCHIVE_FILE_BYTES;

pub(crate) fn exec_project_create_checkpoint(ctx: &mut Ctx<'_>, parsed: CreateCheckpointParams) -> Result<CommandOutcome, EngineError> {
    let name = parsed.name.trim().to_owned();
    if name.is_empty() {
        return Err(bad_input("checkpoint `name` must not be empty"));
    }
    validate_title(&name)?;

    let id = match parsed.id {
        Some(raw) => {
            let trimmed = raw.trim().to_owned();
            if trimmed.is_empty() {
                return Err(bad_input("checkpoint `id` must not be empty"));
            }
            if trimmed.len() > curvebook_doc::error::MAX_SHEET_ID_BYTES {
                return Err(bad_input_ptr(
                    "/id",
                    format!("checkpoint `id` byte length ({}) exceeds maximum {}", trimmed.len(), curvebook_doc::error::MAX_SHEET_ID_BYTES),
                ));
            }
            validate_title(&trimmed)?;
            trimmed
        }
        None => next_checkpoint_id(&ctx.session.doc),
    };

    if ctx.session.doc.checkpoints.len() >= MAX_CHECKPOINTS_PER_PROJECT {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("checkpoint limit reached (maximum {MAX_CHECKPOINTS_PER_PROJECT} checkpoints per project)"),
        )
        .with_remediation("Delete an older checkpoint with `project.deleteCheckpoint` before creating another."));
    }
    if ctx.session.doc.checkpoints.iter().any(|cp| cp.id == id) {
        return Err(EngineError::with_code(ErrorCode::AlreadyExists, format!("checkpoint `{id}` already exists"))
            .with_remediation("Choose a distinct `id` or omit it to auto-assign."));
    }

    let note = parsed.note.unwrap_or_default();
    validate_title(&note)?;
    let created_utc = resolve_optional_utc_timestamp(parsed.timestamp_utc.as_deref(), "timestamp_utc")?;

    let retained_bytes: usize = ctx.session.doc.checkpoints.iter().fold(0usize, |acc, cp| acc.saturating_add(cp.snapshot_json.len()));
    let budget_exceeded_err = || {
        EngineError::with_code(ErrorCode::ResourceLimit, format!("checkpoint storage exceeds maximum {MAX_TOTAL_CHECKPOINT_BYTES} byte budget"))
            .with_remediation("Delete older checkpoints with `project.deleteCheckpoint` to free space.")
    };
    if retained_bytes >= MAX_TOTAL_CHECKPOINT_BYTES {
        return Err(budget_exceeded_err());
    }
    let remaining = MAX_TOTAL_CHECKPOINT_BYTES.saturating_sub(retained_bytes);

    let saved_checkpoints = std::mem::take(&mut ctx.session.doc.checkpoints);
    let validation_res = validate_project_document(&ctx.session.doc);
    if let Err(err) = validation_res {
        ctx.session.doc.checkpoints = saved_checkpoints;
        return Err(err.into());
    }
    let mut writer = crate::services::BoundedVecWriter::new(remaining);
    let serialize_res = serde_json::to_writer(&mut writer, &ctx.session.doc);
    ctx.session.doc.checkpoints = saved_checkpoints;
    if let Err(err) = serialize_res {
        if writer.exceeded() {
            return Err(budget_exceeded_err());
        }
        return Err(EngineError::with_code(ErrorCode::InternalError, format!("failed serializing checkpoint snapshot: {err}")));
    }
    let snapshot_json = String::from_utf8(writer.into_inner())
        .map_err(|err| EngineError::with_code(ErrorCode::InternalError, format!("checkpoint snapshot was not valid UTF-8: {err}")))?;
    if retained_bytes.saturating_add(snapshot_json.len()) > MAX_TOTAL_CHECKPOINT_BYTES {
        return Err(budget_exceeded_err());
    }

    ctx.session.doc.checkpoints.push(NamedCheckpoint {
        id: id.clone(),
        name: name.clone(),
        note: note.clone(),
        created_utc: created_utc.clone(),
        snapshot_json,
    });

    Ok(CommandOutcome::mutated(
        "project.createCheckpoint",
        "created checkpoint",
        json!({
            "id": id,
            "name": name,
            "note": note,
            "created_utc": created_utc,
            "checkpoint_count": ctx.session.doc.checkpoints.len(),
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListCheckpointsParams {}

pub(crate) fn exec_project_list_checkpoints(ctx: &mut Ctx<'_>, _parsed: ListCheckpointsParams) -> Result<CommandOutcome, EngineError> {
    let entries: Vec<Value> = ctx
        .session
        .doc
        .checkpoints
        .iter()
        .map(|cp| {
            json!({
                "id": cp.id,
                "name": cp.name,
                "note": cp.note,
                "created_utc": cp.created_utc,
            })
        })
        .collect();
    Ok(CommandOutcome::read_only(
        "project.listCheckpoints",
        "listed checkpoints",
        json!({
            "count": entries.len(),
            "checkpoints": entries,
        }),
    ))
}

#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct CheckpointRefParams {
    /// Checkpoint ID to locate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<String>,
    /// Checkpoint name to locate.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

fn find_checkpoint_index(doc: &ProjectDocument, command_id: &str, params: &CheckpointRefParams) -> Result<usize, EngineError> {
    if params.id.is_some() && params.name.is_some() {
        return Err(crate::cmd::helpers::bad_input_ptr("/name", format!("`{command_id}` accepts either `id` or `name`, not both"))
            .with_remediation("Provide only one of `id` or `name`."));
    }
    if let Some(id) = params.id.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return doc
            .checkpoints
            .iter()
            .position(|cp| cp.id == id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("checkpoint id `{id}` not found")));
    }
    if let Some(name) = params.name.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
        return doc
            .checkpoints
            .iter()
            .position(|cp| cp.name == name)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("checkpoint `{name}` not found")));
    }
    Err(bad_input(format!("`{command_id}` requires `id` or `name`")).with_remediation("Provide a non-empty checkpoint `id` or `name`."))
}

pub(crate) fn exec_project_restore_checkpoint(ctx: &mut Ctx<'_>, parsed: CheckpointRefParams) -> Result<CommandOutcome, EngineError> {
    let idx = find_checkpoint_index(&ctx.session.doc, "project.restoreCheckpoint", &parsed)?;
    let cp =
        ctx.session.doc.checkpoints.get(idx).cloned().ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, "checkpoint index out of bounds"))?;
    if cp.snapshot_json.len() > MAX_ARCHIVE_FILE_BYTES {
        return Err(EngineError::with_code(
            ErrorCode::ResourceLimit,
            format!("checkpoint `{}` snapshot exceeds maximum allowed archive size", cp.id),
        ));
    }
    let (mut restored, mut warnings) = open_project_json_bytes_with_warnings(cp.snapshot_json.as_bytes())?;
    restored.checkpoints.clear();
    let sanitized_cycles = sanitize_circular_hooks(&mut restored);
    warnings.extend(restored.clear_dangling_selection_ids());
    warnings.extend(normalize_loaded_document(&mut restored));
    if !sanitized_cycles.is_empty() {
        warnings.push(format!("cleared {} circular inline hook(s) while restoring checkpoint `{}`", sanitized_cycles.len(), cp.id));
    }
    let normalized_snapshot =
        if warnings.is_empty() { None } else { serde_json::to_string(&restored).ok().filter(|s| s.len() <= MAX_ARCHIVE_FILE_BYTES) };
    restored.checkpoints.clone_from(&ctx.session.doc.checkpoints);
    if let Some(updated_snap) = normalized_snapshot
        && let Some(slot) = restored.checkpoints.get_mut(idx)
    {
        slot.snapshot_json = updated_snap;
    }
    validate_project_document_skip_checkpoints(&restored)?;
    ctx.session.doc = restored;

    Ok(CommandOutcome::mutated(
        "project.restoreCheckpoint",
        "restored checkpoint",
        json!({
            "id": cp.id,
            "name": cp.name,
            "created_utc": cp.created_utc,
            "title": ctx.session.doc.title,
            "sheet_count": ctx.session.doc.total_sheet_count(),
            "checkpoint_count": ctx.session.doc.checkpoints.len(),
            "sanitized_cycles": sanitized_cycles.len(),
        }),
    )
    .with_warnings(warnings))
}

pub(crate) fn exec_project_delete_checkpoint(ctx: &mut Ctx<'_>, parsed: CheckpointRefParams) -> Result<CommandOutcome, EngineError> {
    let idx = find_checkpoint_index(&ctx.session.doc, "project.deleteCheckpoint", &parsed)?;
    let removed = ctx
        .session
        .doc
        .checkpoints
        .try_remove(idx)
        .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("checkpoint index {idx} out of bounds")))?;

    Ok(CommandOutcome::mutated(
        "project.deleteCheckpoint",
        "deleted checkpoint",
        json!({
            "id": removed.id,
            "name": removed.name,
            "remaining": ctx.session.doc.checkpoints.len(),
        }),
    ))
}
