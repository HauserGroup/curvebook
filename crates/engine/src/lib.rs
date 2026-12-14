//! Core session, undo/redo history, reactive `Data -> Analysis -> Graph -> Layout` recalculation
//! pipeline, command registry and panic recovery boundary for CurveBook.
//!
//! Layer L5 crate: shared identically by the desktop app, headless CLI and MCP
//! server. Nothing in or below this crate depends on a UI toolkit.
//! Governing spec: `docs/architecture.md`, `docs/implementation/data-tables-and-transforms.md` (§6), and `docs/development.md`.
#![forbid(unsafe_code)]
#![deny(clippy::indexing_slicing)]

pub mod cmd;
pub use cmd::graph_presets::{
    GRAPH_PRESETS, GraphPreset, GraphPresetErrorBars, GraphPresetGdo, GraphPresetOptions, HistogramPresetDefaults, apply_graph_preset,
    default_preset_for_kind, find_graph_preset, validate_graph_preset_options,
};
pub use cmd::{Caller, EngineCommand};
pub mod dag;
mod error;
pub use error::EngineError;
pub mod examples;
pub use examples::{EXAMPLE_PROJECTS, ExampleOpenMode, ExampleProjectId, ExampleProjectSpec, build_example_session, build_example_session_with_mode};
pub mod guard;
pub mod methods_report;
pub mod monte_carlo;
pub mod path_policy;
pub use path_policy::{ExternalPathPolicy, PATH_PARAM_KEYS, WriteGuardContext, WriteTargetKind, capture_project_fingerprint};
pub mod services;
pub use services::{BatchCommandStep, BatchStepFailure, UserEquationEntry, UserEquationLibrary, normalize_loaded_document};
mod undo;
pub use undo::{CommandOutcome, MAX_UNDO_CELL_BUDGET, MAX_UNDO_CHECKPOINT_BYTES_BUDGET, MAX_UNDO_ENTRIES};

use std::collections::{BTreeSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};

use curvebook_chart::ChartScene;
pub use curvebook_doc::{ErrorCategory, ErrorCode, RemediationKind};
use curvebook_doc::{MAX_SHEETS_PER_PROJECT, ProjectDocument, SheetId, TableArchetype, validate_title};
use curvebook_format::DirectoryJournalBackend;
use curvebook_format::recovery::{CrashRecoveryJournal, JournalBackend, JournalRecoveryWarning, RecoveryReport};
use curvebook_format::{FormatError, normalize_command_params_in_place};
use curvebook_platform::FileFingerprint;
use serde_json::{Value, json};
use undo::{SingleCellDelta, UndoEntry, document_allocated_cell_slots, document_checkpoint_bytes};

#[cfg(test)]
mod dispatch_tests {
    use super::*;
    use crate::cmd::params::empty_object_schema;
    use crate::cmd::{CommandGroup, CommandSpec, Ctx, Effects};

    #[test]
    fn execute_with_caller_handles_cancellation_conflict_readonly_and_rollback() {
        let mut session = Session::new();
        let cancelled = AtomicBool::new(true);
        let err =
            session.execute_with_caller("project.inspect", json!({}), Caller::Mcp, &cancelled).expect_err("pre-cancelled command must fail loudly");
        assert_eq!(err.code, ErrorCode::Cancelled);
        assert!(err.retryable);

        fn disabled(_session: &Session) -> bool {
            false
        }
        fn always_ok(_session: &Session) -> bool {
            true
        }
        fn noop_run(_ctx: &mut Ctx<'_>, _params: Value) -> Result<CommandOutcome, EngineError> {
            Ok(CommandOutcome {
                command_id: String::from("test.read"),
                mutated: false,
                message: String::from("ok"),
                payload: json!({}),
                warnings: Vec::new(),
            })
        }
        fn mutating_fail(ctx: &mut Ctx<'_>, _params: Value) -> Result<CommandOutcome, EngineError> {
            ctx.session.doc.title = String::from("Corrupted Title");
            ctx.session.dirty = true;
            Err(EngineError::with_code(ErrorCode::BadInput, "boom"))
        }

        let disabled_spec = CommandSpec {
            id: "test.disabled",
            label: "Disabled",
            menu_path: "",
            shortcut: "",
            summary: "Disabled command",
            beginner: "",
            group: CommandGroup::Project,
            effects: Effects::NONE,
            input_schema: empty_object_schema,
            enabled: disabled,
            run: noop_run,
        };
        let active = AtomicBool::new(false);
        let conflict =
            session.execute_synthetic_spec(&disabled_spec, json!({}), Caller::Cli, &active).expect_err("disabled spec should emit Conflict");
        assert_eq!(conflict.code, ErrorCode::Conflict);

        let ro_spec = CommandSpec { id: "test.read", enabled: always_ok, ..disabled_spec };
        let res = session.execute_synthetic_spec(&ro_spec, json!({}), Caller::Control, &active).expect("read-only spec executes cleanly");
        assert!(!res.mutated);
        assert_eq!(session.undo_depth(), 0);
        assert!(!session.is_dirty());

        let original_title = session.doc.title.clone();
        let fail_spec = CommandSpec { id: "test.fail", effects: Effects::MUTATES_DOCUMENT, run: mutating_fail, ..ro_spec };
        let rollback_err =
            session.execute_synthetic_spec(&fail_spec, json!({}), Caller::Replay, &active).expect_err("failing mutating command must fail");
        assert_eq!(rollback_err.code, ErrorCode::BadInput);
        assert_eq!(session.doc.title, original_title);
        assert!(!session.is_dirty());
        assert_eq!(session.undo_depth(), 0);
    }
}

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

#[derive(Debug)]
struct CloneableAtomicUsize(AtomicUsize);

impl CloneableAtomicUsize {
    const fn new(val: usize) -> Self {
        Self(AtomicUsize::new(val))
    }

    fn load(&self) -> usize {
        self.0.load(Ordering::Relaxed)
    }

    fn store(&self, val: usize) {
        self.0.store(val, Ordering::Relaxed);
    }
}

impl Clone for CloneableAtomicUsize {
    fn clone(&self) -> Self {
        Self::new(self.load())
    }
}

/// Stateful project session owning undo/redo history, dirty tracking, and guarded command execution.
#[derive(Debug, Clone)]
pub struct Session {
    doc: ProjectDocument,
    file_path: Option<PathBuf>,
    file_fingerprint: Option<FileFingerprint>,
    dirty: bool,
    path_policy: ExternalPathPolicy,
    authorized_external_link_paths: BTreeSet<PathBuf>,
    undo_stack: VecDeque<UndoEntry>,
    redo_stack: Vec<UndoEntry>,
    session_id: u64,
    mutation_epoch: u64,
    history_epoch: u64,
    clean_epoch: u64,
    baseline_verified: bool,
    cached_cell_text_bytes: Option<usize>,
    record_undo: bool,
    wal_undo_depth: CloneableAtomicUsize,
    wal_redo_depth: CloneableAtomicUsize,
}

impl PartialEq for Session {
    fn eq(&self, other: &Self) -> bool {
        self.doc == other.doc
            && self.file_path == other.file_path
            && self.dirty == other.dirty
            && self.path_policy == other.path_policy
            && self.authorized_external_link_paths == other.authorized_external_link_paths
            && self.undo_stack == other.undo_stack
            && self.redo_stack == other.redo_stack
    }
}

pub(crate) fn docs_equal_ignoring_selection(a: &ProjectDocument, b: &ProjectDocument) -> bool {
    let ProjectDocument {
        schema_version: sv_a,
        title: title_a,
        data_sheets: data_a,
        info_sheets: info_a,
        result_sheets: res_a,
        graph_sheets: graph_a,
        layout_sheets: layout_a,
        active_sheet_id: _,
        family_anchor_sheet_id: _,
        checkpoints: cp_a,
        image_assets: img_a,
        legacy_unverified_links: leg_a,
        figure_style: fs_a,
        axis_link_groups: alg_a,
    } = a;
    let ProjectDocument {
        schema_version: sv_b,
        title: title_b,
        data_sheets: data_b,
        info_sheets: info_b,
        result_sheets: res_b,
        graph_sheets: graph_b,
        layout_sheets: layout_b,
        active_sheet_id: _,
        family_anchor_sheet_id: _,
        checkpoints: cp_b,
        image_assets: img_b,
        legacy_unverified_links: leg_b,
        figure_style: fs_b,
        axis_link_groups: alg_b,
    } = b;
    sv_a == sv_b
        && title_a == title_b
        && data_a == data_b
        && info_a == info_b
        && res_a == res_b
        && graph_a == graph_b
        && layout_a == layout_b
        && cp_a == cp_b
        && img_a == img_b
        && leg_a == leg_b
        && fs_a == fs_b
        && alg_a == alg_b
}

