//! Unpacked `.curvebook.d/` directory read/write, symlink containment,
//! transactional staging, rollback, and crash recovery.

use std::collections::HashSet;
use std::fs::{OpenOptions, Permissions};
use std::io::Write;
#[cfg(unix)]
use std::os::unix::fs::OpenOptionsExt as _;
use std::path::{Path, PathBuf};

use curvebook_doc::ProjectDocument;

use crate::error::FormatError;
use crate::zip::{ZipLimits, sanitize_zip_path};

use super::io::{
    ArchiveSource, LoadedArchive, build_archive_entries, clamp_peek_schema_version, ensure_schema_version_supported, open_from_source,
    peek_json_schema_version, platform_read_regular_file, platform_sync_dir, platform_write_atomic,
};
use super::streaming::DocumentSchemaPeek;
use super::{
    ASSETS_DIR, ArchiveKind, ArchiveManifest, DOCUMENT_PATH, FORMAT_MAGIC, MANIFEST_PATH, MAX_ARCHIVE_ENTRY_BYTES, SHEETS_DIR,
    native_archive_zip_limits, parse_and_validate_manifest, validate_asset_rel_path, validate_sheet_csv_path, validate_tracked_subpath,
};

pub(super) const UNPACKED_TX_DIR: &str = ".curvebook.tx";
pub(super) const UNPACKED_TX_NEXT_DIR: &str = "next";
pub(super) const UNPACKED_TX_PREV_DIR: &str = "prev";
pub(super) const UNPACKED_TX_COMMIT_MARKER: &str = "COMMITTING";
const UNPACKED_TX_FORMAT: &str = "curvebook-unpacked-tx";

fn stage_unpacked_entry_file(
    parent: &Path,
    target: &Path,
    rel: &str,
    bytes: &[u8],
    existing_perms: Option<Permissions>,
) -> Result<(PathBuf, String), FormatError> {
    let staged = curvebook_platform::fs::write_staged_sibling(parent, target, "stage", bytes, existing_perms)?;
    let stage_rel = stage_rel_for_entry(rel, staged.path())?;
    Ok((staged.into_path(), stage_rel))
}

/// Inspect any existing unpacked `.curvebook.d/` directory at `dir` (and any pending crash
/// recovery snapshots under `.curvebook.tx/`) and refuse if any `schema_version` exceeds
/// [`curvebook_doc::CURRENT_SCHEMA_VERSION`].
pub fn ensure_existing_unpacked_dir_not_newer(dir: &Path) -> Result<(), FormatError> {
    match std::fs::metadata(dir) {
        Ok(meta) if meta.is_dir() => {
            let canon_root = std::fs::canonicalize(dir).map_err(|err| FormatError::io_context("failed to resolve directory", dir, &err))?;
            ensure_existing_unpacked_not_newer(&canon_root)
        }
        Ok(_) => Ok(()),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(err) => Err(FormatError::io_context("failed to inspect directory", dir, &err)),
    }
}

/// Return `true` when `path` is an existing directory containing a valid unpacked `.curvebook.d/`
/// project manifest and document payload (rejecting template archives and escaping symlinks).
#[must_use]
pub fn is_unpacked_project_dir(path: &Path) -> bool {
    check_unpacked_project_dir(path).unwrap_or(false)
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
    save_project_unpacked_dir_driven_with_rollback(doc, dir, on_commit_entry, platform_write_atomic)
}

