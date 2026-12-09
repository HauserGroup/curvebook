//! Unpacked `.curvebook.d/` directory read/write, capability-anchored symlink containment,
//! transactional staging, rollback, and crash recovery.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::ffi::OsStr;
use std::path::Path;

use curvebook_doc::ProjectDocument;
use curvebook_platform::{AtomicWriteGuard, ConfinedDir, ConfinedPermissions, FileFingerprint, PlatformError};

use crate::error::FormatError;
use crate::zip::{ZipLimits, sanitize_zip_path};

use super::io::{
    ArchiveEntry, ArchiveSource, LoadedArchive, build_archive_entries, clamp_peek_schema_version, ensure_schema_version_supported, open_from_source,
    peek_json_schema_version,
};
use super::streaming::DocumentSchemaPeek;
use super::{
    ASSETS_DIR, ArchiveKind, ArchiveManifest, DOCUMENT_PATH, FORMAT_MAGIC, MANIFEST_PATH, MAX_ARCHIVE_ENTRY_BYTES, MAX_MANIFEST_BYTES, SHEETS_DIR,
    native_archive_zip_limits, parse_and_validate_manifest, validate_asset_rel_path, validate_sheet_csv_path, validate_tracked_subpath,
};

pub(super) const UNPACKED_TX_DIR: &str = ".curvebook.tx";
pub(super) const UNPACKED_TX_NEXT_DIR: &str = "next";
pub(super) const UNPACKED_TX_PREV_DIR: &str = "prev";
pub(super) const UNPACKED_TX_COMMIT_MARKER: &str = "COMMITTING";
const UNPACKED_TX_FORMAT: &str = "curvebook-unpacked-tx";

fn map_confined_err(err: PlatformError, rel: &str) -> FormatError {
    match err {
        PlatformError::PathEscape { .. } => FormatError::UnsafePath { path: rel.to_owned() },
        other => FormatError::from(other),
    }
}

fn split_rel_parent_and_name(rel: &str) -> Result<(Option<&str>, &str), FormatError> {
    validate_unpacked_relative_path(rel)?;
    match rel.rsplit_once('/') {
        Some((dir_prefix, file_name)) if !dir_prefix.is_empty() && !file_name.is_empty() => Ok((Some(dir_prefix), file_name)),
        None if !rel.is_empty() => Ok((None, rel)),
        _ => Err(FormatError::UnsafePath { path: rel.to_owned() }),
    }
}

fn stage_unpacked_entry_file(
    parent: &ConfinedDir,
    target_name: &str,
    rel: &str,
    bytes: &[u8],
    existing_perms: Option<ConfinedPermissions>,
) -> Result<(String, String), FormatError> {
    let staged = parent.write_staged_sibling(OsStr::new(target_name), "stage", bytes, existing_perms).map_err(|err| map_confined_err(err, rel))?;
    let stage_name = staged.into_file_name();
    let stage_rel = stage_rel_for_entry(rel, &stage_name)?;
    Ok((stage_name, stage_rel))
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
/// transactionally across staged temp files.
pub fn save_project_unpacked_dir(doc: &ProjectDocument, dir: &Path) -> Result<(), FormatError> {
    save_project_unpacked_dir_with_hook(doc, dir, |_| Ok(()))
}

/// Write `doc` transactionally into an already-open capability-anchored [`ConfinedDir`].
pub fn save_project_unpacked_dir_in(doc: &ProjectDocument, root: &ConfinedDir) -> Result<(), FormatError> {
    save_project_unpacked_dir_in_with_hook(doc, root, |_| Ok(()))
}

/// Write `doc` transactionally into an anchored [`ConfinedDir`], invoking `before_commit(rel)`
/// before each entry's anchored rename.
pub fn save_project_unpacked_dir_in_with_hook<F>(doc: &ProjectDocument, root: &ConfinedDir, mut before_commit: F) -> Result<(), FormatError>
where
    F: FnMut(&str) -> Result<(), std::io::Error>,
{
    save_project_unpacked_dir_in_driven_with_rollback(
        doc,
        root,
        |rel| match before_commit(rel) {
            Ok(()) => MidCommitDirective::Proceed,
            Err(err) => MidCommitDirective::FailRollback(err),
        },
        confined_restore_file,
    )
}

pub(super) enum MidCommitDirective {
    Proceed,
    FailRollback(std::io::Error),
    #[cfg(test)]
    SimulateCrash,
}

pub(super) fn save_project_unpacked_dir_with_hook<F>(doc: &ProjectDocument, dir: &Path, mut before_commit: F) -> Result<(), FormatError>
where
    F: FnMut(&str) -> Result<(), std::io::Error>,
{
    save_project_unpacked_dir_driven(doc, dir, |rel| match before_commit(rel) {
        Ok(()) => MidCommitDirective::Proceed,
        Err(err) => MidCommitDirective::FailRollback(err),
    })
}

pub(super) fn save_project_unpacked_dir_driven<F>(doc: &ProjectDocument, dir: &Path, on_commit_entry: F) -> Result<(), FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
{
    let root = ConfinedDir::create_ambient_dir_all_and_open(dir).map_err(FormatError::from)?;
    save_project_unpacked_dir_in_driven_with_rollback(doc, &root, on_commit_entry, confined_restore_file)
}

#[cfg(test)]
pub(super) fn save_project_unpacked_dir_driven_with_rollback<F, R>(
    doc: &ProjectDocument,
    dir: &Path,
    on_commit_entry: F,
    mut restore_file: R,
) -> Result<(), FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&Path, &[u8]) -> Result<(), FormatError>,
{
    let root = ConfinedDir::create_ambient_dir_all_and_open(dir).map_err(FormatError::from)?;
    save_project_unpacked_dir_in_driven_with_rollback(doc, &root, on_commit_entry, |parent, name, bytes| {
        restore_file(&parent.display_root().join(name), bytes)
    })
}

fn confined_restore_file(parent: &ConfinedDir, target_name: &str, bytes: &[u8]) -> Result<(), FormatError> {
    let guard = AtomicWriteGuard::default().with_refuse_readonly(false);
    let _ = parent.write_atomic_guarded(Path::new(target_name), bytes, &guard).map_err(|err| map_confined_err(err, target_name))?;
    Ok(())
}

