//! Unpacked `.curvebook.d/` directory read/write, capability-anchored symlink containment,
//! transactional staging, rollback, and crash recovery.

mod plan;
mod tx;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::Path;

use curvebook_doc::ProjectDocument;
use curvebook_platform::{AtomicWriteGuard, ConfinedDir, ConfinedPermissions, FileFingerprint, PlatformError, StagedConfinedSibling};

use crate::error::FormatError;
use crate::zip::sanitize_zip_path;

#[cfg(test)]
pub(in crate::archive) use self::plan::{ExistingEntryState, PriorSnapshot, inspect_existing_unpacked_entry};
use self::plan::{
    commit_staged_unpacked_entries_with_rollback, inspect_prior_unpacked_state, plan_unpacked_writes, prune_stale_unpacked_files,
    stage_planned_unpacked_entries, stage_rel_for_entry, sync_unpacked_target_dirs_warnings,
};
use self::tx::{
    PendingUnpackedTx, begin_unpacked_delta_tx, check_snapshot_project_dir, ensure_existing_unpacked_not_newer, inspect_pending_tx_state,
    preflight_unpacked_save, reconcile_pending_unpacked_tx, verify_and_read_overlay_snapshot_opts, verify_and_read_snapshot_opts,
    write_unpacked_tx_commit_marker,
};
use super::io::{LoadedArchive, build_unpacked_archive_entries};
use super::{
    ASSETS_DIR, ArchiveKind, ArchiveManifest, DOCUMENT_PATH, MANIFEST_PATH, MAX_MANIFEST_BYTES, SHEETS_DIR, native_archive_zip_limits,
    validate_tracked_subpath,
};

/// Result of a guarded unpacked `.curvebook.d/` save, carrying both the project byte total and the
/// post-save [`FileFingerprint`] captured before releasing the per-project write lock (`CB-1594`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnpackedSaveOutcome {
    /// Byte total of the project entries the directory now holds (excluding `.git` or user files).
    pub bytes_len: usize,
    /// Combined [`FileFingerprint`] captured under the write lock immediately after commit.
    pub fingerprint: Option<FileFingerprint>,
    /// Problems met after the project was already committed; the save itself succeeded.
    pub warnings: Vec<String>,
}

pub(in crate::archive) const UNPACKED_TX_DIR: &str = ".curvebook.tx";
pub(in crate::archive) const UNPACKED_TX_NEXT_DIR: &str = "next";
pub(in crate::archive) const UNPACKED_TX_PREV_DIR: &str = "prev";
pub(in crate::archive) const UNPACKED_TX_COMMIT_MARKER: &str = "COMMITTING";
pub(super) const UNPACKED_TX_FORMAT: &str = "curvebook-unpacked-tx";

pub(super) fn map_confined_err(err: PlatformError, rel: &str) -> FormatError {
    match err {
        PlatformError::PathEscape { .. } => FormatError::UnsafePath { path: rel.to_owned() },
        other => FormatError::from(other),
    }
}

pub(super) fn split_rel_parent_and_name(rel: &str) -> Result<(Option<&str>, &str), FormatError> {
    validate_unpacked_relative_path(rel)?;
    match rel.rsplit_once('/') {
        Some((dir_prefix, file_name)) if !dir_prefix.is_empty() && !file_name.is_empty() => Ok((Some(dir_prefix), file_name)),
        None if !rel.is_empty() => Ok((None, rel)),
        _ => Err(FormatError::UnsafePath { path: rel.to_owned() }),
    }
}

pub(super) fn stage_unpacked_entry_file(
    parent: &ConfinedDir,
    target_name: &str,
    rel: &str,
    bytes: &[u8],
    existing_perms: Option<ConfinedPermissions>,
) -> Result<(StagedConfinedSibling, String), FormatError> {
    let staged = parent.write_staged_sibling(OsStr::new(target_name), "stage", bytes, existing_perms).map_err(|err| map_confined_err(err, rel))?;
    // Validate `stage_rel` while `staged` is still armed so errors never leak the temp file.
    let stage_rel = stage_rel_for_entry(rel, staged.file_name())?;
    Ok((staged, stage_rel))
}

/// Inspect any existing unpacked `.curvebook.d/` directory at `dir` (and any pending crash
/// recovery snapshots under `.curvebook.tx/`) and refuse if any `schema_version` exceeds
/// [`curvebook_doc::CURRENT_SCHEMA_VERSION`].
pub fn ensure_existing_unpacked_dir_not_newer(dir: &Path) -> Result<(), FormatError> {
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {
            let root = ConfinedDir::open_ambient(dir).map_err(FormatError::from)?;
            ensure_existing_unpacked_dir_not_newer_in(&root)
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(FormatError::io_context("failed to inspect directory", dir, &err)),
    }
}

/// Inspect an already-open anchored unpacked `.curvebook.d/` [`ConfinedDir`] (and any pending
/// crash recovery snapshots under `.curvebook.tx/`) and refuse if any `schema_version` exceeds
/// [`curvebook_doc::CURRENT_SCHEMA_VERSION`].
pub fn ensure_existing_unpacked_dir_not_newer_in(root: &ConfinedDir) -> Result<(), FormatError> {
    ensure_existing_unpacked_not_newer(root)
}

/// Return `true` when `path` is an existing directory containing a valid unpacked `.curvebook.d/`
/// project manifest and document payload (rejecting template archives and escaping symlinks).
#[must_use]
pub fn is_unpacked_project_dir(path: &Path) -> bool {
    let Ok(root) = ConfinedDir::open_ambient(path) else {
        return false;
    };
    is_unpacked_project_dir_in(&root)
}

/// Return `true` when `root` is an anchored unpacked `.curvebook.d/` project directory containing
/// a valid project manifest and document payload (rejecting template archives and escaping symlinks).
#[must_use]
pub fn is_unpacked_project_dir_in(root: &ConfinedDir) -> bool {
    check_unpacked_project_dir(root).unwrap_or(false)
}