pub(super) fn save_project_unpacked_dir_driven_with_rollback<F, R>(
    doc: &ProjectDocument,
    dir: &Path,
    mut on_commit_entry: F,
    restore_file: R,
) -> Result<(), FormatError>
where
    F: FnMut(&str) -> MidCommitDirective,
    R: FnMut(&Path, &[u8]) -> Result<(), FormatError>,
{
    let entries = build_archive_entries(doc, ArchiveKind::Project)?;
    ensure_dir_exists(dir)?;
    let canon_root = std::fs::canonicalize(dir).map_err(|err| FormatError::io_context("failed to resolve directory", dir, &err))?;
    preflight_unpacked_save(&canon_root, &entries)?;
    reconcile_pending_unpacked_tx(&canon_root)?;

    let prior_paths = collect_prior_manifest_csv_paths(&canon_root)?;
    let expected_paths: HashSet<String> = entries.iter().map(|(rel, _)| rel.clone()).collect();
    if !unpacked_changes_needed(&canon_root, &entries, &prior_paths, &expected_paths)? {
        return Ok(());
    }

    let prev_entries = capture_prior_snapshot_entries(&canon_root, native_archive_zip_limits());
    let mut tx_guard = begin_unpacked_tx(&canon_root, &entries, prev_entries.as_deref())?;

    let sheets_dir = canon_root.join(SHEETS_DIR);
    let sheets_existed_before = std::fs::symlink_metadata(&sheets_dir).is_ok();
    let assets_dir = canon_root.join(ASSETS_DIR);
    let assets_existed_before = std::fs::symlink_metadata(&assets_dir).is_ok();
    let cleanup_new_dirs = || {
        if !sheets_existed_before {
            let _ = std::fs::remove_dir(&sheets_dir);
        }
        if !assets_existed_before {
            let _ = std::fs::remove_dir(&assets_dir);
        }
    };

    let (staged, mut stage_guard) = match stage_changed_unpacked_entries(&canon_root, &entries) {
        Ok(res) => res,
        Err(err) => {
            cleanup_new_dirs();
            return Err(err);
        }
    };

    if let Err(err) = write_unpacked_tx_commit_marker(&canon_root, &staged, &prior_paths, &entries) {
        drop(stage_guard);
        cleanup_new_dirs();
        return Err(err);
    }

    if let Err(err) = commit_staged_unpacked_entries_with_rollback(&staged, &mut stage_guard, &mut tx_guard, &mut on_commit_entry, restore_file) {
        drop(stage_guard);
        cleanup_new_dirs();
        return Err(err);
    }

    prune_stale_unpacked_files(&canon_root, &prior_paths, &expected_paths)?;
    sync_unpacked_target_dirs(&canon_root)?;
    tx_guard.finish()?;
    platform_sync_dir(&canon_root)
}

/// Read and validate an unpacked `.curvebook.d/` project directory, enforcing strict relative-path
/// containment, symlink boundaries, CRC-32 verification, size caps, and schema migration.
pub fn open_project_unpacked_dir(dir: &Path) -> Result<ProjectDocument, FormatError> {
    open_project_unpacked_dir_with_warnings(dir).map(|(doc, _)| doc)
}

/// Read and validate an unpacked `.curvebook.d/` project directory, returning both the validated
/// [`ProjectDocument`] and any non-fatal load warnings (such as cleared dangling selection IDs).
pub fn open_project_unpacked_dir_with_warnings(dir: &Path) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    if !std::fs::metadata(dir).map_err(|err| FormatError::io_context("failed to inspect directory", dir, &err))?.is_dir() {
        return Err(FormatError::Io(format!("`{}` is not a directory", dir.display())));
    }
    let canon_root = std::fs::canonicalize(dir).map_err(|err| FormatError::io_context("failed to resolve directory", dir, &err))?;
    let limits = native_archive_zip_limits();
    match inspect_pending_tx_state(&canon_root)? {
        PendingUnpackedTx::None => open_validated_unpacked_snapshot_with_warnings(&canon_root, limits),
        PendingUnpackedTx::Committing { next_dir, prev_dir } => match open_validated_unpacked_snapshot_with_warnings(&next_dir, limits) {
            Ok(pair) => Ok(pair),
            Err(err @ (FormatError::UnsupportedSchemaVersion { .. } | FormatError::InvalidArchiveKind { .. } | FormatError::UnsafePath { .. })) => {
                Err(err)
            }
            Err(next_err) => {
                if let Some(prev) = prev_dir
                    && let Ok(pair) = open_validated_unpacked_snapshot_with_warnings(&prev, limits)
                {
                    return Ok(pair);
                }
                Err(next_err)
            }
        },
    }
}

fn check_unpacked_project_dir(path: &Path) -> Result<bool, FormatError> {
    if !std::fs::metadata(path).map(|m| m.is_dir()).unwrap_or(false) {
        return Ok(false);
    }
    let canon_root = std::fs::canonicalize(path)?;
    match inspect_pending_tx_state(&canon_root)? {
        PendingUnpackedTx::None => check_snapshot_project_dir(&canon_root, false),
        PendingUnpackedTx::Committing { next_dir, prev_dir } => {
            if check_snapshot_project_dir(&next_dir, true).unwrap_or(false) {
                return Ok(true);
            }
            if let Some(prev) = prev_dir {
                return check_snapshot_project_dir(&prev, true);
            }
            Ok(false)
        }
    }
}

fn ensure_dir_exists(dir: &Path) -> Result<(), FormatError> {
    match std::fs::symlink_metadata(dir) {
        Ok(_) => {
            if !std::fs::metadata(dir).map_err(|err| FormatError::io_context("failed to inspect directory", dir, &err))?.is_dir() {
                return Err(FormatError::Io(format!("`{}` exists and is not a directory", dir.display())));
            }
            Ok(())
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            std::fs::create_dir_all(dir).map_err(|err| FormatError::io_context("failed to create directory", dir, &err))?;
            Ok(())
        }
        Err(err) => Err(FormatError::io_context("failed to inspect directory", dir, &err)),
    }
}

