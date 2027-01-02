//! Command outcomes and undo/redo history entries for [`crate::Session`].

use std::path::PathBuf;
use std::sync::Arc;

use curvebook_doc::{
    Cell, CellCoord, CellExclusionNote, ErrorCode, PlateCellOrigin, ProjectDocument, ResultSheet, SheetId, TableArchetype, VariableRole,
};
use curvebook_platform::FileFingerprint;
use serde::{Deserialize, Serialize};

use crate::EngineError;
use crate::cmd::CommandSpec;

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
    pub(crate) result_sheets: Option<Vec<(usize, ResultSheet)>>,
    pub(crate) active_sheet_id: Option<SheetId>,
    pub(crate) family_anchor_sheet_id: Option<SheetId>,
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

/// Maximum number of target sheet or object identifiers recorded per [`UndoMetadata`] entry.
const MAX_UNDO_METADATA_TARGETS: usize = 64;

/// Command-aware metadata attached to each undoable history entry (`DP4.4`, `R36.12`).
///
/// Surfaces the active action name in `Edit > Undo <action>` / `Edit > Redo <action>` and records
/// affected sheet and object identifiers as the foundation for future object-scoped selective undo.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UndoMetadata {
    /// Canonical engine command identifier (for example `"table.setCell"` or `"sheet.rename"`).
    pub command_id: String,
    /// Human-readable English action label derived from [`CommandSpec::label`].
    pub action_label: String,
    /// Sheet identifiers affected by this mutation (deduplicated, bounded).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_sheets: Vec<SheetId>,
    /// Object identifiers affected by this mutation (annotations, panels, cells, notes, checkpoints).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub target_objects: Vec<String>,
}

impl UndoMetadata {
    /// Derive typed undo metadata from an executed command specification and its structured outcome payload.
    #[must_use]
    pub(crate) fn from_command_outcome(spec: &CommandSpec, payload: &serde_json::Value, active_sheet_id: Option<&SheetId>) -> Self {
        let mut target_sheets = Vec::new();
        let mut target_objects = Vec::new();
        collect_targets_from_payload(payload, &mut target_sheets, &mut target_objects);
        if target_sheets.is_empty()
            && let Some(sid) = active_sheet_id
        {
            push_unique_sheet(&mut target_sheets, sid.clone());
        }
        Self { command_id: spec.id.to_owned(), action_label: spec.label.to_owned(), target_sheets, target_objects }
    }

    /// Derive typed undo metadata for a single-cell delta fast path (`table.setCell`).
    #[must_use]
    pub(crate) fn from_cell_delta(spec: &CommandSpec, delta: &SingleCellDelta) -> Self {
        Self {
            command_id: spec.id.to_owned(),
            action_label: spec.label.to_owned(),
            target_sheets: vec![delta.sheet_id.clone()],
            target_objects: vec![format!("cell:{},{},{}", delta.coord.row, delta.coord.col, delta.coord.subcol)],
        }
    }

    /// Fallback metadata when an atomic group mutates the document without invoking a tracked command.
    #[must_use]
    pub(crate) fn fallback_group(active_sheet_id: Option<&SheetId>) -> Self {
        let mut target_sheets = Vec::new();
        if let Some(sid) = active_sheet_id {
            target_sheets.push(sid.clone());
        }
        Self { command_id: String::from("edit.group"), action_label: String::from("Edit"), target_sheets, target_objects: Vec::new() }
    }

    /// Merge a step's metadata into an in-progress atomic-group accumulator, preserving the leading
    /// command's `command_id` and `action_label` while unioning affected sheets and objects.
    pub(crate) fn merge_group(acc: &mut Option<Self>, next: Self) {
        let Some(existing) = acc.as_mut() else {
            *acc = Some(next);
            return;
        };
        for sheet_id in next.target_sheets {
            push_unique_sheet(&mut existing.target_sheets, sheet_id);
        }
        for obj_id in next.target_objects {
            push_unique_object(&mut existing.target_objects, obj_id);
        }
    }
}

fn push_unique_sheet(list: &mut Vec<SheetId>, sheet_id: SheetId) {
    if list.len() < MAX_UNDO_METADATA_TARGETS && !sheet_id.as_str().is_empty() && !list.contains(&sheet_id) {
        list.push(sheet_id);
    }
}