/// Write `doc` to an unpacked, Git-friendly `.curvebook.d/` project directory using the exact
/// deterministic `.curvebook` layout (`manifest.json`, canonical 2-space `document.json` with
/// compact-JSON fallback for large documents, and RFC-4180 `sheets/<id>.csv` CSVs), pruning stale
/// tracked sheet files without disturbing `.git` or user files, enforcing
/// [`native_archive_zip_limits()`], refusing future-schema overwrites, and committing
/// transactionally across staged temp files. Returns the byte total of the project entries the directory
/// now holds (not of `.git` or other files left in place).
pub fn save_project_unpacked_dir(doc: &ProjectDocument, dir: &Path) -> Result<usize, FormatError> {
    save_project_unpacked_dir_with_hook(doc, dir, |_| Ok(()))
}

/// Write `doc` transactionally into an already-open capability-anchored [`ConfinedDir`].
pub fn save_project_unpacked_dir_in(doc: &ProjectDocument, root: &ConfinedDir) -> Result<usize, FormatError> {
    save_project_unpacked_dir_in_with_hook(doc, root, |_| Ok(()))
}

/// Write `doc` transactionally to an unpacked `.curvebook.d/` directory while enforcing `guard`
/// (read-only target and expected-fingerprint conflict checks) and capturing the resulting
/// [`FileFingerprint`] strictly inside the per-project write lock (`CB-1594`). Once the files are
/// committed the save succeeds; an unreadable fingerprint is `None` plus an entry in `warnings`.
pub fn save_project_unpacked_dir_guarded(doc: &ProjectDocument, dir: &Path, guard: &AtomicWriteGuard) -> Result<UnpackedSaveOutcome, FormatError> {
    let root = ConfinedDir::create_ambient_dir_all_and_open(dir).map_err(FormatError::from)?;
    save_project_unpacked_dir_in_guarded(doc, &root, guard)
}

/// Write `doc` transactionally into an already-open anchored [`ConfinedDir`] while enforcing
/// `guard` (read-only target and expected-fingerprint conflict checks) and capturing the resulting
/// [`FileFingerprint`] strictly inside the per-project write lock (`CB-1594`).
pub fn save_project_unpacked_dir_in_guarded(
    doc: &ProjectDocument,
    root: &ConfinedDir,
    guard: &AtomicWriteGuard,
) -> Result<UnpackedSaveOutcome, FormatError> {
    save_project_unpacked_dir_in_driven_with_rollback(doc, root, Some(guard), true, |_| MidCommitDirective::Proceed, confined_restore_file)
}

/// Write `doc` transactionally into an anchored [`ConfinedDir`], invoking `before_commit(rel)`
/// before each entry's anchored rename.
pub fn save_project_unpacked_dir_in_with_hook<F>(doc: &ProjectDocument, root: &ConfinedDir, mut before_commit: F) -> Result<usize, FormatError>
where
    F: FnMut(&str) -> Result<(), std::io::Error>,
{
    save_project_unpacked_dir_in_driven_with_rollback(
        doc,
        root,
        None,
        false,
        |rel| match before_commit(rel) {
            Ok(()) => MidCommitDirective::Proceed,
            Err(err) => MidCommitDirective::FailRollback(err),
        },
        confined_restore_file,
    )
    .map(|outcome| outcome.bytes_len)
}

pub(in crate::archive) enum MidCommitDirective {
    Proceed,
    FailRollback(std::io::Error),
    #[cfg(test)]
    SimulateCrash,
}

pub(in crate::archive) fn save_project_unpacked_dir_with_hook<F>(
    doc: &ProjectDocument,
    dir: &Path,
    mut before_commit: F,
) -> Result<usize, FormatError>
where
    F: FnMut(&str) -> Result<(), std::io::Error>,
{
    save_project_unpacked_dir_driven(doc, dir, |rel| match before_commit(rel) {
        Ok(()) => MidCommitDirective::Proceed,
        Err(err) => MidCommitDirective::FailRollback(err),
    })
}

pub(in crate::archive) fn save_project_unpacked_dir_driven<F>(doc: &ProjectDocument, dir: &Path, on_commit_entry: F) -> Result<usize, FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
{
    let root = ConfinedDir::create_ambient_dir_all_and_open(dir).map_err(FormatError::from)?;
    save_project_unpacked_dir_in_driven_with_rollback(doc, &root, None, false, on_commit_entry, confined_restore_file)
        .map(|outcome| outcome.bytes_len)
}

#[cfg(test)]
pub(in crate::archive) fn save_project_unpacked_dir_driven_with_rollback<F, R>(
    doc: &ProjectDocument,
    dir: &Path,
    on_commit_entry: F,
    mut restore_file: R,
) -> Result<usize, FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&Path, &[u8]) -> Result<(), FormatError>,
{
    let root = ConfinedDir::create_ambient_dir_all_and_open(dir).map_err(FormatError::from)?;
    save_project_unpacked_dir_in_driven_with_rollback(doc, &root, None, false, on_commit_entry, |parent, name, bytes| {
        restore_file(&parent.display_root().join(name), bytes)
    })
    .map(|outcome| outcome.bytes_len)
}

pub(super) fn confined_restore_file(parent: &ConfinedDir, target_name: &str, bytes: &[u8]) -> Result<(), FormatError> {
    let guard = AtomicWriteGuard::default().with_refuse_readonly(false);
    let _ = parent.write_atomic_guarded(Path::new(target_name), bytes, &guard).map_err(|err| map_confined_err(err, target_name))?;
    Ok(())
}

