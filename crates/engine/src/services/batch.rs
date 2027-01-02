//! Atomic multi-step command batch execution with eviction-safe rollback.

use std::io;
use std::sync::atomic::{AtomicBool, Ordering};

use curvebook_doc::ErrorCode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::cmd::{Effects, registry};
use crate::{Caller, CommandOutcome, EngineError, Session};

/// Maximum cumulative serialized outcome bytes retained across a single batch execution (`7 MiB`).
///
/// Keeping batch outcomes under `7 MiB` ensures higher-level transports (such as MCP's dual
/// `structuredContent` + `content[0].text` response framing) stay safely below the `16 MiB`
/// response ceiling without allocating gigabytes of intermediate JSON.
pub const MAX_BATCH_OUTCOME_BYTES: usize = 7 * 1024 * 1024;

/// Zero-allocation [`io::Write`] sink that counts written bytes and fails immediately once
/// `limit` is exceeded.
#[derive(Debug, Clone, Copy)]
pub struct BoundedJsonByteCounter {
    count: usize,
    limit: usize,
}

impl BoundedJsonByteCounter {
    /// Construct a new byte counter permitting at most `limit` bytes.
    #[must_use]
    pub const fn new(limit: usize) -> Self {
        Self { count: 0, limit }
    }

    /// Return the total number of bytes counted so far.
    #[must_use]
    pub const fn count(&self) -> usize {
        self.count
    }
}

impl io::Write for BoundedJsonByteCounter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(next) = self.count.checked_add(buf.len()) else {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "serialized JSON exceeds byte limit"));
        };
        if next > self.limit {
            return Err(io::Error::new(io::ErrorKind::WriteZero, "serialized JSON exceeds byte limit"));
        }
        self.count = next;
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Measure the compact JSON serialized byte length of `value` without allocating an intermediate
/// buffer, returning `None` if serialization fails or exceeds `limit` bytes.
#[must_use]
pub fn serialized_json_len_bounded<T: Serialize>(value: &T, limit: usize) -> Option<usize> {
    let mut counter = BoundedJsonByteCounter::new(limit);
    serde_json::to_writer(&mut counter, value).ok()?;
    Some(counter.count())
}

/// Bounded [`io::Write`] sink that collects written bytes into a [`Vec<u8>`] and fails immediately
/// with [`io::ErrorKind::WriteZero`] before exceeding `limit` bytes.
#[derive(Debug, Clone)]
pub struct BoundedVecWriter {
    buf: Vec<u8>,
    limit: usize,
    exceeded: bool,
}

impl BoundedVecWriter {
    /// Construct a new empty bounded writer permitting at most `limit` bytes.
    #[must_use]
    pub const fn new(limit: usize) -> Self {
        Self { buf: Vec::new(), limit, exceeded: false }
    }

    /// Construct a bounded writer pre-allocated to `capacity.min(limit)` bytes.
    #[must_use]
    pub fn with_capacity(capacity: usize, limit: usize) -> Self {
        Self { buf: Vec::with_capacity(capacity.min(limit)), limit, exceeded: false }
    }

    /// Return the total number of bytes written so far.
    #[must_use]
    pub fn len(&self) -> usize {
        self.buf.len()
    }

    /// Return `true` when no bytes have been written.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.buf.is_empty()
    }

    /// Return `true` if a write was rejected because it would have exceeded `limit`.
    #[must_use]
    pub const fn exceeded(&self) -> bool {
        self.exceeded
    }

    /// Borrow the bytes collected so far.
    #[must_use]
    pub fn as_slice(&self) -> &[u8] {
        &self.buf
    }

    /// Consume this writer and return the collected byte buffer.
    #[must_use]
    pub fn into_inner(self) -> Vec<u8> {
        self.buf
    }
}