fn validate_unpacked_relative_path(raw: &str) -> Result<(), FormatError> {
    let clean = sanitize_zip_path(raw)?;
    if clean.ends_with('/') {
        return Err(FormatError::UnsafePath { path: raw.to_owned() });
    }
    Ok(())
}

fn check_symlink_contained(cur: &Path, canon_root: &Path, rel: &str) -> Result<(), FormatError> {
    let Ok(resolved) = std::fs::canonicalize(cur) else {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    };
    if !resolved.starts_with(canon_root) {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    }
    Ok(())
}

fn resolve_contained_path(canon_root: &Path, rel: &str, must_exist: bool) -> Result<PathBuf, FormatError> {
    validate_unpacked_relative_path(rel)?;
    let mut cur = canon_root.to_path_buf();
    let mut parts = rel.split('/').peekable();
    while let Some(seg) = parts.next() {
        let is_last = parts.peek().is_none();
        cur.push(seg);
        match std::fs::symlink_metadata(&cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() {
                    check_symlink_contained(&cur, canon_root, rel)?;
                }
                if !is_last && !std::fs::metadata(&cur).map(|m| m.is_dir()).unwrap_or(false) {
                    return Err(if must_exist {
                        FormatError::MissingArchiveEntry { path: rel.to_owned() }
                    } else {
                        FormatError::Io(format!("path component `{}` for `{rel}` is not a directory", cur.display()))
                    });
                }
                if is_last && !must_exist && std::fs::metadata(&cur).is_ok_and(|m| !m.is_file()) {
                    return Err(FormatError::Io(format!("target path `{rel}` exists and is not a regular file")));
                }
            }
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                if must_exist {
                    return Err(FormatError::MissingArchiveEntry { path: rel.to_owned() });
                }
                for rest in parts {
                    cur.push(rest);
                }
                return Ok(cur);
            }
            Err(err) => return Err(FormatError::Io(err.to_string())),
        }
    }
    if let Ok(resolved) = std::fs::canonicalize(&cur)
        && !resolved.starts_with(canon_root)
    {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    }
    Ok(cur)
}

pub(super) fn read_contained_file(canon_root: &Path, rel: &str, max_entry_bytes: u64, remaining_budget: &mut u64) -> Result<Vec<u8>, FormatError> {
    let resolved = resolve_contained_path(canon_root, rel, true)?;
    let entry_cap = max_entry_bytes.min(*remaining_budget);
    let cap_usize = usize::try_from(entry_cap).unwrap_or(usize::MAX);
    let buf = match platform_read_regular_file(&resolved, cap_usize) {
        Ok(bytes) => bytes,
        Err(FormatError::FileTooLarge { actual_bytes: Some(actual), .. }) => {
            return Err(FormatError::ZipBomb { reason: format!("entry `{rel}` size {actual} exceeds security limit {entry_cap}") });
        }
        Err(FormatError::FileTooLarge { actual_bytes: None, .. }) => {
            return Err(FormatError::ZipBomb { reason: format!("entry `{rel}` payload exceeds security limit") });
        }
        Err(err) => return Err(err),
    };
    *remaining_budget = remaining_budget.saturating_sub(buf.len() as u64);
    Ok(buf)
}

fn check_subdir_symlinks_contained(canon_root: &Path, subdir: &str) -> Result<(), FormatError> {
    let dir_path = canon_root.join(subdir);
    if let Ok(meta) = std::fs::symlink_metadata(&dir_path) {
        if meta.file_type().is_symlink() {
            check_symlink_contained(&dir_path, canon_root, subdir)?;
        } else if meta.is_dir() {
            for entry in std::fs::read_dir(&dir_path)? {
                let entry = entry?;
                if entry.file_type()?.is_symlink() {
                    let rel = format!("{subdir}/{}", entry.file_name().to_string_lossy());
                    check_symlink_contained(&entry.path(), canon_root, &rel)?;
                }
            }
        }
    }
    Ok(())
}

fn preflight_unpacked_save(canon_root: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), FormatError> {
    ensure_existing_unpacked_not_newer(canon_root)?;
    for (rel, _) in entries {
        resolve_contained_path(canon_root, rel, false)?;
    }
    check_subdir_symlinks_contained(canon_root, SHEETS_DIR)?;
    check_subdir_symlinks_contained(canon_root, ASSETS_DIR)?;
    Ok(())
}

