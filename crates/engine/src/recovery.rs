//! Crash-recovery journal opening, WAL command recording, checkpointing, and replay.

use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{ErrorCode, ProjectDocument};
use curvebook_format::DirectoryJournalBackend;
use curvebook_format::recovery::{CrashRecoveryJournal, JournalBackend, JournalRecoveryWarning, RecoveryReport};
use curvebook_format::{FormatError, normalize_command_params_in_place};
use serde_json::{Value, json};

use crate::{Caller, CloneableAtomicUsize, CommandOutcome, EngineCommand, EngineError, ExternalPathPolicy, Session, cmd, normalize_loaded_document};

impl Session {
    /// Open or crash-recover a [`Session`] from `backend`, sanitizing any circular hooks and
    /// replaying committed journal commands strictly on top of the latest snapshot.
    ///
    /// If opening the baseline snapshot or replaying any recovered command fails, the acquired
    /// journal lock lease is released before returning [`EngineError`].
    pub fn open_with_recovery<B: JournalBackend>(
        backend: B,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(Self, CrashRecoveryJournal<B>, RecoveryReport), EngineError> {
        Self::open_with_recovery_and_policy(backend, owner_id, ttl_ms, now_epoch_ms, ExternalPathPolicy::Unconstrained, false)
    }

    /// Open or crash-recover a [`Session`] from `backend` in opt-in salvage mode, skipping
    /// individual journal records that cannot be replayed while recording structured
    /// [`JournalRecoveryWarning`] entries in [`RecoveryReport::warnings`] and checkpointing the
    /// salvaged document state.
    pub fn open_with_best_effort_recovery<B: JournalBackend>(
        backend: B,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(Self, CrashRecoveryJournal<B>, RecoveryReport), EngineError> {
        Self::open_with_recovery_and_policy(backend, owner_id, ttl_ms, now_epoch_ms, ExternalPathPolicy::Unconstrained, true)
    }

    /// Open or crash-recover a [`Session`] from `backend` with an explicit [`ExternalPathPolicy`]
    /// installed *before* WAL replay begins (`AUD-13-01`).
    ///
    /// Regardless of `path_policy`, WAL replay strictly restricts recovered commands to in-memory
    /// document mutations and refuses any command declaring `READS_FILESYSTEM`, `WRITES_FILESYSTEM`,
    /// or `LAUNCHES_PROCESS`.
    pub fn open_with_recovery_and_policy<B: JournalBackend>(
        backend: B,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
        path_policy: ExternalPathPolicy,
        skip_unreplayable: bool,
    ) -> Result<(Self, CrashRecoveryJournal<B>, RecoveryReport), EngineError> {
        let (mut journal, mut report) = CrashRecoveryJournal::open_or_recover(backend, owner_id, ttl_ms, now_epoch_ms)?;
        let doc = match &report.snapshot {
            Some(bytes) => match curvebook_format::open_project_bytes(bytes) {
                Ok(mut doc) => {
                    for msg in normalize_loaded_document(&mut doc) {
                        report.warnings.push(JournalRecoveryWarning { line: 0, kind: String::from("normalized_legacy_analysis"), message: msg });
                    }
                    doc
                }
                Err(err) => {
                    let _ = journal.release_or_restore_stale_lease(report.recovered_from_stale_lock.as_ref());
                    return Err(err.into());
                }
            },
            None => ProjectDocument::default(),
        };
        let mut session = Self::from_document(doc).with_path_policy(path_policy);
        let skipped = match replay_recovered_commands(&mut session, &report, skip_unreplayable) {
            Ok(warnings) => warnings,
            Err(err) => {
                let _ = journal.release_or_restore_stale_lease(report.recovered_from_stale_lock.as_ref());
                return Err(err);
            }
        };
        if !skipped.is_empty() {
            report.warnings.extend(skipped);
            if let Err(err) = session.checkpoint_journal(&mut journal) {
                let _ = journal.release_or_restore_stale_lease(report.recovered_from_stale_lock.as_ref());
                return Err(err);
            }
        }
        Ok((session, journal, report))
    }

    /// Acquire a recovery journal lease on `backend` without loading a snapshot or replaying WAL
    /// commands (`AUD-13-01`). Useful when a host is only probing a lock or attaching an
    /// already-loaded document and intends to overwrite the journal with a fresh checkpoint.
    pub fn open_journal_lease_only<B: JournalBackend>(
        backend: B,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(CrashRecoveryJournal<B>, RecoveryReport), EngineError> {
        Ok(CrashRecoveryJournal::open_or_recover(backend, owner_id, ttl_ms, now_epoch_ms)?)
    }

    /// Native-only helper opening a [`Session`] backed by [`DirectoryJournalBackend`] in `dir`.
    pub fn open_dir_with_recovery(
        dir: impl AsRef<Path>,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(Self, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), EngineError> {
        let backend = DirectoryJournalBackend::open_dir(dir)?;
        Self::open_with_recovery(backend, owner_id, ttl_ms, now_epoch_ms)
    }

    /// Native-only opt-in helper opening a [`Session`] backed by [`DirectoryJournalBackend`] in
    /// `dir`, skipping unreplayable WAL records with [`RecoveryReport::warnings`] diagnostics.
    pub fn open_dir_with_best_effort_recovery(
        dir: impl AsRef<Path>,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(Self, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), EngineError> {
        let backend = DirectoryJournalBackend::open_dir(dir)?;
        Self::open_with_best_effort_recovery(backend, owner_id, ttl_ms, now_epoch_ms)
    }

    /// Native-only helper opening a [`Session`] backed by [`DirectoryJournalBackend`] in `dir`
    /// with an explicit [`ExternalPathPolicy`] applied before WAL replay (`AUD-13-01`).
    pub fn open_dir_with_recovery_and_policy(
        dir: impl AsRef<Path>,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
        path_policy: ExternalPathPolicy,
        skip_unreplayable: bool,
    ) -> Result<(Self, CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), EngineError> {
        let backend = DirectoryJournalBackend::open_dir(dir)?;
        Self::open_with_recovery_and_policy(backend, owner_id, ttl_ms, now_epoch_ms, path_policy, skip_unreplayable)
    }

    /// Native-only lease-only helper claiming [`DirectoryJournalBackend`] in `dir` without
    /// replaying any `ops.journal` commands (`AUD-13-01`).
    pub fn open_dir_journal_lease_only(
        dir: impl AsRef<Path>,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
    ) -> Result<(CrashRecoveryJournal<DirectoryJournalBackend>, RecoveryReport), EngineError> {
        let backend = DirectoryJournalBackend::open_dir(dir)?;
        Self::open_journal_lease_only(backend, owner_id, ttl_ms, now_epoch_ms)
    }

    /// Record a command invocation `{ command_id, params }` into the WAL `journal`, returning its sequence number.
    pub fn record_to_journal<B: JournalBackend>(
        &self,
        journal: &mut CrashRecoveryJournal<B>,
        command_id: &str,
        params: &serde_json::Value,
    ) -> Result<u64, EngineError> {
        let entry = json!({
            "command_id": command_id,
            "params": params,
        });
        Ok(journal.record_command(entry)?)
    }

    /// Whether replaying `command_id` from `{ command_id, params }` alone is unsafe across crash
    /// recovery (undo/redo depend on ephemeral stacks; wall-clock-defaulting checkpoint/exclusion
    /// commands mint non-deterministic timestamps when omitted; `READS_FILESYSTEM` commands depend on
    /// external files that may change or disappear before recovery) and must instead checkpoint an
    /// atomic document snapshot.
    #[must_use]
    pub fn command_requires_wal_checkpoint(command_id: &str) -> bool {
        cmd::registry()
            .get(command_id)
            .is_some_and(|spec| spec.effects.intersects(cmd::Effects::REQUIRES_WAL_CHECKPOINT.with(cmd::Effects::READS_FILESYSTEM)))
    }

    /// Materialize any generated non-deterministic inputs (such as fresh randomization or random
    /// row-sampling seeds) from `outcome.payload` into `params` before recording to `ops.journal`
    /// so crash-recovery WAL replay reproduces the exact same document state.
    #[must_use]
    pub fn materialize_journal_params(command_id: &str, params: &serde_json::Value, outcome: &CommandOutcome) -> serde_json::Value {
        let needs_seed = has_unresolved_random_seed(command_id, params);
        if !needs_seed {
            return params.clone();
        }
        let Some(seed) = outcome.payload.get("seed").and_then(Value::as_u64) else {
            return params.clone();
        };
        let mut materialized = params.clone();
        if let Some(obj) = materialized.as_object_mut() {
            obj.insert(String::from("seed"), json!(seed));
        }
        materialized
    }

    /// Record an already-executed command's effect to `journal` cleanly when `mutated` is true:
    /// checkpoints a full snapshot for undo/redo or external-file-reading commands, or appends a
    /// checksummed WAL record for deterministic mutations.
    pub fn record_outcome_to_journal<B: JournalBackend>(
        &self,
        journal: &mut CrashRecoveryJournal<B>,
        command_id: &str,
        params: &serde_json::Value,
        mutated: bool,
    ) -> Result<(), EngineError> {
        let _checkpointed = self.record_outcome_to_journal_inner(journal, command_id, params, mutated)?;
        Ok(())
    }

    fn record_outcome_to_journal_inner<B: JournalBackend>(
        &self,
        journal: &mut CrashRecoveryJournal<B>,
        command_id: &str,
        params: &serde_json::Value,
        mutated: bool,
    ) -> Result<bool, EngineError> {
        if !mutated {
            return Ok(false);
        }
        let can_wal_replay = if command_id == "edit.undo" {
            self.wal_undo_depth.load() > 0
        } else if command_id == "edit.redo" {
            self.wal_redo_depth.load() > 0
        } else if command_id == "table.excludeCellsWithReason" {
            params.get("timestamp_utc").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
        } else if has_unresolved_random_seed(command_id, params) {
            false
        } else {
            !Self::command_requires_wal_checkpoint(command_id)
        };
        if !can_wal_replay {
            self.checkpoint_journal(journal)?;
            return Ok(true);
        }
        let mut journal_params = params.clone();
        let _ = normalize_command_params_in_place(command_id, &mut journal_params);
        match journal.record_command(json!({
            "command_id": command_id,
            "params": journal_params,
        })) {
            Ok(_) => {
                if command_id == "edit.undo" {
                    self.wal_undo_depth.store(self.wal_undo_depth.load().saturating_sub(1));
                    self.wal_redo_depth.store(self.wal_redo_depth.load().saturating_add(1).min(self.redo_stack.len()));
                } else if command_id == "edit.redo" {
                    self.wal_redo_depth.store(self.wal_redo_depth.load().saturating_sub(1));
                    self.wal_undo_depth.store(self.wal_undo_depth.load().saturating_add(1).min(self.undo_stack.len()));
                } else {
                    self.wal_undo_depth.store(self.wal_undo_depth.load().saturating_add(1).min(self.undo_stack.len()));
                    self.wal_redo_depth.store(0);
                }
                Ok(false)
            }
            Err(FormatError::JournalLimitExceeded { .. }) => {
                self.checkpoint_journal(journal)?;
                Ok(true)
            }
            Err(err) => Err(err.into()),
        }
    }

    /// Clone this [`Session`] for isolated background execution without copying retained undo or
    /// redo history snapshots (`CB-1288`).
    ///
    /// The returned worker session starts with empty `undo_stack` and `redo_stack`, preserves
    /// document content, path/fingerprint, dirty flag, security policies, authorized external link
    /// paths, and recalculation caches, and records at most a single undo entry for a background
    /// mutation that can be committed back via [`Self::commit_worker_session_with_journal`].
    #[must_use]
    pub fn clone_without_history(&self) -> Self {
        Self {
            doc: self.doc.clone(),
            file_path: self.file_path.clone(),
            save_date: self.save_date.clone(),
            file_fingerprint: self.file_fingerprint.clone(),
            dirty: self.dirty,
            clean_undo_depth: (!self.dirty).then_some(0),
            path_policy: self.path_policy.clone(),
            authorized_external_link_paths: self.authorized_external_link_paths.clone(),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            session_id: self.session_id,
            mutation_epoch: self.mutation_epoch,
            history_epoch: self.history_epoch,
            clean_epoch: self.clean_epoch,
            baseline_verified: self.baseline_verified,
            cached_cell_text_bytes: self.cached_cell_text_bytes,
            record_undo: self.record_undo,
            pending_group_metadata: None,
            wal_undo_depth: CloneableAtomicUsize::new(self.wal_undo_depth.load()),
            wal_redo_depth: CloneableAtomicUsize::new(self.wal_redo_depth.load()),
            recalc_fingerprints: self.recalc_fingerprints.clone(),
            detached_history: true,
        }
    }

    /// Commit a completed worker [`Session`] back onto `self`, persisting to `journal` before
    /// mutating `self` so journal I/O failures leave `self` untouched (`R17.11`, `CB-1288`).
    ///
    /// When `worker` was constructed with [`Self::clone_without_history`], `self`'s existing
    /// `undo_stack` is preserved and any undo entry produced by the worker is appended.
    ///
    /// # Errors
    /// Returns [`EngineError`] if persisting the command outcome to `journal` fails.
    pub fn commit_worker_session_with_journal<B: JournalBackend>(
        &mut self,
        mut worker: Self,
        journal: Option<&mut CrashRecoveryJournal<B>>,
        command_id: &str,
        params: &serde_json::Value,
        mutated: bool,
    ) -> Result<(), EngineError> {
        if !worker.detached_history {
            if let Some(j) = journal {
                worker.record_outcome_to_journal(j, command_id, params, mutated)?;
            }
            *self = worker;
            return Ok(());
        }
        let has_journal = journal.is_some();
        let checkpointed = match journal {
            Some(j) => worker.record_outcome_to_journal_inner(j, command_id, params, mutated)?,
            None => false,
        };
        self.doc = worker.doc;
        // Detached-history workers only run background compute/analysis commands and never own
        // file-save metadata; preserve the live session's `file_path`, `file_fingerprint`, and
        // `clean_epoch` so a concurrent save while the worker ran is never clobbered (`CB-1369`).
        let saved_concurrently = self.clean_epoch != worker.clean_epoch;
        if mutated {
            self.dirty = true;
        }
        self.authorized_external_link_paths = worker.authorized_external_link_paths;
        self.baseline_verified = worker.baseline_verified;
        self.cached_cell_text_bytes = worker.cached_cell_text_bytes;
        self.mutation_epoch = worker.mutation_epoch;
        self.recalc_fingerprints = worker.recalc_fingerprints;
        if mutated {
            while let Some(mut entry) = worker.undo_stack.pop_front() {
                if saved_concurrently {
                    entry.sync_file_metadata(&self.file_path, &self.file_fingerprint);
                }
                self.push_undo_entry(entry);
            }
            self.redo_stack.clear();
            if has_journal {
                if checkpointed {
                    self.wal_undo_depth.store(0);
                    self.wal_redo_depth.store(0);
                } else {
                    self.wal_undo_depth.store(self.wal_undo_depth.load().saturating_add(1).min(self.undo_stack.len()));
                    self.wal_redo_depth.store(0);
                }
            }
        }
        Ok(())
    }

    /// Execute `command_id` transactionally and persist its effect to `journal` only when the
    /// command succeeds and mutates state (atomically checkpointing undo/redo and external-file
    /// readers, or appending deterministic commands to `ops.journal`).
    ///
    /// If persisting to `journal` fails, the in-memory document, undo/redo history, `file_path`,
    /// and `dirty` state are rolled back atomically.
    pub fn execute_and_record<B: JournalBackend>(
        &mut self,
        journal: &mut CrashRecoveryJournal<B>,
        command_id: &str,
        params: serde_json::Value,
    ) -> Result<CommandOutcome, EngineError> {
        let cancelled = AtomicBool::new(false);
        self.execute_with_caller_and_record(journal, command_id, params, Caller::Ui, &cancelled)
    }

    /// Execute `command_id` on behalf of `caller` and persist its effect to `journal` when it
    /// mutates state, rolling back all session mutations atomically if journaling fails.
    pub fn execute_with_caller_and_record<B: JournalBackend>(
        &mut self,
        journal: &mut CrashRecoveryJournal<B>,
        command_id: &str,
        params: serde_json::Value,
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<CommandOutcome, EngineError> {
        let mut journal_params = params.clone();
        let _ = normalize_command_params_in_place(command_id, &mut journal_params);
        self.execute_with_caller_and_hook(command_id, params, caller, cancelled, |session, outcome| {
            let effective_params = Self::materialize_journal_params(command_id, &journal_params, outcome);
            session.record_outcome_to_journal(journal, command_id, &effective_params, outcome.mutated)
        })
    }

    /// Execute a typed [`EngineCommand`] and persist its canonical wire form to `journal` when it
    /// mutates state, rolling back all session mutations atomically if journaling fails.
    pub fn execute_typed_and_record<B: JournalBackend>(
        &mut self,
        journal: &mut CrashRecoveryJournal<B>,
        command: EngineCommand,
    ) -> Result<CommandOutcome, EngineError> {
        let cancelled = AtomicBool::new(false);
        self.execute_typed_with_caller_and_record(journal, command, Caller::Ui, &cancelled)
    }

    /// Execute a typed [`EngineCommand`] on behalf of `caller` and persist its canonical wire form
    /// to `journal` when it mutates state, rolling back all session mutations atomically if
    /// journaling fails.
    pub fn execute_typed_with_caller_and_record<B: JournalBackend>(
        &mut self,
        journal: &mut CrashRecoveryJournal<B>,
        command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<CommandOutcome, EngineError> {
        let command_id = command.command_id();
        let journal_params = command.to_wire_json()?;
        self.execute_typed_with_caller_and_hook(command, caller, cancelled, |session, outcome| {
            let effective_params = Self::materialize_journal_params(command_id, &journal_params, outcome);
            session.record_outcome_to_journal(journal, command_id, &effective_params, outcome.mutated)
        })
    }

    /// Persist a full `.curvebook` snapshot of the current document into `journal` and prune replayed WAL entries.
    pub fn checkpoint_journal<B: JournalBackend>(&self, journal: &mut CrashRecoveryJournal<B>) -> Result<(), EngineError> {
        let snapshot_bytes = curvebook_format::save_recovery_snapshot_bytes(&self.doc)?;
        journal.checkpoint(&snapshot_bytes)?;
        self.wal_undo_depth.store(0);
        self.wal_redo_depth.store(0);
        Ok(())
    }

    /// Flush a clean final snapshot, remove the WAL log and lease lockfile, and return the underlying backend.
    pub fn close_journal_cleanly<B: JournalBackend>(&mut self, journal: CrashRecoveryJournal<B>) -> Result<B, EngineError> {
        let final_snapshot_bytes = curvebook_format::save_recovery_snapshot_bytes(&self.doc)?;
        let backend = journal.close_cleanly(&final_snapshot_bytes)?;
        self.wal_undo_depth.store(0);
        self.wal_redo_depth.store(0);
        self.dirty = false;
        self.clean_undo_depth = Some(self.undo_stack.len());
        Ok(backend)
    }

    /// Discard the active recovery journal cleanly without writing a final snapshot: verifies lease
    /// ownership, clears `ops.journal` and snapshot-covered sequence metadata, releases the lease,
    /// resets WAL depth counters, and returns the underlying backend (`CB-1964`).
    ///
    /// Callers using a directory backend that may already have a persisted `snapshot.curvebook`
    /// should use [`Self::discard_dir_journal_cleanly`] or remove any persisted snapshot before
    /// releasing the lease so discarded edits are never resurrected on next launch.
    pub fn discard_journal_cleanly<B: JournalBackend>(&mut self, journal: CrashRecoveryJournal<B>) -> Result<B, EngineError> {
        let owner_id = journal.lease().owner_id.clone();
        let mut backend = journal.abandon();
        verify_backend_lease_owner(&backend, &owner_id, "discard journal cleanly")?;
        backend.clear_journal()?;
        backend.clear_snapshot_covered_seq()?;
        backend.release_lease(&owner_id)?;
        self.wal_undo_depth.store(0);
        self.wal_redo_depth.store(0);
        self.dirty = false;
        self.clean_undo_depth = Some(self.undo_stack.len());
        Ok(backend)
    }

    /// Native-only helper discarding a directory-backed crash-recovery journal cleanly (`CB-1964`):
    /// verifies lease ownership, deletes any persisted `snapshot.curvebook` inside `dir`, clears
    /// `ops.journal` and covered-sequence metadata, and releases the lease without saving unsaved edits.
    pub fn discard_dir_journal_cleanly(
        &mut self,
        journal: CrashRecoveryJournal<DirectoryJournalBackend>,
        dir: &Path,
    ) -> Result<DirectoryJournalBackend, EngineError> {
        let owner_id = journal.lease().owner_id.clone();
        let mut backend = journal.abandon();
        verify_backend_lease_owner(&backend, &owner_id, "discard directory journal cleanly")?;
        let snapshot_path = dir.join(curvebook_format::recovery::SNAPSHOT_FILE_NAME);
        match std::fs::remove_file(&snapshot_path) {
            Ok(()) => {}
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {}
            Err(err) => {
                return Err(EngineError::with_code(
                    ErrorCode::IoError,
                    format!("failed to remove recovery snapshot `{}`: {err}", snapshot_path.display()),
                ));
            }
        }
        backend.clear_journal()?;
        backend.clear_snapshot_covered_seq()?;
        backend.release_lease(&owner_id)?;
        self.wal_undo_depth.store(0);
        self.wal_redo_depth.store(0);
        self.dirty = false;
        self.clean_undo_depth = Some(self.undo_stack.len());
        Ok(backend)
    }
}

fn is_random_sample_shorthand(raw: &str) -> bool {
    matches!(raw.trim().to_ascii_lowercase().as_str(), "random_sample" | "sample" | "transform.random_sample")
}

fn has_non_null_seed(obj: &serde_json::Map<String, Value>) -> bool {
    obj.get("seed").is_some_and(|v| !v.is_null())
}

fn has_unresolved_random_seed(command_id: &str, params: &Value) -> bool {
    let Some(obj) = params.as_object() else {
        return false;
    };
    match command_id {
        "table.randomizeGroups" | "table.randomSampleRows" => !has_non_null_seed(obj),
        "transform.run" | "analysis.run" | "analysis.add" | "analysis.updateParams" => {
            let is_shorthand = obj.get("kind").and_then(Value::as_str).is_some_and(is_random_sample_shorthand);
            if !is_shorthand {
                return false;
            }
            let nested_has_seed = obj.get("params").and_then(Value::as_object).is_some_and(has_non_null_seed);
            !has_non_null_seed(obj) && !nested_has_seed
        }
        _ => false,
    }
}

fn verify_backend_lease_owner<B: JournalBackend>(backend: &B, owner_id: &str, action: &str) -> Result<(), EngineError> {
    match backend.read_lease()? {
        Some(existing) if existing.owner_id == owner_id => Ok(()),
        Some(existing) => Err(EngineError::with_code(
            ErrorCode::Conflict,
            format!("cannot {action}: journal lock is owned by `{}` instead of `{owner_id}`", existing.owner_id),
        )),
        None => Err(EngineError::with_code(ErrorCode::Conflict, format!("cannot {action}: journal lock for `{owner_id}` is missing"))),
    }
}

fn attach_replay_failure_context(mut err: EngineError, seq: u64, replay_index: usize, command_id: &str) -> EngineError {
    if err.remediation.is_none() {
        err = err.with_remediation("Use Session::open_with_best_effort_recovery to skip unreplayable journal entries while preserving intact edits.");
    }
    let mut details_map = match err.details.take() {
        Some(Value::Object(map)) => map,
        Some(other) => {
            let mut map = serde_json::Map::new();
            map.insert(String::from("cause"), other);
            map
        }
        None => serde_json::Map::new(),
    };
    details_map.entry(String::from("seq")).or_insert_with(|| json!(seq));
    details_map.entry(String::from("replay_index")).or_insert_with(|| json!(replay_index));
    details_map.entry(String::from("command_id")).or_insert_with(|| json!(command_id));
    err.details = Some(Value::Object(details_map));
    err
}

fn replay_recovered_commands(
    session: &mut Session,
    report: &RecoveryReport,
    skip_unreplayable: bool,
) -> Result<Vec<JournalRecoveryWarning>, EngineError> {
    let mut skipped = Vec::new();
    for (idx, cmd) in report.recovered_commands.iter().enumerate() {
        let seq = report.recovered_seqs.get(idx).copied().unwrap_or(0);
        let Some(command_id) = cmd.get("command_id").or_else(|| cmd.get("id")).or_else(|| cmd.get("command")).and_then(serde_json::Value::as_str)
        else {
            if skip_unreplayable {
                skipped.push(JournalRecoveryWarning {
                    line: 0,
                    kind: String::from("skipped_unreplayable_command"),
                    message: format!("skipped recovered journal entry at seq {seq} (index {idx}): missing `command_id` string"),
                });
                continue;
            }
            return Err(EngineError::new("recovered journal entry missing `command_id` string")
                .with_details(json!({ "seq": seq, "replay_index": idx }))
                .with_remediation(
                    "Use Session::open_with_best_effort_recovery to skip unreplayable journal entries while preserving intact edits.",
                ));
        };
        let fs_effects = cmd::Effects::READS_FILESYSTEM.with(cmd::Effects::WRITES_FILESYSTEM).with(cmd::Effects::LAUNCHES_PROCESS);
        if let Some(spec) = cmd::registry().get(command_id)
            && spec.effects.intersects(fs_effects)
        {
            let err = EngineError::with_code(
                ErrorCode::PathEscape,
                format!("WAL replay refuses filesystem/process-accessing command `{command_id}`; only in-memory document mutations may be replayed"),
            );
            if skip_unreplayable {
                skipped.push(JournalRecoveryWarning {
                    line: 0,
                    kind: String::from("skipped_unreplayable_command"),
                    message: format!("skipped recovered journal command `{command_id}` at seq {seq} (index {idx}): {err}"),
                });
                continue;
            }
            return Err(attach_replay_failure_context(err, seq, idx, command_id));
        }
        let params = cmd.get("params").cloned().unwrap_or_else(|| json!({}));
        let cancel = AtomicBool::new(false);
        if let Err(err) = session.execute_with_caller(command_id, params, Caller::Replay, &cancel) {
            if skip_unreplayable {
                skipped.push(JournalRecoveryWarning {
                    line: 0,
                    kind: String::from("skipped_unreplayable_command"),
                    message: format!("skipped recovered journal command `{command_id}` at seq {seq} (index {idx}): {err}"),
                });
                continue;
            }
            return Err(attach_replay_failure_context(err, seq, idx, command_id));
        }
    }
    Ok(skipped)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::expect_used)]

    use std::path::PathBuf;

    use curvebook_doc::ErrorCode;
    use curvebook_format::recovery::{MemoryJournalBackend, SNAPSHOT_FILE_NAME};
    use serde_json::json;

    use crate::Session;

    #[test]
    fn discard_journal_cleanly_clears_wal_without_writing_snapshot() {
        let backend = MemoryJournalBackend::default();
        let (mut session, mut journal, _) = Session::open_with_recovery(backend, "win-1", 60_000, 1_000).unwrap();
        session
            .execute_and_record(
                &mut journal,
                "sheet.createData",
                json!({ "sheet_id": "d1", "title": "Draft", "kind": "column", "cols": 1, "rows": 2 }),
            )
            .unwrap();
        assert!(session.is_dirty());

        let backend = session.discard_journal_cleanly(journal).unwrap();
        assert!(!session.is_dirty());
        let (reopened, _j2, report) = Session::open_with_recovery(backend, "win-2", 60_000, 2_000).unwrap();
        assert!(report.snapshot.is_none());
        assert!(report.recovered_commands.is_empty());
        assert!(reopened.document().data_sheets.is_empty());
    }

    #[test]
    fn discard_dir_journal_cleanly_removes_snapshot_so_discarded_edits_never_return() {
        let dir: PathBuf = std::env::temp_dir().join(format!("cb_discard_dir_journal_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();

        let (mut session, mut journal, _) = Session::open_dir_with_recovery(&dir, "win-1", 60_000, 1_000).unwrap();
        session
            .execute_and_record(
                &mut journal,
                "sheet.createData",
                json!({ "sheet_id": "discarded", "title": "Unsaved", "kind": "column", "cols": 1, "rows": 2 }),
            )
            .unwrap();
        session.checkpoint_journal(&mut journal).unwrap();
        assert!(dir.join(SNAPSHOT_FILE_NAME).exists());

        let _backend = session.discard_dir_journal_cleanly(journal, &dir).unwrap();
        assert!(!dir.join(SNAPSHOT_FILE_NAME).exists(), "discarded snapshot must be removed");

        let (reopened, mut j2, report) = Session::open_dir_with_recovery(&dir, "win-2", 60_000, 2_000).unwrap();
        assert!(report.snapshot.is_none());
        assert!(report.recovered_commands.is_empty());
        assert!(reopened.document().data_sheets.is_empty());

        // Losing lease ownership causes discard to fail closed with Conflict.
        j2.release_lease().unwrap();
        let mut s2 = reopened;
        let err = s2.discard_dir_journal_cleanly(j2, &dir).unwrap_err();
        assert_eq!(err.code, ErrorCode::Conflict);

        let _ = std::fs::remove_dir_all(&dir);
    }
}
