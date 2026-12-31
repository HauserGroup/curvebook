use std::fs::{Metadata, OpenOptions};
use std::io::{ErrorKind, Read, Seek, SeekFrom, Write};
#[cfg(unix)]
use std::os::unix::fs::{MetadataExt as _, OpenOptionsExt as _};
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::FormatError;

use super::{
    CORRUPT_GRACE_BACKOFF_MS, CURRENT_SNAPSHOT_META_VERSION, EVICTION_LOCK_FILE_NAME, EVICTION_LOCK_TTL_MS, FRESH_CORRUPT_LOCK_AGE_MS,
    JOURNAL_FILE_NAME, JournalBackend, JournalLockLease, JournalRecoveryWarning, LOCK_CONTENTION_BACKOFF_MS, LOCK_TMP_SEQ, LOCKFILE_NAME,
    MAX_CORRUPT_GRACE_ATTEMPTS, MAX_JOURNAL_BYTES, MAX_LOCK_ATTEMPTS, MAX_LOCKFILE_BYTES, SNAPSHOT_FILE_NAME, SNAPSHOT_META_FILE_NAME,
    SNAPSHOT_PENDING_META_FILE_NAME, SnapshotMeta, SnapshotPublishOutcome, is_dead_same_host_owner, is_lease_reclaimable,
};

#[derive(Debug)]
struct OpenJournalHandle {
    file: std::fs::File,
    len: u64,
    ends_with_newline: bool,
}

/// Native filesystem crash-recovery backend storing `curvebook.lock`, `snapshot.curvebook`, and
/// `ops.journal` inside a dedicated recovery directory.
#[derive(Debug)]
pub struct DirectoryJournalBackend {
    dir: PathBuf,
    pending_warnings: Vec<JournalRecoveryWarning>,
    open_journal: Option<OpenJournalHandle>,
}

impl Clone for DirectoryJournalBackend {
    fn clone(&self) -> Self {
        Self { dir: self.dir.clone(), pending_warnings: self.pending_warnings.clone(), open_journal: None }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct EvictionLockRecord {
    owner_id: String,
    acquired_wall_ms: u64,
    ttl_ms: u64,
    nonce: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    host_id: Option<String>,
}

struct EvictionLockGuard {
    path: PathBuf,
    expected_bytes: Vec<u8>,
}

impl Drop for EvictionLockGuard {
    fn drop(&mut self) {
        if let Ok(BoundedLockRead::Bytes(current)) = read_bounded_lock_bytes(&self.path, MAX_LOCKFILE_BYTES)
            && current == self.expected_bytes
        {
            let _ = std::fs::remove_file(&self.path);
        }
    }
}

enum LockfileState {
    Missing,
    Active(JournalLockLease),
    FutureVersion { version: u32, max_supported: u32 },
    Corrupt(String),
}

pub(super) enum BoundedLockRead {
    Missing,
    Oversized(u64),
    Bytes(Vec<u8>),
}

enum ExpectedEvictionState<'a> {
    Bytes(&'a [u8]),
    Oversized,
}

fn current_wall_epoch_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

#[cfg(unix)]
fn apply_no_symlink_nonblock(opts: &mut OpenOptions) {
    let mut flags = 0_i32;
    if let Some(nonblock) = curvebook_platform::fs::unix_o_nonblock() {
        flags |= nonblock;
    }
    if let Some(nofollow) = curvebook_platform::fs::unix_o_nofollow() {
        flags |= nofollow;
    }
    if flags != 0 {
        opts.custom_flags(flags);
    }
}

#[cfg(unix)]
fn is_unix_eloop(err: &std::io::Error) -> bool {
    curvebook_platform::fs::is_unix_eloop(err)
}

#[cfg(unix)]
fn verify_same_file_identity(path: &Path, pre_meta: &Metadata, fd_meta: &Metadata) -> Result<(), FormatError> {
    if fd_meta.dev() != pre_meta.dev() || fd_meta.ino() != pre_meta.ino() {
        return Err(FormatError::Io(format!("journal path `{}` changed identity between inspection and open", path.display())));
    }
    Ok(())
}

#[cfg(not(unix))]
fn verify_same_file_identity(_path: &Path, _pre_meta: &Metadata, _fd_meta: &Metadata) -> Result<(), FormatError> {
    Ok(())
}

fn inspect_missing_or_non_symlink_regular_file(path: &Path) -> Result<Option<Metadata>, FormatError> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) => {
            if !meta.file_type().is_file() {
                return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", path.display())));
            }
            Ok(Some(meta))
        }
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(None),
        Err(err) => Err(FormatError::from(err)),
    }
}

fn ensure_missing_or_non_symlink_regular_file(path: &Path) -> Result<bool, FormatError> {
    Ok(inspect_missing_or_non_symlink_regular_file(path)?.is_some())
}