/// Commands that only mutate graph/layout specs, sheet metadata, or project-level styling/title
/// and cannot introduce invalid data cells, non-finite cell values, or dependency cycles.
fn is_non_data_mutating_command(command_id: &str) -> bool {
    command_id.starts_with("graph.")
        || command_id.starts_with("layout.")
        || matches!(
            command_id,
            "sheet.rename"
                | "sheet.setTabColor"
                | "sheet.setFrozen"
                | "sheet.reorder"
                | "sheet.setActive"
                | "project.setTitle"
                | "project.setFigureStyle"
                | "project.setTheme"
        )
}

/// Scoped post-command validation for non-data-mutating commands on an already-verified baseline.
///
/// Validates project title, sheet counts and unique IDs, selection IDs, sheet titles, info/graph/
/// layout specs, figure style, axis link groups, and non-finite floats in graph/layout/style
/// metadata in O(sheets) without rescanning every data/result cell.
fn validate_non_data_mutation(doc: &ProjectDocument) -> Result<(), FormatError> {
    validate_title(&doc.title)?;
    let total_sheets = doc.total_sheet_count();
    if total_sheets > MAX_SHEETS_PER_PROJECT {
        return Err(curvebook_doc::DocError::TooManySheets { count: total_sheets, max: MAX_SHEETS_PER_PROJECT }.into());
    }
    let mut seen = BTreeSet::new();
    for id in doc
        .data_sheets
        .iter()
        .map(|s| &s.id)
        .chain(doc.info_sheets.iter().map(|s| &s.id))
        .chain(doc.result_sheets.iter().map(|s| &s.id))
        .chain(doc.graph_sheets.iter().map(|s| &s.id))
        .chain(doc.layout_sheets.iter().map(|s| &s.id))
    {
        id.validate_non_empty_bounded()?;
        if !seen.insert(id.as_str()) {
            return Err(curvebook_doc::DocError::DuplicateSheetId { sheet_id: id.clone() }.into());
        }
    }
    doc.validate_selection_ids()?;
    for ds in &doc.data_sheets {
        validate_title(&ds.title)?;
    }
    for res in &doc.result_sheets {
        validate_title(res.title())?;
    }
    for info in &doc.info_sheets {
        info.validate()?;
    }
    for graph in &doc.graph_sheets {
        if let Some(field) = graph.first_non_finite_float() {
            return Err(FormatError::NonFiniteFloat { location: format!("{}.{field}", graph.id) });
        }
        graph.validate()?;
    }
    for layout in &doc.layout_sheets {
        if let Some(field) = layout.first_non_finite_float() {
            return Err(FormatError::NonFiniteFloat { location: format!("{}.{field}", layout.id) });
        }
        layout.validate()?;
    }
    if let Some(style) = &doc.figure_style {
        if let Some(field) = style.first_non_finite_float() {
            return Err(FormatError::NonFiniteFloat { location: field.to_string() });
        }
        style.validate()?;
    }
    for group in &doc.axis_link_groups {
        if let Some((lo, hi)) = group.manual_limits
            && (!lo.is_finite() || !hi.is_finite())
        {
            return Err(FormatError::NonFiniteFloat { location: format!("axis_link_groups.{}.manual_limits", group.id) });
        }
    }
    doc.validate_axis_link_groups()?;
    Ok(())
}

/// Optional crash-recovery WAL journal hooks backed by `curvebook_format::recovery`.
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

fn invoke_typed_command(
    session: &mut Session,
    command: EngineCommand,
    caller: Caller,
    cancelled: &AtomicBool,
) -> Result<CommandOutcome, EngineError> {
    let command_id = command.command_id();
    guard::run_guarded(command_id, || {
        let mut ctx = cmd::Ctx { session, caller, cancelled };
        command.execute(&mut ctx)
    })
}

#[cfg(test)]
fn invoke_spec_run(
    session: &mut Session,
    spec: &cmd::CommandSpec,
    params: Value,
    caller: Caller,
    cancelled: &AtomicBool,
) -> Result<CommandOutcome, EngineError> {
    guard::run_guarded(spec.id, || {
        let mut ctx = cmd::Ctx { session, caller, cancelled };
        (spec.run)(&mut ctx, params)
    })
}

impl Default for Session {
    fn default() -> Self {
        Self::new()
    }
}

impl Session {
    /// Create a fresh empty project session.
    #[must_use]
    pub fn new() -> Self {
        Self::from_document(ProjectDocument::default())
    }

