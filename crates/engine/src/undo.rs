//! Command outcomes and undo/redo history entries for [`crate::Session`].

use std::path::PathBuf;
use std::sync::Arc;

use curvebook_doc::{Cell, CellCoord, CellExclusionNote, ErrorCode, PlateCellOrigin, ProjectDocument, SheetId, TableArchetype, VariableRole};
use curvebook_platform::FileFingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;

/// Structured result emitted after executing a command on [`crate::Session`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CommandOutcome {
    pub command_id: String,
    pub mutated: bool,
    pub message: String,
    pub payload: serde_json::Value,
    /// Non-fatal warnings emitted during execution (for example retired parameter aliases).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

impl CommandOutcome {
    /// Construct a mutating command outcome.
    #[must_use]
    pub fn mutated(command_id: impl Into<String>, message: impl Into<String>, payload: serde_json::Value) -> Self {
        Self { command_id: command_id.into(), mutated: true, message: message.into(), payload, warnings: Vec::new() }
    }

    /// Construct a read-only command outcome (leaves undo stack and dirty state untouched).
    #[must_use]
    pub fn read_only(command_id: impl Into<String>, message: impl Into<String>, payload: serde_json::Value) -> Self {
        Self { command_id: command_id.into(), mutated: false, message: message.into(), payload, warnings: Vec::new() }
    }

    /// Attach non-fatal execution or load warnings to this outcome.
    #[must_use]
    pub fn with_warnings(mut self, warnings: Vec<String>) -> Self {
        self.warnings = warnings;
        self
    }
}

/// Maximum number of document snapshots retained on a session's undo stack.
pub const MAX_UNDO_ENTRIES: usize = 64;

/// Maximum cumulative allocated data-table cell slots retained across undo snapshots.
///
/// The newest snapshot is always retained even if it alone exceeds this budget.
pub const MAX_UNDO_CELL_BUDGET: usize = 25_000_000;