impl io::Write for BoundedVecWriter {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        let Some(next) = self.buf.len().checked_add(buf.len()) else {
            self.exceeded = true;
            return Err(io::Error::new(io::ErrorKind::WriteZero, "serialized JSON exceeds byte limit"));
        };
        if next > self.limit {
            self.exceeded = true;
            return Err(io::Error::new(io::ErrorKind::WriteZero, "serialized JSON exceeds byte limit"));
        }
        self.buf.extend_from_slice(buf);
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

/// Single command step inside an atomic batch execution request.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchCommandStep {
    /// Registered engine command identifier (e.g. `"table.setCells"`).
    pub command_id: String,
    /// JSON parameter object for the command.
    pub params: Value,
}

impl BatchCommandStep {
    /// Construct a new batch step.
    #[must_use]
    pub fn new(command_id: impl Into<String>, params: Value) -> Self {
        Self { command_id: command_id.into(), params }
    }
}

/// Structured failure report emitted when [`Session::execute_batch_atomic`] rolls back.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BatchStepFailure {
    /// Zero-based index of the failing step in the submitted batch.
    pub failed_index: usize,
    /// Identifier of the failing command.
    pub failed_command_id: String,
    /// Underlying structured engine error.
    pub error: EngineError,
    /// Outcomes of steps that succeeded prior to the failure (before rollback).
    pub completed_before_failure: Vec<CommandOutcome>,
    /// Indices and command IDs of steps that performed host filesystem writes before failure.
    pub persisted_filesystem_steps: Vec<(usize, String)>,
}

fn has_non_empty_dest_path_param(params: &Value) -> bool {
    let Some(obj) = params.as_object() else {
        return false;
    };
    ["path", "output_path", "outputPath", "file_path", "filePath"]
        .iter()
        .any(|key| obj.get(*key).and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty()))
}

fn is_optional_path_export_or_save_cmd(command_id: &str) -> bool {
    matches!(command_id, "project.saveTemplate" | "table.exportCsv" | "analysis.exportJson" | "analysis.exportCsv" | "result.generateReport")
        || command_id.starts_with("export.")
        || command_id.contains(".export")
}

/// Return `true` when invoking `command_id` with `params` will write to the host filesystem.
#[must_use]
pub fn command_step_writes_filesystem(command_id: &str, params: &Value) -> bool {
    if command_id == "ui.screenshot" {
        return has_non_empty_dest_path_param(params);
    }
    if command_id == "project.save" {
        return has_non_empty_dest_path_param(params) || !params.get("return_bytes").and_then(Value::as_bool).unwrap_or(false);
    }
    if command_id == "fit.cloneBuiltinEquation" {
        return params.get("save").and_then(Value::as_bool).unwrap_or(true);
    }
    let Some(spec) = registry().get(command_id) else {
        return false;
    };
    if !spec.effects.contains(Effects::WRITES_FILESYSTEM) {
        return false;
    }
    if is_optional_path_export_or_save_cmd(command_id) { has_non_empty_dest_path_param(params) } else { true }
}

fn outcome_has_written_path(outcome: &CommandOutcome) -> bool {
    outcome.payload.get("path").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
}

struct AtomicBatchRollbackState {
    persisted_filesystem_steps: Vec<(usize, String)>,
    /// Post-write fingerprint captured when a `project.save` step wrote to `baseline.file_path`.
    /// Outer `Some` indicates `baseline.file_path` was overwritten during the batch; inner `Option`
    /// reconciles to the latest post-save fingerprint (or invalidates to `None` if unavailable).
    latest_same_path_save_fp: Option<Option<curvebook_platform::FileFingerprint>>,
    /// Whether the latest persisted `project.save` targeting `baseline.file_path` wrote content
    /// differing from `baseline.doc` (ignoring sheet selection).
    same_path_save_diverges: bool,
    /// Whether any other persisted filesystem write (e.g. `project.save` to a different/new path
    /// or a file export) ran while in-memory project content differed from `baseline.doc`.
    other_persisted_write_diverges: bool,
}