fn ensure_non_symlink_journal_dir(dir_path: &Path) -> Result<(), FormatError> {
    if dir_path.as_os_str().is_empty() {
        return Err(FormatError::Io(String::from("journal directory path must not be empty")));
    }
    match std::fs::symlink_metadata(dir_path) {
        Ok(meta) => {
            if meta.file_type().is_symlink() || !meta.is_dir() {
                return Err(FormatError::Io(format!("journal directory `{}` must be a regular non-symlink directory", dir_path.display())));
            }
            if let Some(parent) = dir_path.parent()
                && parent.components().count() > 2
                && let Ok(parent_meta) = std::fs::symlink_metadata(parent)
                && parent_meta.file_type().is_symlink()
            {
                return Err(FormatError::Io(format!("journal directory parent `{}` must not be a symbolic link", parent.display())));
            }
            return Ok(());
        }
        Err(err) if err.kind() == ErrorKind::NotFound => {}
        Err(err) => return Err(FormatError::from(err)),
    }

    let mut missing_dirs: Vec<PathBuf> = Vec::new();
    let mut cur = dir_path;
    loop {
        match std::fs::symlink_metadata(cur) {
            Ok(meta) => {
                if meta.file_type().is_symlink() || !meta.is_dir() {
                    return Err(FormatError::Io(format!("journal directory ancestor `{}` must be a regular non-symlink directory", cur.display())));
                }
                break;
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {
                missing_dirs.push(cur.to_path_buf());
                match cur.parent() {
                    Some(p) if !p.as_os_str().is_empty() => cur = p,
                    _ => break,
                }
            }
            Err(err) => return Err(FormatError::from(err)),
        }
    }

    for missing in missing_dirs.into_iter().rev() {
        match std::fs::create_dir(&missing) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {}
            Err(err) => return Err(FormatError::from(err)),
        }
        let meta = std::fs::symlink_metadata(&missing)?;
        if meta.file_type().is_symlink() || !meta.is_dir() {
            return Err(FormatError::Io(format!("journal directory `{}` must be a regular non-symlink directory", missing.display())));
        }
    }
    Ok(())
}

fn read_non_symlink_regular_file_if_exists(path: &Path, max_bytes: usize) -> Result<Option<Vec<u8>>, FormatError> {
    if !ensure_missing_or_non_symlink_regular_file(path)? {
        return Ok(None);
    }
    Ok(curvebook_platform::fs::read_regular_file_bytes_if_exists(path, max_bytes)?)
}

fn is_eviction_guard_reclaimable(bytes: &[u8]) -> bool {
    match serde_json::from_slice::<EvictionLockRecord>(bytes) {
        Ok(existing) => {
            existing.owner_id.trim().is_empty()
                || is_dead_same_host_owner(&existing.owner_id, existing.host_id.as_deref())
                || current_wall_epoch_ms() >= existing.acquired_wall_ms.saturating_add(existing.ttl_ms)
        }
        Err(_) => true,
    }
}

fn write_non_symlink_atomic(path: &Path, bytes: &[u8]) -> Result<(), FormatError> {
    let _ = ensure_missing_or_non_symlink_regular_file(path)?;
    curvebook_platform::fs::write_atomic(path, bytes)?;
    Ok(())
}

pub(super) fn read_bounded_lock_bytes(path: &Path, max_bytes: usize) -> Result<BoundedLockRead, FormatError> {
    let pre_meta = match std::fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(BoundedLockRead::Missing),
        Err(err) => return Err(FormatError::from(err)),
    };
    if !pre_meta.file_type().is_file() {
        return Err(FormatError::Io(format!("journal lock path `{}` must be a regular non-symlink file", path.display())));
    }
    let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
    let pre_len = pre_meta.len();
    if pre_len > max_bytes_u64 {
        return Ok(BoundedLockRead::Oversized(pre_len));
    }

    let mut opts = OpenOptions::new();
    opts.read(true);
    #[cfg(unix)]
    apply_no_symlink_nonblock(&mut opts);
    let file = match opts.open(path) {
        Ok(f) => f,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(BoundedLockRead::Missing),
        #[cfg(unix)]
        Err(err) if is_unix_eloop(&err) => {
            return Err(FormatError::Io(format!("journal lock path `{}` must be a regular non-symlink file", path.display())));
        }
        Err(err) => return Err(FormatError::from(err)),
    };
    let fd_meta = file.metadata()?;
    if !fd_meta.file_type().is_file() {
        return Err(FormatError::Io(format!("journal lock path `{}` must be a regular non-symlink file", path.display())));
    }
    verify_same_file_identity(path, &pre_meta, &fd_meta)?;
    let file_len = fd_meta.len();
    if file_len > max_bytes_u64 {
        return Ok(BoundedLockRead::Oversized(file_len));
    }
    let cap = usize::try_from(file_len).unwrap_or(0).min(max_bytes);
    let mut out = Vec::with_capacity(cap);
    file.take(max_bytes_u64.saturating_add(1)).read_to_end(&mut out)?;
    if out.len() > max_bytes {
        return Ok(BoundedLockRead::Oversized(u64::try_from(out.len()).unwrap_or(u64::MAX)));
    }
    Ok(BoundedLockRead::Bytes(out))
}