fn ensure_non_symlink_subpath(parent: &Path, child_name: &str, rel_label: &str) -> Result<Option<PathBuf>, FormatError> {
    let path = parent.join(child_name);
    match std::fs::symlink_metadata(&path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() {
                return Err(FormatError::UnsafePath { path: rel_label.to_owned() });
            }
            Ok(Some(path))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(err) => Err(FormatError::Io(err.to_string())),
    }
}

fn ensure_unpacked_metadata_files_not_newer(dir_root: &Path, allow_corrupt_json: bool) -> Result<(), FormatError> {
    let cap = usize::try_from(MAX_ARCHIVE_ENTRY_BYTES).unwrap_or(usize::MAX);
    for rel in [MANIFEST_PATH, DOCUMENT_PATH] {
        let resolved = match resolve_contained_path(dir_root, rel, true) {
            Ok(path) => path,
            Err(FormatError::MissingArchiveEntry { .. }) => continue,
            Err(err) => return Err(err),
        };
        let bytes = platform_read_regular_file(&resolved, cap)?;
        if bytes.is_empty() {
            continue;
        }
        match serde_json::from_slice::<DocumentSchemaPeek>(&bytes) {
            Ok(peek) => {
                if let Some(version) = peek.schema_version.map(clamp_peek_schema_version) {
                    ensure_schema_version_supported(version)?;
                }
            }
            Err(_) if allow_corrupt_json => continue,
            Err(err) => {
                return Err(FormatError::Json(format!("existing unpacked `{rel}` could not be parsed while checking schema version: {err}")));
            }
        }
    }
    Ok(())
}

fn ensure_existing_unpacked_not_newer(canon_root: &Path) -> Result<(), FormatError> {
    let tx_dir = ensure_non_symlink_subpath(canon_root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)?;
    let tx_commit_active = match tx_dir.as_ref() {
        Some(dir) if std::fs::metadata(dir).map(|m| m.is_dir()).unwrap_or(false) => {
            let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
            ensure_non_symlink_subpath(dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)?.is_some()
        }
        _ => false,
    };
    ensure_unpacked_metadata_files_not_newer(canon_root, tx_commit_active)?;
    let Some(tx_dir) = tx_dir else {
        return Ok(());
    };
    if !std::fs::metadata(&tx_dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Ok(());
    }
    for sub in [UNPACKED_TX_NEXT_DIR, UNPACKED_TX_PREV_DIR] {
        if let Some(canon_sub) = validated_tx_subdir(canon_root, &tx_dir, sub)? {
            ensure_unpacked_metadata_files_not_newer(&canon_sub, true)?;
        }
    }
    Ok(())
}

enum PendingUnpackedTx {
    None,
    Committing { next_dir: PathBuf, prev_dir: Option<PathBuf> },
}

fn validated_tx_subdir(canon_root: &Path, tx_dir: &Path, name: &str) -> Result<Option<PathBuf>, FormatError> {
    let rel = format!("{UNPACKED_TX_DIR}/{name}");
    let Some(sub) = ensure_non_symlink_subpath(tx_dir, name, &rel)? else {
        return Ok(None);
    };
    if !std::fs::metadata(&sub).map(|m| m.is_dir()).unwrap_or(false) {
        return Ok(None);
    }
    let canon_sub = std::fs::canonicalize(&sub)?;
    if !canon_sub.starts_with(canon_root) {
        return Err(FormatError::UnsafePath { path: rel });
    }
    Ok(Some(canon_sub))
}