fn save_project_unpacked_dir_in_driven_with_rollback<F, R>(
    doc: &ProjectDocument,
    root: &ConfinedDir,
    mut on_commit_entry: F,
    restore_file: R,
) -> Result<(), FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&ConfinedDir, &str, &[u8]) -> Result<(), FormatError>,
{
    let entries = build_archive_entries(doc, ArchiveKind::Project)?;
    let _write_lock = curvebook_platform::acquire_path_write_lock(root.display_root())?;
    let preflight_cache = preflight_unpacked_save(root, &entries)?;
    let tx_reconciled = reconcile_pending_unpacked_tx(root)?;
    let cached_root = if tx_reconciled { None } else { preflight_cache };

    let limits = native_archive_zip_limits();
    let expected_paths: HashSet<String> = entries.iter().map(|entry| entry.path.clone()).collect();
    let new_entries_map: HashMap<&str, &[u8]> = entries.iter().map(|entry| (entry.path.as_str(), entry.bytes.as_ref())).collect();
    let mut prior_state = inspect_prior_unpacked_state(root, &new_entries_map, cached_root, limits)?;
    let writes = plan_unpacked_writes(root, &entries, &mut prior_state)?;

    let has_stale_to_prune = prior_state.prior_tracked_paths.iter().any(|rel| !expected_paths.contains(rel) && validate_tracked_subpath(rel));
    if writes.is_empty() && !has_stale_to_prune {
        return Ok(());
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

    if let Err(err) = commit_staged_unpacked_entries_with_rollback(&staged, &mut stage_guard, &mut tx_guard, &mut on_commit_entry, restore_file) {
        drop(stage_guard);
        cleanup_new_dirs();
        return Err(err);
    }

    prune_stale_unpacked_files(root, &prior_state.prior_tracked_paths, &expected_paths)?;
    sync_unpacked_target_dirs(root)?;
    tx_guard.finish()?;
    root.sync_all().map_err(FormatError::from)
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

fn validate_unpacked_relative_path(raw: &str) -> Result<(), FormatError> {
    let clean = sanitize_zip_path(raw)?;
    if clean.ends_with('/') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

fn verify_contained_entry(root: &ConfinedDir, rel: &str, must_exist: bool) -> Result<(), FormatError> {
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

pub(super) fn read_contained_file_if_exists(
    root: &ConfinedDir,
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<Option<Vec<u8>>, FormatError> {
    validate_unpacked_relative_path(rel)?;
    let entry_cap = max_entry_bytes.min(*remaining_budget);
    let cap_usize = usize::try_from(entry_cap).unwrap_or(usize::MAX);
    let buf = match root.read_regular_file_bytes_if_exists(Path::new(rel), cap_usize) {
        Ok(Some(bytes)) => bytes,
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
    *remaining_budget = remaining_budget.saturating_sub(buf.len() as u64);
    Ok(Some(buf))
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
    validate_unpacked_relative_path(rel)?;
    let entry_cap = max_entry_bytes.min(*remaining_budget);
    let cap_usize = usize::try_from(entry_cap).unwrap_or(usize::MAX);
    let (buf, fp) = match root.read_regular_file_bytes_with_fingerprint_if_exists(Path::new(rel), cap_usize) {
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
    *remaining_budget = remaining_budget.saturating_sub(buf.len() as u64);
    Ok(Some((buf, fp)))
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

fn check_subdir_symlinks_contained(root: &ConfinedDir, subdir: &str) -> Result<(), FormatError> {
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

struct PriorDiskFile {
    bytes: Vec<u8>,
    perms: Option<ConfinedPermissions>,
    is_regular_non_symlink: bool,
}

#[derive(Default)]
struct PreflightRootCache {
    manifest: Option<PriorDiskFile>,
    document: Option<PriorDiskFile>,
}

fn preflight_unpacked_save(root: &ConfinedDir, entries: &[ArchiveEntry<'_>]) -> Result<Option<PreflightRootCache>, FormatError> {
    let cache = ensure_existing_unpacked_not_newer_inner(root, true)?;
    for entry in entries {
        verify_contained_entry(root, &entry.path, false)?;
    }
    check_subdir_symlinks_contained(root, SHEETS_DIR)?;
    check_subdir_symlinks_contained(root, ASSETS_DIR)?;
    Ok(cache)
}

fn ensure_non_symlink_subpath(parent: &ConfinedDir, child_name: &str, rel_label: &str) -> Result<Option<bool>, FormatError> {
    match parent.symlink_metadata_if_exists(Path::new(child_name)) {
        Ok(Some(meta)) => {
            if meta.is_symlink {
                return Err(FormatError::UnsafePath { path: rel_label.to_owned() });
            }
            Ok(Some(meta.is_dir))
        }
        Ok(None) => Ok(None),
        Err(err) => Err(map_confined_err(err, rel_label)),
    }
}

fn ensure_unpacked_metadata_files_not_newer(
    dir_root: &ConfinedDir,
    allow_corrupt_json: bool,
    capture_cache: bool,
) -> Result<Option<PreflightRootCache>, FormatError> {
    let mut cache = capture_cache.then(PreflightRootCache::default);
    for (rel, limit) in [(MANIFEST_PATH, MAX_MANIFEST_BYTES), (DOCUMENT_PATH, MAX_ARCHIVE_ENTRY_BYTES)] {
        let meta = if capture_cache {
            match dir_root.symlink_metadata_if_exists(Path::new(rel)) {
                Ok(Some(meta)) => Some(meta),
                Ok(None) => continue,
                Err(err) => return Err(map_confined_err(err, rel)),
            }
        } else {
            None
        };
        let cap = usize::try_from(limit).unwrap_or(usize::MAX);
        let bytes = match dir_root.read_regular_file_bytes_if_exists(Path::new(rel), cap) {
            Ok(Some(bytes)) => bytes,
            Ok(None) => continue,
            Err(err) => return Err(map_confined_err(err, rel)),
        };
        if !bytes.is_empty() {
            match serde_json::from_slice::<DocumentSchemaPeek>(&bytes) {
                Ok(peek) => {
                    if let Some(version) = peek.schema_version.map(clamp_peek_schema_version) {
                        ensure_schema_version_supported(version)?;
                    }
                }
                Err(_) if allow_corrupt_json => {}
                Err(err) => {
                    return Err(FormatError::Json(format!("existing unpacked `{rel}` could not be parsed while checking schema version: {err}")));
                }
            }
        }
        if let Some(ref mut cached) = cache
            && let Some(meta) = meta
        {
            let file = PriorDiskFile { bytes, perms: Some(meta.permissions), is_regular_non_symlink: !meta.is_symlink && meta.is_file };
            if rel == MANIFEST_PATH {
                cached.manifest = Some(file);
            } else {
                cached.document = Some(file);
            }
        }
    }
    Ok(cache)
}

fn ensure_existing_unpacked_not_newer(root: &ConfinedDir) -> Result<(), FormatError> {
    let _ = ensure_existing_unpacked_not_newer_inner(root, false)?;
    Ok(())
}

fn ensure_existing_unpacked_not_newer_inner(root: &ConfinedDir, capture_cache: bool) -> Result<Option<PreflightRootCache>, FormatError> {
    let tx_is_dir = ensure_non_symlink_subpath(root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)?;
    let tx_dir = if tx_is_dir == Some(true) {
        Some(root.open_dir(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?)
    } else {
        None
    };
    let tx_commit_active = match tx_dir.as_ref() {
        Some(dir) => {
            let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
            ensure_non_symlink_subpath(dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)?.is_some()
        }
        None => false,
    };
    let cache = ensure_unpacked_metadata_files_not_newer(root, tx_commit_active, capture_cache && tx_is_dir.is_none())?;
    let Some(tx_dir) = tx_dir else {
        return Ok(cache);
    };
    for sub in [UNPACKED_TX_NEXT_DIR, UNPACKED_TX_PREV_DIR] {
        if let Some(sub_dir) = validated_tx_subdir(&tx_dir, sub)? {
            let _ = ensure_unpacked_metadata_files_not_newer(&sub_dir, true, false)?;
        }
    }
    Ok(None)
}

enum PendingUnpackedTx {
    None,
    Committing { next_dir: ConfinedDir, prev_dir: Option<ConfinedDir> },
}

fn validated_tx_subdir(tx_dir: &ConfinedDir, name: &str) -> Result<Option<ConfinedDir>, FormatError> {
    let rel = format!("{UNPACKED_TX_DIR}/{name}");
    let Some(is_dir) = ensure_non_symlink_subpath(tx_dir, name, &rel)? else {
        return Ok(None);
    };
    if !is_dir {
        return Ok(None);
    }
    let child = tx_dir.open_dir(Path::new(name)).map_err(|err| map_confined_err(err, &rel))?;
    Ok(Some(child))
}

fn inspect_pending_tx_state(root: &ConfinedDir) -> Result<PendingUnpackedTx, FormatError> {
    let Some(tx_is_dir) = ensure_non_symlink_subpath(root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)? else {
        return Ok(PendingUnpackedTx::None);
    };
    if !tx_is_dir {
        return Ok(PendingUnpackedTx::None);
    }
    let tx_dir = root.open_dir(Path::new(UNPACKED_TX_DIR)).map_err(|err| map_confined_err(err, UNPACKED_TX_DIR))?;
    let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
    let Some(marker_is_dir) = ensure_non_symlink_subpath(&tx_dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)? else {
        return Ok(PendingUnpackedTx::None);
    };
    if marker_is_dir {
        return Ok(PendingUnpackedTx::None);
    }
    let next_dir = validated_tx_subdir(&tx_dir, UNPACKED_TX_NEXT_DIR)?
        .ok_or_else(|| FormatError::MissingArchiveEntry { path: format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_NEXT_DIR}/{MANIFEST_PATH}") })?;
    let prev_dir = validated_tx_subdir(&tx_dir, UNPACKED_TX_PREV_DIR)?;
    Ok(PendingUnpackedTx::Committing { next_dir, prev_dir })
}

fn verify_and_read_snapshot_opts(
    snap_dir: &ConfinedDir,
    limits: ZipLimits,
    collect_entries: bool,
    record_fingerprints: bool,
) -> Result<LoadedArchive, FormatError> {
    let mut source = ArchiveSource::UnpackedDir {
        snap_dir,
        limits,
        remaining_budget: limits.max_total_uncompressed_bytes,
        entry_fps: record_fingerprints.then(BTreeMap::new),
    };
    open_from_source(&mut source, Some(ArchiveKind::Project), Some(limits.max_entries), collect_entries)
}

fn verify_and_read_overlay_snapshot_opts(
    overlay_dir: &ConfinedDir,
    fallback_dir: &ConfinedDir,
    limits: ZipLimits,
    collect_entries: bool,
    record_fingerprints: bool,
) -> Result<LoadedArchive, FormatError> {
    let mut source = ArchiveSource::UnpackedOverlay {
        overlay_dir,
        fallback_dir,
        limits,
        remaining_budget: limits.max_total_uncompressed_bytes,
        entry_fps: record_fingerprints.then(BTreeMap::new),
        overlay_paths: HashSet::new(),
    };
    open_from_source(&mut source, Some(ArchiveKind::Project), Some(limits.max_entries), collect_entries)
}

fn check_snapshot_project_dir(snap_dir: &ConfinedDir, fallback_dir: Option<&ConfinedDir>, verify_doc_crc: bool) -> Result<bool, FormatError> {
    let limits = native_archive_zip_limits();
    let mut remaining_budget = limits.max_total_uncompressed_bytes;
    let manifest_bytes =
        read_contained_file(snap_dir, MANIFEST_PATH, limits.max_entry_uncompressed_bytes.min(MAX_MANIFEST_BYTES), &mut remaining_budget)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|err| FormatError::InvalidZip { reason: format!("entry `{MANIFEST_PATH}` is not valid UTF-8: {err}") })?;
    let manifest = parse_and_validate_manifest(manifest_text)?;
    if manifest.kind != ArchiveKind::Project {
        return Ok(false);
    }
    if verify_doc_crc {
        let doc_bytes = match read_contained_file_if_exists(snap_dir, DOCUMENT_PATH, limits.max_entry_uncompressed_bytes, &mut remaining_budget)? {
            Some(bytes) => bytes,
            None => match fallback_dir {
                Some(fallback) => read_contained_file(fallback, DOCUMENT_PATH, limits.max_entry_uncompressed_bytes, &mut remaining_budget)?,
                None => return Err(FormatError::MissingArchiveEntry { path: String::from(DOCUMENT_PATH) }),
            },
        };
        return Ok(crc32fast::hash(&doc_bytes) == manifest.document_crc32);
    }
    let Some(doc_meta) = snap_dir.symlink_metadata_if_exists(Path::new(DOCUMENT_PATH)).map_err(|e| map_confined_err(e, DOCUMENT_PATH))? else {
        return Ok(false);
    };
    if doc_meta.is_symlink {
        snap_dir.verify_contained(Path::new(DOCUMENT_PATH)).map_err(|_| FormatError::UnsafePath { path: DOCUMENT_PATH.to_owned() })?;
        snap_dir.ensure_regular_file(Path::new(DOCUMENT_PATH)).map_err(|e| map_confined_err(e, DOCUMENT_PATH))?;
        let doc_bytes = read_contained_file(snap_dir, DOCUMENT_PATH, limits.max_entry_uncompressed_bytes, &mut remaining_budget)?;
        return Ok(doc_bytes.len() as u64 <= limits.max_entry_uncompressed_bytes);
    }
    Ok(doc_meta.is_file && doc_meta.len <= limits.max_entry_uncompressed_bytes)
}

#[derive(serde::Serialize, serde::Deserialize)]
struct UnpackedTxCommitRecord {
    format: String,
    version: u32,
    stage_paths: Vec<String>,
    prior_csv_paths: Vec<String>,
    new_csv_paths: Vec<String>,
}

struct TxDirGuard {
    root: ConfinedDir,
    active: bool,
}

impl TxDirGuard {
    fn new(root: &ConfinedDir) -> Result<Self, FormatError> {
        Ok(Self { root: root.try_clone().map_err(FormatError::from)?, active: true })
    }

    fn preserve_for_recovery(&mut self) {
        self.active = false;
    }

    fn finish(mut self) -> Result<(), FormatError> {
        self.active = false;
        if let Ok(tx_dir) = self.root.open_dir(Path::new(UNPACKED_TX_DIR))
            && tx_dir.symlink_metadata_if_exists(Path::new(UNPACKED_TX_COMMIT_MARKER)).ok().flatten().is_some()
        {
            tx_dir.remove_file(Path::new(UNPACKED_TX_COMMIT_MARKER)).map_err(FormatError::from)?;
        }
        self.root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(FormatError::from)?;
        let _ = self.root.sync_all();
        Ok(())
    }
}

impl Drop for TxDirGuard {
    fn drop(&mut self) {
        if self.active {
            if let Ok(tx_dir) = self.root.open_dir(Path::new(UNPACKED_TX_DIR)) {
                let _ = tx_dir.remove_file(Path::new(UNPACKED_TX_COMMIT_MARKER));
            }
            let _ = self.root.remove_dir_all(Path::new(UNPACKED_TX_DIR));
        }
    }
}

fn write_snapshot_dir(snap_dir: &ConfinedDir, entries: &[(&str, &[u8])]) -> Result<(), FormatError> {
    for &(rel, bytes) in entries {
        let (parent_rel, file_name) = split_rel_parent_and_name(rel)?;
        let target_dir = match parent_rel {
            Some(p) => snap_dir.create_dir_all_and_open(Path::new(p)).map_err(|err| map_confined_err(err, rel))?,
            None => snap_dir.try_clone().map_err(FormatError::from)?,
        };
        target_dir.write_new_file(Path::new(file_name), bytes).map_err(|err| map_confined_err(err, rel))?;
    }
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        if let Ok(Some(meta)) = snap_dir.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
        {
            let sub = snap_dir.open_dir(Path::new(subdir)).map_err(|err| map_confined_err(err, subdir))?;
            sub.sync_all().map_err(FormatError::from)?;
        }
    }
    snap_dir.sync_all().map_err(FormatError::from)
}

fn begin_unpacked_delta_tx(
    root: &ConfinedDir,
    entries: &[ArchiveEntry<'_>],
    writes: &[PlannedWrite],
    prior_state: &PriorUnpackedState,
) -> Result<TxDirGuard, FormatError> {
    let mut next_delta: Vec<(&str, &[u8])> = Vec::with_capacity(writes.len().saturating_add(1));
    let mut next_has_manifest = false;
    for write in writes {
        if let Some(entry) = entries.get(write.entry_idx) {
            if entry.path == MANIFEST_PATH {
                next_has_manifest = true;
            }
            next_delta.push((entry.path.as_str(), entry.bytes.as_ref()));
        }
    }
    if !next_has_manifest && let Some(manifest_entry) = entries.iter().find(|entry| entry.path == MANIFEST_PATH) {
        next_delta.push((MANIFEST_PATH, manifest_entry.bytes.as_ref()));
    }

    let prev_delta = if prior_state.valid_prior_snapshot {
        let mut prev: Vec<(&str, &[u8])> = Vec::with_capacity(writes.len().saturating_add(prior_state.prior_files.len()).saturating_add(1));
        let mut prev_has_manifest = false;
        for write in writes {
            if !write.in_prior_manifest {
                continue;
            }
            if let (Some(entry), PriorSnapshot::Existed(prior_bytes)) = (entries.get(write.entry_idx), &write.prior) {
                if entry.path == MANIFEST_PATH {
                    prev_has_manifest = true;
                }
                prev.push((entry.path.as_str(), prior_bytes.as_slice()));
            }
        }
        for (rel, file) in &prior_state.prior_files {
            if rel == MANIFEST_PATH {
                prev_has_manifest = true;
            }
            prev.push((rel.as_str(), file.bytes.as_slice()));
        }
        if !prev_has_manifest && let Some(manifest_entry) = entries.iter().find(|entry| entry.path == MANIFEST_PATH) {
            prev.push((MANIFEST_PATH, manifest_entry.bytes.as_ref()));
        }
        Some(prev)
    } else {
        None
    };

    if root.symlink_metadata_if_exists(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?.is_some() {
        root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
    }
    let tx_dir = root.create_dir_all_and_open(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
    let guard = TxDirGuard::new(root)?;
    let next_dir = tx_dir.create_dir_all_and_open(Path::new(UNPACKED_TX_NEXT_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_NEXT_DIR))?;
    write_snapshot_dir(&next_dir, &next_delta)?;
    if let Some(prev) = prev_delta.as_deref() {
        let prev_dir = tx_dir.create_dir_all_and_open(Path::new(UNPACKED_TX_PREV_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_PREV_DIR))?;
        write_snapshot_dir(&prev_dir, prev)?;
    }
    tx_dir.sync_all().map_err(FormatError::from)?;
    Ok(guard)
}

fn collect_csv_paths(entries: &[ArchiveEntry<'_>]) -> Vec<String> {
    entries.iter().map(|entry| &entry.path).filter(|rel| validate_tracked_subpath(rel)).cloned().collect()
}

fn write_unpacked_tx_commit_marker(
    root: &ConfinedDir,
    staged: &[StagedWrite],
    prior_paths: &[String],
    entries: &[ArchiveEntry<'_>],
) -> Result<(), FormatError> {
    let tx_dir = root.open_dir(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
    let record = UnpackedTxCommitRecord {
        format: String::from(UNPACKED_TX_FORMAT),
        version: 1,
        stage_paths: staged.iter().map(|s| s.stage_rel.clone()).collect(),
        prior_csv_paths: prior_paths.to_vec(),
        new_csv_paths: collect_csv_paths(entries),
    };
    let bytes = serde_json::to_vec(&record).map_err(|err| FormatError::Json(format!("serialize unpacked tx marker failed: {err}")))?;
    let write_guard = AtomicWriteGuard::default().with_refuse_readonly(false);
    let _ = tx_dir
        .write_atomic_guarded(Path::new(UNPACKED_TX_COMMIT_MARKER), &bytes, &write_guard)
        .map_err(|e| map_confined_err(e, UNPACKED_TX_COMMIT_MARKER))?;
    tx_dir.sync_all().map_err(FormatError::from)
}

/// Strictly validate that `rel` matches the staged sibling file naming convention created by
/// `stage_unpacked_entry_file` (`[sheets/|assets/].{stem}.stage.{pid}.{seq}`), preventing tampered
/// `.curvebook.tx/COMMITTING` markers from deleting `.git/` metadata or user files.
fn validate_unpacked_stage_rel_path(rel: &str) -> Result<(), FormatError> {
    validate_unpacked_relative_path(rel)?;
    let file_name = match rel.split_once('/') {
        None => rel,
        Some((dir, rest)) if matches!(dir, SHEETS_DIR | ASSETS_DIR) && !rest.contains('/') => rest,
        Some(_) => return Err(FormatError::UnsafePath { path: rel.to_owned() }),
    };
    let Some(without_dot) = file_name.strip_prefix('.') else {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    };
    let Some((before_seq, seq)) = without_dot.rsplit_once('.') else {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    };
    let Some((before_pid, pid)) = before_seq.rsplit_once('.') else {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    };
    let Some((stem, tag)) = before_pid.rsplit_once('.') else {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    };
    let valid_digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
    let valid_stem = !stem.is_empty()
        && stem.len() <= 48
        && stem != "."
        && stem != ".."
        && stem.chars().all(|ch| ch.is_ascii_alphanumeric() || matches!(ch, '.' | '-' | '_'));
    if tag != "stage" || !valid_digits(pid) || !valid_digits(seq) || !valid_stem {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    }
    Ok(())
}

fn remove_stage_rel_files(root: &ConfinedDir, stage_rels: &[String]) -> Result<(), FormatError> {
    for rel in stage_rels {
        validate_unpacked_stage_rel_path(rel)?;
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(rel))
            && !meta.is_symlink
            && meta.is_file
        {
            let _ = root.remove_file(Path::new(rel));
        }
    }
    Ok(())
}

fn install_recovered_snapshot(
    root: &ConfinedDir,
    entries: &[(String, Vec<u8>)],
    stale_candidates: &[String],
    keep_csv_paths: &[String],
) -> Result<(), FormatError> {
    let write_guard = AtomicWriteGuard::default().with_refuse_readonly(false);
    for (rel, bytes) in entries {
        verify_contained_entry(root, rel, false)?;
        let _ = root.write_atomic_guarded(Path::new(rel), bytes, &write_guard).map_err(|err| map_confined_err(err, rel))?;
    }
    let keep_set: HashSet<String> = keep_csv_paths.iter().cloned().collect();
    prune_stale_unpacked_files(root, stale_candidates, &keep_set)?;
    sync_unpacked_target_dirs(root)
}

fn reconcile_pending_unpacked_tx(root: &ConfinedDir) -> Result<bool, FormatError> {
    let Some(tx_is_dir) = ensure_non_symlink_subpath(root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)? else {
        return Ok(false);
    };
    if !tx_is_dir {
        return Err(FormatError::Io(format!("`{}` exists and is not a directory", root.display_root().join(UNPACKED_TX_DIR).display())));
    }
    let tx_dir = root.open_dir(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
    let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
    let Some(_marker_is_dir) = ensure_non_symlink_subpath(&tx_dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)? else {
        root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(FormatError::from)?;
        root.sync_all().map_err(FormatError::from)?;
        return Ok(true);
    };
    let cap = usize::try_from(crate::zip::MAX_ZIP_ENTRY_BYTES).unwrap_or(usize::MAX);
    let marker_bytes = tx_dir.read_regular_file_bytes(Path::new(UNPACKED_TX_COMMIT_MARKER), cap).map_err(|e| map_confined_err(e, &marker_rel))?;
    let record: UnpackedTxCommitRecord =
        serde_json::from_slice(&marker_bytes).map_err(|err| FormatError::Json(format!("unpacked transaction marker could not be parsed: {err}")))?;
    if record.format != UNPACKED_TX_FORMAT || record.version != 1 {
        return Err(FormatError::Io(String::from("unsupported unpacked transaction marker format")));
    }

    for rel in &record.stage_paths {
        validate_unpacked_stage_rel_path(rel)?;
    }
    let next_dir = validated_tx_subdir(&tx_dir, UNPACKED_TX_NEXT_DIR)?;
    let prev_dir = validated_tx_subdir(&tx_dir, UNPACKED_TX_PREV_DIR)?;

    let limits = native_archive_zip_limits();
    let mut primary_err: Option<FormatError> = None;
    let recovered = match next_dir {
        Some(ref next) => match verify_and_read_overlay_snapshot_opts(next, root, limits, true, false) {
            Ok(snap) => {
                install_recovered_snapshot(root, &snap.entries, &record.prior_csv_paths, &record.new_csv_paths)?;
                true
            }
            Err(err @ (FormatError::UnsupportedSchemaVersion { .. } | FormatError::InvalidArchiveKind { .. } | FormatError::UnsafePath { .. })) => {
                return Err(err);
            }
            Err(err) => {
                primary_err = Some(err);
                false
            }
        },
        None => false,
    };

    if !recovered {
        if let Some(prev) = prev_dir {
            let prev_snap = verify_and_read_overlay_snapshot_opts(&prev, root, limits, true, false)?;
            let mut prev_tracked: Vec<String> = prev_snap.manifest.sheets.into_iter().filter_map(|e| e.csv_path).collect();
            prev_tracked.extend(prev_snap.manifest.assets.into_iter().map(|e| e.path));
            install_recovered_snapshot(root, &prev_snap.entries, &record.new_csv_paths, &prev_tracked)?;
        } else if let Some(err) = primary_err {
            return Err(err);
        } else {
            return Err(FormatError::MissingArchiveEntry { path: format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_NEXT_DIR}/{MANIFEST_PATH}") });
        }
    }

    remove_stage_rel_files(root, &record.stage_paths)?;
    tx_dir.remove_file(Path::new(UNPACKED_TX_COMMIT_MARKER)).map_err(FormatError::from)?;
    root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(FormatError::from)?;
    root.sync_all().map_err(FormatError::from)?;
    Ok(true)
}

#[derive(Default)]
struct PriorUnpackedState {
    prior_tracked_paths: Vec<String>,
    prior_manifest_paths: HashSet<String>,
    valid_prior_snapshot: bool,
    unchanged_paths: HashSet<String>,
    prior_files: HashMap<String, PriorDiskFile>,
}

struct PlannedWrite {
    entry_idx: usize,
    prior: PriorSnapshot,
    perms: Option<ConfinedPermissions>,
    in_prior_manifest: bool,
}

fn record_prior_entry(
    rel: &str,
    file: PriorDiskFile,
    new_entries_map: &HashMap<&str, &[u8]>,
    unchanged_paths: &mut HashSet<String>,
    prior_files: &mut HashMap<String, PriorDiskFile>,
) {
    if file.is_regular_non_symlink && new_entries_map.get(rel) == Some(&file.bytes.as_slice()) {
        unchanged_paths.insert(rel.to_owned());
    } else {
        prior_files.insert(rel.to_owned(), file);
    }
}

fn read_prior_disk_file_if_exists(
    root: &ConfinedDir,
    rel: &str,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<Option<Result<PriorDiskFile, ()>>, FormatError> {
    let Some(meta) = root.symlink_metadata_if_exists(Path::new(rel)).map_err(|err| map_confined_err(err, rel))? else {
        return Ok(None);
    };
    match read_contained_file_if_exists(root, rel, max_entry_bytes, remaining_budget) {
        Ok(Some(bytes)) => {
            Ok(Some(Ok(PriorDiskFile { bytes, perms: Some(meta.permissions), is_regular_non_symlink: !meta.is_symlink && meta.is_file })))
        }
        Ok(None) => Ok(None),
        Err(err @ FormatError::UnsafePath { .. }) => Err(err),
        Err(_) => Ok(Some(Err(()))),
    }
}

fn take_or_read_prior_disk_file(
    root: &ConfinedDir,
    rel: &str,
    cached: Option<PriorDiskFile>,
    max_entry_bytes: u64,
    remaining_budget: &mut u64,
) -> Result<Option<Result<PriorDiskFile, ()>>, FormatError> {
    if let Some(file) = cached {
        let len = file.bytes.len() as u64;
        if len <= max_entry_bytes && len <= *remaining_budget {
            *remaining_budget = remaining_budget.saturating_sub(len);
            return Ok(Some(Ok(file)));
        }
        return Ok(Some(Err(())));
    }
    read_prior_disk_file_if_exists(root, rel, max_entry_bytes, remaining_budget)
}

fn collect_fallback_prior_tracked_paths(manifest_bytes: &[u8]) -> Result<Vec<String>, FormatError> {
    let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(manifest_bytes) else {
        return Ok(Vec::new());
    };
    if manifest.format != FORMAT_MAGIC || manifest.kind != ArchiveKind::Project {
        return Ok(Vec::new());
    }
    ensure_schema_version_supported(manifest.schema_version)?;
    let mut tracked: Vec<String> =
        manifest.sheets.into_iter().filter_map(|e| e.csv_path).filter(|rel| validate_sheet_csv_path(rel).is_ok()).collect();
    tracked.extend(manifest.assets.into_iter().map(|e| e.path).filter(|rel| validate_asset_rel_path(rel).is_ok()));
    Ok(tracked)
}

fn verify_and_read_prior_tracked_entries(
    root: &ConfinedDir,
    manifest: &ArchiveManifest,
    cached_doc: Option<PriorDiskFile>,
    new_entries_map: &HashMap<&str, &[u8]>,
    limits: ZipLimits,
    remaining_budget: &mut u64,
    state: &mut PriorUnpackedState,
) -> Result<bool, FormatError> {
    if limits.max_entries < 2 {
        return Ok(false);
    }
    let mut valid = true;
    match take_or_read_prior_disk_file(root, DOCUMENT_PATH, cached_doc, limits.max_entry_uncompressed_bytes, remaining_budget)? {
        Some(Ok(doc_file)) => {
            if crc32fast::hash(&doc_file.bytes) != manifest.document_crc32 {
                valid = false;
            }
            record_prior_entry(DOCUMENT_PATH, doc_file, new_entries_map, &mut state.unchanged_paths, &mut state.prior_files);
        }
        _ => valid = false,
    }

    let mut seen_paths = HashSet::with_capacity(manifest.sheets.len().saturating_add(manifest.assets.len()));
    let mut entry_count = 2_usize;
    for sheet in &manifest.sheets {
        let Some(csv_path) = &sheet.csv_path else {
            continue;
        };
        if !seen_paths.insert(csv_path.as_str()) || entry_count >= limits.max_entries {
            return Ok(false);
        }
        entry_count += 1;
        match read_prior_disk_file_if_exists(root, csv_path, limits.max_entry_uncompressed_bytes, remaining_budget)? {
            Some(Ok(csv_file)) => {
                if let Some(expected_crc) = sheet.crc32
                    && crc32fast::hash(&csv_file.bytes) != expected_crc
                {
                    valid = false;
                }
                record_prior_entry(csv_path, csv_file, new_entries_map, &mut state.unchanged_paths, &mut state.prior_files);
            }
            _ => valid = false,
        }
    }

    for asset in &manifest.assets {
        if !seen_paths.insert(asset.path.as_str()) || entry_count >= limits.max_entries {
            return Ok(false);
        }
        entry_count += 1;
        match read_prior_disk_file_if_exists(root, &asset.path, limits.max_entry_uncompressed_bytes, remaining_budget)? {
            Some(Ok(asset_file)) => {
                if asset_file.bytes.len() as u64 != asset.byte_len || crc32fast::hash(&asset_file.bytes) != asset.crc32 {
                    valid = false;
                }
                record_prior_entry(&asset.path, asset_file, new_entries_map, &mut state.unchanged_paths, &mut state.prior_files);
            }
            _ => valid = false,
        }
    }

    Ok(valid)
}

fn inspect_prior_unpacked_state(
    root: &ConfinedDir,
    new_entries_map: &HashMap<&str, &[u8]>,
    mut cached_root: Option<PreflightRootCache>,
    limits: ZipLimits,
) -> Result<PriorUnpackedState, FormatError> {
    let mut state = PriorUnpackedState::default();
    let mut remaining_budget = limits.max_total_uncompressed_bytes;
    let manifest_cap = limits.max_entry_uncompressed_bytes.min(MAX_MANIFEST_BYTES);
    let cached_manifest = cached_root.as_mut().and_then(|c| c.manifest.take());
    let cached_doc = cached_root.as_mut().and_then(|c| c.document.take());

    let Some(Ok(manifest_file)) = take_or_read_prior_disk_file(root, MANIFEST_PATH, cached_manifest, manifest_cap, &mut remaining_budget)? else {
        return Ok(state);
    };
    if let Some(version) = peek_json_schema_version(&manifest_file.bytes) {
        ensure_schema_version_supported(version)?;
    }

    let parsed_manifest = std::str::from_utf8(&manifest_file.bytes).ok().and_then(|text| parse_and_validate_manifest(text).ok());
    let Some(manifest) = parsed_manifest.filter(|m| m.kind == ArchiveKind::Project) else {
        state.prior_tracked_paths = collect_fallback_prior_tracked_paths(&manifest_file.bytes)?;
        record_prior_entry(MANIFEST_PATH, manifest_file, new_entries_map, &mut state.unchanged_paths, &mut state.prior_files);
        return Ok(state);
    };

    let mut tracked = Vec::with_capacity(manifest.sheets.len().saturating_add(manifest.assets.len()));
    tracked.extend(manifest.sheets.iter().filter_map(|e| e.csv_path.clone()));
    tracked.extend(manifest.assets.iter().map(|e| e.path.clone()));

    state.prior_manifest_paths.reserve(tracked.len().saturating_add(2));
    state.prior_manifest_paths.insert(String::from(MANIFEST_PATH));
    state.prior_manifest_paths.insert(String::from(DOCUMENT_PATH));
    for rel in &tracked {
        state.prior_manifest_paths.insert(rel.clone());
    }
    state.prior_tracked_paths = tracked;
    record_prior_entry(MANIFEST_PATH, manifest_file, new_entries_map, &mut state.unchanged_paths, &mut state.prior_files);

    state.valid_prior_snapshot =
        verify_and_read_prior_tracked_entries(root, &manifest, cached_doc, new_entries_map, limits, &mut remaining_budget, &mut state)?;
    Ok(state)
}

fn plan_unpacked_writes(
    root: &ConfinedDir,
    entries: &[ArchiveEntry<'_>],
    prior_state: &mut PriorUnpackedState,
) -> Result<Vec<PlannedWrite>, FormatError> {
    let mut writes = Vec::new();
    for (entry_idx, entry) in entries.iter().enumerate() {
        let rel = entry.path.as_str();
        if prior_state.unchanged_paths.contains(rel) {
            continue;
        }
        if let Some(prior_file) = prior_state.prior_files.remove(rel) {
            writes.push(PlannedWrite {
                entry_idx,
                prior: PriorSnapshot::Existed(prior_file.bytes),
                perms: prior_file.perms,
                in_prior_manifest: prior_state.prior_manifest_paths.contains(rel),
            });
            continue;
        }
        let (parent_rel, file_name) = split_rel_parent_and_name(rel)?;
        let parent_dir = match parent_rel {
            Some(p) => {
                if root.symlink_metadata_if_exists(Path::new(p)).map_err(|err| map_confined_err(err, rel))?.is_none() {
                    writes.push(PlannedWrite { entry_idx, prior: PriorSnapshot::DidNotExist, perms: None, in_prior_manifest: false });
                    continue;
                }
                root.open_dir(Path::new(p)).map_err(|err| map_confined_err(err, rel))?
            }
            None => root.try_clone().map_err(FormatError::from)?,
        };
        match inspect_existing_unpacked_entry_in(&parent_dir, file_name, entry.bytes.as_ref(), rel)? {
            ExistingEntryState::Unchanged => {}
            ExistingEntryState::NeedsWrite { prior, perms } => {
                writes.push(PlannedWrite { entry_idx, prior, perms, in_prior_manifest: prior_state.prior_manifest_paths.contains(rel) });
            }
        }
    }
    Ok(writes)
}

fn sync_unpacked_target_dirs(root: &ConfinedDir) -> Result<(), FormatError> {
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
        {
            let sub = root.open_dir(Path::new(subdir)).map_err(|e| map_confined_err(e, subdir))?;
            sub.sync_all().map_err(FormatError::from)?;
        }
    }
    root.sync_all().map_err(FormatError::from)
}

pub(super) enum PriorSnapshot {
    Existed(Vec<u8>),
    DidNotExist,
}

struct StagedWrite {
    rel: String,
    stage_rel: String,
    parent_dir: ConfinedDir,
    target_name: String,
    stage_name: String,
    prior: PriorSnapshot,
}

struct UnpackedStageGuard {
    staged: Vec<Option<(ConfinedDir, String)>>,
    active: bool,
}

impl UnpackedStageGuard {
    fn new(len: usize) -> Self {
        Self { staged: Vec::with_capacity(len), active: true }
    }

    fn push(&mut self, parent: ConfinedDir, stage_name: String) {
        self.staged.push(Some((parent, stage_name)));
    }

    fn take(&mut self, idx: usize) {
        if let Some(slot) = self.staged.get_mut(idx) {
            slot.take();
        }
    }

    #[cfg(test)]
    fn preserve_for_recovery(&mut self) {
        self.active = false;
    }
}

impl Drop for UnpackedStageGuard {
    fn drop(&mut self) {
        if !self.active {
            return;
        }
        for (parent, stage_name) in self.staged.iter().flatten() {
            let _ = parent.remove_file(Path::new(stage_name));
        }
    }
}

fn stage_rel_for_entry(entry_rel: &str, stage_file_name: &str) -> Result<String, FormatError> {
    let stage_rel = match entry_rel.rsplit_once('/') {
        Some((dir_prefix, _)) => format!("{dir_prefix}/{stage_file_name}"),
        None => stage_file_name.to_owned(),
    };
    validate_unpacked_relative_path(&stage_rel)?;
    Ok(stage_rel)
}

fn stage_planned_unpacked_entries(
    root: &ConfinedDir,
    entries: &[ArchiveEntry<'_>],
    writes: Vec<PlannedWrite>,
) -> Result<(Vec<StagedWrite>, UnpackedStageGuard), FormatError> {
    let mut staged = Vec::with_capacity(writes.len());
    let mut guard = UnpackedStageGuard::new(writes.len());

    for write in writes {
        let Some(entry) = entries.get(write.entry_idx) else {
            continue;
        };
        let rel = entry.path.as_str();
        let bytes = entry.bytes.as_ref();
        let (parent_rel, target_name) = split_rel_parent_and_name(rel)?;
        let parent_dir = match parent_rel {
            Some(p) => root.create_dir_all_and_open(Path::new(p)).map_err(|err| map_confined_err(err, rel))?,
            None => root.try_clone().map_err(FormatError::from)?,
        };

        let (stage_name, stage_rel) = stage_unpacked_entry_file(&parent_dir, target_name, rel, bytes, write.perms)?;
        guard.push(parent_dir.try_clone().map_err(FormatError::from)?, stage_name.clone());
        staged.push(StagedWrite { rel: rel.to_owned(), stage_rel, parent_dir, target_name: target_name.to_owned(), stage_name, prior: write.prior });
    }

    Ok((staged, guard))
}

pub(super) enum ExistingEntryState {
    Unchanged,
    NeedsWrite { prior: PriorSnapshot, perms: Option<ConfinedPermissions> },
}

#[cfg(test)]
pub(super) fn inspect_existing_unpacked_entry(target: &Path, new_bytes: &[u8]) -> Result<ExistingEntryState, FormatError> {
    let parent_path = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target.file_name().and_then(|s| s.to_str()).ok_or_else(|| FormatError::UnsafePath { path: target.display().to_string() })?;
    let parent = ConfinedDir::open_ambient(parent_path).map_err(FormatError::from)?;
    inspect_existing_unpacked_entry_in(&parent, file_name, new_bytes, file_name)
}

fn inspect_existing_unpacked_entry_in(parent: &ConfinedDir, file_name: &str, new_bytes: &[u8], rel: &str) -> Result<ExistingEntryState, FormatError> {
    let max_entry = usize::try_from(MAX_ARCHIVE_ENTRY_BYTES).unwrap_or(usize::MAX);
    let target_rel = Path::new(file_name);
    match parent.symlink_metadata_if_exists(target_rel) {
        Ok(Some(meta)) => {
            if !meta.is_symlink
                && meta.is_file
                && meta.len == new_bytes.len() as u64
                && new_bytes.len() <= max_entry
                && let Ok(existing) = parent.read_regular_file_bytes(target_rel, new_bytes.len())
            {
                if existing == new_bytes {
                    return Ok(ExistingEntryState::Unchanged);
                }
                return Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(existing), perms: Some(meta.permissions) });
            }
            let existing = parent.read_regular_file_bytes(target_rel, max_entry).map_err(|e| map_confined_err(e, rel))?;
            Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(existing), perms: Some(meta.permissions) })
        }
        Ok(None) => Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::DidNotExist, perms: None }),
        Err(err) => Err(map_confined_err(err, rel)),
    }
}

fn commit_staged_unpacked_entries_with_rollback<F, R>(
    staged: &[StagedWrite],
    guard: &mut UnpackedStageGuard,
    tx_guard: &mut TxDirGuard,
    on_commit_entry: &mut F,
    mut restore_file: R,
) -> Result<(), FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&ConfinedDir, &str, &[u8]) -> Result<(), FormatError>,
{
    for (idx, item) in staged.iter().enumerate() {
        let rename_res: Result<(), String> = match on_commit_entry(&item.rel) {
            MidCommitDirective::Proceed => {
                item.parent_dir.rename_entry(Path::new(&item.stage_name), Path::new(&item.target_name)).map_err(|err| err.to_string())
            }
            MidCommitDirective::FailRollback(err) => Err(err.to_string()),
            #[cfg(test)]
            MidCommitDirective::SimulateCrash => {
                guard.preserve_for_recovery();
                tx_guard.preserve_for_recovery();
                return Err(FormatError::Io(String::from("simulated abrupt crash mid-commit")));
            }
        };
        if let Err(err) = rename_res {
            let committed = staged.get(..idx).unwrap_or(staged);
            if let Err(rollback_failures) = rollback_unpacked_commits(committed, &mut restore_file) {
                tx_guard.preserve_for_recovery();
                return Err(FormatError::Io(format!(
                    "unpacked commit failed at `{}` ({err}); rollback also failed ({}); preserved `{UNPACKED_TX_DIR}` recovery snapshot",
                    item.rel,
                    rollback_failures.join("; ")
                )));
            }
            return Err(FormatError::Io(err));
        }
        guard.take(idx);
    }
    Ok(())
}

fn rollback_unpacked_commits<R>(committed: &[StagedWrite], restore_file: &mut R) -> Result<(), Vec<String>>
where
    R: FnMut(&ConfinedDir, &str, &[u8]) -> Result<(), FormatError>,
{
    let mut failures = Vec::new();
    for item in committed.iter().rev() {
        match &item.prior {
            PriorSnapshot::Existed(bytes) => {
                if let Err(err) = restore_file(&item.parent_dir, &item.target_name, bytes) {
                    failures.push(format!("{}: {err}", item.rel));
                }
            }
            PriorSnapshot::DidNotExist => {
                if let Err(err) = item.parent_dir.remove_file(Path::new(&item.target_name)) {
                    let is_not_found = matches!(&err, PlatformError::Io { message, .. } if message.to_ascii_lowercase().contains("not found") || message.to_ascii_lowercase().contains("no such file"));
                    if !is_not_found {
                        failures.push(format!("{}: {err}", item.rel));
                    }
                }
            }
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(failures) }
}

fn prune_stale_unpacked_files(root: &ConfinedDir, prior_paths: &[String], expected_paths: &HashSet<String>) -> Result<(), FormatError> {
    for rel in prior_paths {
        if expected_paths.contains(rel) || !validate_tracked_subpath(rel) {
            continue;
        }
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(rel))
            && !meta.is_symlink
            && meta.is_file
        {
            root.remove_file(Path::new(rel)).map_err(|e| map_confined_err(e, rel))?;
        }
    }

    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        let has_outputs = expected_paths.iter().any(|p| p.starts_with(&format!("{subdir}/")));
        if !has_outputs
            && let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
        {
            // `remove_dir` succeeds only when empty, preserving any user-managed files inside the subdirectory.
            let _ = root.remove_dir(Path::new(subdir));
        }
    }
    Ok(())
}
