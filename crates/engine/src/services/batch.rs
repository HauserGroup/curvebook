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
    matches!(
        command_id,
        "project.save" | "project.saveTemplate" | "table.exportCsv" | "analysis.exportJson" | "analysis.exportCsv" | "result.generateReport"
    ) || command_id.starts_with("export.")
        || command_id.contains(".export")
}

/// Return `true` when invoking `command_id` with `params` will write to the host filesystem.
#[must_use]
pub fn command_step_writes_filesystem(command_id: &str, params: &Value) -> bool {
    if command_id == "ui.screenshot" {
        return has_non_empty_dest_path_param(params);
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
    /// host filesystem writes after restoring `self` to its exact pre-batch state.
    pub fn execute_batch_atomic(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>> {
        self.execute_batch_atomic_with_budget(steps, caller, cancelled, MAX_BATCH_OUTCOME_BYTES)
    }

    pub(crate) fn execute_batch_atomic_with_budget(
        &mut self,
        steps: &[BatchCommandStep],
        caller: Caller,
        cancelled: &AtomicBool,
        max_outcome_bytes: usize,
    ) -> Result<Vec<CommandOutcome>, Box<BatchStepFailure>> {
        let baseline = self.clone();
        let mut outcomes = Vec::with_capacity(steps.len());
        let mut persisted_filesystem_steps: Vec<(usize, String)> = Vec::new();
        let mut latest_same_path_fp: Option<curvebook_platform::FileFingerprint> = None;
        let mut cumulative_outcome_bytes: usize = 0;

        for (idx, step) in steps.iter().enumerate() {
            if cancelled.load(Ordering::Acquire) {
                *self = baseline;
                if let Some(fp) = latest_same_path_fp {
                    self.file_fingerprint = Some(fp);
                }
                return Err(Box::new(BatchStepFailure {
                    failed_index: idx,
                    failed_command_id: step.command_id.clone(),
                    error: EngineError::with_code(ErrorCode::Cancelled, format!("command `{}` cancelled", step.command_id))
                        .with_retryable(true)
                        .with_details(json!({ "command_id": step.command_id })),
                    completed_before_failure: outcomes,
                    persisted_filesystem_steps,
                }));
            }
            let writes_fs_hint = command_step_writes_filesystem(&step.command_id, &step.params);
            match self.execute_with_caller(&step.command_id, step.params.clone(), caller, cancelled) {
                Ok(outcome) => {
                    if writes_fs_hint || outcome_has_written_path(&outcome) {
                        persisted_filesystem_steps.push((idx, step.command_id.clone()));
                    }
                    if let (Some(base_path), Some(cur_path)) = (baseline.file_path.as_deref(), self.file_path.as_deref())
                        && curvebook_platform::paths_refer_to_same_file(base_path, cur_path)
                        && let Some(ref cur_fp) = self.file_fingerprint
                    {
                        latest_same_path_fp = Some(cur_fp.clone());
                    }
                    let remaining = max_outcome_bytes.saturating_sub(cumulative_outcome_bytes);
                    let Some(outcome_bytes) = serialized_json_len_bounded(&outcome, remaining) else {
                        let completed_count = outcomes.len();
                        drop(outcome);
                        *self = baseline;
                        if let Some(fp) = latest_same_path_fp {
                            self.file_fingerprint = Some(fp);
                        }
                        return Err(Box::new(BatchStepFailure {
                            failed_index: idx,
                            failed_command_id: step.command_id.clone(),
                            error: EngineError::with_code(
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
                            })),
                            completed_before_failure: Vec::new(),
                            persisted_filesystem_steps,
                        }));
                    };
                    cumulative_outcome_bytes = cumulative_outcome_bytes.saturating_add(outcome_bytes);
                    outcomes.push(outcome);
                }
                Err(error) => {
                    *self = baseline;
                    if let Some(fp) = latest_same_path_fp {
                        self.file_fingerprint = Some(fp);
                    }
                    return Err(Box::new(BatchStepFailure {
                        failed_index: idx,
                        failed_command_id: step.command_id.clone(),
                        error,
                        completed_before_failure: outcomes,
                        persisted_filesystem_steps,
                    }));
                }
            }
        }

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
}