fn inspect_pending_tx_state(canon_root: &Path) -> Result<PendingUnpackedTx, FormatError> {
    let Some(tx_dir) = ensure_non_symlink_subpath(canon_root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)? else {
        return Ok(PendingUnpackedTx::None);
    };
    if !std::fs::metadata(&tx_dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Ok(PendingUnpackedTx::None);
    }
    let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
    let Some(marker) = ensure_non_symlink_subpath(&tx_dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)? else {
        return Ok(PendingUnpackedTx::None);
    };
    if !std::fs::metadata(&marker).map(|m| m.is_file()).unwrap_or(false) {
        return Ok(PendingUnpackedTx::None);
    }
    let next_dir = validated_tx_subdir(canon_root, &tx_dir, UNPACKED_TX_NEXT_DIR)?
        .ok_or_else(|| FormatError::MissingArchiveEntry { path: format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_NEXT_DIR}/{MANIFEST_PATH}") })?;
    let prev_dir = validated_tx_subdir(canon_root, &tx_dir, UNPACKED_TX_PREV_DIR)?;
    Ok(PendingUnpackedTx::Committing { next_dir, prev_dir })
}

fn verify_and_read_snapshot(canon_snap: &Path, limits: ZipLimits, collect_entries: bool) -> Result<LoadedArchive, FormatError> {
    let mut source = ArchiveSource::UnpackedDir { canon_snap, limits, remaining_budget: limits.max_total_uncompressed_bytes };
    open_from_source(&mut source, Some(ArchiveKind::Project), Some(limits.max_entries), collect_entries)
}

fn open_validated_unpacked_snapshot_with_warnings(canon_snap: &Path, limits: ZipLimits) -> Result<(ProjectDocument, Vec<String>), FormatError> {
    verify_and_read_snapshot(canon_snap, limits, false).map(|snap| (snap.doc, snap.warnings))
}

fn check_snapshot_project_dir(canon_snap: &Path, verify_doc_crc: bool) -> Result<bool, FormatError> {
    let limits = native_archive_zip_limits();
    let mut remaining_budget = limits.max_total_uncompressed_bytes;
    let manifest_bytes = read_contained_file(canon_snap, MANIFEST_PATH, limits.max_entry_uncompressed_bytes, &mut remaining_budget)?;
    let manifest_text = std::str::from_utf8(&manifest_bytes)
        .map_err(|err| FormatError::InvalidZip { reason: format!("entry `{MANIFEST_PATH}` is not valid UTF-8: {err}") })?;
    let manifest = parse_and_validate_manifest(manifest_text)?;
    if manifest.kind != ArchiveKind::Project {
        return Ok(false);
    }
    if verify_doc_crc {
        let doc_bytes = read_contained_file(canon_snap, DOCUMENT_PATH, limits.max_entry_uncompressed_bytes, &mut remaining_budget)?;
        return Ok(crc32fast::hash(&doc_bytes) == manifest.document_crc32);
    }
    let doc_path = resolve_contained_path(canon_snap, DOCUMENT_PATH, true)?;
    let doc_meta = std::fs::metadata(doc_path)?;
    Ok(doc_meta.is_file() && doc_meta.len() <= limits.max_entry_uncompressed_bytes)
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
    root_dir: PathBuf,
    tx_dir: PathBuf,
    active: bool,
}

impl TxDirGuard {
    fn new(root_dir: &Path, tx_dir: PathBuf) -> Self {
        Self { root_dir: root_dir.to_path_buf(), tx_dir, active: true }
    }

    fn preserve_for_recovery(&mut self) {
        self.active = false;
    }

    fn finish(mut self) -> Result<(), FormatError> {
        self.active = false;
        let marker = self.tx_dir.join(UNPACKED_TX_COMMIT_MARKER);
        if std::fs::symlink_metadata(&marker).is_ok() {
            std::fs::remove_file(&marker)?;
        }
        std::fs::remove_dir_all(&self.tx_dir)?;
        let _ = platform_sync_dir(&self.root_dir);
        Ok(())
    }
}

impl Drop for TxDirGuard {
    fn drop(&mut self) {
        if self.active {
            let marker = self.tx_dir.join(UNPACKED_TX_COMMIT_MARKER);
            let _ = std::fs::remove_file(&marker);
            let _ = std::fs::remove_dir_all(&self.tx_dir);
        }
    }
}

fn write_snapshot_dir(snap_dir: &Path, entries: &[(String, Vec<u8>)]) -> Result<(), FormatError> {
    std::fs::create_dir_all(snap_dir)?;
    for (rel, bytes) in entries {
        validate_unpacked_relative_path(rel)?;
        let target = snap_dir.join(rel);
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut opts = OpenOptions::new();
        opts.write(true).create_new(true);
        #[cfg(unix)]
        opts.mode(0o644);
        let mut file = opts.open(&target)?;
        file.write_all(bytes)?;
        file.sync_all()?;
    }
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        let sub_path = snap_dir.join(subdir);
        if std::fs::symlink_metadata(&sub_path).is_ok_and(|m| m.is_dir()) {
            platform_sync_dir(&sub_path)?;
        }
    }
    platform_sync_dir(snap_dir)
}

fn capture_prior_snapshot_entries(canon_root: &Path, limits: ZipLimits) -> Option<Vec<(String, Vec<u8>)>> {
    verify_and_read_snapshot(canon_root, limits, true).ok().map(|snap| snap.entries)
}