struct BatchStepSuccessCtx<'a> {
    idx: usize,
    command_id: &'a str,
    writes_fs_hint: bool,
    outcome: &'a CommandOutcome,
    prev_clean_epoch: u64,
    session: &'a Session,
    baseline: &'a Session,
}

impl AtomicBatchRollbackState {
    fn new() -> Self {
        Self {
            persisted_filesystem_steps: Vec::new(),
            latest_same_path_save_fp: None,
            same_path_save_diverges: false,
            other_persisted_write_diverges: false,
        }
    }

    fn record_step_success(&mut self, ctx: BatchStepSuccessCtx<'_>) {
        let BatchStepSuccessCtx { idx, command_id, writes_fs_hint, outcome, prev_clean_epoch, session, baseline } = ctx;
        let wrote_fs = writes_fs_hint || outcome_has_written_path(outcome);
        if !wrote_fs {
            return;
        }
        self.persisted_filesystem_steps.push((idx, command_id.to_owned()));

        let content_diverges_from_baseline = !crate::docs_equal_ignoring_selection(&session.doc, &baseline.doc);
        let saved_project_to_disk = session.clean_epoch != prev_clean_epoch || command_id == "project.save";
        let wrote_baseline_project_file = saved_project_to_disk
            && matches!(
                (baseline.file_path.as_deref(), session.file_path.as_deref()),
                (Some(base_path), Some(cur_path)) if curvebook_platform::paths_refer_to_same_file(base_path, cur_path)
            );

        if wrote_baseline_project_file {
            self.latest_same_path_save_fp = Some(session.file_fingerprint.clone());
            self.same_path_save_diverges = content_diverges_from_baseline;
        } else if content_diverges_from_baseline {
            self.other_persisted_write_diverges = true;
        }
    }

    fn rollback_and_fail(
        self,
        session: &mut Session,
        baseline: Session,
        failed_index: usize,
        failed_command_id: String,
        error: EngineError,
        completed_before_failure: Vec<CommandOutcome>,
    ) -> Box<BatchStepFailure> {
        *session = baseline;
        if let Some(reconciled_fp) = self.latest_same_path_save_fp {
            session.file_fingerprint = reconciled_fp;
        }
        if self.same_path_save_diverges || self.other_persisted_write_diverges {
            session.mark_unsaved();
        }
        Box::new(BatchStepFailure {
            failed_index,
            failed_command_id,
            error,
            completed_before_failure,
            persisted_filesystem_steps: self.persisted_filesystem_steps,
        })
    }
}

