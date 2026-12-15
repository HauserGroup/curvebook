//! Crash-recovery journal opening, WAL command recording, checkpointing, and replay.

use std::path::Path;
use std::sync::atomic::AtomicBool;

use curvebook_doc::{ErrorCode, ProjectDocument};
use curvebook_format::DirectoryJournalBackend;
use curvebook_format::recovery::{CrashRecoveryJournal, JournalBackend, JournalRecoveryWarning, RecoveryReport};
use curvebook_format::{FormatError, normalize_command_params_in_place};
use serde_json::{Value, json};

use crate::{Caller, CommandOutcome, EngineCommand, EngineError, ExternalPathPolicy, Session, cmd, normalize_loaded_document};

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
                    let _ = journal.release_lease();
                    return Err(err.into());
                }
            },
            None => ProjectDocument::default(),
        };
        let mut session = Self::from_document(doc).with_path_policy(path_policy);
        let skipped = match replay_recovered_commands(&mut session, &report, skip_unreplayable) {
            Ok(warnings) => warnings,
            Err(err) => {
                let _ = journal.release_lease();
                return Err(err);
            }
        };
        if !skipped.is_empty() {
            report.warnings.extend(skipped);
            if let Err(err) = session.checkpoint_journal(&mut journal) {
                let _ = journal.release_lease();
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
        if !mutated {
            return Ok(());
        }
        let can_wal_replay = if command_id == "edit.undo" {
            self.wal_undo_depth.load() > 0
        } else if command_id == "edit.redo" {
            self.wal_redo_depth.load() > 0
        } else if command_id == "table.excludeCellsWithReason" {
            params.get("timestamp_utc").and_then(Value::as_str).is_some_and(|s| !s.trim().is_empty())
        } else {
            !Self::command_requires_wal_checkpoint(command_id)
        };
        if !can_wal_replay {
            return self.checkpoint_journal(journal);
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
                Ok(())
            }
            Err(FormatError::JournalLimitExceeded { .. }) => self.checkpoint_journal(journal),
            Err(err) => Err(err.into()),
        }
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
            session.record_outcome_to_journal(journal, command_id, &journal_params, outcome.mutated)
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
            session.record_outcome_to_journal(journal, command_id, &journal_params, outcome.mutated)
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
        Ok(backend)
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