fn push_unique_object(list: &mut Vec<String>, object_id: String) {
    if list.len() < MAX_UNDO_METADATA_TARGETS && !object_id.is_empty() && !list.contains(&object_id) {
        list.push(object_id);
    }
}

fn collect_targets_from_payload(payload: &serde_json::Value, sheets: &mut Vec<SheetId>, objects: &mut Vec<String>) {
    const SHEET_KEYS: &[&str] = &[
        "sheet_id",
        "table_id",
        "graph_id",
        "layout_id",
        "result_id",
        "data_sheet_id",
        "source_sheet_id",
        "target_sheet_id",
        "new_sheet_id",
        "created_sheet_id",
        "deleted_sheet_id",
    ];
    const SHEET_ARRAY_KEYS: &[&str] = &["sheet_ids", "created_sheet_ids", "deleted_sheet_ids", "affected_sheet_ids"];
    const OBJECT_STR_KEYS: &[(&str, &str)] = &[
        ("annotation_id", "annotation:"),
        ("panel_id", "panel:"),
        ("note_id", "note:"),
        ("checkpoint_id", "checkpoint:"),
        ("asset_id", "asset:"),
        ("image_asset_id", "asset:"),
        ("constant_key", "constant:"),
        ("series_id", "series:"),
    ];
    const OBJECT_IDX_KEYS: &[(&str, &str)] = &[
        ("annotation_index", "annotation:"),
        ("panel_index", "panel:"),
        ("item_index", "item:"),
        ("series_index", "series:"),
        ("overlay_index", "overlay:"),
    ];

    let Some(map) = payload.as_object() else {
        return;
    };
    for &key in SHEET_KEYS {
        if let Some(id) = map.get(key).and_then(serde_json::Value::as_str) {
            push_unique_sheet(sheets, SheetId::new(id));
        }
    }
    for &key in SHEET_ARRAY_KEYS {
        if let Some(arr) = map.get(key).and_then(serde_json::Value::as_array) {
            for item in arr {
                if let Some(id) = item.as_str() {
                    push_unique_sheet(sheets, SheetId::new(id));
                }
            }
        }
    }
    for &(key, prefix) in OBJECT_STR_KEYS {
        if let Some(val) = map.get(key).and_then(serde_json::Value::as_str)
            && !val.is_empty()
        {
            push_unique_object(objects, format!("{prefix}{val}"));
        }
    }
    for &(key, prefix) in OBJECT_IDX_KEYS {
        if let Some(idx) = map.get(key).and_then(serde_json::Value::as_u64) {
            push_unique_object(objects, format!("{prefix}{idx}"));
        }
    }
}

#[derive(Debug, Clone)]
struct UndoEntryInner {
    payload: UndoPayload,
    file_path: Option<PathBuf>,
    file_fingerprint: Option<FileFingerprint>,
    cell_slots: usize,
    checkpoint_bytes: usize,
    cp_verified: bool,
    metadata: UndoMetadata,
}

impl PartialEq for UndoEntryInner {
    fn eq(&self, other: &Self) -> bool {
        self.payload == other.payload
            && self.file_path == other.file_path
            && self.cell_slots == other.cell_slots
            && self.checkpoint_bytes == other.checkpoint_bytes
            && self.metadata == other.metadata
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
        metadata: UndoMetadata,
    ) -> Self {
        Self::from_snapshot_with_omitted(doc, file_path, file_fingerprint, cp_verified, false, false, metadata)
    }