impl Session {
    /// Execute a slice of [`BatchCommandStep`]s atomically against `self`.
    ///
    /// Snapshots the entire session state (`doc`, `file_path`, `dirty`, `undo_stack`, `redo_stack`)
    /// before running any step so rollback on error or cancellation is exact even when the batch
    /// executes more mutating commands than [`crate::MAX_UNDO_ENTRIES`] or triggers undo-stack
    /// memory-budget eviction.
    ///
    /// On success, intermediate undo entries collapse into a single undo step via
    /// [`Self::collapse_atomic_group`]; purely read-only batches leave `dirty` and undo/redo stacks
    /// untouched.
    ///
    /// # Errors
    /// Returns [`BatchStepFailure`] describing the failing step, prior outcomes, and any non-revertible
    /// host filesystem writes after restoring `self` to its pre-batch document and history state. When
    /// earlier persisted filesystem writes diverged from the restored in-memory document, `self` is
    /// marked dirty and any saved baseline-path fingerprint is reconciled with the persisted file.
    pub fn execute_batch_atomic(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>> {
        self.execute_batch_atomic_with_progress_and_budget(steps, caller, cancelled, MAX_BATCH_OUTCOME_BYTES, |_, _, _| {})
    }

    /// Execute a slice of [`BatchCommandStep`]s atomically against `self`, invoking
    /// `on_step(completed_count, total_steps, command_id)` immediately after each step completes
    /// within the outcome byte budget.
    ///
    /// # Errors
    /// Returns [`BatchStepFailure`] after rolling `self` back to its pre-batch state on step
    /// failure, cancellation, or outcome budget exhaustion.
    pub fn execute_batch_atomic_with_progress<F>(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
        on_step: F,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>>
    where
        F: FnMut(usize, usize, &str),
    {
        self.execute_batch_atomic_with_progress_and_budget(steps, caller, cancelled, MAX_BATCH_OUTCOME_BYTES, on_step)
    }

    #[cfg(test)]
    pub(crate) fn execute_batch_atomic_with_budget(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
        max_outcome_bytes: usize,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>> {
        self.execute_batch_atomic_with_progress_and_budget(steps, caller, cancelled, max_outcome_bytes, |_, _, _| {})
    }

    fn execute_batch_atomic_with_progress_and_budget<F>(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
        max_outcome_bytes: usize,
        mut on_step: F,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>>
    where
        F: FnMut(usize, usize, &str),
    {
        let baseline = self.clone();
        let has_history_step = steps.iter().any(|s| matches!(s.command_id.as_str(), "edit.undo" | "edit.redo"));
        let prev_record_undo = self.record_undo;
        if !has_history_step {
            self.record_undo = false;
        }
        let mut outcomes = Vec::with_capacity(steps.len());
        let mut rollback = AtomicBatchRollbackState::new();
        let mut cumulative_outcome_bytes: usize = 0;
        let total = steps.len();

        for (idx, step) in steps.iter().enumerate() {
            if cancelled.load(Ordering::Acquire) {
                let error = EngineError::with_code(ErrorCode::Cancelled, format!("command `{}` cancelled", step.command_id))
                    .with_retryable(true)
                    .with_details(json!({ "command_id": step.command_id }));
                return Err(rollback.rollback_and_fail(self, baseline, idx, step.command_id.clone(), error, outcomes));
            }
            let writes_fs_hint = command_step_writes_filesystem(&step.command_id, &step.params);
            let prev_clean_epoch = self.clean_epoch;
            match self.execute_with_caller(&step.command_id, step.params.clone(), caller, cancelled) {
                Ok(outcome) => {
                    rollback.record_step_success(BatchStepSuccessCtx {
                        idx,
                        command_id: &step.command_id,
                        writes_fs_hint,
                        outcome: &outcome,
                        prev_clean_epoch,
                        session: self,
                        baseline: &baseline,
                    });
                    let remaining = max_outcome_bytes.saturating_sub(cumulative_outcome_bytes);
                    let Some(outcome_bytes) = serialized_json_len_bounded(&outcome, remaining) else {
                        let completed_count = outcomes.len();
                        drop(outcome);
                        let error = EngineError::with_code(
                            ErrorCode::ResourceLimit,
                            format!(
                                "atomic batch outcome size exceeds maximum {max_outcome_bytes} byte budget at step {idx} (`{}`)",
                                step.command_id
                            ),
                        )
                        .with_remediation(
                            "Split the batch into smaller chunks or write large artifacts to a guarded `path` with `return_bytes: false`.",
                        )
                        .with_details(json!({
                            "command_id": step.command_id,
                            "failed_index": idx,
                            "completed_count": completed_count,
                            "max_outcome_bytes": max_outcome_bytes,
                        }));
                        return Err(rollback.rollback_and_fail(self, baseline, idx, step.command_id.clone(), error, Vec::new()));
                    };
                    cumulative_outcome_bytes = cumulative_outcome_bytes.saturating_add(outcome_bytes);
                    outcomes.push(outcome);
                    on_step(idx.saturating_add(1), total, &step.command_id);
                }
                Err(error) => {
                    return Err(rollback.rollback_and_fail(self, baseline, idx, step.command_id.clone(), error, outcomes));
                }
            }
        }

        self.record_undo = prev_record_undo;
        let _ = self.collapse_atomic_group(baseline);
        Ok(outcomes)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{ErrorCode, ProjectDocument, SheetId};
    use serde_json::json;

    use super::{BatchCommandStep, serialized_json_len_bounded};
    use crate::{Caller, Session};

    #[test]
    fn atomic_batch_outcome_budget_aborts_early_and_rolls_back() {
        let mut session = Session::from_document(ProjectDocument::new("Budget Test").unwrap());
        let cancel = AtomicBool::new(false);

        let create_step =
            BatchCommandStep::new("sheet.createData", json!({ "sheet_id": "d-budget", "title": "Budget Data", "kind": "xy", "cols": 2, "rows": 4 }));
        let save_step = BatchCommandStep::new("project.save", json!({ "return_bytes": true }));

        // Measure the exact serialized byte size of step 0 and one project.save outcome.
        let mut probe = session.clone();
        let create_out = probe.execute_with_caller(&create_step.command_id, create_step.params.clone(), Caller::Mcp, &cancel).unwrap();
        let save_out = probe.execute_with_caller(&save_step.command_id, save_step.params.clone(), Caller::Mcp, &cancel).unwrap();
        let create_bytes = serialized_json_len_bounded(&create_out, usize::MAX).unwrap();
        let save_bytes = serialized_json_len_bounded(&save_out, usize::MAX).unwrap();
        assert!(save_bytes > 100);

        // Build a 16-step batch: 1 mutation + 15 inline project.save steps.
        let mut steps = Vec::with_capacity(16);
        steps.push(create_step);
        for _ in 0..15 {
            steps.push(save_step.clone());
        }

        // Budget allows step 0 + exactly 2 saves, so step 3 (the 3rd save) must abort.
        let tight_budget = create_bytes + save_bytes * 2 + (save_bytes / 2);
        let failure = session.execute_batch_atomic_with_budget(&steps, Caller::Mcp, &cancel, tight_budget).unwrap_err();
        assert_eq!(failure.error.code, ErrorCode::ResourceLimit);
        assert_eq!(failure.failed_index, 3, "must abort immediately on the first overflowing step");
        assert_eq!(failure.failed_command_id, "project.save");
        assert!(failure.completed_before_failure.is_empty(), "oversized prior outcomes must not be retained on budget failure");
        assert!(
            session.document().data_sheet(&SheetId::new("d-budget")).is_none(),
            "in-memory mutation from step 0 must be rolled back on budget failure"
        );
    }

    #[test]
    fn atomic_batch_outcome_budget_boundary_succeeds_at_exact_limit_and_fails_one_byte_below() {
        let mut session = Session::from_document(ProjectDocument::new("Boundary Test").unwrap());
        let cancel = AtomicBool::new(false);

        let create_step =
            BatchCommandStep::new("sheet.createData", json!({ "sheet_id": "d-exact", "title": "Exact Budget", "kind": "xy", "cols": 1, "rows": 2 }));
        let save_step = BatchCommandStep::new("project.save", json!({ "return_bytes": true }));
        let steps = vec![create_step.clone(), save_step.clone(), save_step];

        let mut probe = session.clone();
        let outcomes = probe.execute_batch_atomic_with_budget(&steps, Caller::Mcp, &cancel, usize::MAX).unwrap();
        let exact_bytes: usize = outcomes.iter().map(|out| serialized_json_len_bounded(out, usize::MAX).unwrap()).sum();

        // One byte below the exact total must fail and roll back.
        let failure = session.execute_batch_atomic_with_budget(&steps, Caller::Mcp, &cancel, exact_bytes - 1).unwrap_err();
        assert_eq!(failure.error.code, ErrorCode::ResourceLimit);
        assert_eq!(failure.failed_index, 2);
        assert!(session.document().data_sheet(&SheetId::new("d-exact")).is_none());

        // At the exact total, the batch must succeed and commit.
        let committed = session.execute_batch_atomic_with_budget(&steps, Caller::Mcp, &cancel, exact_bytes).unwrap();
        assert_eq!(committed.len(), 3);
        assert!(session.document().data_sheet(&SheetId::new("d-exact")).is_some());
    }

    fn first_column_cell_number(session: &Session, sheet_id: &str) -> Option<f64> {
        let ds = session.document().data_sheet(&SheetId::new(sheet_id))?;
        match &ds.archetype {
            curvebook_doc::TableArchetype::Column(tbl) => match tbl.data_sets[0].cells[0][0].value {
                curvebook_doc::CellValue::Number(v) => Some(v),
                _ => None,
            },
            _ => None,
        }
    }

    #[test]
    fn atomic_batch_marks_dirty_and_reconciles_fingerprint_when_persisted_save_diverges_on_error() {
        let dir = curvebook_testkit::TempDirGuard::new("batch-dirty-error").expect("temp dir");
        let path = dir.path().join("study.curvebook");
        let path_str = path.to_string_lossy().into_owned();
        let cancel = AtomicBool::new(false);

        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).unwrap();
        session.execute("project.save", json!({ "path": path_str })).unwrap();
        assert!(!session.is_dirty());
        let fp_before = session.file_fingerprint().cloned();
        assert!(fp_before.is_some());

        let failure = session
            .execute_batch_atomic(
                &[
                    BatchCommandStep::new("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 42.0 })),
                    BatchCommandStep::new("project.save", json!({ "path": path_str })),
                    BatchCommandStep::new("table.setCell", json!({ "sheet_id": "missing-sheet", "row": 0, "col": 0, "value": 1.0 })),
                ],
                Caller::Mcp,
                &cancel,
            )
            .expect_err("failing step must roll back batch");

        assert_eq!(failure.failed_index, 2);
        assert_eq!(failure.failed_command_id, "table.setCell");
        assert_eq!(failure.persisted_filesystem_steps, vec![(1, String::from("project.save"))]);
        assert_eq!(first_column_cell_number(&session, "d1"), Some(10.0), "in-memory document must roll back");
        assert!(session.is_dirty(), "rolled-back session must be dirty when disk diverges from memory");
        assert_ne!(session.file_fingerprint(), fp_before.as_ref(), "saved fingerprint must reconcile to the persisted batch write");

        // Disk holds the mutated value (42.0) written by step 1.
        let mut from_disk = Session::new();
        from_disk.execute("project.open", json!({ "path": path_str })).unwrap();
        assert_eq!(first_column_cell_number(&from_disk, "d1"), Some(42.0));

        // Saving the rolled-back session succeeds cleanly (no false external_modification conflict)
        // and restores 10.0 to disk while clearing dirty.
        session.execute("project.save", json!({ "path": path_str })).unwrap();
        assert!(!session.is_dirty());
        let mut restored = Session::new();
        restored.execute("project.open", json!({ "path": path_str })).unwrap();
        assert_eq!(first_column_cell_number(&restored, "d1"), Some(10.0));
    }

    #[test]
    fn atomic_batch_marks_dirty_when_persisted_save_diverges_on_budget_overflow() {
        let dir = curvebook_testkit::TempDirGuard::new("batch-dirty-budget").expect("temp dir");
        let path = dir.path().join("budget_study.curvebook");
        let path_str = path.to_string_lossy().into_owned();
        let cancel = AtomicBool::new(false);

        let mut session = Session::new();
        session.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 })).unwrap();
        session.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 10.0 })).unwrap();
        session.execute("project.save", json!({ "path": path_str })).unwrap();
        assert!(!session.is_dirty());