pub(in crate::archive) fn save_project_unpacked_dir_in_driven_with_rollback<F, R>(
    doc: &ProjectDocument,
    root: &ConfinedDir,
    write_guard: Option<&AtomicWriteGuard>,
    capture_fingerprint: bool,
    mut on_commit_entry: F,
    restore_file: R,
) -> Result<UnpackedSaveOutcome, FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&ConfinedDir, &str, &[u8]) -> Result<(), FormatError>,
{
    let entries = build_unpacked_archive_entries(doc, ArchiveKind::Project)?;
    // Bytes of the project entries the directory holds after this save (unchanged or rewritten), so callers
    // report the project's size without walking the target, which may hold `.git` or user files (`CB-1116`).
    let project_bytes = entries.iter().map(|entry| entry.bytes.len()).sum::<usize>();
    let _write_lock = curvebook_platform::acquire_path_write_lock(root.display_root())?;
    let preflight_cache = preflight_unpacked_save(root, &entries)?;
    if let Some(guard) = write_guard {
        if guard.refuse_readonly {
            for name in [MANIFEST_PATH, DOCUMENT_PATH] {
                if root.is_readonly_if_exists(Path::new(name)).map_err(FormatError::from)? == Some(true) {
                    return Err(FormatError::ReadOnlyTarget { path: root.display_root().display().to_string() });
                }
            }
        }
        if let Some(expected) = guard.expected_fingerprint.as_ref() {
            // Compare against the effective project state (overlaying a pending `COMMITTING`
            // transaction to match `open_project_unpacked_dir_with_warnings_and_fingerprint`)
            // without mutating disk when rejecting an external modification.
            let actual = match inspect_pending_tx_state(root)? {
                PendingUnpackedTx::None => capture_unpacked_project_fingerprint_in(root).map_err(FormatError::from)?,
                PendingUnpackedTx::Committing { .. } => match open_project_unpacked_dir_in_loaded(root, true) {
                    Ok(loaded) => loaded.unpacked_fingerprint,
                    Err(
                        err
                        @ (FormatError::UnsupportedSchemaVersion { .. } | FormatError::InvalidArchiveKind { .. } | FormatError::UnsafePath { .. }),
                    ) => return Err(err),
                    Err(_) => capture_unpacked_project_fingerprint_in(root).map_err(FormatError::from)?,
                },
            };
            if let Some(actual) = actual
                && !expected.matches_on_disk(&actual)
            {
                return Err(FormatError::ModifiedExternally { path: root.display_root().display().to_string() });
            }
        }
    }
    let tx_reconciled = reconcile_pending_unpacked_tx(root)?;
    let cached_root = if tx_reconciled { None } else { preflight_cache };

    let limits = native_archive_zip_limits();
    let expected_paths: HashSet<String> = entries.iter().map(|entry| entry.path.clone()).collect();
    let new_entries_map: HashMap<&str, &[u8]> = entries.iter().map(|entry| (entry.path.as_str(), entry.bytes.as_ref())).collect();
    let mut prior_state = inspect_prior_unpacked_state(root, &new_entries_map, cached_root, limits)?;
    let writes = plan_unpacked_writes(root, &entries, &mut prior_state)?;

    let has_stale_to_prune = prior_state.prior_tracked_paths.iter().any(|rel| !expected_paths.contains(rel) && validate_tracked_subpath(rel));
    if writes.is_empty() && !has_stale_to_prune {
        return Ok(saved_unpacked_outcome(root, project_bytes, capture_fingerprint, Vec::new()));
    }

    let mut tx_guard = begin_unpacked_delta_tx(root, &entries, &writes, &prior_state)?;
    prior_state.prior_files.clear();

    let sheets_existed_before = root.symlink_metadata_if_exists(Path::new(SHEETS_DIR)).ok().flatten().is_some();
    let assets_existed_before = root.symlink_metadata_if_exists(Path::new(ASSETS_DIR)).ok().flatten().is_some();
    let cleanup_new_dirs = || {
        if !sheets_existed_before {
            let _ = root.remove_dir(Path::new(SHEETS_DIR));
        }
        if !assets_existed_before {
            let _ = root.remove_dir(Path::new(ASSETS_DIR));
        }
    };

    let (staged, mut stage_guard) = match stage_planned_unpacked_entries(root, &entries, writes) {
        Ok(res) => res,
        Err(err) => {
            cleanup_new_dirs();
            return Err(err);
        }
    };

    if let Err(err) = write_unpacked_tx_commit_marker(root, &staged, &prior_state.prior_tracked_paths, &entries) {
        drop(stage_guard);
        cleanup_new_dirs();
        return Err(err);
    }
    // Preserve `.curvebook.tx/` immediately once `COMMITTING` is durable so any panic mid-commit
    // or mid-rollback leaves the recovery journal intact; only a verified full rollback re-arms
    // automatic cleanup or `tx_guard.finish()` removes it after commit succeeds.
    tx_guard.preserve_for_recovery();

    if let Err(err) = commit_staged_unpacked_entries_with_rollback(&staged, &mut stage_guard, &mut tx_guard, &mut on_commit_entry, restore_file) {
        drop(stage_guard);
        cleanup_new_dirs();
        return Err(err);
    }

    let mut warnings = prune_stale_unpacked_files(root, &prior_state.prior_tracked_paths, &expected_paths);
    warnings.extend(sync_unpacked_target_dirs_warnings(root));
    let root_flush_already_warned = warnings.iter().any(|w| w.contains("the folder could not be flushed to disk"));
    if let Err(err) = tx_guard.finish() {
        warnings.push(format!("The project was saved, but temporary transaction files could not be removed: {err}"));
    }
    if let Err(err) = root.sync_all()
        && !root_flush_already_warned
    {
        warnings.push(format!("The project was saved, but the folder could not be flushed to disk: {err}"));
    }
    Ok(saved_unpacked_outcome(root, project_bytes, capture_fingerprint, warnings))
}

/// Outcome of a save whose files are already in place. Problems from here on are warnings: an error
/// would make the caller treat a committed project as unsaved and refuse the next save.
fn saved_unpacked_outcome(root: &ConfinedDir, bytes_len: usize, capture_fingerprint: bool, mut warnings: Vec<String>) -> UnpackedSaveOutcome {
    let fingerprint = if capture_fingerprint {
        capture_unpacked_project_fingerprint_in(root).unwrap_or_else(|err| {
            warnings.push(format!(
                "The project was saved, but its files could not be read back, so changes made by other programs will not be detected before the next save: {err}"
            ));
            None
        })
    } else {
        None
    };
    UnpackedSaveOutcome { bytes_len, fingerprint, warnings }
}

/// Read and validate an unpacked `.curvebook.d/` project directory, enforcing strict relative-path
/// containment, symlink boundaries, CRC-32 verification, size caps, and schema migration.
pub fn open_project_unpacked_dir(dir: &Path) -> Result<ProjectDocument, FormatError> {
    open_project_unpacked_dir_with_warnings(dir).map(|(doc, _)| doc)
}