impl DirectoryJournalBackend {
    /// Open or create a filesystem journal directory at `dir`.
    pub fn open_dir(dir: impl AsRef<Path>) -> Result<Self, FormatError> {
        let dir_path = dir.as_ref().to_path_buf();
        ensure_non_symlink_journal_dir(&dir_path)?;
        Ok(Self { dir: dir_path, pending_warnings: Vec::new(), open_journal: None })
    }

    /// Root directory backing this journal.
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// Full path to `curvebook.lock`.
    pub fn lock_path(&self) -> PathBuf {
        self.dir.join(LOCKFILE_NAME)
    }

    /// Full path to `snapshot.curvebook`.
    pub fn snapshot_path(&self) -> PathBuf {
        self.dir.join(SNAPSHOT_FILE_NAME)
    }

    /// Full path to `ops.journal`.
    pub fn journal_path(&self) -> PathBuf {
        self.dir.join(JOURNAL_FILE_NAME)
    }

    fn snapshot_meta_path(&self) -> PathBuf {
        self.dir.join(SNAPSHOT_META_FILE_NAME)
    }

    fn pending_snapshot_meta_path(&self) -> PathBuf {
        self.dir.join(SNAPSHOT_PENDING_META_FILE_NAME)
    }

    fn eviction_lock_path(&self) -> PathBuf {
        self.dir.join(EVICTION_LOCK_FILE_NAME)
    }

    fn next_unique_sibling_path(&self, stem: &str) -> PathBuf {
        let seq = LOCK_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        self.dir.join(format!(".{stem}.tmp.{}.{seq}", std::process::id()))
    }

    fn read_matching_snapshot_meta(&self, meta_path: &Path, actual_crc: u32, actual_len: u64) -> Result<Option<u64>, FormatError> {
        let Some(meta_bytes) = read_non_symlink_regular_file_if_exists(meta_path, MAX_LOCKFILE_BYTES)? else {
            return Ok(None);
        };
        let Ok(meta) = serde_json::from_slice::<SnapshotMeta>(&meta_bytes) else {
            return Ok(None);
        };
        if meta.format_version == CURRENT_SNAPSHOT_META_VERSION && meta.snapshot_crc32 == actual_crc && meta.snapshot_len == actual_len {
            return Ok(Some(meta.covered_seq));
        }
        Ok(None)
    }

    #[cfg(test)]
    pub(super) fn write_snapshot_with_seq_impl(
        &mut self,
        bytes: &[u8],
        covered_seq: u64,
        finalize_meta: impl FnOnce(&Path, &Path, &Path) -> Result<(), FormatError>,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        let snapshot_crc = crc32fast::hash(bytes);
        self.write_snapshot_with_seq_and_crc_impl(bytes, snapshot_crc, covered_seq, finalize_meta)
    }

    fn write_snapshot_with_seq_and_crc_impl(
        &mut self,
        bytes: &[u8],
        snapshot_crc: u32,
        covered_seq: u64,
        finalize_meta: impl FnOnce(&Path, &Path, &Path) -> Result<(), FormatError>,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        let snapshot_len = u64::try_from(bytes.len()).map_err(|_| FormatError::Io(String::from("snapshot length overflow")))?;
        let meta = SnapshotMeta { format_version: CURRENT_SNAPSHOT_META_VERSION, covered_seq, snapshot_crc32: snapshot_crc, snapshot_len };
        let meta_bytes = serde_json::to_vec(&meta)?;
        let pending_path = self.pending_snapshot_meta_path();
        let meta_path = self.snapshot_meta_path();
        let _ = ensure_missing_or_non_symlink_regular_file(&meta_path)?;
        write_non_symlink_atomic(&pending_path, &meta_bytes)?;

        let mut warnings = Vec::new();
        if let Err(err) = write_non_symlink_atomic(&self.snapshot_path(), bytes) {
            let snapshot_read = self.read_snapshot();
            let seq_read = self.read_snapshot_covered_seq_with_crc(snapshot_crc, snapshot_len);
            let recognized = matches!(snapshot_read, Ok(Some(ref on_disk)) if on_disk.as_slice() == bytes)
                && matches!(seq_read, Ok(Some(seq)) if seq == covered_seq);
            if !recognized {
                let not_regular_file = std::fs::symlink_metadata(&self.snapshot_path()).is_ok_and(|m| !m.file_type().is_file());
                let definitely_not_published = not_regular_file
                    || matches!(snapshot_read, Ok(None))
                    || matches!(snapshot_read, Ok(Some(ref on_disk)) if on_disk.as_slice() != bytes);
                if definitely_not_published {
                    let _ = std::fs::remove_file(&pending_path);
                }
                return Err(err);
            }
            warnings.push(JournalRecoveryWarning {
                line: 0,
                kind: String::from("snapshot_post_publish_sync_warning"),
                message: format!("snapshot committed for seq {covered_seq}, but post-publish directory sync failed (retryable): {err}"),
            });
        }

        // Transaction boundary crossed: `snapshot.curvebook` and `snapshot.pending.meta.json`
        // match on disk, so recovery already recognizes the new snapshot and `covered_seq`.
        if let Err(err) = finalize_meta(&pending_path, &meta_path, &self.dir) {
            warnings.push(JournalRecoveryWarning {
                line: 0,
                kind: String::from("snapshot_metadata_finalize_warning"),
                message: format!(
                    "snapshot committed for seq {covered_seq}, but finalizing `{SNAPSHOT_META_FILE_NAME}` or syncing dir failed (retryable): {err}"
                ),
            });
        }
        Ok(SnapshotPublishOutcome { warnings })
    }