    /// Wrap an existing [`ProjectDocument`] in a clean session.
    #[must_use]
    pub fn from_document(mut document: ProjectDocument) -> Self {
        let _ = curvebook_format::sanitize_circular_hooks(&mut document);
        let empty_baseline = document.data_sheets.is_empty()
            && document.info_sheets.is_empty()
            && document.result_sheets.is_empty()
            && document.graph_sheets.is_empty()
            && document.layout_sheets.is_empty()
            && document.checkpoints.is_empty()
            && document.image_assets.is_empty();
        Self {
            doc: document,
            file_path: None,
            file_fingerprint: None,
            dirty: false,
            path_policy: ExternalPathPolicy::Unconstrained,
            authorized_external_link_paths: BTreeSet::new(),
            undo_stack: VecDeque::new(),
            redo_stack: Vec::new(),
            session_id: NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed),
            mutation_epoch: 0,
            history_epoch: 0,
            clean_epoch: 0,
            baseline_verified: empty_baseline,
            cached_cell_text_bytes: empty_baseline.then_some(0),
            record_undo: true,
            wal_undo_depth: CloneableAtomicUsize::new(0),
            wal_redo_depth: CloneableAtomicUsize::new(0),
        }
    }

    /// Create an empty session that skips undo snapshot cloning during one-shot or bulk construction.
    #[must_use]
    pub fn new_without_undo() -> Self {
        let mut session = Self::new();
        session.record_undo = false;
        session
    }

    /// Enable or disable undo snapshot recording on this session.
    ///
    /// One-shot headless workflows (such as CLI `run`/`batch`/`commands`) that never invoke undo
    /// can disable undo recording to avoid retaining undo snapshots.
    pub const fn set_record_undo(&mut self, enabled: bool) {
        self.record_undo = enabled;
    }

    /// Consume this session and return its owned [`ProjectDocument`] without cloning.
    #[must_use]
    pub fn into_document(self) -> ProjectDocument {
        self.doc
    }

    /// Active external filesystem path policy on this session.
    #[must_use]
    pub const fn path_policy(&self) -> &ExternalPathPolicy {
        &self.path_policy
    }

    /// Replace the active external filesystem path policy on this session.
    pub fn set_path_policy(&mut self, policy: ExternalPathPolicy) {
        self.path_policy = policy;
    }

    /// Fluent builder setting the active external filesystem path policy on this session.
    #[must_use]
    pub fn with_path_policy(mut self, policy: ExternalPathPolicy) -> Self {
        self.path_policy = policy;
        self
    }

    /// Authorize one exact canonical external delimited-file path for live-link refreshes in this
    /// in-memory session.
    ///
    /// Grants live strictly on [`Session`] (never persisted inside [`ProjectDocument`]) and are
    /// cleared whenever a new document is opened or created. Approving one path authorizes only
    /// that exact canonical path; symlinks resolving elsewhere or substituted paths remain inert.
    ///
    /// # Errors
    /// Returns [`EngineError`] if `path` violates the active [`ExternalPathPolicy`], is empty,
    /// contains NUL bytes, is non-UTF-8, or cannot be canonicalized on disk.
    pub fn authorize_external_link_path(&mut self, path: &Path) -> Result<PathBuf, EngineError> {
        let raw = path.to_str().ok_or_else(|| EngineError::with_code(ErrorCode::BadInput, "external link authorization path must be valid UTF-8"))?;
        let resolved = self.path_policy.resolve_target_path(raw, "external link")?;
        let canon = std::fs::canonicalize(&resolved).map_err(|err| {
            EngineError::with_code(ErrorCode::IoError, format!("failed canonicalizing authorized external link path `{raw}`: {err}"))
                .with_remediation("Verify the external file exists and is accessible before authorizing it.")
        })?;
        if let ExternalPathPolicy::Workdir(ref guard) = self.path_policy {
            let canon_str = canon.to_string_lossy();
            let _ = guard.resolve(&canon_str)?;
        }
        self.authorized_external_link_paths.insert(canon.clone());
        Ok(canon)
    }

    /// Borrow the set of canonical external-link file paths currently authorized in this session.
    #[must_use]
    pub fn authorized_external_link_paths(&self) -> &BTreeSet<PathBuf> {
        &self.authorized_external_link_paths
    }

    /// Revoke all in-memory external-link path authorization grants on this session.
    pub fn clear_authorized_external_link_paths(&mut self) {
        self.authorized_external_link_paths.clear();
    }

    /// Validate a host filesystem write destination against this session's [`ExternalPathPolicy`]
    /// before generating output bytes.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy/escape violation or
    /// [`ErrorCode::BadInput`] if `raw_path` is blank or contains NUL bytes.
    pub fn validate_host_write_path(&self, raw_path: &str) -> Result<String, EngineError> {
        let mut resolved = raw_path.to_owned();
        self.path_policy.enforce_path_string("path", &mut resolved)?;
        Ok(resolved)
    }

    /// Atomically write `bytes` to `raw_path`, enforcing this session's [`ExternalPathPolicy`]
    /// and write guard before touching the host filesystem.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::PathEscape`] on policy/escape violation,
    /// [`ErrorCode::BadInput`] if `raw_path` is blank, contains NUL bytes, or targets a protected
    /// native archive, [`ErrorCode::Conflict`] if the target is read-only, or
    /// [`ErrorCode::IoError`] on filesystem write failure.
    pub fn write_host_file_atomic(&self, raw_path: &str, bytes: &[u8]) -> Result<(), EngineError> {
        let _ = self.write_guarded_export(raw_path, bytes, "file")?;
        Ok(())
    }

    /// Borrow the recorded on-disk [`FileFingerprint`] for [`Self::file_path`], if captured.
    #[must_use]
    pub const fn file_fingerprint(&self) -> Option<&FileFingerprint> {
        self.file_fingerprint.as_ref()
    }

    /// Build a [`WriteGuardContext`] bound to this session's active `file_path` and fingerprint.
    #[must_use]
    pub fn write_guard_context(&self, allow_overwrite_conflict: bool) -> WriteGuardContext<'_> {
        WriteGuardContext {
            active_project_path: self.file_path.as_deref(),
            expected_fingerprint: self.file_fingerprint.as_ref(),
            allow_overwrite_conflict,
        }
    }

    /// Atomically write non-project export bytes through the shared write guard without modifying
    /// this session's active `file_path` or dirty state (`R30.1`, `CB-180`, `CB-181`).
    ///
    /// # Errors
    /// Returns [`EngineError`] on path-policy escape, cross-format overwrite refusal, read-only
    /// target refusal, or I/O failure.
    pub fn write_guarded_export(&self, raw_path: &str, bytes: &[u8], format_id: &'static str) -> Result<FileFingerprint, EngineError> {
        let guard = self.write_guard_context(false);
        self.path_policy.write_guarded_bytes(raw_path, bytes, WriteTargetKind::Export(format_id), &guard)
    }

    /// Atomically write `.cbtemplate` archive bytes through the shared write guard without
    /// modifying this session's active `file_path` or dirty state (`R30.1`, `CB-180`, `CB-181`).
    ///
    /// # Errors
    /// Returns [`EngineError`] on path-policy escape, cross-format overwrite refusal, newer-schema
    /// refusal, read-only target refusal, or I/O failure.
    pub fn write_guarded_template(&self, raw_path: &str, bytes: &[u8]) -> Result<FileFingerprint, EngineError> {
        let guard = self.write_guard_context(false);
        self.path_policy.write_guarded_bytes(raw_path, bytes, WriteTargetKind::TemplateArchive, &guard)
    }

    /// Execute an engine command explicitly on behalf of the GUI (`Caller::Ui`).
    ///
    /// # Errors
    /// Returns [`EngineError`] if the command fails validation, preconditions, or panics inside the guard boundary.
    pub fn execute_as_ui(&mut self, command_id: &str, params: serde_json::Value) -> Result<CommandOutcome, EngineError> {
        let cancelled = AtomicBool::new(false);
        self.execute_with_caller(command_id, params, Caller::Ui, &cancelled)
    }

    /// Borrow the active [`ProjectDocument`].
    #[must_use]
    pub fn document(&self) -> &ProjectDocument {
        &self.doc
    }

    /// Borrow the associated archive file path, if saved or opened from disk.
    #[must_use]
    pub fn file_path(&self) -> Option<&Path> {
        self.file_path.as_deref()
    }

    /// Associate or clear the archive file path and reset dirty tracking.
    ///
    /// When the session operates under [`ExternalPathPolicy::Workdir`], relative or non-canonical
    /// paths are canonicalized against the workdir guard so host callers cannot clobber a
    /// canonicalized `file_path` with a raw relative parameter (`AUD-13-23`).
    pub fn set_file_path(&mut self, path: Option<PathBuf>, mark_clean: bool) {
        self.set_file_path_with_fingerprint(path, None, mark_clean);
    }

    /// Associate or clear the archive file path, installing an already-captured `fingerprint`
    /// directly without performing a redundant disk read/hash pass (`R30.13`, `AUD-05`, `AUD-10`).
    ///
    /// When `path` is `Some` and `fingerprint` is `Some(fp)`, `fp` is installed directly without
    /// touching the filesystem. When `path` is `Some` and `fingerprint` is `None`, the fingerprint
    /// is captured from disk only if `mark_clean || path_changed`.
    pub fn set_file_path_with_fingerprint(&mut self, path: Option<PathBuf>, fingerprint: Option<FileFingerprint>, mark_clean: bool) {
        let normalized = match (&self.path_policy, path) {
            (ExternalPathPolicy::Workdir(guard), Some(raw)) => {
                if let Some(raw_str) = raw.to_str()
                    && let Ok(resolved) = guard.resolve(raw_str)
                {
                    Some(resolved)
                } else {
                    Some(raw)
                }
            }
            (_, other) => other,
        };
        let path_changed = self.file_path != normalized;
        self.file_path = normalized;
        match self.file_path.as_deref() {
            None => self.file_fingerprint = None,
            Some(_) if fingerprint.is_some() => {
                self.file_fingerprint = fingerprint;
            }
            Some(p) if mark_clean || path_changed => {
                let is_unpacked = curvebook_format::is_unpacked_project_dir(p) || crate::services::has_unpacked_dir_suffix(p);
                self.file_fingerprint = capture_project_fingerprint(p, is_unpacked);
            }
            Some(_) => {}
        }
        if mark_clean {
            self.dirty = false;
        }
    }

    pub(crate) fn mark_saved_clean_with_fingerprint(&mut self, path: PathBuf, fingerprint: Option<FileFingerprint>) {
        self.set_file_path_with_fingerprint(Some(path), fingerprint, true);
        self.clean_epoch = self.clean_epoch.wrapping_add(1);
    }

    /// Whether the project has unsaved edits since creation or the last clean save/load.
    #[must_use]
    pub const fn is_dirty(&self) -> bool {
        self.dirty
    }

    /// Current number of snapshots retained on the undo stack.
    #[must_use]
    pub fn undo_depth(&self) -> usize {
        self.undo_stack.len()
    }

    /// Current number of snapshots retained on the redo stack.
    #[must_use]
    pub fn redo_depth(&self) -> usize {
        self.redo_stack.len()
    }

    /// Total allocated data-table cell slots across all retained undo snapshots.
    #[must_use]
    pub fn undo_cell_slots(&self) -> usize {
        self.undo_stack.iter().fold(0usize, |acc, entry| acc.saturating_add(entry.cell_slots()))
    }

    fn undo_checkpoint_bytes(&self) -> usize {
        self.undo_stack.iter().fold(0usize, |acc, entry| acc.saturating_add(entry.checkpoint_bytes()))
    }

    fn push_undo_entry(&mut self, entry: UndoEntry) {
        self.undo_stack.push_back(entry);
        let mut total_cells = self.undo_cell_slots();
        let mut total_cp_bytes = self.undo_checkpoint_bytes();
        while self.undo_stack.len() > 1
            && (self.undo_stack.len() > MAX_UNDO_ENTRIES || total_cells > MAX_UNDO_CELL_BUDGET || total_cp_bytes > MAX_UNDO_CHECKPOINT_BYTES_BUDGET)
        {
            if let Some(evicted) = self.undo_stack.pop_front() {
                total_cells = total_cells.saturating_sub(evicted.cell_slots());
                total_cp_bytes = total_cp_bytes.saturating_sub(evicted.checkpoint_bytes());
            }
        }
    }

    fn push_undo_snapshot(&mut self, doc: ProjectDocument, file_path: Option<PathBuf>, file_fingerprint: Option<FileFingerprint>, cp_verified: bool) {
        self.push_undo_entry(UndoEntry::from_snapshot(doc, file_path, file_fingerprint, cp_verified));
    }

    /// Collapse a sequence of mutating operations executed after `baseline` into a single atomic
    /// undo step on `self`, returning `true` when the document content or history changed.
    ///
    /// Read-only sheet selection changes (`active_sheet_id` / `family_anchor_sheet_id`) do not
    /// push spurious undo entries, wipe `redo_stack`, or dirty the session; clean `project.save` /
    /// `project.open` transitions preserve `dirty == false`; and batches containing `edit.undo` /
    /// `edit.redo` retain their exact undo/redo stack state instead of inverting history.
    pub fn collapse_atomic_group(&mut self, mut baseline: Self) -> bool {
        let history_changed = self.history_epoch > baseline.history_epoch;
        let saved_or_opened_clean = self.clean_epoch > baseline.clean_epoch;

        if history_changed {
            return true;
        }

        let content_changed = if self.session_id == baseline.session_id && self.mutation_epoch == baseline.mutation_epoch {
            false
        } else if self.mutation_epoch > baseline.mutation_epoch && self.file_path != baseline.file_path {
            true
        } else {
            !docs_equal_ignoring_selection(&self.doc, &baseline.doc)
        };

        if content_changed {
            let pre_doc = std::mem::take(&mut baseline.doc);
            let pre_path = baseline.file_path.take();
            let pre_fp = baseline.file_fingerprint.take();
            self.undo_stack = baseline.undo_stack;
            if self.record_undo {
                self.push_undo_snapshot(pre_doc, pre_path, pre_fp, baseline.baseline_verified);
            }
            self.redo_stack.clear();
            if !saved_or_opened_clean {
                self.dirty = true;
            }
            true
        } else {
            self.undo_stack = baseline.undo_stack;
            self.redo_stack = baseline.redo_stack;
            self.baseline_verified = baseline.baseline_verified;
            if !saved_or_opened_clean {
                self.dirty = baseline.dirty;
            }
            false
        }
    }

    /// Execute a multi-step session operation `f` as a single atomic transaction: if `f` returns
    /// `Err`, the entire [`Session`] (document, undo/redo stacks, dirty state, path) rolls back
    /// cleanly; if `f` returns `Ok` and mutated the document, intermediate undo entries collapse into
    /// a single undo step.
    pub fn execute_atomic_group<T, E>(&mut self, f: impl FnOnce(&mut Self) -> Result<T, E>) -> Result<T, E> {
        let baseline = self.clone();
        let prev_record_undo = self.record_undo;
        self.record_undo = false;
        let result = f(self);
        self.record_undo = prev_record_undo;
        match result {
            Ok(val) => {
                let _ = self.collapse_atomic_group(baseline);
                Ok(val)
            }
            Err(err) => {
                *self = baseline;
                Err(err)
            }
        }
    }

    /// Execute an engine command with panic recovery and transactional undo recording.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the command identifier is unknown, parameters are invalid, or a
    /// guarded panic occurs; mutating commands roll back atomically on failure.
    pub fn execute(&mut self, command_id: &str, params: serde_json::Value) -> Result<CommandOutcome, EngineError> {
        let cancelled = AtomicBool::new(false);
        self.execute_with_caller(command_id, params, Caller::Ui, &cancelled)
    }

    /// Execute an engine command on behalf of `caller` with cooperative cancellation,
    /// declarative [`cmd::Registry`] lookup, panic recovery, and transactional undo recording.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::Cancelled`] if `cancelled` is set before dispatch,
    /// [`ErrorCode::Conflict`] if the registered command is disabled in this session,
    /// [`ErrorCode::NotFound`] if the command is unknown, [`ErrorCode::InternalPanic`] on caught
    /// unwinds, or domain errors; mutating commands roll back atomically on failure.
    pub fn execute_with_caller(
        &mut self,
        command_id: &str,
        params: Value,
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<CommandOutcome, EngineError> {
        self.execute_with_caller_and_hook(command_id, params, caller, cancelled, |_, _| Ok(()))
    }

    /// Execute a typed [`EngineCommand`] with panic recovery and transactional undo recording.
    ///
    /// # Errors
    /// Returns [`EngineError`] if the command is disabled, violates path policy, fails domain
    /// validation, or triggers a guarded panic; mutating commands roll back atomically on failure.
    pub fn execute_typed(&mut self, command: EngineCommand) -> Result<CommandOutcome, EngineError> {
        let cancelled = AtomicBool::new(false);
        self.execute_typed_with_caller(command, Caller::Ui, &cancelled)
    }

    /// Execute a typed [`EngineCommand`] on behalf of `caller` with cooperative cancellation,
    /// single-point typed [`ExternalPathPolicy`] enforcement, panic recovery, and transactional
    /// undo recording.
    ///
    /// # Errors
    /// Returns [`EngineError`] with [`ErrorCode::Cancelled`] if `cancelled` is set before dispatch,
    /// [`ErrorCode::Conflict`] if the registered command is disabled in this session,
    /// [`ErrorCode::PathEscape`] on path-policy violations, [`ErrorCode::InternalPanic`] on caught
    /// unwinds, or domain errors; mutating commands roll back atomically on failure.
    pub fn execute_typed_with_caller(
        &mut self,
        command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<CommandOutcome, EngineError> {
        self.execute_typed_with_caller_and_hook(command, caller, cancelled, |_, _| Ok(()))
    }

    fn execute_typed_with_caller_and_hook<F>(
        &mut self,
        command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        let command_id = command.command_id();
        if cancelled.load(Ordering::Relaxed) {
            return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled"))
                .with_retryable(true)
                .with_details(json!({ "command_id": command_id })));
        }
        let spec = command.spec();
        if !(spec.enabled)(self) {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("command `{}` is currently disabled", spec.id))
                .with_details(json!({ "command_id": spec.id })));
        }
        self.execute_typed_checked_with_hook(spec, command, caller, cancelled, after_commit)
    }

    fn execute_with_caller_and_hook<F>(
        &mut self,
        command_id: &str,
        params: Value,
        caller: Caller,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        if cancelled.load(Ordering::Relaxed) {
            return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{command_id}` cancelled"))
                .with_retryable(true)
                .with_details(json!({ "command_id": command_id })));
        }

        let spec = cmd::registry().get(command_id).ok_or_else(|| {
            EngineError::with_code(ErrorCode::NotFound, format!("unknown engine command `{command_id}`"))
                .with_remediation("Inspect the command registry to discover valid command IDs.")
                .with_details(json!({ "command_id": command_id }))
        })?;
        if !(spec.enabled)(self) {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("command `{}` is currently disabled", spec.id))
                .with_details(json!({ "command_id": spec.id })));
        }
        let command = EngineCommand::decode_wire(spec.id, params)?;
        self.execute_typed_checked_with_hook(spec, command, caller, cancelled, after_commit)
    }

    #[cfg(test)]
    fn execute_synthetic_spec(
        &mut self,
        spec: &cmd::CommandSpec,
        params: Value,
        caller: Caller,
        cancelled: &AtomicBool,
    ) -> Result<CommandOutcome, EngineError> {
        if !(spec.enabled)(self) {
            return Err(EngineError::with_code(ErrorCode::Conflict, format!("command `{}` is currently disabled", spec.id))
                .with_details(json!({ "command_id": spec.id })));
        }
        // Strictly for synthetic test-only CommandSpec fixtures not in cmd::registry().
        let before = self.doc.clone();
        let before_path = self.file_path.clone();
        let before_dirty = self.dirty;
        let before_authorized = self.authorized_external_link_paths.clone();
        match invoke_spec_run(self, spec, params, caller, cancelled) {
            Ok(res) => {
                self.cached_cell_text_bytes = None;
                Ok(res)
            }
            Err(err) => {
                self.doc = before;
                self.file_path = before_path;
                self.dirty = before_dirty;
                self.authorized_external_link_paths = before_authorized;
                Err(err)
            }
        }
    }

    fn execute_typed_checked_with_hook<F>(
        &mut self,
        spec: &cmd::CommandSpec,
        mut command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        if self.path_policy.is_constrained() && spec.effects.intersects(cmd::Effects::READS_FILESYSTEM.with(cmd::Effects::WRITES_FILESYSTEM)) {
            command.enforce_path_policy(&self.path_policy, &self.doc)?;
        }
        if matches!(command, EngineCommand::EditUndo(_) | EngineCommand::EditRedo(_)) {
            return self.execute_undo_redo_typed_with_hook(spec, command, caller, cancelled, after_commit);
        }

        let read_only = !spec.effects.contains(cmd::Effects::MUTATES_DOCUMENT)
            || (spec.effects.contains(cmd::Effects::SUPPORTS_PREVIEW_ONLY) && command.is_preview_only_request());
        if read_only {
            let before_active = self.doc.active_sheet_id.clone();
            let before_anchor = self.doc.family_anchor_sheet_id.clone();
            let before_path = self.file_path.clone();
            let before_dirty = self.dirty;
            let before_clean_epoch = self.clean_epoch;
            let res = invoke_typed_command(self, command, caller, cancelled)?;
            if let Err(hook_err) = after_commit(self, &res) {
                self.doc.active_sheet_id = before_active;
                self.doc.family_anchor_sheet_id = before_anchor;
                self.file_path = before_path;
                self.dirty = before_dirty;
                self.clean_epoch = before_clean_epoch;
                return Err(hook_err);
            }
            return Ok(res);
        }

        self.execute_mutating_typed_with_hook(spec, command, caller, cancelled, after_commit)
    }

    fn execute_undo_redo_typed_with_hook<F>(
        &mut self,
        spec: &cmd::CommandSpec,
        command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        let before_dirty = self.dirty;
        let before_history_epoch = self.history_epoch;
        let before_cp_verified = self.baseline_verified;
        let redo_may_evict = spec.id == "edit.redo"
            && !self.redo_stack.is_empty()
            && (self.undo_stack.len() >= MAX_UNDO_ENTRIES
                || self.undo_cell_slots().saturating_add(document_allocated_cell_slots(&self.doc)) > MAX_UNDO_CELL_BUDGET
                || self.undo_checkpoint_bytes().saturating_add(document_checkpoint_bytes(&self.doc)) > MAX_UNDO_CHECKPOINT_BYTES_BUDGET);
        let undo_backup = redo_may_evict.then(|| self.undo_stack.clone());

        let res = invoke_typed_command(self, command, caller, cancelled)?;
        if let Err(hook_err) = after_commit(self, &res) {
            if res.mutated {
                if spec.id == "edit.undo" {
                    if let Some(before_entry) = self.redo_stack.pop() {
                        let (restored, _) = before_entry.swap_into_document(
                            &mut self.doc,
                            &mut self.file_path,
                            &mut self.file_fingerprint,
                            self.baseline_verified,
                        )?;
                        self.undo_stack.push_back(restored);
                    }
                } else if let Some(prev_entry) = self.undo_stack.pop_back() {
                    let (restored, _) =
                        prev_entry.swap_into_document(&mut self.doc, &mut self.file_path, &mut self.file_fingerprint, self.baseline_verified)?;
                    self.redo_stack.push(restored);
                    if let Some(full_undo) = undo_backup {
                        self.undo_stack = full_undo;
                    }
                }
                self.dirty = before_dirty;
                self.history_epoch = before_history_epoch;
                self.baseline_verified = before_cp_verified;
                self.cached_cell_text_bytes = None;
            }
            return Err(hook_err);
        }
        Ok(res)
    }

    fn check_fast_cell_text_budget(&mut self, old_text_bytes: usize, new_text_bytes: usize) -> Result<Option<usize>, EngineError> {
        if new_text_bytes > old_text_bytes {
            let delta = new_text_bytes - old_text_bytes;
            let base = match self.cached_cell_text_bytes {
                Some(cached) => cached,
                None => {
                    let total = self.doc.total_cell_text_bytes().map_err(EngineError::from)?;
                    self.cached_cell_text_bytes = Some(total);
                    total
                }
            };
            let projected = base.saturating_add(delta);
            if projected > curvebook_doc::MAX_PROJECT_CELL_TEXT_BYTES {
                return Err(curvebook_doc::DocError::ProjectCellTextTooLarge {
                    total_bytes: projected,
                    max_bytes: curvebook_doc::MAX_PROJECT_CELL_TEXT_BYTES,
                }
                .into());
            }
            Ok(Some(projected))
        } else if old_text_bytes > new_text_bytes {
            let shrink = old_text_bytes - new_text_bytes;
            Ok(self.cached_cell_text_bytes.map(|cached| cached.saturating_sub(shrink)))
        } else {
            Ok(self.cached_cell_text_bytes)
        }
    }

    fn execute_fast_set_cell_with_hook<F>(
        &mut self,
        spec: &cmd::CommandSpec,
        fast: cmd::table::FastSetCellPrep,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        let before_cached_text_bytes = self.cached_cell_text_bytes;
        let next_cached_text_bytes = self.check_fast_cell_text_budget(fast.old_text_bytes, fast.new_text_bytes)?;
        let checkpoint_bytes = document_checkpoint_bytes(&self.doc);
        let before_dirty = self.dirty;
        let affected_result_indices = if fast.has_dependents {
            dag::affected_result_sheet_indices(&self.doc, std::slice::from_ref(&fast.sheet_id))?
        } else {
            Vec::new()
        };
        let prev_result_sheets: Option<Vec<(usize, curvebook_doc::ResultSheet)>> = if affected_result_indices.is_empty() {
            None
        } else {
            Some(
                affected_result_indices
                    .iter()
                    .filter_map(|&idx| self.doc.result_sheets.get(idx).map(|rs| (idx, rs.clone())))
                    .collect(),
            )
        };
        let ds = self
            .doc
            .data_sheet_mut(&fast.sheet_id)
            .ok_or_else(|| EngineError::with_code(ErrorCode::NotFound, format!("data sheet `{}` not found", fast.sheet_id)))?;
        let prev_cell = ds.archetype.data_cell(fast.coord).cloned().ok_or_else(|| {
            EngineError::with_code(
                ErrorCode::BadInput,
                format!("cell ({},{},{}) out of bounds", fast.coord.row, fast.coord.col, fast.coord.subcol),
            )
        })?;
        let prev_mv_role = match &ds.archetype {
            TableArchetype::MultipleVariables(mv) => mv.variables.get(fast.coord.col).map(|v| v.role),
            _ => None,
        };
        let prev_exclusion_notes =
            if !fast.cell.excluded && ds.exclusion_notes.iter().any(|entry| entry.coord == fast.coord) { Some(ds.exclusion_notes.clone()) } else { None };
        let prev_plate_well_origins =
            if prev_cell.value != fast.cell.value && ds.plate_well_origins.iter().any(|entry| entry.coord == fast.coord) {
                Some(ds.plate_well_origins.clone())
            } else {
                None
            };
        if let Err(err) = ds.set_cell(fast.coord, fast.cell) {
            return Err(err.into());
        }

        let restore_fast = |session: &mut Self,
                            sheet_id: &SheetId,
                            coord: curvebook_doc::CellCoord,
                            cell: curvebook_doc::Cell,
                            mv_role: Option<curvebook_doc::VariableRole>,
                            exclusion_notes: Option<Vec<curvebook_doc::CellExclusionNote>>,
                            plate_well_origins: Option<Vec<curvebook_doc::PlateCellOrigin>>,
                            saved_results: Option<Vec<(usize, curvebook_doc::ResultSheet)>>| {
            if let Some(ds_mut) = session.doc.data_sheet_mut(sheet_id) {
                if let Some(slot) = ds_mut.archetype.data_cell_mut(coord) {
                    *slot = cell;
                }
                if let TableArchetype::MultipleVariables(mv) = &mut ds_mut.archetype
                    && let Some(var) = mv.variables.get_mut(coord.col)
                    && let Some(prev_role) = mv_role
                {
                    var.role = prev_role;
                }
                if let Some(notes) = exclusion_notes {
                    ds_mut.exclusion_notes = notes;
                }
                if let Some(origins) = plate_well_origins {
                    ds_mut.plate_well_origins = origins;
                }
            }
            if let Some(results) = saved_results {
                for (idx, prev_rs) in results {
                    if let Some(slot) = session.doc.result_sheets.get_mut(idx) {
                        *slot = prev_rs;
                    }
                }
            }
            session.cached_cell_text_bytes = before_cached_text_bytes;
            session.dirty = before_dirty;
        };

        let outcome = if fast.has_dependents {
            match guard::run_guarded(spec.id, || {
                dag::recalculate_dirty_with_links_report(&mut self.doc, std::slice::from_ref(&fast.sheet_id), None, Some(cancelled), true)
            }) {
                Ok((report, refreshed_links)) => {
                    if cancelled.load(Ordering::Relaxed) {
                        restore_fast(
                            self,
                            &fast.sheet_id,
                            fast.coord,
                            prev_cell,
                            prev_mv_role,
                            prev_exclusion_notes,
                            prev_plate_well_origins,
                            prev_result_sheets,
                        );
                        return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{}` cancelled", spec.id))
                            .with_retryable(true)
                            .with_details(json!({ "command_id": spec.id })));
                    }
                    let mut rs_val_err: Option<EngineError> = None;
                    for &idx in &affected_result_indices {
                        if let Some(rs) = self.doc.result_sheets.get(idx) {
                            if let Err(err) = rs.validate() {
                                rs_val_err = Some(err.into());
                                break;
                            }
                            if let Some(data) = &rs.analyzable_data
                                && let Err(err) = data.validate()
                            {
                                rs_val_err = Some(err.into());
                                break;
                            }
                        }
                    }
                    if let Some(err) = rs_val_err {
                        restore_fast(
                            self,
                            &fast.sheet_id,
                            fast.coord,
                            prev_cell,
                            prev_mv_role,
                            prev_exclusion_notes,
                            prev_plate_well_origins,
                            prev_result_sheets,
                        );
                        return Err(err);
                    }
                    cmd::table::fast_set_cell_outcome_with_recalc(&self.doc, &fast.sheet_id, fast.coord, report, refreshed_links)
                }
                Err(err) => {
                    restore_fast(
                        self,
                        &fast.sheet_id,
                        fast.coord,
                        prev_cell,
                        prev_mv_role,
                        prev_exclusion_notes,
                        prev_plate_well_origins,
                        prev_result_sheets,
                    );
                    return Err(err);
                }
            }
        } else {
            cmd::table::fast_set_cell_outcome(&fast.sheet_id, fast.coord)
        };
        self.cached_cell_text_bytes = if fast.has_dependents { None } else { next_cached_text_bytes };
        self.dirty = true;
        if let Err(hook_err) = after_commit(self, &outcome) {
            restore_fast(
                self,
                &fast.sheet_id,
                fast.coord,
                prev_cell,
                prev_mv_role,
                prev_exclusion_notes,
                prev_plate_well_origins,
                prev_result_sheets,
            );
            return Err(hook_err);
        }
        if self.record_undo {
            let delta = SingleCellDelta {
                sheet_id: fast.sheet_id,
                coord: fast.coord,
                cell: prev_cell,
                mv_role: prev_mv_role,
                exclusion_notes: prev_exclusion_notes,
                plate_well_origins: prev_plate_well_origins,
                result_sheets: prev_result_sheets,
            };
            self.push_undo_entry(UndoEntry::from_cell_delta(
                delta,
                self.file_path.clone(),
                self.file_fingerprint.clone(),
                checkpoint_bytes,
                true,
            ));
        }
        self.redo_stack.clear();
        self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
        Ok(outcome)
    }

    fn execute_mutating_typed_with_hook<F>(
        &mut self,
        spec: &cmd::CommandSpec,
        command: EngineCommand,
        caller: Caller,
        cancelled: &AtomicBool,
        after_commit: F,
    ) -> Result<CommandOutcome, EngineError>
    where
        F: FnOnce(&Self, &CommandOutcome) -> Result<(), EngineError>,
    {
        if let EngineCommand::TableSetCell(ref set_cell_params) = command
            && self.baseline_verified
            && let Some(fast) = guard::run_guarded(spec.id, || cmd::table::prepare_fast_set_cell_typed(&self.doc, set_cell_params))?
        {
            return self.execute_fast_set_cell_with_hook(spec, fast, cancelled, after_commit);
        }

        let opens_project_path = matches!(&command, EngineCommand::ProjectOpen(p) if p.path.as_deref().is_some_and(|s| !s.trim().is_empty()));
        let clears_file_path_on_mutate =
            matches!(&command, EngineCommand::FileNew(_) | EngineCommand::ProjectNew(_) | EngineCommand::ProjectInstantiateTemplate(_))
                || matches!(&command, EngineCommand::TableImportPrism(p) if !p.merge.unwrap_or(false))
                || matches!(&command, EngineCommand::TableImportPzfx(p) if !p.merge.unwrap_or(false))
                || matches!(&command, EngineCommand::TableImportXlsx(p) if !p.merge.unwrap_or(false))
                || (matches!(&command, EngineCommand::ProjectOpen(_)) && !opens_project_path);
        let may_modify_checkpoints = !self.baseline_verified || spec.effects.contains(cmd::Effects::MODIFIES_CHECKPOINTS);
        let omit_checkpoints = !spec.effects.contains(cmd::Effects::MODIFIES_CHECKPOINTS);
        let omit_image_assets = !spec.effects.contains(cmd::Effects::MODIFIES_IMAGE_ASSETS);
        let before_cp_verified = self.baseline_verified;
        let before_cp_len = self.doc.checkpoints.len();
        let before_assets_len = self.doc.image_assets.len();
        let taken_checkpoints = (self.record_undo && omit_checkpoints).then(|| std::mem::take(&mut self.doc.checkpoints));
        let taken_image_assets = (self.record_undo && omit_image_assets).then(|| std::mem::take(&mut self.doc.image_assets));
        let before = self.record_undo.then(|| self.doc.clone());
        if let Some(cps) = taken_checkpoints {
            self.doc.checkpoints = cps;
        }
        if let Some(assets) = taken_image_assets {
            self.doc.image_assets = assets;
        }
        let before_path = self.file_path.clone();
        let before_fingerprint = self.file_fingerprint.clone();
        let before_dirty = self.dirty;
        let before_authorized = self.authorized_external_link_paths.clone();
        let before_cached_text_bytes = self.cached_cell_text_bytes;
        let restore_before =
            |session: &mut Self, before_doc: Option<ProjectDocument>, path: Option<PathBuf>, fingerprint: Option<FileFingerprint>| {
                if let Some(mut before_doc) = before_doc {
                    if omit_checkpoints {
                        before_doc.checkpoints = std::mem::take(&mut session.doc.checkpoints);
                    }
                    if omit_image_assets {
                        before_doc.image_assets = std::mem::take(&mut session.doc.image_assets);
                    }
                    session.doc = before_doc;
                }
                session.file_path = path;
                session.file_fingerprint = fingerprint;
                session.dirty = before_dirty;
                session.authorized_external_link_paths = before_authorized;
                session.cached_cell_text_bytes = before_cached_text_bytes;
            };
        let outcome = invoke_typed_command(self, command, caller, cancelled);

        match outcome {
            Ok(res) => {
                if cancelled.load(Ordering::Relaxed) {
                    restore_before(self, before, before_path, before_fingerprint);
                    return Err(EngineError::with_code(ErrorCode::Cancelled, format!("command `{}` cancelled", spec.id))
                        .with_retryable(true)
                        .with_details(json!({ "command_id": spec.id })));
                }
                if res.mutated {
                    let cp_len_changed = self.doc.checkpoints.len() != before_cp_len;
                    let assets_len_changed = self.doc.image_assets.len() != before_assets_len;
                    let validate_checkpoints = may_modify_checkpoints || cp_len_changed;
                    let validate_image_assets = !self.baseline_verified || !omit_image_assets || assets_len_changed;
                    let val_res = if self.baseline_verified
                        && !validate_checkpoints
                        && !validate_image_assets
                        && is_non_data_mutating_command(spec.id)
                    {
                        validate_non_data_mutation(&self.doc)
                    } else {
                        curvebook_format::validate_project_document_with_flags(&self.doc, validate_checkpoints, validate_image_assets)
                    };
                    if let Err(err) = val_res {
                        restore_before(self, before, before_path, before_fingerprint);
                        return Err(err.into());
                    }
                    if clears_file_path_on_mutate {
                        self.file_path = None;
                        self.file_fingerprint = None;
                    }
                    if clears_file_path_on_mutate || opens_project_path {
                        self.authorized_external_link_paths.clear();
                    }
                    self.dirty = !opens_project_path;
                    if let Err(hook_err) = after_commit(self, &res) {
                        restore_before(self, before, before_path, before_fingerprint);
                        return Err(hook_err);
                    }
                    self.baseline_verified = true;
                    self.cached_cell_text_bytes = None;
                    let before_snapshot_verified = before_cp_verified && !may_modify_checkpoints && !cp_len_changed;
                    if let Some(before) = before {
                        self.push_undo_entry(UndoEntry::from_snapshot_with_omitted(
                            before,
                            before_path,
                            before_fingerprint,
                            before_snapshot_verified,
                            omit_checkpoints,
                            omit_image_assets,
                        ));
                    }
                    self.redo_stack.clear();
                    self.mutation_epoch = self.mutation_epoch.wrapping_add(1);
                    if opens_project_path {
                        self.clean_epoch = self.clean_epoch.wrapping_add(1);
                    }
                } else if let Err(hook_err) = after_commit(self, &res) {
                    restore_before(self, before, before_path, before_fingerprint);
                    return Err(hook_err);
                }
                Ok(res)
            }
            Err(err) => {
                restore_before(self, before, before_path, before_fingerprint);
                Err(err)
            }
        }
    }

    /// Restore the previous document snapshot onto the active document (along with its paired file path).
    pub fn undo(&mut self) -> Result<bool, EngineError> {
        let Some(prev) = self.undo_stack.pop_back() else {
            return Ok(false);
        };
        let (redo_entry, restored_verified) =
            prev.swap_into_document(&mut self.doc, &mut self.file_path, &mut self.file_fingerprint, self.baseline_verified)?;
        self.redo_stack.push(redo_entry);
        self.baseline_verified = restored_verified;
        self.cached_cell_text_bytes = None;
        self.dirty = true;
        self.history_epoch = self.history_epoch.wrapping_add(1);
        Ok(true)
    }

    /// Re-apply the most recently undone document snapshot (along with its paired file path).
    pub fn redo(&mut self) -> Result<bool, EngineError> {
        let Some(next) = self.redo_stack.pop() else {
            return Ok(false);
        };
        let (undo_entry, restored_verified) =
            next.swap_into_document(&mut self.doc, &mut self.file_path, &mut self.file_fingerprint, self.baseline_verified)?;
        self.push_undo_entry(undo_entry);
        self.baseline_verified = restored_verified;
        self.cached_cell_text_bytes = None;
        self.dirty = true;
        self.history_epoch = self.history_epoch.wrapping_add(1);
        Ok(true)
    }

    /// Re-evaluate all upstream-to-downstream dependencies in topological order, returning the full report.
    pub fn recalculate_all_with_report(&mut self) -> Result<dag::RecalcReport, EngineError> {
        self.recalculate_all_with_report_cancellable(None)
    }

    /// [`Self::recalculate_all_with_report`] that stops with [`ErrorCode::Cancelled`] once `cancelled` is set,
    /// leaving the document untouched (`CB-1117`).
    pub fn recalculate_all_with_report_cancellable(&mut self, cancelled: Option<&AtomicBool>) -> Result<dag::RecalcReport, EngineError> {
        let report = guard::run_guarded("project.recalculate", || {
            let (report, _) = dag::recalculate_project_sanitized_with_report_cancellable(&mut self.doc, cancelled)?;
            Ok(report)
        })?;
        self.cached_cell_text_bytes = None;
        Ok(report)
    }

    /// Re-evaluate all upstream-to-downstream dependencies in topological order.
    pub fn recalculate_all(&mut self) -> Result<(), EngineError> {
        let _ = self.recalculate_all_with_report()?;
        Ok(())
    }

    /// Return structured failure details for any result sheets currently in [`curvebook_doc::ResultStatus::Failed`].
    #[must_use]
    pub fn failed_result_sheets(&self) -> Vec<dag::FailedResultSheet> {
        dag::collect_failed_result_sheets(&self.doc)
    }

    /// Compile a graph or layout sheet into a resolution-independent [`ChartScene`].
    pub fn render_sheet_scene(&self, sheet_id: &SheetId) -> Result<ChartScene, EngineError> {
        guard::run_guarded("session.render_sheet_scene", || cmd::helpers::compile_sheet_scene(&self.doc, sheet_id))
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicBool;

    use curvebook_doc::{ErrorCode, SheetId};
    use serde_json::json;

    use super::{Caller, EngineError, Session, cmd};

    #[test]
    fn engine_error_formats_message() {
        let err = EngineError::new("table not found");
        assert_eq!(err.to_string(), "table not found");
    }

    #[test]
    fn session_execute_undo_redo_and_render_smoke() {
        assert!(cmd::registry().get("sheet.createData").is_some());

        let mut session = Session::new();
        assert!(!session.is_dirty());

        let outcome =
            session.execute("sheet.createData", json!({ "sheet_id": "data-1", "title": "Dose", "graph_sheet_id": "graph-1" })).expect("create data");
        assert!(outcome.mutated);
        assert!(session.is_dirty());
        assert!(session.document().data_sheet(&SheetId::new("data-1")).is_some());

        session.execute("table.setCell", json!({ "sheet_id": "data-1", "row": 0, "col": 0, "value": 42.5 })).expect("set cell");
        let scene = session.render_sheet_scene(&SheetId::new("graph-1")).expect("render scene");
        assert!(scene.width_pt > 0.0);

        assert!(session.undo().expect("undo cell"));
        assert!(session.redo().expect("redo cell"));
        session.recalculate_all().expect("recalculate");
    }

    #[test]
    fn host_write_helpers_enforce_reject_external_and_workdir_containment() {
        use std::path::Path;

        use crate::ExternalPathPolicy;

        let reject = Session::new().with_path_policy(ExternalPathPolicy::RejectExternal);
        let err = reject.validate_host_write_path("/tmp/nope.png").expect_err("RejectExternal must reject validation");
        assert_eq!(err.code, ErrorCode::PathEscape);
        let write_err = reject.write_host_file_atomic("/tmp/nope.png", b"data").expect_err("RejectExternal must reject write");
        assert_eq!(write_err.code, ErrorCode::PathEscape);

        let wd = std::env::temp_dir().join(format!("cb-engine-host-write-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&wd);
        std::fs::create_dir_all(&wd).expect("create temp workdir");
        let guard = curvebook_platform::WorkdirGuard::new(&wd).expect("guard");
        let confined = Session::new().with_path_policy(ExternalPathPolicy::from_guard(guard));

        let esc = confined.validate_host_write_path("../outside.pdf").expect_err("traversal must fail");
        assert_eq!(esc.code, ErrorCode::PathEscape);

        let valid = confined.validate_host_write_path("nested/out.png").expect("valid inside workdir");
        assert!(Path::new(&valid).starts_with(wd.canonicalize().expect("canon wd")));
        confined.write_host_file_atomic("nested/out.png", b"png-bytes").expect("atomic write inside workdir");
        assert_eq!(std::fs::read(wd.join("nested/out.png")).expect("read written file"), b"png-bytes");

        let _ = std::fs::remove_dir_all(&wd);
    }

    #[test]
    fn fast_set_cell_delta_preserves_mv_role_exclusion_notes_and_rollback() {
        use curvebook_doc::{
            Cell, CellCoord, CellExclusionNote, CellValue, DataSheet, MultipleVariablesTable, PlateCellOrigin, ProjectDocument, TableArchetype,
            VariableRole,
        };

        let mut mv = MultipleVariablesTable::new(1, 3).expect("mv table");
        if let Some(var) = mv.variables.get_mut(0) {
            var.role = VariableRole::Continuous;
            var.role_inferred = true;
            if let Some(slot) = var.cells.get_mut(0) {
                *slot = Cell::excluded_number(10.0);
            }
            if let Some(slot) = var.cells.get_mut(1) {
                *slot = Cell::number(20.0);
            }
            if let Some(slot) = var.cells.get_mut(2) {
                *slot = Cell::number(30.0);
            }
        }
        let mut ds = DataSheet::new(SheetId::from("mv-1"), "MV", TableArchetype::MultipleVariables(mv)).expect("mv sheet");
        ds.exclusion_notes.push(CellExclusionNote {
            coord: CellCoord::new(0, 0, 0),
            reason_tag: String::from("outlier"),
            note: String::from("pipetting outlier"),
            timestamp_utc: String::from("unix:1"),
        });
        ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(0, 0, 0), well: String::from("A01") });
        ds.plate_well_origins.push(PlateCellOrigin { coord: CellCoord::new(2, 0, 0), well: String::from("G12") });
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add mv");
        let mut session = Session::from_document(doc);

        // First mutation validates document cleanly and primes `baseline_verified`.
        session.execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 1, "col": 0, "value": 25.0 })).expect("first edit");

        // Second mutation uses O(1) cell delta fast path: replaces excluded cell with text, updating MV role, exclusion notes, and plate origin.
        session
            .execute("table.setCell", json!({ "sheet_id": "mv-1", "row": 0, "col": 0, "value": "Control", "excluded": false }))
            .expect("fast text edit");

        let ds_after = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1");
        assert!(ds_after.exclusion_notes.is_empty(), "clearing excluded flag must clear exclusion note");
        assert_eq!(ds_after.plate_well_origin(CellCoord::new(0, 0, 0)), None, "overwriting cell value must clear plate well origin");
        assert_eq!(ds_after.plate_well_origin(CellCoord::new(2, 0, 0)), Some("G12"), "unrelated plate well origin must remain intact");
        let mv_after = match &ds_after.archetype {
            TableArchetype::MultipleVariables(t) => t,
            other => panic!("unexpected archetype: {other:?}"),
        };
        assert_eq!(mv_after.variables.first().map(|v| v.role), Some(VariableRole::Categorical));

        // Failing post-commit hook on fast path must roll back cell, MV role, notes, plate origin, and dirty state.
        let snapshot_before_fail = session.clone();
        let cancel = AtomicBool::new(false);
        let _err = session
            .execute_with_caller_and_hook(
                "table.setCell",
                json!({ "sheet_id": "mv-1", "row": 2, "col": 0, "value": 99.0 }),
                Caller::Ui,
                &cancel,
                |_, _| Err(EngineError::new("forced commit failure")),
            )
            .expect_err("forced hook error");
        assert_eq!(session, snapshot_before_fail);
        assert_eq!(
            session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1").plate_well_origin(CellCoord::new(2, 0, 0)),
            Some("G12"),
            "failed commit hook must restore plate_well_origins"
        );

        // Undo and redo must faithfully restore excluded value, exclusion note, plate well origin, and inferred Continuous role.
        assert!(session.undo().expect("undo text edit"));
        let ds_undone = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1 undone");
        assert_eq!(ds_undone.exclusion_notes.len(), 1);
        assert_eq!(ds_undone.plate_well_origin(CellCoord::new(0, 0, 0)), Some("A01"), "undo must restore cleared plate well origin");
        assert_eq!(ds_undone.cell(CellCoord::new(0, 0, 0)), Some(&Cell::excluded_number(10.0)));
        if let TableArchetype::MultipleVariables(t) = &ds_undone.archetype {
            assert_eq!(t.variables.first().map(|v| v.role), Some(VariableRole::Continuous));
        }

        assert!(session.redo().expect("redo text edit"));
        let ds_redone = session.document().data_sheet(&SheetId::from("mv-1")).expect("mv-1 redone");
        assert!(ds_redone.exclusion_notes.is_empty());
        assert_eq!(ds_redone.plate_well_origin(CellCoord::new(0, 0, 0)), None, "redo must re-clear plate well origin");
        assert_eq!(ds_redone.cell(CellCoord::new(0, 0, 0)), Some(&Cell { value: CellValue::Text(String::from("Control")), excluded: false }));
    }

    #[test]
    fn fast_set_cell_delta_charges_single_cell_slot_budget_and_cached_decode_validates_consistently() {
        use crate::EngineCommand;
        use curvebook_doc::{ColumnDesignHint, ColumnTable, DataSheet, ProjectDocument, TableArchetype};

        let col = ColumnTable::new(ColumnDesignHint::default(), 10, 200).expect("column table");
        let ds = DataSheet::new(SheetId::from("col-budget"), "Budget", TableArchetype::Column(col)).expect("col sheet");
        let mut doc = ProjectDocument::default();
        doc.add_data_sheet(ds).expect("add col");
        let mut session = Session::from_document(doc);

        // First edit primes `baseline_verified` with a full Snapshot entry (2000 cell slots).
        session.execute("table.setCell", json!({ "sheet_id": "col-budget", "row": 0, "col": 0, "value": 1.0 })).expect("first edit");
        assert_eq!(session.undo_stack.len(), 1);
        assert!(session.undo_stack[0].cell_slots() >= 2000);

        // Subsequent single-cell edits use `SingleCellDelta` and charge `cell_slots == 1`.
        for row in 1..6 {
            session.execute("table.setCell", json!({ "sheet_id": "col-budget", "row": row, "col": 0, "value": row as f64 })).expect("delta edit");
        }
        assert_eq!(session.undo_stack.len(), 6);
        for entry in session.undo_stack.iter().skip(1) {
            assert_eq!(entry.cell_slots(), 1, "SingleCellDelta must charge 1 cell slot, not full document size");
        }

        // Cached schema decoding must consistently accept valid payloads and reject invalid payloads across calls.
        let valid1 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "row": 0, "col": 0, "value": 42.0 }));
        let valid2 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "row": 1, "col": 0, "value": 43.0 }));
        assert!(valid1.is_ok() && valid2.is_ok());
        let invalid1 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "unknown_field": true }));
        let invalid2 = EngineCommand::decode_wire("table.setCell", json!({ "sheet_id": "col-budget", "unknown_field": true }));
        assert_eq!(invalid1.expect_err("invalid1").code, ErrorCode::BadInput);
        assert_eq!(invalid2.expect_err("invalid2").code, ErrorCode::BadInput);
    }
}