/// Read and validate an unpacked `.curvebook.d/` project directory, returning both the validated
/// [`ProjectDocument`] and any non-fatal load warnings (such as cleared dangling selection IDs).
pub fn open_project_unpacked_dir_with_warnings(dir: &Path) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_project_unpacked_dir_with_warnings_and_bytes(dir).map(|(doc, warnings, _)| (doc, warnings))
}

/// Read and validate an unpacked `.curvebook.d/` project directory, returning the validated
/// [`ProjectDocument`], any non-fatal load warnings, and the exact sum of verified
/// manifest-referenced bytes read from the active snapshot.
pub fn open_project_unpacked_dir_with_warnings_and_bytes(dir: &Path) -> Result<(ProjectDocument, Vec<String>, usize), FormatError> {
    if !std::fs::metadata(dir).map_err(|err| FormatError::io_context("failed to inspect directory", dir, &err))?.is_dir() {
        return Err(FormatError::Io(format!("`{}` is not a directory", dir.display())));
    }
    let root = ConfinedDir::open_ambient(dir).map_err(FormatError::from)?;
    open_project_unpacked_dir_in_with_warnings_and_bytes(&root)
}

/// Read and validate an unpacked `.curvebook.d/` project directory, returning the validated
/// [`ProjectDocument`], any non-fatal load warnings, and the combined [`FileFingerprint`]
/// derived from the exact snapshot entries read in a single pass (`R30.13`, `AUD-05`).
pub fn open_project_unpacked_dir_with_warnings_and_fingerprint(
    dir: &Path,
) -> Result<(ProjectDocument, Vec<String>, Option<FileFingerprint>), FormatError> {
    if !std::fs::metadata(dir).map_err(|err| FormatError::io_context("failed to inspect directory", dir, &err))?.is_dir() {
        return Err(FormatError::Io(format!("`{}` is not a directory", dir.display())));
    }
    let root = ConfinedDir::open_ambient(dir).map_err(FormatError::from)?;
    open_project_unpacked_dir_in_with_warnings_and_fingerprint(&root)
}

/// Read and validate an unpacked `.curvebook.d/` project from an already-open anchored [`ConfinedDir`].
pub fn open_project_unpacked_dir_in(root: &ConfinedDir) -> Result<ProjectDocument, FormatError> {
    open_project_unpacked_dir_in_with_warnings(root).map(|(doc, _)| doc)
}

/// Read and validate an unpacked `.curvebook.d/` project from an already-open anchored
/// [`ConfinedDir`], returning both the validated [`ProjectDocument`] and any non-fatal load warnings.
pub fn open_project_unpacked_dir_in_with_warnings(root: &ConfinedDir) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    open_project_unpacked_dir_in_with_warnings_and_bytes(root).map(|(doc, warnings, _)| (doc, warnings))
}

/// Read and validate an unpacked `.curvebook.d/` project from an already-open anchored
/// [`ConfinedDir`], returning the validated [`ProjectDocument`], any non-fatal load warnings, and
/// the exact sum of verified manifest-referenced bytes read from the active snapshot.
pub fn open_project_unpacked_dir_in_with_warnings_and_bytes(root: &ConfinedDir) -> Result<(ProjectDocument, Vec<String>, usize), FormatError> {
    open_project_unpacked_dir_in_loaded(root, false).map(|snap| (snap.doc, snap.warnings, snap.bytes_read))
}

/// Read and validate an unpacked `.curvebook.d/` project from an already-open anchored
/// [`ConfinedDir`], returning the validated [`ProjectDocument`], any non-fatal load warnings, and
/// the combined [`FileFingerprint`] derived from the exact snapshot entries read in a single pass
/// (`R30.13`, `AUD-05`).
pub fn open_project_unpacked_dir_in_with_warnings_and_fingerprint(
    root: &ConfinedDir,
) -> Result<(ProjectDocument, Vec<String>, Option<FileFingerprint>), FormatError> {
    open_project_unpacked_dir_in_loaded(root, true).map(|snap| (snap.doc, snap.warnings, snap.unpacked_fingerprint))
}

fn open_project_unpacked_dir_in_loaded(root: &ConfinedDir, record_fingerprints: bool) -> Result<LoadedArchive, FormatError> {
    let limits = native_archive_zip_limits();
    match inspect_pending_tx_state(root)? {
        PendingUnpackedTx::None => verify_and_read_snapshot_opts(root, limits, false, record_fingerprints),
        PendingUnpackedTx::Committing { next_dir, prev_dir } => {
            match verify_and_read_overlay_snapshot_opts(&next_dir, root, limits, false, record_fingerprints) {
                Ok(loaded) => Ok(loaded),
                Err(
                    err @ (FormatError::UnsupportedSchemaVersion { .. } | FormatError::InvalidArchiveKind { .. } | FormatError::UnsafePath { .. }),
                ) => Err(err),
                Err(next_err) => {
                    if let Some(prev) = prev_dir
                        && let Ok(loaded) = verify_and_read_overlay_snapshot_opts(&prev, root, limits, false, record_fingerprints)
                    {
                        return Ok(loaded);
                    }
                    Err(next_err)
                }
            }
        }
    }
}

fn check_unpacked_project_dir(root: &ConfinedDir) -> Result<bool, FormatError> {
    match inspect_pending_tx_state(root)? {
        PendingUnpackedTx::None => check_snapshot_project_dir(root, None, false),
        PendingUnpackedTx::Committing { next_dir, prev_dir } => {
            if check_snapshot_project_dir(&next_dir, Some(root), true).unwrap_or(false) {
                return Ok(true);
            }
            if let Some(prev) = prev_dir {
                return check_snapshot_project_dir(&prev, Some(root), true);
            }
            Ok(false)
        }
    }
}