    fn read_snapshot_covered_seq_with_crc(&self, actual_crc: u32, actual_len: u64) -> Result<Option<u64>, FormatError> {
        let finalized = self.read_matching_snapshot_meta(&self.snapshot_meta_path(), actual_crc, actual_len)?;
        let pending = self.read_matching_snapshot_meta(&self.pending_snapshot_meta_path(), actual_crc, actual_len)?;
        Ok(match (finalized, pending) {
            (Some(a), Some(b)) => Some(a.max(b)),
            (Some(a), None) | (None, Some(a)) => Some(a),
            (None, None) => None,
        })
    }

    fn open_or_get_journal_handle(&mut self) -> Result<&mut OpenJournalHandle, FormatError> {
        if self.open_journal.is_none() {
            let journal_path = self.journal_path();
            let pre_meta = inspect_missing_or_non_symlink_regular_file(&journal_path)?;
            let mut opts = OpenOptions::new();
            opts.create(true).read(true).append(true);
            #[cfg(unix)]
            apply_no_symlink_nonblock(&mut opts);
            let mut file = match opts.open(&journal_path) {
                Ok(f) => f,
                #[cfg(unix)]
                Err(err) if is_unix_eloop(&err) => {
                    return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", journal_path.display())));
                }
                Err(err) => return Err(FormatError::from(err)),
            };
            let fd_meta = file.metadata()?;
            if !fd_meta.file_type().is_file() {
                return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", journal_path.display())));
            }
            let created = pre_meta.is_none();
            if let Some(ref pre) = pre_meta {
                verify_same_file_identity(&journal_path, pre, &fd_meta)?;
            }
            if created {
                curvebook_platform::fs::sync_dir(&self.dir)?;
            }
            let pre_len = fd_meta.len();
            let ends_with_newline = if pre_len > 0 {
                file.seek(SeekFrom::Start(pre_len - 1))?;
                let mut last = [0u8; 1];
                file.read_exact(&mut last)?;
                last[0] == b'\n'
            } else {
                true
            };
            file.seek(SeekFrom::End(0))?;
            self.open_journal = Some(OpenJournalHandle { file, len: pre_len, ends_with_newline });
        }
        self.open_journal.as_mut().ok_or_else(|| FormatError::Io(String::from("failed to initialize journal file handle")))
    }

    fn try_create_file_exclusively(&self, target_path: &Path, stem: &str, bytes: &[u8], durable: bool) -> Result<bool, FormatError> {
        let tmp_guard = std::mem::DropGuard::new(self.next_unique_sibling_path(stem), |path| {
            let _ = std::fs::remove_file(path);
        });
        {
            let mut tmp_file = OpenOptions::new().write(true).create_new(true).open(&*tmp_guard)?;
            tmp_file.write_all(bytes)?;
            if durable {
                tmp_file.sync_all()?;
            }
        }

        match std::fs::hard_link(&*tmp_guard, target_path) {
            Ok(()) => {
                drop(tmp_guard);
                if durable {
                    curvebook_platform::fs::sync_dir(&self.dir)?;
                }
                Ok(true)
            }
            Err(err) if err.kind() == ErrorKind::AlreadyExists => {
                drop(tmp_guard);
                Ok(false)
            }
            Err(err) if matches!(err.kind(), ErrorKind::Unsupported | ErrorKind::PermissionDenied) => {
                // Fallback for filesystems without hard-link support (e.g. exFAT/FAT32):
                // clean up the staging temp file and fall back to exclusive file creation.
                drop(tmp_guard);
                match OpenOptions::new().write(true).create_new(true).open(target_path) {
                    Ok(mut file) => {
                        let write_res = if durable { file.write_all(bytes).and_then(|()| file.sync_all()) } else { file.write_all(bytes) };
                        drop(file);
                        if let Err(write_err) = write_res {
                            let _ = std::fs::remove_file(target_path);
                            return Err(FormatError::from(write_err));
                        }
                        if durable {
                            curvebook_platform::fs::sync_dir(&self.dir)?;
                        }
                        match read_bounded_lock_bytes(target_path, MAX_LOCKFILE_BYTES)? {
                            BoundedLockRead::Bytes(actual) if actual == bytes => Ok(true),
                            _ => Ok(false),
                        }
                    }
                    Err(create_err) if create_err.kind() == ErrorKind::AlreadyExists => Ok(false),
                    Err(create_err) => Err(FormatError::from(create_err)),
                }
            }
            Err(err) => {
                drop(tmp_guard);
                Err(FormatError::from(err))
            }
        }
    }