        let set_step = BatchCommandStep::new("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 77.0 }));
        let save_step = BatchCommandStep::new("project.save", json!({ "path": path_str, "return_bytes": true }));

        // Measure step 0 bytes so step 1 (project.save with inline bytes) overflows the budget.
        let mut probe = session.clone();
        let set_out = probe.execute_with_caller(&set_step.command_id, set_step.params.clone(), Caller::Mcp, &cancel).unwrap();
        let set_bytes = serialized_json_len_bounded(&set_out, usize::MAX).unwrap();

        let failure = session
            .execute_batch_atomic_with_budget(&[set_step, save_step], Caller::Mcp, &cancel, set_bytes + 8)
            .expect_err("oversized save outcome must trigger budget rollback");
        assert_eq!(failure.error.code, ErrorCode::ResourceLimit);
        assert_eq!(failure.failed_index, 1);
        assert_eq!(failure.persisted_filesystem_steps, vec![(1, String::from("project.save"))]);
        assert_eq!(first_column_cell_number(&session, "d1"), Some(10.0));
        assert!(session.is_dirty(), "budget overflow rollback after divergent project.save must mark session dirty");

        // Subsequent save reconciles cleanly without false external_modification conflict.
        session.execute("project.save", json!({ "path": path_str })).unwrap();
        assert!(!session.is_dirty());
    }

