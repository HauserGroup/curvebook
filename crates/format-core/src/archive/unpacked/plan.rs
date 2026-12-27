//! Prior-state inspection, incremental write planning, staging, rollback, and stale-file pruning.

use std::collections::{HashMap, HashSet};
use std::path::Path;

use curvebook_platform::{ConfinedDir, ConfinedPermissions, PlatformError};

use crate::error::FormatError;
use crate::zip::ZipLimits;

use super::super::io::{ArchiveEntry, ensure_schema_version_supported, peek_json_schema_version};
use super::super::{
    ASSETS_DIR, ArchiveKind, ArchiveManifest, DOCUMENT_PATH, FORMAT_MAGIC, MANIFEST_PATH, MAX_ARCHIVE_ENTRY_BYTES, MAX_MANIFEST_BYTES, SHEETS_DIR,
    parse_and_validate_manifest, validate_asset_rel_path, validate_sheet_csv_path, validate_tracked_subpath,
};
use super::tx::{PreflightRootCache, PriorDiskFile, TxDirGuard};
use super::{
    MidCommitDirective, UNPACKED_TX_DIR, map_confined_err, read_contained_file_if_exists, split_rel_parent_and_name, stage_unpacked_entry_file,
    validate_unpacked_relative_path,
};

#[derive(Default)]
pub(super) struct PriorUnpackedState {
    pub(super) prior_tracked_paths: Vec<String>,
    pub(super) prior_manifest_paths: HashSet<String>,
    pub(super) valid_prior_snapshot: bool,
    pub(super) unchanged_paths: HashSet<String>,
    pub(super) prior_files: HashMap<String, PriorDiskFile>,
}

pub(super) struct PlannedWrite {
    pub(super) entry_idx: usize,
    pub(super) prior: PriorSnapshot,
    pub(super) perms: Option<ConfinedPermissions>,
    pub(super) in_prior_manifest: bool,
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

pub(super) fn inspect_prior_unpacked_state(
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

pub(super) fn plan_unpacked_writes(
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

pub(super) fn sync_unpacked_target_dirs(root: &ConfinedDir) -> Result<(), FormatError> {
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

pub(super) fn sync_unpacked_target_dirs_warnings(root: &ConfinedDir) -> Vec<String> {
    let mut warnings = Vec::new();
    for subdir in [SHEETS_DIR, ASSETS_DIR] {
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(subdir))
            && !meta.is_symlink
            && meta.is_dir
            && let Err(err) = root.open_dir(Path::new(subdir)).and_then(|sub| sub.sync_all())
        {
            warnings.push(format!("The project was saved, but the `{subdir}` folder could not be flushed to disk: {err}"));
        }
    }
    if let Err(err) = root.sync_all() {
        warnings.push(format!("The project was saved, but the folder could not be flushed to disk: {err}"));
    }
    warnings
}

pub(in crate::archive) enum PriorSnapshot {
    Existed(Vec<u8>),
    DidNotExist,
}

pub(super) struct StagedWrite {
    pub(super) rel: String,
    pub(super) stage_rel: String,
    parent_dir: ConfinedDir,
    target_name: String,
    stage_name: String,
    prior: PriorSnapshot,
}

pub(super) struct UnpackedStageGuard {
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
    pub(super) fn preserve_for_recovery(&mut self) {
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

pub(super) fn stage_rel_for_entry(entry_rel: &str, stage_file_name: &str) -> Result<String, FormatError> {
    let stage_rel = match entry_rel.rsplit_once('/') {
        Some((dir_prefix, _)) => format!("{dir_prefix}/{stage_file_name}"),
        None => stage_file_name.to_owned(),
    };
    validate_unpacked_relative_path(&stage_rel)?;
    Ok(stage_rel)
}

pub(super) fn stage_planned_unpacked_entries(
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

pub(in crate::archive) enum ExistingEntryState {
    Unchanged,
    NeedsWrite { prior: PriorSnapshot, perms: Option<ConfinedPermissions> },
}

#[cfg(test)]
pub(in crate::archive) fn inspect_existing_unpacked_entry(target: &Path, new_bytes: &[u8]) -> Result<ExistingEntryState, FormatError> {
    let parent_path = target.parent().unwrap_or_else(|| Path::new("."));
    let file_name = target.file_name().and_then(|s| s.to_str()).ok_or_else(|| FormatError::UnsafePath { path: target.display().to_string() })?;
    let parent = ConfinedDir::open_ambient(parent_path).map_err(FormatError::from)?;
    inspect_existing_unpacked_entry_in(&parent, file_name, new_bytes, file_name)
}

pub(in crate::archive) fn inspect_existing_unpacked_entry_in(
    parent: &ConfinedDir,
    file_name: &str,
    new_bytes: &[u8],
    rel: &str,
) -> Result<ExistingEntryState, FormatError> {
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

pub(super) fn commit_staged_unpacked_entries_with_rollback<F, R>(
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

/// Remove files of deleted sheets and images. Runs after the new project is in place and nothing refers to these
/// files any more, so a file that cannot be removed is a warning, not an error.
pub(super) fn prune_stale_unpacked_files(root: &ConfinedDir, prior_paths: &[String], expected_paths: &HashSet<String>) -> Vec<String> {
    let mut warnings = Vec::new();
    for rel in prior_paths {
        if expected_paths.contains(rel) || !validate_tracked_subpath(rel) {
            continue;
        }
        if let Ok(Some(meta)) = root.symlink_metadata_if_exists(Path::new(rel))
            && !meta.is_symlink
            && meta.is_file
            && let Err(err) = root.remove_file(Path::new(rel))
        {
            warnings.push(format!("The project was saved, but `{rel}`, which it no longer uses, could not be removed: {err}"));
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
    warnings
}