    fn inspect_lockfile(&self) -> Result<LockfileState, FormatError> {
        let bytes = match read_bounded_lock_bytes(&self.lock_path(), MAX_LOCKFILE_BYTES)? {
            BoundedLockRead::Missing => return Ok(LockfileState::Missing),
            BoundedLockRead::Oversized(len) => {
                return Ok(LockfileState::Corrupt(format!("lockfile size {len} bytes exceeds maximum {MAX_LOCKFILE_BYTES} bytes")));
            }
            BoundedLockRead::Bytes(bytes) => bytes,
        };
        match JournalLockLease::from_json_bytes(&bytes) {
            Ok(lease) => Ok(LockfileState::Active(lease)),
            Err(FormatError::UnsupportedSchemaVersion { version, max_supported }) => Ok(LockfileState::FutureVersion { version, max_supported }),
            Err(FormatError::Json(msg)) => Ok(LockfileState::Corrupt(msg)),
            Err(err) => Err(err),
        }
    }

    fn reclaim_stale_eviction_lock(&self, evict_path: &Path, expected: ExpectedEvictionState<'_>) -> Result<(), FormatError> {
        let reclaim_path = self.next_unique_sibling_path("curvebook.lock.evict.reclaim");
        match std::fs::rename(evict_path, &reclaim_path) {
            Ok(()) => {}
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) => return Err(FormatError::from(err)),
        }
        let reclaim_guard = std::mem::DropGuard::new(reclaim_path, |path| {
            let _ = std::fs::remove_file(path);
        });
        let actual = read_bounded_lock_bytes(&reclaim_guard, MAX_LOCKFILE_BYTES)?;
        let should_restore = match (expected, actual) {
            (ExpectedEvictionState::Bytes(observed_bytes), BoundedLockRead::Bytes(actual_bytes)) => actual_bytes != observed_bytes,
            (ExpectedEvictionState::Oversized, BoundedLockRead::Bytes(actual_bytes)) => !is_eviction_guard_reclaimable(&actual_bytes),
            (_, BoundedLockRead::Oversized(_) | BoundedLockRead::Missing) => false,
        };
        if should_restore {
            // Another contender installed a fresh guard just before rename; restore best-effort without clobbering.
            let _ = std::fs::hard_link(&*reclaim_guard, evict_path);
        }
        drop(reclaim_guard);
        Ok(())
    }

    fn try_acquire_eviction_guard(&self, owner_id: &str) -> Result<Option<EvictionLockGuard>, FormatError> {
        let evict_path = self.eviction_lock_path();
        let nonce = LOCK_TMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let record = EvictionLockRecord {
            owner_id: owner_id.to_owned(),
            acquired_wall_ms: current_wall_epoch_ms(),
            ttl_ms: EVICTION_LOCK_TTL_MS,
            nonce,
            host_id: curvebook_platform::local_host_fingerprint(),
        };
        let guard_bytes = serde_json::to_vec(&record)?;

        if self.try_create_file_exclusively(&evict_path, "curvebook.lock.evict", &guard_bytes, false)? {
            return Ok(Some(EvictionLockGuard { path: evict_path, expected_bytes: guard_bytes }));
        }

        let observed_bytes = match read_bounded_lock_bytes(&evict_path, MAX_LOCKFILE_BYTES)? {
            BoundedLockRead::Missing => return Ok(None),
            BoundedLockRead::Oversized(_) => {
                self.reclaim_stale_eviction_lock(&evict_path, ExpectedEvictionState::Oversized)?;
                return Ok(None);
            }
            BoundedLockRead::Bytes(bytes) => bytes,
        };

        if is_eviction_guard_reclaimable(&observed_bytes) {
            self.reclaim_stale_eviction_lock(&evict_path, ExpectedEvictionState::Bytes(&observed_bytes))?;
        }
        Ok(None)
    }

    fn acquire_eviction_guard_with_retry(&self, owner_id: &str, timeout_msg: &str) -> Result<EvictionLockGuard, FormatError> {
        for attempt in 0..MAX_LOCK_ATTEMPTS {
            if let Some(guard) = self.try_acquire_eviction_guard(owner_id)? {
                return Ok(guard);
            }
            if attempt + 1 < MAX_LOCK_ATTEMPTS {
                std::thread::sleep(Duration::from_millis(LOCK_CONTENTION_BACKOFF_MS));
            }
        }
        Err(FormatError::LeaseContention { reason: String::from(timeout_msg) })
    }

    pub(super) fn renew_lease_if_owned(&mut self, owner_id: &str, now_epoch_ms: u64) -> Result<bool, FormatError> {
        if owner_id.trim().is_empty() {
            return Err(FormatError::Io(String::from("journal lock owner_id must not be empty")));
        }
        let _guard = self.acquire_eviction_guard_with_retry(owner_id, "concurrent journal lock contention during background renewal")?;
        let Some(mut existing) = self.read_lease()? else {
            return Ok(false);
        };
        if existing.owner_id != owner_id {
            return Ok(false);
        }
        existing.acquired_epoch_ms = existing.acquired_epoch_ms.max(now_epoch_ms);
        let bytes = serde_json::to_vec(&existing)?;
        write_non_symlink_atomic(&self.lock_path(), &bytes)?;
        Ok(true)
    }

    fn evict_lock_inside_guard(&mut self, lease_bytes: &[u8], now_epoch_ms: u64) -> Result<Option<Option<JournalLockLease>>, FormatError> {
        match self.inspect_lockfile()? {
            LockfileState::Missing => {
                if self.try_create_file_exclusively(&self.lock_path(), LOCKFILE_NAME, lease_bytes, true)? {
                    return Ok(Some(None));
                }
                Ok(None)
            }
            LockfileState::FutureVersion { version, max_supported } => Err(FormatError::UnsupportedSchemaVersion { version, max_supported }),
            LockfileState::Active(current) => {
                if !is_lease_reclaimable(&current, now_epoch_ms) {
                    return Err(FormatError::LeaseContention {
                        reason: format!(
                            "journal lock `{LOCKFILE_NAME}` is actively held by `{}` until {}ms",
                            current.owner_id,
                            current.expires_epoch_ms()
                        ),
                    });
                }
                write_non_symlink_atomic(&self.lock_path(), lease_bytes)?;
                Ok(Some(Some(current)))
            }
            LockfileState::Corrupt(err_msg) => {
                write_non_symlink_atomic(&self.lock_path(), lease_bytes)?;
                self.pending_warnings.push(JournalRecoveryWarning {
                    line: 0,
                    kind: String::from("corrupt_lockfile"),
                    message: format!("reclaimed corrupt journal lock `{LOCKFILE_NAME}`: {err_msg}"),
                });
                Ok(Some(None))
            }
        }
    }
}