/// Maximum cumulative checkpoint snapshot JSON bytes retained across undo snapshots.
pub const MAX_UNDO_CHECKPOINT_BYTES_BUDGET: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SingleCellDelta {
    pub(crate) sheet_id: SheetId,
    pub(crate) coord: CellCoord,
    pub(crate) cell: Cell,
    pub(crate) mv_role: Option<VariableRole>,
    pub(crate) exclusion_notes: Option<Vec<CellExclusionNote>>,
    pub(crate) plate_well_origins: Option<Vec<PlateCellOrigin>>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UndoSnapshot {
    pub(crate) doc: ProjectDocument,
    /// When `true`, `doc.checkpoints` was omitted because the command did not modify checkpoints;
    /// swapping preserves the active document's `checkpoints` in place without cloning.
    pub(crate) omit_checkpoints: bool,
    /// When `true`, `doc.image_assets` was omitted because the command did not modify image assets;
    /// swapping preserves the active document's `image_assets` in place without cloning.
    pub(crate) omit_image_assets: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum UndoPayload {
    Snapshot(Box<UndoSnapshot>),
    CellDelta(SingleCellDelta),
}

#[derive(Debug, Clone)]
struct UndoEntryInner {
    payload: UndoPayload,
    file_path: Option<PathBuf>,
    file_fingerprint: Option<FileFingerprint>,
    cell_slots: usize,
    checkpoint_bytes: usize,
    cp_verified: bool,
}

impl PartialEq for UndoEntryInner {
    fn eq(&self, other: &Self) -> bool {
        self.payload == other.payload
            && self.file_path == other.file_path
            && self.cell_slots == other.cell_slots
            && self.checkpoint_bytes == other.checkpoint_bytes
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct UndoEntry(Arc<UndoEntryInner>);

impl UndoEntry {
    pub(crate) fn from_snapshot(
        doc: ProjectDocument,
        file_path: Option<PathBuf>,
        file_fingerprint: Option<FileFingerprint>,
        cp_verified: bool,
    ) -> Self {
        Self::from_snapshot_with_omitted(doc, file_path, file_fingerprint, cp_verified, false, false)
    }

    pub(crate) fn from_snapshot_with_omitted(
        doc: ProjectDocument,
        file_path: Option<PathBuf>,
        file_fingerprint: Option<FileFingerprint>,
        cp_verified: bool,
        omit_checkpoints: bool,
        omit_image_assets: bool,
    ) -> Self {
        let cell_slots = document_allocated_cell_slots(&doc);
        let checkpoint_bytes = document_checkpoint_bytes(&doc);
        Self(Arc::new(UndoEntryInner {
            payload: UndoPayload::Snapshot(Box::new(UndoSnapshot { doc, omit_checkpoints, omit_image_assets })),
            file_path,
            file_fingerprint,
            cell_slots,
            checkpoint_bytes,
            cp_verified,
        }))
    }

    pub(crate) fn from_cell_delta(
        delta: SingleCellDelta,
        file_path: Option<PathBuf>,
        file_fingerprint: Option<FileFingerprint>,
        checkpoint_bytes: usize,
        cp_verified: bool,
    ) -> Self {
        Self(Arc::new(UndoEntryInner {
            payload: UndoPayload::CellDelta(delta),
            file_path,
            file_fingerprint,
            cell_slots: 1,
            checkpoint_bytes,
            cp_verified,
        }))
    }

    pub(crate) fn cell_slots(&self) -> usize {
        self.0.cell_slots
    }

    pub(crate) fn checkpoint_bytes(&self) -> usize {
        self.0.checkpoint_bytes
    }

    pub(crate) fn swap_into_document(
        self,
        doc: &mut ProjectDocument,
        file_path: &mut Option<PathBuf>,
        file_fingerprint: &mut Option<FileFingerprint>,
        current_cp_verified: bool,
    ) -> Result<(Self, bool), EngineError> {
        let mut inner = match Arc::try_unwrap(self.0) {
            Ok(owned) => owned,
            Err(shared) => (*shared).clone(),
        };
        match inner.payload {
            UndoPayload::Snapshot(snap) => {
                let UndoSnapshot { doc: prev_doc, omit_checkpoints, omit_image_assets } = *snap;
                let same_path = match (file_path.as_deref(), inner.file_path.as_deref()) {
                    (Some(cur), Some(prev)) => curvebook_platform::paths_refer_to_same_file(cur, prev),
                    (None, None) => true,
                    _ => false,
                };
                let kept_checkpoints = omit_checkpoints.then(|| std::mem::take(&mut doc.checkpoints));
                let kept_image_assets = omit_image_assets.then(|| std::mem::take(&mut doc.image_assets));
                let current_doc = std::mem::replace(doc, prev_doc);
                if let Some(cps) = kept_checkpoints {
                    doc.checkpoints = cps;
                }
                if let Some(assets) = kept_image_assets {
                    doc.image_assets = assets;
                }
                let current_path = std::mem::replace(file_path, inner.file_path);
                let current_fp = if same_path { file_fingerprint.clone() } else { std::mem::replace(file_fingerprint, inner.file_fingerprint) };
                Ok((
                    Self::from_snapshot_with_omitted(current_doc, current_path, current_fp, current_cp_verified, omit_checkpoints, omit_image_assets),
                    inner.cp_verified,
                ))
            }
            UndoPayload::CellDelta(ref mut delta) => {
                let ds = doc
                    .data_sheet_mut(&delta.sheet_id)
                    .ok_or_else(|| EngineError::with_code(ErrorCode::InternalError, format!("undo target sheet `{}` missing", delta.sheet_id)))?;
                let slot = ds.archetype.data_cell_mut(delta.coord).ok_or_else(|| {
                    EngineError::with_code(
                        ErrorCode::InternalError,
                        format!("undo target cell ({},{},{}) missing", delta.coord.row, delta.coord.col, delta.coord.subcol),
                    )
                })?;
                std::mem::swap(slot, &mut delta.cell);
                if let TableArchetype::MultipleVariables(mv) = &mut ds.archetype
                    && let Some(var) = mv.variables.get_mut(delta.coord.col)
                    && let Some(prev_role) = delta.mv_role.take()
                {
                    delta.mv_role = Some(var.role);
                    var.role = prev_role;
                }
                if let Some(prev_notes) = delta.exclusion_notes.take() {
                    let old_notes = std::mem::replace(&mut ds.exclusion_notes, prev_notes);
                    delta.exclusion_notes = Some(old_notes);
                }
                if let Some(prev_origins) = delta.plate_well_origins.take() {
                    let old_origins = std::mem::replace(&mut ds.plate_well_origins, prev_origins);
                    delta.plate_well_origins = Some(old_origins);
                }
                let same_path = match (file_path.as_deref(), inner.file_path.as_deref()) {
                    (Some(cur), Some(prev)) => curvebook_platform::paths_refer_to_same_file(cur, prev),
                    (None, None) => true,
                    _ => false,
                };
                let current_path = std::mem::replace(file_path, inner.file_path.take());
                let current_fp =
                    if same_path { file_fingerprint.clone() } else { std::mem::replace(file_fingerprint, inner.file_fingerprint.take()) };
                inner.file_path = current_path;
                inner.file_fingerprint = current_fp;
                inner.cp_verified = current_cp_verified;
                Ok((Self(Arc::new(inner)), true))
            }
        }
    }
}

pub(crate) fn document_allocated_cell_slots(doc: &ProjectDocument) -> usize {
    doc.data_sheets.iter().fold(0usize, |acc, sheet| acc.saturating_add(sheet.archetype.allocated_cell_slots()))
}

pub(crate) fn document_checkpoint_bytes(doc: &ProjectDocument) -> usize {
    let cp_bytes = doc.checkpoints.iter().fold(0usize, |acc, cp| acc.saturating_add(cp.snapshot_json.len()));
    let asset_bytes = doc.image_assets.iter().fold(0usize, |acc, asset| acc.saturating_add(asset.bytes.len()));
    cp_bytes.saturating_add(asset_bytes)
}

pub(crate) fn command_may_modify_checkpoints(command_id: &str) -> bool {
    matches!(
        command_id,
        "file.new"
            | "project.new"
            | "project.open"
            | "project.instantiateTemplate"
            | "project.createCheckpoint"
            | "project.deleteCheckpoint"
            | "project.renameCheckpoint"
            | "project.restoreCheckpoint"
            | "table.importPrism"
            | "table.importPzfx"
            | "table.importXlsx"
    )
}

pub(crate) fn command_may_modify_image_assets(command_id: &str) -> bool {
    matches!(
        command_id,
        "file.new"
            | "project.new"
            | "project.open"
            | "project.merge"
            | "project.instantiateTemplate"
            | "project.restoreCheckpoint"
            | "edit.pasteImage"
            | "graph.insertImage"
            | "layout.insertImage"
            | "table.importPrism"
            | "table.importPzfx"
            | "table.importXlsx"
    )
}