    #[test]
    fn atomic_batch_dirty_state_distinguishes_divergent_vs_non_divergent_persisted_writes() {
        let dir = curvebook_testkit::TempDirGuard::new("batch-dirty-cases").expect("temp dir");
        let existing_path = dir.path().join("existing.curvebook");
        let existing_str = existing_path.to_string_lossy().into_owned();
        let new_path = dir.path().join("new_out.curvebook");
        let new_str = new_path.to_string_lossy().into_owned();
        let cancel = AtomicBool::new(false);

        // Case 1: Unsaved clean session (file_path = None) mutates, saves to a new path, then fails.
        let mut unsaved = Session::from_document(ProjectDocument::new("Unsaved").unwrap());
        assert!(!unsaved.is_dirty() && unsaved.file_path().is_none());
        let err_new = unsaved
            .execute_batch_atomic(
                &[
                    BatchCommandStep::new("sheet.createData", json!({ "sheet_id": "d-new", "title": "New", "kind": "column", "rows": 2, "cols": 1 })),
                    BatchCommandStep::new("project.save", json!({ "path": new_str })),
                    BatchCommandStep::new("nonexistent.cmd", json!({})),
                ],
                Caller::Mcp,
                &cancel,
            )
            .expect_err("must fail");
        assert_eq!(err_new.persisted_filesystem_steps, vec![(1, String::from("project.save"))]);
        assert!(unsaved.document().data_sheet(&SheetId::new("d-new")).is_none());
        assert!(unsaved.file_path().is_none());
        assert!(unsaved.is_dirty(), "unsaved session must become dirty when persisted save wrote divergent content");

        // Case 2: Clean saved session runs project.save BEFORE any mutation, then mutates and fails.
        // Because disk received the unchanged baseline document, in-memory state matches disk.
        let mut saved = Session::new();
        saved.execute("sheet.createData", json!({ "sheet_id": "d1", "title": "Data", "kind": "column", "rows": 2, "cols": 1 })).unwrap();
        saved.execute("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 5.0 })).unwrap();
        saved.execute("project.save", json!({ "path": existing_str })).unwrap();
        assert!(!saved.is_dirty());

        let err_same = saved
            .execute_batch_atomic(
                &[
                    BatchCommandStep::new("project.save", json!({ "path": existing_str })),
                    BatchCommandStep::new("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 99.0 })),
                    BatchCommandStep::new("nonexistent.cmd", json!({})),
                ],
                Caller::Mcp,
                &cancel,
            )
            .expect_err("must fail");
        assert_eq!(err_same.persisted_filesystem_steps, vec![(0, String::from("project.save"))]);
        assert_eq!(first_column_cell_number(&saved, "d1"), Some(5.0));
        assert!(!saved.is_dirty(), "clean session must remain clean when persisted save matched baseline content");

        // Case 3: Inline project.save (return_bytes: true, no path) never writes to disk.
        let err_inline = saved
            .execute_batch_atomic(
                &[
                    BatchCommandStep::new("table.setCell", json!({ "sheet_id": "d1", "row": 0, "col": 0, "value": 123.0 })),
                    BatchCommandStep::new("project.save", json!({ "return_bytes": true })),
                    BatchCommandStep::new("nonexistent.cmd", json!({})),
                ],
                Caller::Mcp,
                &cancel,
            )
            .expect_err("must fail");
        assert!(err_inline.persisted_filesystem_steps.is_empty());
        assert!(!saved.is_dirty(), "in-memory project.save without disk write must keep clean state on rollback");
    }

    #[test]
    fn bounded_vec_writer_enforces_exact_limit_and_matches_serde_json() {
        use super::BoundedVecWriter;

        let payload = json!({ "k": "hello \"world\" \\ slash", "nums": [1, 2, 3] });
        let expected = serde_json::to_vec(&payload).unwrap();

        let mut exact = BoundedVecWriter::with_capacity(expected.len().saturating_mul(4), expected.len());
        serde_json::to_writer(&mut exact, &payload).expect("exact limit must succeed");
        assert!(!exact.exceeded());
        assert_eq!(exact.len(), expected.len());
        assert!(!exact.is_empty());
        assert_eq!(exact.as_slice(), expected.as_slice());
        assert_eq!(exact.into_inner(), expected);

        let mut too_small = BoundedVecWriter::new(expected.len() - 1);
        assert!(serde_json::to_writer(&mut too_small, &payload).is_err());
        assert!(too_small.exceeded());
        assert!(too_small.len() < expected.len());

        let expected_pretty = serde_json::to_vec_pretty(&payload).unwrap();
        let mut pretty_exact = BoundedVecWriter::new(expected_pretty.len());
        serde_json::to_writer_pretty(&mut pretty_exact, &payload).expect("pretty exact limit must succeed");
        assert_eq!(pretty_exact.into_inner(), expected_pretty);

        let mut pretty_small = BoundedVecWriter::new(expected_pretty.len() - 1);
        assert!(serde_json::to_writer_pretty(&mut pretty_small, &payload).is_err());
        assert!(pretty_small.exceeded());
    }

    #[test]
    fn execute_batch_atomic_with_progress_streams_steps_before_completion_and_on_rollback() {
        let mut session = Session::from_document(ProjectDocument::new("Progress Batch").unwrap());
        let cancel = AtomicBool::new(false);
        let steps = vec![
            BatchCommandStep::new("sheet.createData", json!({ "sheet_id": "p1", "title": "P1", "kind": "column", "rows": 2, "cols": 1 })),
            BatchCommandStep::new("table.setCell", json!({ "sheet_id": "p1", "row": 0, "col": 0, "value": 42.0 })),
            BatchCommandStep::new("nonexistent.boom", json!({})),
        ];

        let mut seen_before_fail: Vec<(usize, usize, String)> = Vec::new();
        let err = session
            .execute_batch_atomic_with_progress(&steps, Caller::Mcp, &cancel, |done, total, cmd| {
                seen_before_fail.push((done, total, cmd.to_owned()));
            })
            .expect_err("step 2 must fail and roll back");
        assert_eq!(err.failed_index, 2);
        assert!(session.document().data_sheet(&SheetId::new("p1")).is_none(), "session must roll back");
        assert_eq!(
            seen_before_fail,
            vec![(1, 3, String::from("sheet.createData")), (2, 3, String::from("table.setCell"))],
            "progress callback must fire live as each step finishes before rollback"
        );

        let mut seen_ok: Vec<(usize, usize, String)> = Vec::new();
        let outcomes = session
            .execute_batch_atomic_with_progress(&steps[..2], Caller::Mcp, &cancel, |done, total, cmd| {
                seen_ok.push((done, total, cmd.to_owned()));
            })
            .expect("2-step batch must succeed");
        assert_eq!(outcomes.len(), 2);
        assert_eq!(seen_ok, vec![(1, 2, String::from("sheet.createData")), (2, 2, String::from("table.setCell"))]);
    }
}