fn is_fresh_corrupt_lockfile(path: &Path) -> bool {
    let Ok(meta) = std::fs::symlink_metadata(path) else {
        return false;
    };
    if !meta.file_type().is_file() {
        return false;
    }
    let Ok(modified) = meta.modified() else {
        return false;
    };
    SystemTime::now().duration_since(modified).is_ok_and(|age| age < Duration::from_millis(FRESH_CORRUPT_LOCK_AGE_MS))
}

impl JournalBackend for DirectoryJournalBackend {
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
        lease.validate_version()?;
        if lease.owner_id.trim().is_empty() {
            return Err(FormatError::Io(String::from("journal lock owner_id must not be empty")));
        }
        self.pending_warnings.clear();
        let lease_bytes = serde_json::to_vec(lease)?;
        let mut corrupt_grace_attempts = 0usize;

        for attempt in 0..MAX_LOCK_ATTEMPTS {
            if self.try_create_file_exclusively(&self.lock_path(), LOCKFILE_NAME, &lease_bytes, true)? {
                return Ok(None);
            }

            match self.inspect_lockfile()? {
                LockfileState::Missing => continue,
                LockfileState::FutureVersion { version, max_supported } => {
                    return Err(FormatError::UnsupportedSchemaVersion { version, max_supported });
                }
                LockfileState::Active(existing) if !is_lease_reclaimable(&existing, now_epoch_ms) => {
                    return Err(FormatError::LeaseContention {
                        reason: format!(
                            "journal lock `{LOCKFILE_NAME}` is actively held by `{}` until {}ms",
                            existing.owner_id,
                            existing.expires_epoch_ms()
                        ),
                    });
                }
                LockfileState::Corrupt(_) if corrupt_grace_attempts < MAX_CORRUPT_GRACE_ATTEMPTS && is_fresh_corrupt_lockfile(&self.lock_path()) => {
                    corrupt_grace_attempts += 1;
                    std::thread::sleep(Duration::from_millis(CORRUPT_GRACE_BACKOFF_MS));
                    continue;
                }
                LockfileState::Active(_) | LockfileState::Corrupt(_) => {
                    let Some(guard) = self.try_acquire_eviction_guard(&lease.owner_id)? else {
                        if attempt + 1 < MAX_LOCK_ATTEMPTS {
                            std::thread::sleep(Duration::from_millis(LOCK_CONTENTION_BACKOFF_MS));
                            continue;
                        }
                        return Err(FormatError::LeaseContention {
                            reason: String::from("stale journal lock was claimed concurrently by another writer"),
                        });
                    };
                    let outcome = self.evict_lock_inside_guard(&lease_bytes, now_epoch_ms);
                    drop(guard);
                    if let Some(evicted) = outcome? {
                        return Ok(evicted);
                    }
                }
            }
        }