pub(super) fn validate_unpacked_relative_path(raw: &str) -> Result<(), FormatError> {
    let clean = sanitize_zip_path(raw)?;
    if clean.ends_with('/') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

pub(super) fn verify_contained_entry(root: &ConfinedDir, rel: &str, must_exist: bool) -> Result<(), FormatError> {
    validate_unpacked_relative_path(rel)?;
    let mut parts = rel.split('/').peekable();
    let mut prefix = String::new();
    while let Some(seg) = parts.next() {
        let is_last = parts.peek().is_none();
        if !prefix.is_empty() {
            prefix.push('/');
        }
        prefix.push_str(seg);
        let sub_path = Path::new(&prefix);
        match root.symlink_metadata_if_exists(sub_path) {
            Ok(Some(meta)) => {
                if meta.is_symlink {
                    root.verify_contained(sub_path).map_err(|_| FormatError::UnsafePath { path: rel.to_owned() })?;
                }
                if !is_last && !root.is_dir(sub_path).map_err(|err| map_confined_err(err, rel))? {
                    return Err(if must_exist {
                        FormatError::MissingArchiveEntry { path: rel.to_owned() }
                    } else {
                        FormatError::Io(format!("path component `{prefix}` for `{rel}` is not a directory"))
                    });
                }
                if is_last && !must_exist {
                    let is_reg = root.ensure_regular_file(sub_path).is_ok();
                    if !is_reg {
                        return Err(FormatError::Io(format!("target path `{rel}` exists and is not a regular file")));
                    }
                }
            }
            Ok(None) => {
                if must_exist {
                    return Err(FormatError::MissingArchiveEntry { path: rel.to_owned() });
                }
                return Ok(());
            }
            Err(err) => return Err(map_confined_err(err, rel)),
        }
    }
    Ok(())
}

fn read_contained_inner<T>(
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
    read_fn: impl FnOnce(&Path, usize) -> Result<Option<(T, usize)>, PlatformError>,
) -> Result<Option<T>, FormatError> {
    validate_unpacked_relative_path(rel)?;
    let entry_cap = max_entry_bytes.min(*remaining_budget);
    let cap_usize = usize::try_from(entry_cap).unwrap_or(usize::MAX);
    let (val, len) = match read_fn(Path::new(rel), cap_usize) {
        Ok(Some(pair)) => pair,
        Ok(None) => return Ok(None),
        Err(PlatformError::PathEscape { .. }) => return Err(FormatError::UnsafePath { path: rel.to_owned() }),
        Err(PlatformError::FileTooLarge { actual_bytes: Some(actual), .. }) => {
            return Err(FormatError::ZipBomb { reason: format!("entry `{rel}` size {actual} exceeds security limit {entry_cap}") });
        }
        Err(PlatformError::FileTooLarge { actual_bytes: None, .. }) => {
            return Err(FormatError::ZipBomb { reason: format!("entry `{rel}` payload exceeds security limit") });
        }
        Err(err) => return Err(FormatError::from(err)),
    };
    *remaining_budget = remaining_budget.saturating_sub(len as u64);
    Ok(Some(val))
}

pub(super) fn read_contained_file_if_exists(
    root: &ConfinedDir,
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<Option<Vec<u8>>, FormatError> {
    read_contained_inner(rel, max_entry_bytes, remaining_budget, |p, cap| {
        Ok(root.read_regular_file_bytes_if_exists(p, cap)?.map(|buf| {
            let len = buf.len();
            (buf, len)
        }))
    })
}

pub(super) fn read_contained_file(root: &ConfinedDir, rel: &str, max_entry_bytes: u64, remaining_budget: &mut u64) -> Result<Vec<u8>, FormatError> {
    read_contained_file_if_exists(root, rel, max_entry_bytes, remaining_budget)?
        .ok_or_else(|| FormatError::MissingArchiveEntry { path: rel.to_owned() })
}

pub(super) fn read_contained_file_with_fingerprint_if_exists(
    root: &ConfinedDir,
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<Option<(Vec<u8>, FileFingerprint)>, FormatError> {
    read_contained_inner(rel, max_entry_bytes, remaining_budget, |p, cap| {
        Ok(root.read_regular_file_bytes_with_fingerprint_if_exists(p, cap)?.map(|(buf, fp)| {
            let len = buf.len();
            ((buf, fp), len)
        }))
    })
}

pub(super) fn read_contained_file_with_fingerprint(
    root: &ConfinedDir,
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<(Vec<u8>, FileFingerprint), FormatError> {
    read_contained_file_with_fingerprint_if_exists(root, rel, max_entry_bytes, remaining_budget)?
        .ok_or_else(|| FormatError::MissingArchiveEntry { path: rel.to_owned() })
}

fn is_safe_unpacked_rel_path(rel: &str) -> bool {
    let p = Path::new(rel);
    !rel.is_empty() && !p.is_absolute() && p.components().all(|c| matches!(c, std::path::Component::Normal(_)))
}

/// Capture the combined on-disk [`FileFingerprint`] for an unpacked `.curvebook.d/` directory
/// (tracking `manifest.json`, `document.json`, and all safe manifest-tracked sheet/asset entries).
pub fn capture_unpacked_project_fingerprint(dir: &Path) -> Result<Option<FileFingerprint>, PlatformError> {
    let Ok(confined) = ConfinedDir::open_ambient(dir) else {
        return Ok(None);
    };
    capture_unpacked_project_fingerprint_in(&confined)
}

/// Capture the combined on-disk [`FileFingerprint`] for an anchored unpacked `.curvebook.d/`
/// [`ConfinedDir`] (tracking `manifest.json`, `document.json`, and all safe manifest-tracked
/// sheet/asset entries).
pub fn capture_unpacked_project_fingerprint_in(root: &ConfinedDir) -> Result<Option<FileFingerprint>, PlatformError> {
    let manifest_rel = Path::new(MANIFEST_PATH);
    let Some(manifest_fp) = root.capture_file_fingerprint(manifest_rel)? else {
        return Ok(None);
    };
    let mut tracked_paths: Vec<String> = vec![String::from(MANIFEST_PATH), String::from(DOCUMENT_PATH)];
    let manifest_cap = usize::try_from(MAX_MANIFEST_BYTES).unwrap_or(usize::MAX);
    if let Ok(Some(manifest_bytes)) = root.read_regular_file_bytes_if_exists(manifest_rel, manifest_cap)
        && let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(&manifest_bytes)
    {
        for sheet in &manifest.sheets {
            if let Some(ref csv_path) = sheet.csv_path
                && is_safe_unpacked_rel_path(csv_path)
            {
                tracked_paths.push(csv_path.clone());
            }
        }
        for asset in &manifest.assets {
            if is_safe_unpacked_rel_path(&asset.path) {
                tracked_paths.push(asset.path.clone());
            }
        }
    }
    tracked_paths.sort();
    tracked_paths.dedup();

    let mut hasher = curvebook_platform::sha256::Sha256::new();
    let mut total_len = 0_u64;
    for rel in &tracked_paths {
        hasher.update(rel.as_bytes());
        hasher.update(&[0u8]);
        match root.capture_file_fingerprint(Path::new(rel))? {
            Some(fp) => {
                hasher.update(b"F");
                hasher.update(&fp.len.to_le_bytes());
                hasher.update(&fp.sha256);
                total_len = total_len.saturating_add(fp.len);
            }
            None => {
                hasher.update(b"M");
            }
        }
    }
    Ok(Some(FileFingerprint { len: total_len, modified: manifest_fp.modified, identity: manifest_fp.identity, sha256: hasher.finalize() }))
}

pub(super) fn combine_unpacked_entry_fingerprints(entry_fps: &BTreeMap<String, FileFingerprint>) -> Option<FileFingerprint> {
    let manifest_fp = entry_fps.get(MANIFEST_PATH)?;
    let mut hasher = curvebook_platform::sha256::Sha256::new();
    let mut total_len = 0_u64;
    for (rel, fp) in entry_fps {
        hasher.update(rel.as_bytes());
        hasher.update(&[0u8]);
        hasher.update(b"F");
        hasher.update(&fp.len.to_le_bytes());
        hasher.update(&fp.sha256);
        total_len = total_len.saturating_add(fp.len);
    }
    Some(FileFingerprint { len: total_len, modified: manifest_fp.modified, identity: manifest_fp.identity, sha256: hasher.finalize() })
}

pub(super) fn check_subdir_symlinks_contained(root: &ConfinedDir, subdir: &str) -> Result<(), FormatError> {
    let sub_path = Path::new(subdir);
    let Some(meta) = root.symlink_metadata_if_exists(sub_path).map_err(|err| map_confined_err(err, subdir))? else {
        return Ok(());
    };
    if meta.is_symlink {
        root.verify_contained(sub_path).map_err(|_| FormatError::UnsafePath { path: subdir.to_owned() })?;
    } else if meta.is_dir {
        let child_dir = root.open_dir(sub_path).map_err(|err| map_confined_err(err, subdir))?;
        for name in child_dir.list_entry_names().map_err(|err| map_confined_err(err, subdir))? {
            let entry_rel = format!("{subdir}/{}", name.to_string_lossy());
            if let Some(entry_meta) = child_dir.symlink_metadata_if_exists(Path::new(&name)).map_err(|err| map_confined_err(err, &entry_rel))?
                && entry_meta.is_symlink
            {
                root.verify_contained(Path::new(&entry_rel)).map_err(|_| FormatError::UnsafePath { path: entry_rel })?;
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod guard_tests {
    use std::path::Path;

    use curvebook_platform::confined_fs::ConfinedDir;

    use super::{check_subdir_symlinks_contained, validate_unpacked_relative_path, verify_contained_entry};
    use crate::FormatError;

    #[test]
    fn validate_unpacked_relative_path_rejects_trailing_slash_and_traversal() {
        validate_unpacked_relative_path("manifest.json").expect("file path");
        validate_unpacked_relative_path("sheets/data.csv").expect("nested file path");
        for bad in ["sheets/", "../secret.json", "/etc/passwd", ""] {
            assert!(matches!(validate_unpacked_relative_path(bad), Err(FormatError::UnsafePath { .. })), "expected UnsafePath for `{bad}`");
        }
    }

    #[test]
    fn verify_contained_entry_and_subdir_symlinks_enforce_containment() {
        let base = std::env::temp_dir().join(format!("cb_unpacked_guards_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let root_dir = base.join("proj.curvebook.d");
        let outside_dir = base.join("outside");
        std::fs::create_dir_all(root_dir.join("sheets")).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        std::fs::write(root_dir.join("sheets/a.csv"), b"x,y\n1,2\n").unwrap();
        std::fs::write(outside_dir.join("secret.csv"), b"secret").unwrap();

        let confined = ConfinedDir::open_ambient(&root_dir).unwrap();
        verify_contained_entry(&confined, "sheets/a.csv", true).expect("existing regular file");
        verify_contained_entry(&confined, "sheets/new.csv", false).expect("missing file allowed when !must_exist");
        assert!(matches!(verify_contained_entry(&confined, "sheets/missing.csv", true), Err(FormatError::MissingArchiveEntry { .. })));
        assert!(matches!(verify_contained_entry(&confined, "sheets", false), Err(FormatError::Io(_))));
        assert!(matches!(verify_contained_entry(&confined, "sheets/a.csv/child", true), Err(FormatError::MissingArchiveEntry { .. })));
        assert!(matches!(verify_contained_entry(&confined, "sheets/a.csv/child", false), Err(FormatError::Io(_))));
        assert!(matches!(verify_contained_entry(&confined, "../outside/secret.csv", true), Err(FormatError::UnsafePath { .. })));

        check_subdir_symlinks_contained(&confined, "assets").expect("missing subdir is ok");
        check_subdir_symlinks_contained(&confined, "sheets").expect("clean subdir is ok");

        #[cfg(unix)]
        {
            use std::os::unix::fs::symlink;

            symlink(Path::new("a.csv"), root_dir.join("sheets/in_tree.csv")).unwrap();
            verify_contained_entry(&confined, "sheets/in_tree.csv", true).expect("in-tree symlink ok");
            check_subdir_symlinks_contained(&confined, "sheets").expect("in-tree subdir symlink ok");

            symlink(outside_dir.join("secret.csv"), root_dir.join("sheets/escape.csv")).unwrap();
            assert!(matches!(verify_contained_entry(&confined, "sheets/escape.csv", true), Err(FormatError::UnsafePath { .. })));
            assert!(matches!(check_subdir_symlinks_contained(&confined, "sheets"), Err(FormatError::UnsafePath { .. })));

            symlink(&outside_dir, root_dir.join("assets")).unwrap();
            assert!(matches!(check_subdir_symlinks_contained(&confined, "assets"), Err(FormatError::UnsafePath { .. })));
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn guarded_unpacked_save_checks_fingerprint_and_readonly_under_lock_and_captures_post_save_fp() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        use curvebook_doc::ProjectDocument;
        use curvebook_platform::{AtomicWriteGuard, acquire_path_write_lock};

        use super::{capture_unpacked_project_fingerprint, open_project_unpacked_dir, save_project_unpacked_dir_guarded};

        let base = std::env::temp_dir().join(format!("cb_unpacked_guarded_lock_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let proj_dir = base.join("proj.curvebook.d");

        let doc_v1 = ProjectDocument::new("Version 1").unwrap();
        let out_v1 = save_project_unpacked_dir_guarded(&doc_v1, &proj_dir, &AtomicWriteGuard::default()).expect("initial guarded save");
        let fp_v1 = out_v1.fingerprint.expect("initial save must capture fingerprint under lock");
        assert_eq!(capture_unpacked_project_fingerprint(&proj_dir).unwrap(), Some(fp_v1.clone()));

        // No-op re-save with matching fingerprint still returns the fingerprint captured under lock.
        let noop_guard = AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v1.clone()));
        let out_noop = save_project_unpacked_dir_guarded(&doc_v1, &proj_dir, &noop_guard).expect("no-op guarded save");
        assert_eq!(out_noop.fingerprint, Some(fp_v1.clone()));

        // Hold the write lock while a concurrent writer calls `save_project_unpacked_dir_guarded`,
        // mutate the unpacked folder on disk before releasing the lock, and verify the waiting
        // writer observes `ModifiedExternally` instead of overwriting the external change (`CB-1594`).
        let lock = acquire_path_write_lock(&proj_dir).expect("acquire test write lock");
        let started = Arc::new(AtomicBool::new(false));
        let started_bg = Arc::clone(&started);
        let dir_bg = proj_dir.clone();
        let doc_a = ProjectDocument::new("Writer A").unwrap();
        let guard_a = AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v1));
        let handle = std::thread::spawn(move || {
            started_bg.store(true, Ordering::SeqCst);
            save_project_unpacked_dir_guarded(&doc_a, &dir_bg, &guard_a)
        });
        while !started.load(Ordering::SeqCst) {
            std::thread::yield_now();
        }
        std::thread::sleep(Duration::from_millis(40));

        // Simulate external modification while holding the lock.
        let doc_ext = ProjectDocument::new("External Checkout").unwrap();
        let ext_entries = super::super::io::build_unpacked_archive_entries(&doc_ext, super::super::ArchiveKind::Project).unwrap();
        for entry in &ext_entries {
            let dest = proj_dir.join(&entry.path);
            if let Some(parent) = dest.parent() {
                std::fs::create_dir_all(parent).unwrap();
            }
            std::fs::write(&dest, &entry.bytes).unwrap();
        }
        drop(lock);

        let res = handle.join().expect("writer thread joined");
        assert!(matches!(res, Err(FormatError::ModifiedExternally { .. })), "expected ModifiedExternally under lock, got {res:?}");
        let on_disk = open_project_unpacked_dir(&proj_dir).expect("external project remains intact");
        assert_eq!(on_disk.title, "External Checkout");

        // Read-only `manifest.json` must be refused under lock with `ReadOnlyTarget`.
        let manifest_path = proj_dir.join("manifest.json");
        let mut perms = std::fs::metadata(&manifest_path).unwrap().permissions();
        perms.set_readonly(true);
        std::fs::set_permissions(&manifest_path, perms).unwrap();
        let ro_res = save_project_unpacked_dir_guarded(&doc_v1, &proj_dir, &AtomicWriteGuard::default());
        assert!(matches!(ro_res, Err(FormatError::ReadOnlyTarget { .. })), "expected ReadOnlyTarget, got {ro_res:?}");
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt as _;
            let _ = std::fs::set_permissions(&manifest_path, std::fs::Permissions::from_mode(0o644));
        }

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn reconcile_pre_commit_and_dir_marker_cleans_orphaned_stage_files_and_empty_subdirs() {
        use curvebook_doc::ProjectDocument;

        use super::{UNPACKED_TX_COMMIT_MARKER, UNPACKED_TX_DIR, open_project_unpacked_dir, save_project_unpacked_dir};

        let base = std::env::temp_dir().join(format!("cb_unpacked_precommit_orphans_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let proj_dir = base.join("proj.curvebook.d");

        let doc_v1 = ProjectDocument::new("V1").unwrap();
        save_project_unpacked_dir(&doc_v1, &proj_dir).expect("initial save");

        #[cfg(unix)]
        let dead_pid = {
            let mut child = std::process::Command::new("sh")
                .args(["-c", "exit 0"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()
                .unwrap();
            let pid = child.id();
            let _ = child.wait();
            pid
        };
        #[cfg(not(unix))]
        let dead_pid = std::process::id().wrapping_add(50_000).max(2);
        let cur_pid = std::process::id();

        // Case 1: `.curvebook.tx/next/` without `COMMITTING`, plus orphaned stage files & empty assets dir.
        std::fs::create_dir_all(proj_dir.join(UNPACKED_TX_DIR).join("next")).unwrap();
        std::fs::create_dir_all(proj_dir.join("sheets")).unwrap();
        std::fs::create_dir_all(proj_dir.join("assets")).unwrap();
        let root_orphan = proj_dir.join(format!(".manifest.json.stage.{dead_pid}.1"));
        let sheet_orphan = proj_dir.join("sheets").join(format!(".s1.csv.stage.{dead_pid}.2"));
        let asset_orphan = proj_dir.join("assets").join(format!(".img.png.stage.{dead_pid}.3"));
        let live_self_stage = proj_dir.join(format!(".document.json.stage.{cur_pid}.4"));
        let user_note = proj_dir.join(".user-note");
        for f in [&root_orphan, &sheet_orphan, &asset_orphan, &live_self_stage, &user_note] {
            std::fs::write(f, b"data").unwrap();
        }

        let doc_v2 = ProjectDocument::new("V2").unwrap();
        save_project_unpacked_dir(&doc_v2, &proj_dir).expect("save reconciles pre-commit tx");
        assert!(!proj_dir.join(UNPACKED_TX_DIR).exists());
        assert!(!root_orphan.exists(), "dead-PID root stage orphan must be cleaned");
        assert!(!sheet_orphan.exists(), "dead-PID sheets stage orphan must be cleaned");
        assert!(!asset_orphan.exists(), "dead-PID assets stage orphan must be cleaned");
        assert!(!proj_dir.join("assets").exists(), "empty newly-created assets/ dir must be pruned");
        assert!(live_self_stage.exists(), "current-PID stage file must not be deleted");
        assert!(user_note.exists(), "user file must never be deleted");
        assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap().title, "V2");

        // Case 2: `.curvebook.tx/COMMITTING` planted as a directory (not a regular file) must not
        // error out; reconcile cleans it as an incomplete pre-commit tx.
        std::fs::create_dir_all(proj_dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER)).unwrap();
        let dir_marker_orphan = proj_dir.join(format!(".document.json.stage.{dead_pid}.9"));
        std::fs::write(&dir_marker_orphan, b"stale").unwrap();
        let doc_v3 = ProjectDocument::new("V3").unwrap();
        save_project_unpacked_dir(&doc_v3, &proj_dir).expect("save handles COMMITTING directory cleanly");
        assert!(!proj_dir.join(UNPACKED_TX_DIR).exists());
        assert!(!dir_marker_orphan.exists());
        assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap().title, "V3");

        let _ = std::fs::remove_dir_all(&base);
    }

    #[test]
    fn mid_commit_panic_preserves_tx_recovery_and_guarded_save_matches_pending_overlay_fp() {
        use curvebook_doc::ProjectDocument;
        use curvebook_platform::AtomicWriteGuard;

        use super::{
            MidCommitDirective, UNPACKED_TX_COMMIT_MARKER, UNPACKED_TX_DIR, open_project_unpacked_dir,
            open_project_unpacked_dir_with_warnings_and_fingerprint, save_project_unpacked_dir_driven, save_project_unpacked_dir_guarded,
        };

        let base = std::env::temp_dir().join(format!("cb_unpacked_panic_and_fp_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let proj_dir = base.join("proj.curvebook.d");

        let doc_v1 = ProjectDocument::new("V1").unwrap();
        let out_v1 = save_project_unpacked_dir_guarded(&doc_v1, &proj_dir, &AtomicWriteGuard::default()).expect("save V1");
        let fp_v1 = out_v1.fingerprint.expect("fp V1");

        // 1. Mid-commit panic MUST preserve `.curvebook.tx/COMMITTING` and `.curvebook.tx/next/`
        //    so recovery stays intact instead of `TxDirGuard::drop` deleting the recovery journal.
        let doc_v2 = ProjectDocument::new("V2").unwrap();
        let panic_dir = proj_dir.clone();
        let panic_doc = doc_v2.clone();
        let panic_res = std::panic::catch_unwind(move || {
            let _ = save_project_unpacked_dir_driven(&panic_doc, &panic_dir, |rel| {
                if rel == super::MANIFEST_PATH {
                    panic!("simulated mid-commit panic");
                }
                MidCommitDirective::Proceed
            });
        });
        assert!(panic_res.is_err(), "expected simulated mid-commit panic");
        assert!(proj_dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER).is_file(), "COMMITTING marker must survive mid-commit panic");

        // 2. Opening the crashed directory yields V2 + overlay fingerprint `fp_v2`.
        let (opened_v2, _warnings, fp_v2_opt) = open_project_unpacked_dir_with_warnings_and_fingerprint(&proj_dir).expect("open recovered V2");
        assert_eq!(opened_v2.title, "V2");
        let fp_v2 = fp_v2_opt.expect("overlay fingerprint must be captured");

        // 3. A stale writer holding `fp_v1` must still get `ModifiedExternally` without deleting `.curvebook.tx/`.
        let doc_stale = ProjectDocument::new("Stale").unwrap();
        let stale_err = save_project_unpacked_dir_guarded(&doc_stale, &proj_dir, &AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v1)))
            .unwrap_err();
        assert!(matches!(stale_err, FormatError::ModifiedExternally { .. }), "expected ModifiedExternally for stale fp_v1, got {stale_err:?}");
        assert!(proj_dir.join(UNPACKED_TX_DIR).join(UNPACKED_TX_COMMIT_MARKER).is_file(), "rejected save must preserve pending tx");

        // 4. Saving V3 with `fp_v2` (from opening the crashed dir) must reconcile and succeed!
        let doc_v3 = ProjectDocument::new("V3").unwrap();
        let out_v3 = save_project_unpacked_dir_guarded(&doc_v3, &proj_dir, &AtomicWriteGuard::default().with_expected_fingerprint(Some(fp_v2)))
            .expect("guarded save with recovered overlay fingerprint must succeed");
        assert!(out_v3.fingerprint.is_some());
        assert!(!proj_dir.join(UNPACKED_TX_DIR).exists(), "tx dir must be cleaned after reconciled save");
        assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap().title, "V3");

        // 5. Verified full rollback (FailRollback) still cleans up `.curvebook.tx/` cleanly.
        let doc_v4 = ProjectDocument::new("V4").unwrap();
        let rb_err = save_project_unpacked_dir_driven(&doc_v4, &proj_dir, |rel| {
            if rel == super::MANIFEST_PATH {
                MidCommitDirective::FailRollback(std::io::Error::other("injected rollback"))
            } else {
                MidCommitDirective::Proceed
            }
        });
        assert!(rb_err.is_err());
        assert!(!proj_dir.join(UNPACKED_TX_DIR).exists(), "clean full rollback must clean up .curvebook.tx");
        assert_eq!(open_project_unpacked_dir(&proj_dir).unwrap().title, "V3");

        let _ = std::fs::remove_dir_all(&base);
    }
}