fn begin_unpacked_tx(
    canon_root: &Path,
    entries: &[(String, Vec<u8>)],
    prev_entries: Option<&[(String, Vec<u8>)]>,
) -> Result<TxDirGuard, FormatError> {
    let tx_dir = canon_root.join(UNPACKED_TX_DIR);
    if std::fs::symlink_metadata(&tx_dir).is_ok() {
        std::fs::remove_dir_all(&tx_dir)?;
    }
    std::fs::create_dir_all(&tx_dir)?;
    let guard = TxDirGuard::new(canon_root, tx_dir.clone());
    write_snapshot_dir(&tx_dir.join(UNPACKED_TX_NEXT_DIR), entries)?;
    if let Some(prev) = prev_entries {
        write_snapshot_dir(&tx_dir.join(UNPACKED_TX_PREV_DIR), prev)?;
    }
    platform_sync_dir(&tx_dir)?;
    Ok(guard)
}

fn collect_csv_paths(entries: &[(String, Vec<u8>)]) -> Vec<String> {
    entries.iter().map(|(rel, _)| rel).filter(|rel| validate_tracked_subpath(rel)).cloned().collect()
}

fn write_unpacked_tx_commit_marker(
    canon_root: &Path,
    staged: &[StagedWrite],
    prior_paths: &[String],
    entries: &[(String, Vec<u8>)],
) -> Result<(), FormatError> {
    let tx_dir = canon_root.join(UNPACKED_TX_DIR);
    let record = UnpackedTxCommitRecord {
        format: String::from(UNPACKED_TX_FORMAT),
        version: 1,
        stage_paths: staged.iter().map(|s| s.stage_rel.clone()).collect(),
        prior_csv_paths: prior_paths.to_vec(),
        new_csv_paths: collect_csv_paths(entries),
    };
    let bytes = serde_json::to_vec(&record).map_err(|err| FormatError::Json(format!("serialize unpacked tx marker failed: {err}")))?;
    platform_write_atomic(&tx_dir.join(UNPACKED_TX_COMMIT_MARKER), &bytes)?;
    platform_sync_dir(&tx_dir)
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

fn remove_stage_rel_files(canon_root: &Path, stage_rels: &[String]) -> Result<(), FormatError> {
    for rel in stage_rels {
        validate_unpacked_stage_rel_path(rel)?;
        let path = resolve_contained_path(canon_root, rel, false)?;
        if let Ok(meta) = std::fs::symlink_metadata(&path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            let _ = std::fs::remove_file(path);
        }
    }
    Ok(())
}

fn install_recovered_snapshot(
    canon_root: &Path,
    entries: &[(String, Vec<u8>)],
    stale_candidates: &[String],
    keep_csv_paths: &[String],
) -> Result<(), FormatError> {
    for (rel, bytes) in entries {
        let target = resolve_contained_path(canon_root, rel, false)?;
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        platform_write_atomic(&target, bytes)?;
    }
    let keep_set: HashSet<String> = keep_csv_paths.iter().cloned().collect();
    prune_stale_unpacked_files(canon_root, stale_candidates, &keep_set)?;
    sync_unpacked_target_dirs(canon_root)
}

fn reconcile_pending_unpacked_tx(canon_root: &Path) -> Result<(), FormatError> {
    let Some(tx_dir) = ensure_non_symlink_subpath(canon_root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)? else {
        return Ok(());
    };
    if !std::fs::metadata(&tx_dir).map(|m| m.is_dir()).unwrap_or(false) {
        return Err(FormatError::Io(format!("`{}` exists and is not a directory", tx_dir.display())));
    }
    let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
    let Some(marker) = ensure_non_symlink_subpath(&tx_dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)? else {
        std::fs::remove_dir_all(&tx_dir)?;
        return platform_sync_dir(canon_root);
    };
    let cap = usize::try_from(crate::zip::MAX_ZIP_ENTRY_BYTES).unwrap_or(usize::MAX);
    let marker_bytes = platform_read_regular_file(&marker, cap)?;
    let record: UnpackedTxCommitRecord =
        serde_json::from_slice(&marker_bytes).map_err(|err| FormatError::Json(format!("unpacked transaction marker could not be parsed: {err}")))?;
    if record.format != UNPACKED_TX_FORMAT || record.version != 1 {
        return Err(FormatError::Io(String::from("unsupported unpacked transaction marker format")));
    }

    for rel in &record.stage_paths {
        validate_unpacked_stage_rel_path(rel)?;
    }
    let next_dir = validated_tx_subdir(canon_root, &tx_dir, UNPACKED_TX_NEXT_DIR)?;
    let prev_dir = validated_tx_subdir(canon_root, &tx_dir, UNPACKED_TX_PREV_DIR)?;

    let limits = native_archive_zip_limits();
    let mut primary_err: Option<FormatError> = None;
    let recovered = match next_dir {
        Some(ref next) => match verify_and_read_snapshot(next, limits, true) {
            Ok(snap) => {
                install_recovered_snapshot(canon_root, &snap.entries, &record.prior_csv_paths, &record.new_csv_paths)?;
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
            let prev_snap = verify_and_read_snapshot(&prev, limits, true)?;
            let mut prev_tracked: Vec<String> = prev_snap.manifest.sheets.into_iter().filter_map(|e| e.csv_path).collect();
            prev_tracked.extend(prev_snap.manifest.assets.into_iter().map(|e| e.path));
            install_recovered_snapshot(canon_root, &prev_snap.entries, &record.new_csv_paths, &prev_tracked)?;
        } else if let Some(err) = primary_err {
            return Err(err);
        } else {
            return Err(FormatError::MissingArchiveEntry { path: format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_NEXT_DIR}/{MANIFEST_PATH}") });
        }
    }

    remove_stage_rel_files(canon_root, &record.stage_paths)?;
    std::fs::remove_file(&marker)?;
    std::fs::remove_dir_all(&tx_dir)?;
    platform_sync_dir(canon_root)
}

fn unpacked_changes_needed(
    canon_root: &Path,
    entries: &[(String, Vec<u8>)],
    prior_paths: &[String],
    expected_paths: &HashSet<String>,
) -> Result<bool, FormatError> {
    if prior_paths.iter().any(|rel| !expected_paths.contains(rel) && validate_tracked_subpath(rel)) {
        return Ok(true);
    }
    for (rel, bytes) in entries {
        let target = resolve_contained_path(canon_root, rel, false)?;
        if !matches!(inspect_existing_unpacked_entry(&target, bytes)?, ExistingEntryState::Unchanged) {
            return Ok(true);
        }
    }
    Ok(false)
}

fn sync_unpacked_target_dirs(canon_root: &Path) -> Result<(), FormatError> {
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        let sub_dir = canon_root.join(subdir);
        if std::fs::symlink_metadata(&sub_dir).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir()) {
            platform_sync_dir(&sub_dir)?;
        }
    }
    platform_sync_dir(canon_root)
}

fn collect_prior_manifest_csv_paths(canon_root: &Path) -> Result<Vec<String>, FormatError> {
    let manifest_path = match resolve_contained_path(canon_root, MANIFEST_PATH, true) {
        Ok(path) => path,
        Err(FormatError::MissingArchiveEntry { .. }) => return Ok(Vec::new()),
        Err(err) => return Err(err),
    };
    let cap = usize::try_from(MAX_ARCHIVE_ENTRY_BYTES).unwrap_or(usize::MAX);
    let Ok(bytes) = platform_read_regular_file(&manifest_path, cap) else {
        return Ok(Vec::new());
    };
    if let Some(version) = peek_json_schema_version(&bytes) {
        ensure_schema_version_supported(version)?;
    }
    let Ok(manifest) = serde_json::from_slice::<ArchiveManifest>(&bytes) else {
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

pub(super) enum PriorSnapshot {
    Existed(Vec<u8>),
    DidNotExist,
}

struct StagedWrite {
    rel: String,
    stage_rel: String,
    target_path: PathBuf,
    stage_path: PathBuf,
    prior: PriorSnapshot,
}

struct UnpackedStageGuard {
    stage_paths: Vec<Option<PathBuf>>,
    active: bool,
}

impl UnpackedStageGuard {
    fn new(len: usize) -> Self {
        Self { stage_paths: Vec::with_capacity(len), active: true }
    }

    fn push(&mut self, path: PathBuf) {
        self.stage_paths.push(Some(path));
    }

    fn take(&mut self, idx: usize) {
        if let Some(slot) = self.stage_paths.get_mut(idx) {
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
        for path in self.stage_paths.iter().flatten() {
            let _ = std::fs::remove_file(path);
        }
    }
}

fn stage_rel_for_entry(entry_rel: &str, stage_path: &Path) -> Result<String, FormatError> {
    let file_name = stage_path.file_name().and_then(|s| s.to_str()).ok_or_else(|| FormatError::UnsafePath { path: entry_rel.to_owned() })?;
    let stage_rel = match entry_rel.rsplit_once('/') {
        Some((dir_prefix, _)) => format!("{dir_prefix}/{file_name}"),
        None => file_name.to_owned(),
    };
    validate_unpacked_relative_path(&stage_rel)?;
    Ok(stage_rel)
}

fn stage_changed_unpacked_entries(canon_root: &Path, entries: &[(String, Vec<u8>)]) -> Result<(Vec<StagedWrite>, UnpackedStageGuard), FormatError> {
    let mut staged = Vec::new();
    let mut guard = UnpackedStageGuard::new(entries.len());

    for (rel, bytes) in entries {
        let target = resolve_contained_path(canon_root, rel, false)?;
        let parent = target.parent().ok_or_else(|| FormatError::UnsafePath { path: rel.to_owned() })?;
        std::fs::create_dir_all(parent)?;
        let canon_parent = std::fs::canonicalize(parent)?;
        if !canon_parent.starts_with(canon_root) {
            return Err(FormatError::UnsafePath { path: rel.to_owned() });
        }

        let (prior, existing_perms) = match inspect_existing_unpacked_entry(&target, bytes)? {
            ExistingEntryState::Unchanged => continue,
            ExistingEntryState::NeedsWrite { prior, perms } => (prior, perms),
        };

        let (stage_path, stage_rel) = stage_unpacked_entry_file(parent, &target, rel, bytes, existing_perms)?;
        guard.push(stage_path.clone());
        staged.push(StagedWrite { rel: rel.clone(), stage_rel, target_path: target, stage_path, prior });
    }

    Ok((staged, guard))
}

pub(super) enum ExistingEntryState {
    Unchanged,
    NeedsWrite { prior: PriorSnapshot, perms: Option<Permissions> },
}

pub(super) fn inspect_existing_unpacked_entry(target: &Path, new_bytes: &[u8]) -> Result<ExistingEntryState, FormatError> {
    let max_entry = usize::try_from(MAX_ARCHIVE_ENTRY_BYTES).unwrap_or(usize::MAX);
    match std::fs::symlink_metadata(target) {
        Ok(meta) => {
            if !meta.file_type().is_symlink()
                && meta.is_file()
                && meta.len() == new_bytes.len() as u64
                && new_bytes.len() <= max_entry
                && let Ok(existing) = platform_read_regular_file(target, new_bytes.len())
            {
                if existing == new_bytes {
                    return Ok(ExistingEntryState::Unchanged);
                }
                let perms = std::fs::metadata(target).ok().map(|m| m.permissions());
                return Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(existing), perms });
            }
            let existing = platform_read_regular_file(target, max_entry)?;
            let perms = std::fs::metadata(target).ok().map(|m| m.permissions());
            Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::Existed(existing), perms })
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
            Ok(ExistingEntryState::NeedsWrite { prior: PriorSnapshot::DidNotExist, perms: None })
        }
        Err(err) => Err(FormatError::Io(err.to_string())),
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
    R: FnMut(&Path, &[u8]) -> Result<(), FormatError>,
{
    for (idx, item) in staged.iter().enumerate() {
        let rename_res = match on_commit_entry(&item.rel) {
            MidCommitDirective::Proceed => std::fs::rename(&item.stage_path, &item.target_path),
            MidCommitDirective::FailRollback(err) => Err(err),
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
            return Err(FormatError::Io(err.to_string()));
        }
        guard.take(idx);
    }
    Ok(())
}

fn rollback_unpacked_commits<R>(committed: &[StagedWrite], restore_file: &mut R) -> Result<(), Vec<String>>
where
    R: FnMut(&Path, &[u8]) -> Result<(), FormatError>,
{
    let mut failures = Vec::new();
    for item in committed.iter().rev() {
        match &item.prior {
            PriorSnapshot::Existed(bytes) => {
                if let Err(err) = restore_file(&item.target_path, bytes) {
                    failures.push(format!("{}: {err}", item.rel));
                }
            }
            PriorSnapshot::DidNotExist => {
                if let Err(err) = std::fs::remove_file(&item.target_path)
                    && err.kind() != std::io::ErrorKind::NotFound
                {
                    failures.push(format!("{}: {err}", item.rel));
                }
            }
        }
    }
    if failures.is_empty() { Ok(()) } else { Err(failures) }
}

fn prune_stale_unpacked_files(canon_root: &Path, prior_paths: &[String], expected_paths: &HashSet<String>) -> Result<(), FormatError> {
    for rel in prior_paths {
        if expected_paths.contains(rel) || !validate_tracked_subpath(rel) {
            continue;
        }
        if let Ok(path) = resolve_contained_path(canon_root, rel, true)
            && let Ok(meta) = std::fs::symlink_metadata(&path)
            && !meta.file_type().is_symlink()
            && meta.is_file()
        {
            std::fs::remove_file(path)?;
        }
    }

    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        let sub_dir = canon_root.join(subdir);
        let has_outputs = expected_paths.iter().any(|p| p.starts_with(&format!("{subdir}/")));
        if !has_outputs && std::fs::symlink_metadata(&sub_dir).is_ok_and(|m| !m.file_type().is_symlink() && m.is_dir()) {
            // `remove_dir` succeeds only when empty, preserving any user-managed files inside the subdirectory.
            let _ = std::fs::remove_dir(&sub_dir);
        }
    }
    Ok(())
}