        Err(FormatError::LeaseContention { reason: String::from("concurrent journal lock contention") })
    }

    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
        lease.validate_version()?;
        let _guard = self.acquire_eviction_guard_with_retry(&lease.owner_id, "concurrent journal lock contention during renewal")?;
        let Some(existing) = self.read_lease()? else {
            return Err(FormatError::Io(String::from("cannot renew journal lock: lockfile missing")));
        };
        if existing.owner_id != lease.owner_id {
            return Err(FormatError::Io(format!("cannot renew journal lock owned by `{}` from `{}`", existing.owner_id, lease.owner_id)));
        }
        let mut refreshed = lease.clone();
        refreshed.acquired_epoch_ms = now_epoch_ms;
        let bytes = serde_json::to_vec(&refreshed)?;
        write_non_symlink_atomic(&self.lock_path(), &bytes)?;
        Ok(())
    }

    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
        let _guard = self.acquire_eviction_guard_with_retry(owner_id, "concurrent journal lock contention during release")?;
        let Some(existing) = self.read_lease()? else {
            return Ok(());
        };
        if existing.owner_id != owner_id {
            return Err(FormatError::Io(format!("cannot release journal lock owned by `{}` from `{owner_id}`", existing.owner_id)));
        }
        match std::fs::remove_file(self.lock_path()) {
            Ok(()) => {
                curvebook_platform::fs::sync_dir(&self.dir)?;
                Ok(())
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(FormatError::from(err)),
        }
    }

    fn restore_evicted_lease(&mut self, owner_id: &str, stale: &JournalLockLease) -> Result<(), FormatError> {
        stale.validate_version()?;
        let _guard = self.acquire_eviction_guard_with_retry(owner_id, "concurrent journal lock contention during lease restore")?;
        let Some(existing) = self.read_lease()? else {
            return Ok(());
        };
        if existing.owner_id != owner_id {
            return Err(FormatError::Io(format!("cannot restore evicted journal lock owned by `{}` from `{owner_id}`", existing.owner_id)));
        }
        let bytes = serde_json::to_vec(stale)?;
        write_non_symlink_atomic(&self.lock_path(), &bytes)?;
        Ok(())
    }

    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        match read_bounded_lock_bytes(&self.lock_path(), MAX_LOCKFILE_BYTES)? {
            BoundedLockRead::Missing => Ok(None),
            BoundedLockRead::Oversized(len) => {
                Err(FormatError::Json(format!("journal lock `{LOCKFILE_NAME}` size {len} bytes exceeds maximum {MAX_LOCKFILE_BYTES} bytes")))
            }
            BoundedLockRead::Bytes(bytes) => Ok(Some(JournalLockLease::from_json_bytes(&bytes)?)),
        }
    }

    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.clear_snapshot_covered_seq()?;
        write_non_symlink_atomic(&self.snapshot_path(), bytes)?;
        Ok(())
    }

    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        let outcome = self.write_snapshot_with_seq_outcome(bytes, covered_seq)?;
        self.pending_warnings.extend(outcome.warnings);
        Ok(())
    }

    fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
        let snapshot_crc = crc32fast::hash(bytes);
        self.write_snapshot_with_seq_and_crc_outcome(bytes, snapshot_crc, covered_seq)
    }

    fn write_snapshot_with_seq_and_crc_outcome(
        &mut self,
        bytes: &[u8],
        snapshot_crc32: u32,
        covered_seq: u64,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        self.write_snapshot_with_seq_and_crc_impl(bytes, snapshot_crc32, covered_seq, |pending_path, meta_path, dir| {
            std::fs::rename(pending_path, meta_path)?;
            curvebook_platform::fs::sync_dir(dir)?;
            Ok(())
        })
    }

    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        read_non_symlink_regular_file_if_exists(&self.snapshot_path(), crate::archive::MAX_ARCHIVE_FILE_BYTES)
    }

    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        let Some(snapshot_bytes) = self.read_snapshot()? else {
            return Ok(None);
        };
        self.read_snapshot_covered_seq_for(&snapshot_bytes)
    }

    fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
        let actual_crc = crc32fast::hash(snapshot_bytes);
        self.read_snapshot_covered_seq_for_crc(snapshot_bytes, actual_crc)
    }

    fn read_snapshot_covered_seq_for_crc(&self, snapshot_bytes: &[u8], snapshot_crc32: u32) -> Result<Option<u64>, FormatError> {
        let actual_len = u64::try_from(snapshot_bytes.len()).map_err(|_| FormatError::Io(String::from("snapshot length overflow")))?;
        self.read_snapshot_covered_seq_with_crc(snapshot_crc32, actual_len)
    }

    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        let mut removed_any = false;
        for path in [self.snapshot_meta_path(), self.pending_snapshot_meta_path()] {
            match std::fs::remove_file(path) {
                Ok(()) => removed_any = true,
                Err(err) if err.kind() == ErrorKind::NotFound => {}
                Err(err) => return Err(FormatError::from(err)),
            }
        }
        if removed_any {
            curvebook_platform::fs::sync_dir(&self.dir)?;
        }
        Ok(())
    }

    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
        // Keep the journal file descriptor open in append mode and track trailing-newline state
        // in memory instead of repeating lstat + open + seek + 1-byte read per edit (`CB-1197`).
        // A single `fstat` on the open fd detects any external partial write/truncation.
        let handle = self.open_or_get_journal_handle()?;
        let disk_len = handle.file.metadata()?.len();
        if disk_len != handle.len {
            handle.ends_with_newline = if disk_len > 0 {
                handle.file.seek(SeekFrom::Start(disk_len - 1))?;
                let mut last = [0u8; 1];
                handle.file.read_exact(&mut last)?;
                last[0] == b'\n'
            } else {
                true
            };
            handle.file.seek(SeekFrom::End(0))?;
            handle.len = disk_len;
        }
        let pre_len = handle.len;
        let needs_leading_newline = pre_len > 0 && !handle.ends_with_newline;
        let needs_trailing_newline = !ndjson_line.ends_with('\n');
        let added_bytes =
            (ndjson_line.len() as u64).saturating_add(u64::from(needs_leading_newline)).saturating_add(u64::from(needs_trailing_newline));

        let write_result = (|| -> std::io::Result<()> {
            if needs_leading_newline {
                handle.file.write_all(b"\n")?;
            }
            handle.file.write_all(ndjson_line.as_bytes())?;
            if needs_trailing_newline {
                handle.file.write_all(b"\n")?;
            }
            handle.file.sync_data()?;
            Ok(())
        })();
        if let Err(err) = write_result {
            let _ = handle.file.set_len(pre_len);
            self.open_journal = None;
            return Err(FormatError::from(err));
        }
        handle.len = pre_len.saturating_add(added_bytes);
        handle.ends_with_newline = true;
        Ok(())
    }

    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        Ok(read_non_symlink_regular_file_if_exists(&self.journal_path(), MAX_JOURNAL_BYTES)?.unwrap_or_default())
    }

    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.open_journal = None;
        write_non_symlink_atomic(&self.journal_path(), bytes)
    }

    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.open_journal = None;
        match std::fs::remove_file(self.journal_path()) {
            Ok(()) => {
                curvebook_platform::fs::sync_dir(&self.dir)?;
                Ok(())
            }
            Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
            Err(err) => Err(FormatError::from(err)),
        }
    }

    fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
        std::mem::take(&mut self.pending_warnings)
    }

    fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
        let journal_path = self.journal_path();
        let pre_meta = match std::fs::symlink_metadata(&journal_path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Some(Box::new(std::io::empty()))),
            Err(err) => return Err(FormatError::from(err)),
        };
        if !pre_meta.file_type().is_file() {
            return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", journal_path.display())));
        }
        let max_bytes_u64 = u64::try_from(max_bytes).unwrap_or(u64::MAX);
        let pre_len = pre_meta.len();
        if pre_len > max_bytes_u64 {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` size ({pre_len} bytes) exceeds maximum replay limit ({max_bytes} bytes)"),
            });
        }
        let mut opts = OpenOptions::new();
        opts.read(true);
        #[cfg(unix)]
        apply_no_symlink_nonblock(&mut opts);
        let file = match opts.open(&journal_path) {
            Ok(file) => file,
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(Some(Box::new(std::io::empty()))),
            #[cfg(unix)]
            Err(err) if is_unix_eloop(&err) => {
                return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", journal_path.display())));
            }
            Err(err) => return Err(FormatError::from(err)),
        };
        let fd_meta = file.metadata()?;
        if !fd_meta.file_type().is_file() {
            return Err(FormatError::Io(format!("journal path `{}` must be a regular non-symlink file", journal_path.display())));
        }
        #[cfg(unix)]
        verify_same_file_identity(&journal_path, &pre_meta, &fd_meta)?;
        let file_len = fd_meta.len();
        if file_len > max_bytes_u64 {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` size ({file_len} bytes) exceeds maximum replay limit ({max_bytes} bytes)"),
            });
        }
        let limited = std::io::Read::take(file, max_bytes_u64.saturating_add(1));
        Ok(Some(Box::new(std::io::BufReader::new(limited))))
    }
}
