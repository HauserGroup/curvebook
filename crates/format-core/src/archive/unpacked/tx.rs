//! Delta transaction journaling, preflight version guards, and crash recovery for unpacked `.curvebook.d/` saves.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use curvebook_platform::{AtomicWriteGuard, ConfinedDir, ConfinedPermissions};

use crate::error::FormatError;
use crate::zip::ZipLimits;

use super::super::io::{ArchiveEntry, ArchiveSource, LoadedArchive, clamp_peek_schema_version, ensure_schema_version_supported, open_from_source};
use super::super::streaming::DocumentSchemaPeek;
use super::super::{
    ASSETS_DIR, ArchiveKind, DOCUMENT_PATH, MANIFEST_PATH, MAX_ARCHIVE_ENTRY_BYTES, MAX_MANIFEST_BYTES, SHEETS_DIR, native_archive_zip_limits,
    parse_and_validate_manifest, validate_tracked_subpath,
};
use super::plan::{PlannedWrite, PriorSnapshot, PriorUnpackedState, StagedWrite, prune_stale_unpacked_files, sync_unpacked_target_dirs};
use super::{
    UNPACKED_TX_COMMIT_MARKER, UNPACKED_TX_DIR, UNPACKED_TX_FORMAT, UNPACKED_TX_NEXT_DIR, UNPACKED_TX_PREV_DIR, check_subdir_symlinks_contained,
    map_confined_err, read_contained_file, read_contained_file_if_exists, split_rel_parent_and_name, validate_unpacked_relative_path,
    verify_contained_entry,
};

pub(super) struct PriorDiskFile {
    pub(super) bytes: Vec<u8>,
    pub(super) perms: Option<ConfinedPermissions>,
    pub(super) is_regular_non_symlink: bool,
}

#[derive(Default)]
pub(super) struct PreflightRootCache {
    pub(super) manifest: Option<PriorDiskFile>,
    pub(super) document: Option<PriorDiskFile>,
}