    pub(crate) fn from_snapshot_with_omitted(
        doc: ProjectDocument,
        file_path: Option<PathBuf>,
        file_fingerprint: Option<FileFingerprint>,
        cp_verified: bool,
        omit_checkpoints: bool,
        omit_image_assets: bool,
        metadata: UndoMetadata,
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
            metadata,
        }))
    }

    pub(crate) fn from_cell_delta(
        delta: SingleCellDelta,
        file_path: Option<PathBuf>,
        file_fingerprint: Option<FileFingerprint>,
        checkpoint_bytes: usize,
        cp_verified: bool,
        metadata: UndoMetadata,
    ) -> Self {
        Self(Arc::new(UndoEntryInner {
            payload: UndoPayload::CellDelta(delta),
            file_path,
            file_fingerprint,
            cell_slots: 1,
            checkpoint_bytes,
            cp_verified,
            metadata,
        }))
    }

    pub(crate) fn cell_slots(&self) -> usize {
        self.0.cell_slots
    }

    pub(crate) fn checkpoint_bytes(&self) -> usize {
        self.0.checkpoint_bytes
    }

    pub(crate) fn metadata(&self) -> &UndoMetadata {
        &self.0.metadata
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
                    Self::from_snapshot_with_omitted(
                        current_doc,
                        current_path,
                        current_fp,
                        current_cp_verified,
                        omit_checkpoints,
                        omit_image_assets,
                        inner.metadata,
                    ),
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
                if let Some(ref mut saved_results) = delta.result_sheets {
                    for (idx, prev_rs) in saved_results.iter_mut() {
                        let rs_slot = doc.result_sheets.get_mut(*idx).ok_or_else(|| {
                            EngineError::with_code(ErrorCode::InternalError, format!("undo target result sheet index {idx} missing"))
                        })?;
                        std::mem::swap(rs_slot, prev_rs);
                    }
                }
                std::mem::swap(&mut doc.active_sheet_id, &mut delta.active_sheet_id);
                std::mem::swap(&mut doc.family_anchor_sheet_id, &mut delta.family_anchor_sheet_id);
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
                let prev_cp_verified = inner.cp_verified;
                inner.cp_verified = current_cp_verified;
                Ok((Self(Arc::new(inner)), prev_cp_verified))
            }
        }
    }

    /// Refresh retained file path/fingerprint metadata on an undo entry produced by a background
    /// worker when the live session was saved concurrently (`CB-1369`).
    pub(crate) fn sync_file_metadata(&mut self, file_path: &Option<PathBuf>, file_fingerprint: &Option<FileFingerprint>) {
        let inner = Arc::make_mut(&mut self.0);
        inner.file_path.clone_from(file_path);
        inner.file_fingerprint.clone_from(file_fingerprint);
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

#[cfg(test)]
mod tests {
    use curvebook_doc::SheetId;
    use serde_json::json;

    use crate::Session;

    #[test]
    fn undo_metadata_empty_stack_returns_none() {
        let session = Session::new();
        assert!(session.undo_metadata().is_none());
        assert!(session.redo_metadata().is_none());
        assert!(session.undo_action_label().is_none());
        assert!(session.redo_action_label().is_none());
    }

    #[test]
    fn undo_metadata_populated_and_preserved_across_undo_redo() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::new();

        // 1. Snapshot path: create data table
        let created = session.execute("sheet.createData", json!({ "title": "Dose Response", "kind": "xy" }))?;
        let sheet_id = created.payload.get("sheet_id").and_then(|v| v.as_str()).ok_or("missing sheet_id")?.to_owned();
        let create_meta = session.undo_metadata().ok_or("expected create metadata")?.clone();
        assert_eq!(create_meta.command_id, "sheet.createData");
        assert_eq!(create_meta.action_label, "New Data Table");
        assert_eq!(session.undo_action_label(), Some("New Data Table"));
        assert!(create_meta.target_sheets.contains(&SheetId::new(&sheet_id)));

        // 2. Snapshot path: rename sheet
        session.execute("sheet.rename", json!({ "sheet_id": sheet_id, "title": "Binding Assay" }))?;
        let rename_meta = session.undo_metadata().ok_or("expected rename metadata")?.clone();
        assert_eq!(rename_meta.command_id, "sheet.rename");
        assert_eq!(rename_meta.action_label, "Rename Sheet");
        assert!(rename_meta.target_sheets.contains(&SheetId::new(&sheet_id)));

        // 3. Fast SingleCellDelta path: table.setCell
        session.execute("table.setCell", json!({ "sheet_id": sheet_id, "row": 0, "col": 0, "subcol": 0, "value": 42.5 }))?;
        let cell_meta = session.undo_metadata().ok_or("expected cell delta metadata")?.clone();
        assert_eq!(cell_meta.command_id, "table.setCell");
        assert_eq!(cell_meta.action_label, "Set Cell Value");
        assert_eq!(cell_meta.target_sheets, vec![SheetId::new(&sheet_id)]);
        assert_eq!(cell_meta.target_objects, vec![String::from("cell:0,0,0")]);

        // 4. Undo cell delta -> redo carries cell_meta, undo carries rename_meta
        assert!(session.undo()?);
        assert_eq!(session.redo_metadata(), Some(&cell_meta));
        assert_eq!(session.redo_action_label(), Some("Set Cell Value"));
        assert_eq!(session.undo_metadata(), Some(&rename_meta));
        assert_eq!(session.undo_action_label(), Some("Rename Sheet"));

        // 5. Undo snapshot (rename) -> redo carries rename_meta, undo carries create_meta
        assert!(session.undo()?);
        assert_eq!(session.redo_metadata(), Some(&rename_meta));
        assert_eq!(session.undo_metadata(), Some(&create_meta));

        // 6. Redo snapshot (rename) -> undo carries rename_meta, redo carries cell_meta
        assert!(session.redo()?);
        assert_eq!(session.undo_metadata(), Some(&rename_meta));
        assert_eq!(session.redo_metadata(), Some(&cell_meta));

        // 7. Redo cell delta -> undo carries cell_meta, redo is empty
        assert!(session.redo()?);
        assert_eq!(session.undo_metadata(), Some(&cell_meta));
        assert!(session.redo_metadata().is_none());
        Ok(())
    }

    #[test]
    fn undo_metadata_atomic_group_merges_targets_and_preserves_leading_action() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::new();
        let sheet_id = session.execute_atomic_group(|s| -> Result<String, crate::EngineError> {
            let created = s.execute("sheet.createData", json!({ "title": "Group Table", "kind": "xy" }))?;
            let sid = created.payload.get("sheet_id").and_then(|v| v.as_str()).unwrap_or_default().to_owned();
            s.execute("table.setCell", json!({ "sheet_id": sid, "row": 0, "col": 0, "subcol": 0, "value": 1.0 }))?;
            s.execute("table.setCell", json!({ "sheet_id": sid, "row": 1, "col": 0, "subcol": 0, "value": 2.0 }))?;
            Ok(sid)
        })?;

        assert_eq!(session.undo_depth(), 1);
        let meta = session.undo_metadata().ok_or("expected atomic group metadata")?.clone();
        assert_eq!(meta.command_id, "sheet.createData");
        assert_eq!(meta.action_label, "New Data Table");
        assert_eq!(meta.target_sheets, vec![SheetId::new(&sheet_id)]);
        assert!(meta.target_objects.contains(&String::from("cell:0,0,0")));
        assert!(meta.target_objects.contains(&String::from("cell:1,0,0")));

        assert!(session.undo()?);
        assert_eq!(session.redo_metadata(), Some(&meta));
        assert!(session.redo()?);
        assert_eq!(session.undo_metadata(), Some(&meta));
        Ok(())
    }

    #[test]
    fn undo_metadata_preserves_cell_budget_and_cow_sharing() -> Result<(), Box<dyn std::error::Error>> {
        let mut session = Session::new();
        let created = session.execute("sheet.createData", json!({ "title": "Large Table", "kind": "xy", "rows": 600 }))?;
        let sheet_id = created.payload.get("sheet_id").and_then(|v| v.as_str()).ok_or("missing sheet_id")?.to_owned();
        session.execute("table.setCell", json!({ "sheet_id": sheet_id, "row": 500, "col": 0, "subcol": 0, "value": 10.0 }))?;
        let slots_before = session.undo_cell_slots();

        for row in 0..5 {
            session.execute("table.setCell", json!({ "sheet_id": sheet_id, "row": row, "col": 0, "subcol": 0, "value": f64::from(row) }))?;
        }
        // Each fast SingleCellDelta accounts for exactly 1 cell slot, not a full table clone (`pitfalls.md` #28).
        assert_eq!(session.undo_cell_slots(), slots_before + 5);
        let top_meta = session.undo_metadata().ok_or("expected top metadata")?;
        assert_eq!(top_meta.command_id, "table.setCell");
        assert_eq!(top_meta.target_objects, vec![String::from("cell:4,0,0")]);
        Ok(())
    }

    #[test]
    fn record_undo_false_rolls_back_document_on_command_and_hook_errors() -> Result<(), Box<dyn std::error::Error>> {
        use std::sync::atomic::AtomicBool;

        use curvebook_doc::ErrorCode;

        use crate::{Caller, EngineError};

        let mut session = Session::new_without_undo();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "First", "kind": "xy" }))?;
        session.execute("sheet.createData", json!({ "sheet_id": "d2", "title": "Second", "kind": "xy" }))?;
        session.execute("project.createCheckpoint", json!({ "name": "CP-1", "note": "keep" }))?;
        assert_eq!(session.undo_depth(), 0, "record_undo=false must not push undo entries");

        let before_doc = session.document().clone();
        let before_dirty = session.is_dirty();

        // 1. Mid-handler failure after draining `doc.data_sheets` (`sheet.reorder` invalid order).
        let reorder_err =
            session.execute("sheet.reorder", json!({ "folder": "data", "order": ["d1", "missing-sheet"] })).expect_err("invalid order must fail");
        assert_eq!(reorder_err.code, ErrorCode::BadInput);
        assert_eq!(session.document(), &before_doc, "failed mutating command with record_undo=false must roll back self.doc");
        assert_eq!(session.document().data_sheets.len(), 2);
        assert_eq!(session.document().checkpoints.len(), 1);
        assert_eq!(session.is_dirty(), before_dirty);
        assert_eq!(session.undo_depth(), 0);

        // 2. Post-handler `after_commit` hook failure on a mutating command with `record_undo=false`.
        let cancel = AtomicBool::new(false);
        let hook_err = session
            .execute_with_caller_and_hook("sheet.rename", json!({ "sheet_id": "d1", "title": "Mutated Title" }), Caller::Cli, &cancel, |_, _| {
                Err(EngineError::with_code(ErrorCode::IoError, "forced after_commit failure"))
            })
            .expect_err("forced hook failure must fail");
        assert_eq!(hook_err.code, ErrorCode::IoError);
        assert_eq!(session.document(), &before_doc, "after_commit hook error with record_undo=false must roll back self.doc");
        assert_eq!(session.is_dirty(), before_dirty);
        assert_eq!(session.undo_depth(), 0);

        // 3. Caught inner command failure inside `execute_atomic_group` must also roll back that failed step.
        let mut group_session = Session::new();
        group_session.execute("sheet.createData", json!({ "sheet_id": "g1", "title": "G1", "kind": "xy" }))?;
        group_session.execute("sheet.createData", json!({ "sheet_id": "g2", "title": "G2", "kind": "xy" }))?;
        let group_before = group_session.document().clone();
        group_session.execute_atomic_group(|s| -> Result<(), EngineError> {
            let err = s.execute("sheet.reorder", json!({ "folder": "data", "order": ["g1", "g1"] })).expect_err("duplicate order must fail");
            assert_eq!(err.code, ErrorCode::BadInput);
            Ok(())
        })?;
        assert_eq!(group_session.document(), &group_before, "caught inner error inside execute_atomic_group must leave doc intact");
        Ok(())
    }

    #[test]
    fn cell_delta_swap_preserves_unverified_checkpoint_flag() -> Result<(), Box<dyn std::error::Error>> {
        use super::{SingleCellDelta, UndoEntry, UndoMetadata};

        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "D", "kind": "xy" }))?;
        session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 1.0 }))?;
        // Simulate an unverified checkpoint baseline.
        let mut doc = session.document().clone();
        let entry = UndoEntry::from_cell_delta(
            SingleCellDelta {
                sheet_id: SheetId::new("d1"),
                coord: curvebook_doc::CellCoord::new(0, 0, 0),
                cell: curvebook_doc::Cell::number(99.0),
                mv_role: None,
                exclusion_notes: None,
                plate_well_origins: None,
                result_sheets: None,
                active_sheet_id: None,
                family_anchor_sheet_id: None,
            },
            None,
            None,
            0,
            false,
            UndoMetadata {
                command_id: String::from("table.setCell"),
                action_label: String::from("Edit Cell"),
                target_sheets: vec![SheetId::new("d1")],
                target_objects: Vec::new(),
            },
        );
        let mut path = None;
        let mut fp = None;
        let (swapped, prev_cp_verified) = entry.swap_into_document(&mut doc, &mut path, &mut fp, true)?;
        assert!(!prev_cp_verified, "CellDelta swap must return saved cp_verified=false, not hardcoded true");
        let (_swapped_back, restored_cp_verified) = swapped.swap_into_document(&mut doc, &mut path, &mut fp, false)?;
        assert!(restored_cp_verified, "round-trip swap must return the previously swapped cp_verified=true");
        Ok(())
    }
}