pub(super) fn preflight_unpacked_save(root: &ConfinedDir, entries: &[ArchiveEntry<'_>]) -> Result<Option<PreflightRootCache>, FormatError> {
    let cache = ensure_existing_unpacked_not_newer_inner(root, true)?;
    for entry in entries {
        verify_contained_entry(root, &entry.path, false)?;
    }
    check_subdir_symlinks_contained(root, SHEETS_DIR)?;
    check_subdir_symlinks_contained(root, ASSETS_DIR)?;
    Ok(cache)
}

pub(super) fn ensure_non_symlink_subpath(parent: &ConfinedDir, child_name: &str, rel_label: &str) -> Result<Option<bool>, FormatError> {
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

pub(super) fn ensure_existing_unpacked_not_newer(root: &ConfinedDir) -> Result<(), FormatError> {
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

pub(super) enum PendingUnpackedTx {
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

pub(super) fn inspect_pending_tx_state(root: &ConfinedDir) -> Result<PendingUnpackedTx, FormatError> {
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

pub(super) fn verify_and_read_snapshot_opts(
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

pub(super) fn verify_and_read_overlay_snapshot_opts(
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

pub(super) fn check_snapshot_project_dir(
    snap_dir: &ConfinedDir,
    fallback_dir: Option<&ConfinedDir>,
    verify_doc_crc: bool,
) -> Result<bool, FormatError> {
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

pub(super) struct TxDirGuard {
    root: ConfinedDir,
    active: bool,
}

impl TxDirGuard {
    fn new(root: &ConfinedDir) -> Result<Self, FormatError> {
        Ok(Self { root: root.try_clone().map_err(FormatError::from)?, active: true })
    }

    pub(super) fn preserve_for_recovery(&mut self) {
        self.active = false;
    }

    pub(super) fn rearm_for_cleanup(&mut self) {
        self.active = true;
    }

    pub(super) fn finish(mut self) -> Result<(), FormatError> {
        self.active = false;
        if let Ok(tx_dir) = self.root.open_dir(Path::new(UNPACKED_TX_DIR))
            && tx_dir.symlink_metadata_if_exists(Path::new(UNPACKED_TX_COMMIT_MARKER)).ok().flatten().is_some()
        {
            tx_dir.remove_file(Path::new(UNPACKED_TX_COMMIT_MARKER)).map_err(FormatError::from)?;
        }
        self.root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(FormatError::from)?;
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

pub(super) fn begin_unpacked_delta_tx(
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
    // Construct `TxDirGuard` BEFORE creating `.curvebook.tx/` so a `try_clone()` error never leaves
    // an unguarded transaction directory behind.
    let guard = TxDirGuard::new(root)?;
    let tx_dir = root.create_dir_all_and_open(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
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

pub(super) fn write_unpacked_tx_commit_marker(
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

/// Parse and strictly validate that `rel` matches the staged sibling file naming convention
/// created by `stage_unpacked_entry_file` (`[sheets/|assets/].{stem}.stage.{pid}.{seq}`),
/// returning its parsed PID and preventing tampered `.curvebook.tx/COMMITTING` markers from
/// deleting `.git/` metadata or user files.
pub(super) fn parse_unpacked_stage_rel_pid(rel: &str) -> Result<u32, FormatError> {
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
    let Some((before_pid, pid_str)) = before_seq.rsplit_once('.') else {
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
    if tag != "stage" || !valid_digits(pid_str) || !valid_digits(seq) || !valid_stem {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    }
    let pid: u32 = pid_str.parse().map_err(|_| FormatError::UnsafePath { path: rel.to_owned() })?;
    let seq_num: u64 = seq.parse().map_err(|_| FormatError::UnsafePath { path: rel.to_owned() })?;
    if pid == 0 || seq_num == 0 {
        return Err(FormatError::UnsafePath { path: rel.to_owned() });
    }
    Ok(pid)
}

pub(super) fn validate_unpacked_stage_rel_path(rel: &str) -> Result<(), FormatError> {
    let _ = parse_unpacked_stage_rel_pid(rel)?;
    Ok(())
}

fn should_clean_orphaned_stage_file(pid: u32, current_pid: u32, is_hard_expired: bool) -> bool {
    if pid == current_pid {
        return false;
    }
    is_hard_expired || curvebook_platform::fs::is_pid_alive(pid) == Some(false)
}

fn cleanup_orphaned_stage_files_in_dir(dir: &ConfinedDir, prefix: Option<&str>, current_pid: u32, now: std::time::SystemTime) {
    let Ok(names) = dir.list_entry_names() else {
        return;
    };
    for os_name in names {
        let Some(name) = os_name.to_str() else {
            continue;
        };
        let rel = match prefix {
            Some(sub) => format!("{sub}/{name}"),
            None => name.to_owned(),
        };
        let Ok(pid) = parse_unpacked_stage_rel_pid(&rel) else {
            continue;
        };
        let Ok(Some(meta)) = dir.symlink_metadata_if_exists(Path::new(name)) else {
            continue;
        };
        if meta.is_symlink || !meta.is_file {
            continue;
        }
        let is_hard_expired = std::fs::symlink_metadata(dir.display_root().join(name))
            .ok()
            .and_then(|m| m.modified().ok())
            .and_then(|m| now.duration_since(m).ok())
            .is_some_and(|age| age >= curvebook_platform::fs::STALE_TEMP_HARD_MAX_AGE);
        if should_clean_orphaned_stage_file(pid, current_pid, is_hard_expired) {
            let _ = dir.remove_file_if_exists(Path::new(name));
        }
    }
}

fn cleanup_orphaned_unpacked_stage_files(root: &ConfinedDir) {
    let current_pid = std::process::id();
    let now = std::time::SystemTime::now();
    cleanup_orphaned_stage_files_in_dir(root, None, current_pid, now);
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
            && let Ok(sub) = root.open_dir(Path::new(subdir))
        {
            cleanup_orphaned_stage_files_in_dir(&sub, Some(subdir), current_pid, now);
        }
    }
}

fn prune_empty_unpacked_subdirs(root: &ConfinedDir) {
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
        {
            let _ = root.remove_dir(Path::new(subdir));
        }
    }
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
    // A leftover file is not part of the project, so it must not keep the restored project from opening.
    let _leftovers = prune_stale_unpacked_files(root, stale_candidates, &keep_set);
    sync_unpacked_target_dirs(root)
}

pub(super) fn reconcile_pending_unpacked_tx(root: &ConfinedDir) -> Result<bool, FormatError> {
    let Some(tx_is_dir) = ensure_non_symlink_subpath(root, UNPACKED_TX_DIR, UNPACKED_TX_DIR)? else {
        return Ok(false);
    };
    if !tx_is_dir {
        return Err(FormatError::Io(format!("`{}` exists and is not a directory", root.display_root().join(UNPACKED_TX_DIR).display())));
    }
    let tx_dir = root.open_dir(Path::new(UNPACKED_TX_DIR)).map_err(|e| map_confined_err(e, UNPACKED_TX_DIR))?;
    let marker_rel = format!("{UNPACKED_TX_DIR}/{UNPACKED_TX_COMMIT_MARKER}");
    let marker_is_regular = matches!(ensure_non_symlink_subpath(&tx_dir, UNPACKED_TX_COMMIT_MARKER, &marker_rel)?, Some(false));
    if !marker_is_regular {
        cleanup_orphaned_unpacked_stage_files(root);
        prune_empty_unpacked_subdirs(root);
        root.remove_dir_all(Path::new(UNPACKED_TX_DIR)).map_err(FormatError::from)?;
        root.sync_all().map_err(FormatError::from)?;
        return Ok(true);
    }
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
