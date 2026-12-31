//! Crash-recovery write-ahead journal, atomic snapshots, and lease locking (`G2`).
//!
//! Provides two parity backends behind [`JournalBackend`]:
//! - [`MemoryJournalBackend`]: zero-OS-call in-memory model with JSON export/import
//!   (`to_web_storage_json` / `from_web_storage_json`).
//! - [`DirectoryJournalBackend`]: native directory storage
//!   using exclusive lockfile creation (`curvebook.lock`), atomic temp-file + rename snapshots
//!   (`snapshot.curvebook`), and append-only NDJSON command records (`ops.journal`).

mod backend_dir;
mod lease;
mod replay;
#[cfg(test)]
mod tests;
mod wal;

pub use self::backend_dir::DirectoryJournalBackend;
#[cfg(test)]
use self::backend_dir::read_bounded_lock_bytes;
pub use self::lease::{
    ActiveJournalLease, IsolatedJournalOpen, JournalLockLease, RecoveryRootScan, canonicalize_document_path_string, find_concurrent_document_leases,
    is_dead_local_owner, is_dead_same_host_owner, is_isolated_journal_dir_name, is_lease_contention_error, is_lease_reclaimable,
    open_or_fallback_isolated_dir, renew_directory_lease_if_owned, scan_recovery_root,
};
pub use self::wal::{JournalOpRecord, compute_record_crc32};

#[cfg(test)]
use self::replay::{LazySnapshotDigest, extract_matching_snapshot_marker};
use self::replay::{PublishedSnapshotMarker, build_snapshot_marker_record, compact_covered_journal_records, recover_journal_contents};
use self::wal::encode_journal_op_ndjson_line;

use serde::{Deserialize, Serialize};
use std::sync::atomic::AtomicU64;

use crate::FormatError;

/// Current persisted format version of [`JournalOpRecord`] entries in `ops.journal`.
pub const CURRENT_JOURNAL_VERSION: u32 = 2;
/// Current persisted format version of [`JournalLockLease`] files (`curvebook.lock`).
pub const CURRENT_LOCK_VERSION: u32 = 1;

/// Filename of the exclusive writer lease file on native backends.
pub const LOCKFILE_NAME: &str = "curvebook.lock";
/// Filename of the baseline atomic project snapshot on native backends.
pub const SNAPSHOT_FILE_NAME: &str = "snapshot.curvebook";
/// Filename of the append-only NDJSON recovery journal on native backends.
pub const JOURNAL_FILE_NAME: &str = "ops.journal";

/// Maximum serialized web-storage JSON payload size accepted by [`MemoryJournalBackend`] (64 MiB).
pub const MAX_WEB_STORAGE_JSON_BYTES: usize = 64 * 1024 * 1024;
/// Default maximum `ops.journal` size in bytes allowed during recording and recovery replay (32 MiB).
pub const MAX_JOURNAL_BYTES: usize = 32 * 1024 * 1024;
/// Default maximum single NDJSON record line length in bytes in `ops.journal` (16 MiB).
pub const MAX_JOURNAL_LINE_BYTES: usize = 16 * 1024 * 1024;
/// Default maximum number of non-empty records in `ops.journal` allowed during recording and replay.
pub const MAX_JOURNAL_RECORDS: usize = 65_536;

/// Resource limits enforced on WAL journal recording and crash-recovery replay.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalLimits {
    /// Maximum cumulative byte size of `ops.journal`.
    pub max_bytes: usize,
    /// Maximum byte length of a single line in `ops.journal`.
    pub max_line_bytes: usize,
    /// Maximum number of non-empty lines/records in `ops.journal`.
    pub max_records: usize,
}

impl Default for JournalLimits {
    fn default() -> Self {
        Self { max_bytes: MAX_JOURNAL_BYTES, max_line_bytes: MAX_JOURNAL_LINE_BYTES, max_records: MAX_JOURNAL_RECORDS }
    }
}

pub(super) const EVICTION_LOCK_FILE_NAME: &str = ".curvebook.lock.evict";
pub(super) const EVICTION_LOCK_TTL_MS: u64 = 5_000;
pub(super) const MAX_LOCK_ATTEMPTS: usize = 32;
pub(super) const LOCK_CONTENTION_BACKOFF_MS: u64 = 2;
pub(super) const MAX_CORRUPT_GRACE_ATTEMPTS: usize = 12;
pub(super) const CORRUPT_GRACE_BACKOFF_MS: u64 = 5;
pub(super) const FRESH_CORRUPT_LOCK_AGE_MS: u64 = 500;
pub(super) const MAX_LOCKFILE_BYTES: usize = 64 * 1024;
pub(super) static LOCK_TMP_SEQ: AtomicU64 = AtomicU64::new(1);

pub(super) fn default_v1() -> u32 {
    1
}

pub(super) const SNAPSHOT_META_FILE_NAME: &str = "snapshot.meta.json";
/// Staging filename written before replacing `snapshot.curvebook` so crashes during snapshot
/// replacement still keep the covered journal sequence paired with the snapshot checksum.
pub(super) const SNAPSHOT_PENDING_META_FILE_NAME: &str = "snapshot.pending.meta.json";
pub(super) const CURRENT_SNAPSHOT_META_VERSION: u32 = 1;
/// Sentinel key embedded in legacy-backend fallback checkpoint markers inside `ops.journal`.
pub(super) const SNAPSHOT_MARKER_KEY: &str = "__curvebook_snapshot_marker__";

/// Structured warning emitted when crash recovery quarantines a damaged journal entry without
/// aborting recovery of intact records.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalRecoveryWarning {
    /// 1-based non-empty line index in `ops.journal` (`0` if journal-wide).
    pub line: usize,
    /// Classification tag (`"corrupt_tail_line"`, `"corrupt_interior_line"`, etc.).
    pub kind: String,
    /// Human-readable description of the recovered defect.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SnapshotMeta {
    #[serde(default = "default_v1")]
    format_version: u32,
    covered_seq: u64,
    snapshot_crc32: u32,
    snapshot_len: u64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct SnapshotMarkerPayload {
    covered_seq: u64,
    snapshot_crc32: u32,
    snapshot_len: u64,
}

/// Diagnostic and replayed payload returned by [`CrashRecoveryJournal::open_or_recover`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecoveryReport {
    /// Baseline snapshot payload read from `snapshot.curvebook`, if present.
    pub snapshot: Option<Vec<u8>>,
    /// Highest journal sequence number covered by `snapshot`, when recorded atomically at checkpoint.
    #[serde(default)]
    pub snapshot_covered_seq: Option<u64>,
    /// Validated journal command payloads in strict replay sequence order (`seq > snapshot_covered_seq`).
    pub recovered_commands: Vec<serde_json::Value>,
    /// Sequence numbers matching `recovered_commands` 1:1.
    pub recovered_seqs: Vec<u64>,
    /// Number of incomplete/torn tail lines dropped cleanly from `ops.journal`.
    pub discarded_corrupt_tail_lines: usize,
    /// Number of damaged interior lines quarantined cleanly from `ops.journal`.
    #[serde(default)]
    pub discarded_corrupt_interior_lines: usize,
    /// Structured warnings emitted for quarantined/repaired journal entries during recovery.
    #[serde(default)]
    pub warnings: Vec<JournalRecoveryWarning>,
    /// Stale lease that was evicted during recovery, if any.
    pub recovered_from_stale_lock: Option<JournalLockLease>,
    /// Active lease held by the reopened [`CrashRecoveryJournal`].
    pub active_lease: JournalLockLease,
}

impl RecoveryReport {
    /// Total corrupt/truncated lines quarantined across tail and interior positions.
    pub fn total_discarded_corrupt_lines(&self) -> usize {
        self.discarded_corrupt_tail_lines.saturating_add(self.discarded_corrupt_interior_lines)
    }
}

/// Outcome of durably publishing a snapshot (and its covered journal sequence) before any
/// post-publication journal cleanup.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct SnapshotPublishOutcome {
    /// Non-fatal warnings recorded when post-publication metadata finalization or directory sync
    /// failed after recovery already recognizes the published snapshot.
    pub warnings: Vec<JournalRecoveryWarning>,
}

/// Structured commit outcome returned by [`CrashRecoveryJournal::checkpoint`].
///
/// Durable publication of the new snapshot (and its covered journal sequence) is the explicit
/// transaction boundary: pre-publication errors return `Err` so callers roll back, whereas
/// post-publication metadata finalization or `ops.journal` truncation failures return
/// `Ok(CheckpointOutcome)` with retryable cleanup/warning details so callers preserve the
/// matching in-memory edit.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CheckpointOutcome {
    /// Highest journal sequence number durably covered by the published snapshot.
    pub covered_seq: u64,
    /// `true` when post-publication `ops.journal` truncation failed and remains retryable.
    pub pending_journal_cleanup: bool,
    /// Non-fatal post-publication warnings (metadata finalization/dir sync or retryable cleanup).
    pub warnings: Vec<JournalRecoveryWarning>,
}

impl CheckpointOutcome {
    /// Whether the checkpoint committed with zero post-publication warnings or pending cleanup.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        !self.pending_journal_cleanup && self.warnings.is_empty()
    }
}

/// Storage backend abstraction for [`CrashRecoveryJournal`].
pub trait JournalBackend {
    /// Atomically acquire an exclusive lease, evicting a pre-existing lease only if it is stale.
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError>;

    /// Refresh an active lease already held by `lease.owner_id`.
    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError>;

    /// Release the lock lease if currently owned by `owner_id`.
    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError>;

    /// Atomically restore an evicted stale lock lease while `owner_id` still holds the lock.
    ///
    /// Called on failed crash-recovery paths so snapshot-only crash directories retain their stale
    /// lock marker instead of deleting `curvebook.lock` and hiding the directory from future scans.
    fn restore_evicted_lease(&mut self, owner_id: &str, stale: &JournalLockLease) -> Result<(), FormatError> {
        let _ = stale;
        self.release_lease(owner_id)
    }

    /// Read the currently persisted lease, if any.
    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError>;

    /// Write `snapshot.curvebook` atomically so readers never observe partial snapshot bytes.
    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError>;

    /// Atomically replace `snapshot.curvebook` and bind `covered_seq` to the new snapshot bytes.
    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        let _ = covered_seq;
        self.write_snapshot_atomic(bytes)
    }

    /// Atomically replace `snapshot.curvebook` and bind `covered_seq` to the new snapshot bytes,
    /// returning post-publication metadata/sync warnings if recovery already recognizes the snapshot.
    fn write_snapshot_with_seq_outcome(&mut self, bytes: &[u8], covered_seq: u64) -> Result<SnapshotPublishOutcome, FormatError> {
        self.write_snapshot_with_seq(bytes, covered_seq)?;
        Ok(SnapshotPublishOutcome::default())
    }

    /// Atomically replace `snapshot.curvebook` and bind `covered_seq` using a precomputed CRC-32
    /// of `bytes` so callers avoid hashing the full snapshot multiple times (`CB-1197`).
    fn write_snapshot_with_seq_and_crc_outcome(
        &mut self,
        bytes: &[u8],
        snapshot_crc32: u32,
        covered_seq: u64,
    ) -> Result<SnapshotPublishOutcome, FormatError> {
        let _ = snapshot_crc32;
        self.write_snapshot_with_seq_outcome(bytes, covered_seq)
    }

    /// Read baseline `snapshot.curvebook` bytes if present.
    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError>;

    /// Read the highest journal sequence covered by the persisted snapshot, if known.
    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        Ok(None)
    }

    /// Read the highest journal sequence covered by `snapshot_bytes` without re-reading the
    /// persisted snapshot file when supported by the backend.
    ///
    /// Existing [`JournalBackend`] implementations fall back to [`Self::read_snapshot_covered_seq`].
    fn read_snapshot_covered_seq_for(&self, snapshot_bytes: &[u8]) -> Result<Option<u64>, FormatError> {
        let _ = snapshot_bytes;
        self.read_snapshot_covered_seq()
    }

    /// Read the highest journal sequence covered by `snapshot_bytes` using a precomputed CRC-32
    /// (`CB-1197`).
    fn read_snapshot_covered_seq_for_crc(&self, snapshot_bytes: &[u8], snapshot_crc32: u32) -> Result<Option<u64>, FormatError> {
        let _ = snapshot_crc32;
        self.read_snapshot_covered_seq_for(snapshot_bytes)
    }

    /// Clear persisted snapshot-covered sequence metadata once the journal has been cleared cleanly.
    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        Ok(())
    }

    /// Append a single NDJSON journal entry line to `ops.journal`.
    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError>;

    /// Read raw bytes from `ops.journal` (empty vector if absent).
    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError>;

    /// Open a bounded streaming reader over `ops.journal` when supported by the backend.
    ///
    /// Returning `Ok(None)` falls back to [`Self::read_journal_bytes`].
    fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
        let _ = max_bytes;
        Ok(None)
    }

    /// Drain non-fatal recovery warnings recorded during backend operations such as reclaiming a
    /// corrupt lockfile.
    fn take_recovery_warnings(&mut self) -> Vec<JournalRecoveryWarning> {
        Vec::new()
    }

    /// Atomically replace `ops.journal` bytes (for example after stripping damaged lines).
    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError>;

    /// Remove or empty `ops.journal` on checkpoint or clean close.
    fn clear_journal(&mut self) -> Result<(), FormatError>;
}

fn base64_encoded_len(raw_len: usize) -> usize {
    raw_len.div_ceil(3).saturating_mul(4)
}

mod serde_compact_bytes {
    use std::fmt;

    use serde::de::{SeqAccess, Visitor};
    use serde::{Deserializer, Serializer};

    use super::MAX_WEB_STORAGE_JSON_BYTES;

    pub(super) fn serialize<S: Serializer>(bytes: &[u8], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&curvebook_platform::base64::encode(bytes))
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<u8>, D::Error> {
        struct CompactBytesVisitor;

        impl<'de> Visitor<'de> for CompactBytesVisitor {
            type Value = Vec<u8>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("a base64 string or array of byte integers")
            }

            fn visit_str<E: serde::de::Error>(self, value: &str) -> Result<Self::Value, E> {
                if value.is_empty() {
                    return Ok(Vec::new());
                }
                curvebook_platform::base64::decode_capped(value, MAX_WEB_STORAGE_JSON_BYTES).map_err(serde::de::Error::custom)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let cap = seq.size_hint().unwrap_or(0).min(MAX_WEB_STORAGE_JSON_BYTES);
                let mut out = Vec::with_capacity(cap);
                while let Some(byte) = seq.next_element::<u8>()? {
                    out.push(byte);
                }
                Ok(out)
            }
        }

        deserializer.deserialize_any(CompactBytesVisitor)
    }
}

mod serde_opt_compact_bytes {
    use std::fmt;

    use serde::Serializer;
    use serde::de::{Deserializer, Visitor};

    use super::serde_compact_bytes;

    pub(super) fn serialize<S: Serializer>(value: &Option<Vec<u8>>, serializer: S) -> Result<S::Ok, S::Error> {
        match value {
            Some(bytes) => serde_compact_bytes::serialize(bytes, serializer),
            None => serializer.serialize_none(),
        }
    }

    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<Vec<u8>>, D::Error> {
        struct OptCompactBytesVisitor;

        impl<'de> Visitor<'de> for OptCompactBytesVisitor {
            type Value = Option<Vec<u8>>;

            fn expecting(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
                formatter.write_str("null, a base64 string, or an array of byte integers")
            }

            fn visit_none<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_unit<E: serde::de::Error>(self) -> Result<Self::Value, E> {
                Ok(None)
            }

            fn visit_some<D2: Deserializer<'de>>(self, deserializer: D2) -> Result<Self::Value, D2::Error> {
                serde_compact_bytes::deserialize(deserializer).map(Some)
            }
        }

        deserializer.deserialize_option(OptCompactBytesVisitor)
    }
}

/// Pure in-memory journal backend with zero OS calls, plus web-storage JSON import/export.
///
/// Models in-memory journal + lease semantics.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct MemoryJournalBackend {
    #[serde(default)]
    lease: Option<JournalLockLease>,
    #[serde(default, with = "serde_opt_compact_bytes")]
    snapshot: Option<Vec<u8>>,
    #[serde(default)]
    snapshot_covered_seq: Option<u64>,
    #[serde(default, with = "serde_compact_bytes")]
    journal_bytes: Vec<u8>,
}

impl MemoryJournalBackend {
    /// Create an empty in-memory journal backend.
    pub fn new() -> Self {
        Self::default()
    }

    /// Export the entire backend state (lock lease, baseline snapshot, and journal) as JSON
    /// suitable for persisting into browser `localStorage`.
    pub fn to_web_storage_json(&self) -> Result<String, FormatError> {
        let snapshot_b64_len = self.snapshot.as_ref().map_or(0, |bytes| base64_encoded_len(bytes.len()));
        let journal_b64_len = base64_encoded_len(self.journal_bytes.len());
        if snapshot_b64_len.saturating_add(journal_b64_len) > MAX_WEB_STORAGE_JSON_BYTES {
            return Err(FormatError::Io(format!("web-storage journal payload exceeds budget of {MAX_WEB_STORAGE_JSON_BYTES} bytes")));
        }
        let json = serde_json::to_string(self)?;
        if json.len() > MAX_WEB_STORAGE_JSON_BYTES {
            return Err(FormatError::Io(format!(
                "web-storage journal payload ({} bytes) exceeds budget of {MAX_WEB_STORAGE_JSON_BYTES} bytes",
                json.len()
            )));
        }
        Ok(json)
    }

    /// Restore a [`MemoryJournalBackend`] from a JSON string previously created by
    /// [`Self::to_web_storage_json`].
    pub fn from_web_storage_json(json: &str) -> Result<Self, FormatError> {
        if json.len() > MAX_WEB_STORAGE_JSON_BYTES {
            return Err(FormatError::Io(format!(
                "web-storage journal payload ({} bytes) exceeds budget of {MAX_WEB_STORAGE_JSON_BYTES} bytes",
                json.len()
            )));
        }
        let backend: Self = serde_json::from_str(json)?;
        if let Some(lease) = &backend.lease {
            lease.validate_version()?;
            if lease.owner_id.trim().is_empty() {
                return Err(FormatError::Json(String::from("journal lock owner_id must not be empty")));
            }
        }
        Ok(backend)
    }

    /// Inspect the stored snapshot bytes, if present.
    pub fn snapshot_bytes(&self) -> Option<&[u8]> {
        self.snapshot.as_deref()
    }

    /// Inspect the raw journal bytes currently stored.
    pub fn journal_bytes(&self) -> &[u8] {
        &self.journal_bytes
    }

    /// Return the currently stored lock lease, if present.
    pub fn lock_lease(&self) -> Option<&JournalLockLease> {
        self.lease.as_ref()
    }

    /// Overwrite the stored lock lease directly (useful for modeling pre-crash browser storage state).
    pub fn set_lock_lease(&mut self, lease: Option<JournalLockLease>) {
        self.lease = lease;
    }

    /// Append raw bytes directly to the in-memory journal buffer (e.g. simulating a torn tail write).
    pub fn append_raw_journal_bytes(&mut self, bytes: &[u8]) {
        self.journal_bytes.extend_from_slice(bytes);
    }

    /// Replace the raw in-memory journal buffer directly.
    pub fn set_raw_journal_bytes(&mut self, bytes: Vec<u8>) {
        self.journal_bytes = bytes;
    }
}

impl JournalBackend for MemoryJournalBackend {
    fn acquire_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<Option<JournalLockLease>, FormatError> {
        lease.validate_version()?;
        if lease.owner_id.trim().is_empty() {
            return Err(FormatError::Io(String::from("journal lock owner_id must not be empty")));
        }
        let evicted = match &self.lease {
            Some(existing) => {
                existing.validate_version()?;
                if existing.owner_id.trim().is_empty() {
                    None
                } else if !is_lease_reclaimable(existing, now_epoch_ms) {
                    return Err(FormatError::LeaseContention {
                        reason: format!(
                            "journal lock `{LOCKFILE_NAME}` is actively held by `{}` until {}ms",
                            existing.owner_id,
                            existing.expires_epoch_ms()
                        ),
                    });
                } else {
                    Some(existing.clone())
                }
            }
            None => None,
        };
        self.lease = Some(lease.clone());
        Ok(evicted)
    }

    fn renew_lease(&mut self, lease: &JournalLockLease, now_epoch_ms: u64) -> Result<(), FormatError> {
        lease.validate_version()?;
        let Some(existing) = &self.lease else {
            return Err(FormatError::Io(String::from("cannot renew journal lock: no active lease present")));
        };
        existing.validate_version()?;
        if existing.owner_id != lease.owner_id {
            return Err(FormatError::Io(format!("cannot renew journal lock owned by `{}` from `{}`", existing.owner_id, lease.owner_id)));
        }
        let mut refreshed = lease.clone();
        refreshed.acquired_epoch_ms = now_epoch_ms;
        self.lease = Some(refreshed);
        Ok(())
    }

    fn release_lease(&mut self, owner_id: &str) -> Result<(), FormatError> {
        match &self.lease {
            None => Ok(()),
            Some(existing) if existing.owner_id == owner_id => {
                self.lease = None;
                Ok(())
            }
            Some(existing) => Err(FormatError::Io(format!("cannot release journal lock owned by `{}` from `{owner_id}`", existing.owner_id))),
        }
    }

    fn restore_evicted_lease(&mut self, owner_id: &str, stale: &JournalLockLease) -> Result<(), FormatError> {
        stale.validate_version()?;
        match &self.lease {
            None => Ok(()),
            Some(existing) if existing.owner_id == owner_id => {
                self.lease = Some(stale.clone());
                Ok(())
            }
            Some(existing) => Err(FormatError::Io(format!("cannot restore evicted journal lock owned by `{}` from `{owner_id}`", existing.owner_id))),
        }
    }

    fn read_lease(&self) -> Result<Option<JournalLockLease>, FormatError> {
        if let Some(existing) = &self.lease {
            existing.validate_version()?;
        }
        Ok(self.lease.clone())
    }

    fn write_snapshot_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.snapshot = Some(bytes.to_vec());
        self.snapshot_covered_seq = None;
        Ok(())
    }

    fn write_snapshot_with_seq(&mut self, bytes: &[u8], covered_seq: u64) -> Result<(), FormatError> {
        self.snapshot = Some(bytes.to_vec());
        self.snapshot_covered_seq = Some(covered_seq);
        Ok(())
    }

    fn read_snapshot(&self) -> Result<Option<Vec<u8>>, FormatError> {
        Ok(self.snapshot.clone())
    }

    fn read_snapshot_covered_seq(&self) -> Result<Option<u64>, FormatError> {
        Ok(self.snapshot_covered_seq)
    }

    fn clear_snapshot_covered_seq(&mut self) -> Result<(), FormatError> {
        self.snapshot_covered_seq = None;
        Ok(())
    }

    fn append_journal_line(&mut self, ndjson_line: &str) -> Result<(), FormatError> {
        if !self.journal_bytes.is_empty() && !self.journal_bytes.ends_with(b"\n") {
            self.journal_bytes.push(b'\n');
        }
        self.journal_bytes.extend_from_slice(ndjson_line.as_bytes());
        if !ndjson_line.ends_with('\n') {
            self.journal_bytes.push(b'\n');
        }
        Ok(())
    }

    fn read_journal_bytes(&self) -> Result<Vec<u8>, FormatError> {
        Ok(self.journal_bytes.clone())
    }

    fn open_journal_stream(&self, max_bytes: usize) -> Result<Option<Box<dyn std::io::BufRead + '_>>, FormatError> {
        if self.journal_bytes.len() > max_bytes {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal size {} bytes exceeds maximum replay limit of {max_bytes} bytes", self.journal_bytes.len()),
            });
        }
        Ok(Some(Box::new(std::io::Cursor::new(self.journal_bytes.as_slice()))))
    }

    fn replace_journal_bytes_atomic(&mut self, bytes: &[u8]) -> Result<(), FormatError> {
        self.journal_bytes = bytes.to_vec();
        Ok(())
    }

    fn clear_journal(&mut self) -> Result<(), FormatError> {
        self.journal_bytes.clear();
        Ok(())
    }
}

/// Crash-recovery journal session managing exclusive lock acquisition, NDJSON command logging,
/// atomic snapshot checkpointing, torn-tail truncation, and clean shutdown.
#[derive(Debug)]
pub struct CrashRecoveryJournal<B: JournalBackend> {
    backend: B,
    lease: JournalLockLease,
    last_seq: u64,
    limits: JournalLimits,
    pending_record_count: usize,
    pending_journal_bytes: usize,
    published_covered_seq: Option<u64>,
    pending_journal_cleanup: bool,
}

impl<B: JournalBackend> CrashRecoveryJournal<B> {
    /// Open a journal session, acquiring or recovering a stale lock lease, loading any baseline
    /// snapshot, validating CRC32 checksums of `ops.journal`, and safely truncating torn tail
    /// lines without crashing using [`JournalLimits::default`].
    pub fn open_or_recover(backend: B, owner_id: impl Into<String>, ttl_ms: u64, now_epoch_ms: u64) -> Result<(Self, RecoveryReport), FormatError> {
        Self::open_or_recover_with_limits(backend, owner_id, ttl_ms, now_epoch_ms, JournalLimits::default())
    }

    /// Open a journal session using explicit replay/size [`JournalLimits`].
    pub fn open_or_recover_with_limits(
        mut backend: B,
        owner_id: impl Into<String>,
        ttl_ms: u64,
        now_epoch_ms: u64,
        limits: JournalLimits,
    ) -> Result<(Self, RecoveryReport), FormatError> {
        let lease = JournalLockLease::new(owner_id, now_epoch_ms, ttl_ms)?;
        let recovered_from_stale_lock = backend.acquire_lease(&lease, now_epoch_ms)?;
        let lock_warnings = backend.take_recovery_warnings();

        let recovered_state = match recover_journal_contents(&mut backend, limits) {
            Ok(state) => state,
            Err(err) => {
                if let Some(ref stale) = recovered_from_stale_lock {
                    let _ = backend.restore_evicted_lease(&lease.owner_id, stale);
                } else {
                    let _ = backend.release_lease(&lease.owner_id);
                }
                return Err(err);
            }
        };

        let mut warnings = lock_warnings;
        warnings.extend(recovered_state.warnings);

        let last_seq = recovered_state.last_seq;
        let pending_record_count = recovered_state.remaining_record_count;
        let pending_journal_bytes = recovered_state.remaining_journal_bytes;
        let published_covered_seq = recovered_state.snapshot_covered_seq;
        let report = RecoveryReport {
            snapshot: recovered_state.snapshot,
            snapshot_covered_seq: recovered_state.snapshot_covered_seq,
            recovered_commands: recovered_state.commands,
            recovered_seqs: recovered_state.seqs,
            discarded_corrupt_tail_lines: recovered_state.discarded_corrupt_tail_lines,
            discarded_corrupt_interior_lines: recovered_state.discarded_corrupt_interior_lines,
            warnings,
            recovered_from_stale_lock,
            active_lease: lease.clone(),
        };
        Ok((
            Self {
                backend,
                lease,
                last_seq,
                limits,
                pending_record_count,
                pending_journal_bytes,
                published_covered_seq,
                pending_journal_cleanup: false,
            },
            report,
        ))
    }

    /// Return the active [`JournalLimits`] enforced for replay and command appends.
    pub fn limits(&self) -> JournalLimits {
        self.limits
    }

    /// Whether a previous checkpoint left covered records in `ops.journal` because post-publication
    /// truncation failed and awaits retry.
    #[must_use]
    pub const fn has_pending_journal_cleanup(&self) -> bool {
        self.pending_journal_cleanup
    }

    /// Transform the underlying [`JournalBackend`] while preserving the active lease, sequence
    /// number, and replay/write limits.
    pub fn map_backend<B2: JournalBackend>(self, f: impl FnOnce(B) -> B2) -> CrashRecoveryJournal<B2> {
        CrashRecoveryJournal {
            backend: f(self.backend),
            lease: self.lease,
            last_seq: self.last_seq,
            limits: self.limits,
            pending_record_count: self.pending_record_count,
            pending_journal_bytes: self.pending_journal_bytes,
            published_covered_seq: self.published_covered_seq,
            pending_journal_cleanup: self.pending_journal_cleanup,
        }
    }

    fn ensure_lease_ownership(&self, action: &str) -> Result<(), FormatError> {
        let Some(existing) = self.backend.read_lease()? else {
            return Err(FormatError::Io(format!("cannot {action}: journal lock `{LOCKFILE_NAME}` is missing")));
        };
        if existing.owner_id != self.lease.owner_id {
            return Err(FormatError::Io(format!(
                "cannot {action}: journal lock `{LOCKFILE_NAME}` is owned by `{}` instead of `{}`",
                existing.owner_id, self.lease.owner_id
            )));
        }
        Ok(())
    }

    /// Append a new command JSON payload to `ops.journal` with monotonic sequence and CRC32.
    pub fn record_command(&mut self, command_json: serde_json::Value) -> Result<u64, FormatError> {
        self.ensure_lease_ownership("record journal command")?;
        let seq = self.last_seq.checked_add(1).ok_or_else(|| FormatError::Io(String::from("journal sequence number overflow")))?;
        let line = encode_journal_op_ndjson_line(seq, &command_json)?;
        if line.len() > self.limits.max_line_bytes {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!(
                    "journal `{JOURNAL_FILE_NAME}` record size ({} bytes) exceeds maximum line limit ({} bytes)",
                    line.len(),
                    self.limits.max_line_bytes
                ),
            });
        }
        let next_record_count = self.pending_record_count.checked_add(1).filter(|&count| count <= self.limits.max_records).ok_or_else(|| {
            FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` record count exceeds maximum limit ({} records)", self.limits.max_records),
            }
        })?;
        let appended_bytes = if line.ends_with('\n') { line.len() } else { line.len().saturating_add(1) };
        let next_journal_bytes =
            self.pending_journal_bytes.checked_add(appended_bytes).filter(|&total| total <= self.limits.max_bytes).ok_or_else(|| {
                FormatError::JournalLimitExceeded {
                    reason: format!("journal `{JOURNAL_FILE_NAME}` size exceeds maximum replay limit ({} bytes)", self.limits.max_bytes),
                }
            })?;
        self.backend.append_journal_line(&line)?;
        self.pending_record_count = next_record_count;
        self.pending_journal_bytes = next_journal_bytes;
        self.last_seq = seq;
        Ok(seq)
    }

    fn publish_snapshot_and_optional_marker(
        &mut self,
        snapshot_bytes: &[u8],
    ) -> Result<(Option<PublishedSnapshotMarker>, Vec<JournalRecoveryWarning>), FormatError> {
        let covered_seq = self.last_seq;
        // Compute snapshot CRC-32 once and reuse it for both metadata publication and
        // covered-sequence confirmation (`CB-1197`).
        let snapshot_crc = crc32fast::hash(snapshot_bytes);
        let publish_outcome = self.backend.write_snapshot_with_seq_and_crc_outcome(snapshot_bytes, snapshot_crc, covered_seq)?;
        let backend_stored_seq = self.backend.read_snapshot_covered_seq_for_crc(snapshot_bytes, snapshot_crc)? == Some(covered_seq);
        if covered_seq > 0 && !backend_stored_seq {
            let marker_seq = self.last_seq.checked_add(1).ok_or_else(|| FormatError::Io(String::from("journal sequence number overflow")))?;
            let marker = build_snapshot_marker_record(marker_seq, covered_seq, snapshot_bytes)?;
            let line = marker.to_ndjson_line()?;
            self.backend.append_journal_line(&line)?;
            let line_bytes = if line.ends_with('\n') { line.len() } else { line.len().saturating_add(1) };
            return Ok((Some(PublishedSnapshotMarker { seq: marker_seq, line_bytes }), publish_outcome.warnings));
        }
        Ok((None, publish_outcome.warnings))
    }

    /// Persist an atomic snapshot checkpoint binding the covered journal sequence BEFORE
    /// truncating `ops.journal`.
    ///
    /// Snapshot publication (where recovery recognizes the new snapshot and covered sequence) is the
    /// explicit transaction boundary: pre-publication errors return `Err`, while post-publication
    /// metadata finalization or `ops.journal` truncation failures return `Ok(CheckpointOutcome)`
    /// with retryable cleanup/warning status.
    pub fn checkpoint(&mut self, snapshot_bytes: &[u8]) -> Result<CheckpointOutcome, FormatError> {
        self.ensure_lease_ownership("checkpoint journal")?;
        let covered_seq = self.last_seq;
        let (appended_marker, mut warnings) = self.publish_snapshot_and_optional_marker(snapshot_bytes)?;
        self.published_covered_seq = Some(covered_seq);
        if let Err(err) = self.backend.clear_journal() {
            if let Some(marker) = appended_marker {
                self.last_seq = marker.seq;
                self.pending_record_count = self.pending_record_count.saturating_add(1);
                self.pending_journal_bytes = self.pending_journal_bytes.saturating_add(marker.line_bytes);
                self.published_covered_seq = Some(marker.seq);
            }
            self.pending_journal_cleanup = true;
            warnings.push(JournalRecoveryWarning {
                line: 0,
                kind: String::from("checkpoint_journal_cleanup_pending"),
                message: format!("snapshot committed for seq {covered_seq}, but truncating `{JOURNAL_FILE_NAME}` failed (retryable): {err}"),
            });
            return Ok(CheckpointOutcome { covered_seq, pending_journal_cleanup: true, warnings });
        }
        self.pending_record_count = 0;
        self.pending_journal_bytes = 0;
        self.pending_journal_cleanup = false;
        Ok(CheckpointOutcome { covered_seq, pending_journal_cleanup: false, warnings })
    }

    /// Retry post-publication `ops.journal` cleanup when an earlier [`Self::checkpoint`] left
    /// covered records on disk.
    ///
    /// If no newer commands were appended since that checkpoint, removes `ops.journal` directly via
    /// `clear_journal()`. If newer commands were appended after the failed `clear_journal()`,
    /// atomically compacts away only the covered prefix (`seq <= covered_seq` and snapshot markers)
    /// while preserving all newer commands (`seq > covered_seq`).
    ///
    /// Returns `Ok(true)` if pending cleanup ran and succeeded, `Ok(false)` if no cleanup is
    /// pending, or `Err` if lease verification or journal cleanup/compaction fails.
    pub fn retry_pending_cleanup(&mut self) -> Result<bool, FormatError> {
        if !self.pending_journal_cleanup {
            return Ok(false);
        }
        self.ensure_lease_ownership("retry journal cleanup")?;
        let Some(covered_seq) = self.published_covered_seq else {
            self.pending_journal_cleanup = false;
            return Ok(false);
        };
        if covered_seq >= self.last_seq {
            self.backend.clear_journal()?;
            self.pending_record_count = 0;
            self.pending_journal_bytes = 0;
            self.pending_journal_cleanup = false;
            return Ok(true);
        }
        let compacted = compact_covered_journal_records(&mut self.backend, self.limits, covered_seq)?;
        self.pending_record_count = compacted.remaining_record_count;
        self.pending_journal_bytes = compacted.remaining_journal_bytes;
        self.pending_journal_cleanup = false;
        Ok(true)
    }

    /// Refresh the active writer lease timestamp to `now_epoch_ms`.
    pub fn renew_lease(&mut self, now_epoch_ms: u64) -> Result<(), FormatError> {
        self.backend.renew_lease(&self.lease, now_epoch_ms)?;
        self.lease.acquired_epoch_ms = now_epoch_ms;
        Ok(())
    }

    /// Update the active lease's open-document path marker (`R30.7`) and persist it atomically.
    pub fn set_document_path(&mut self, document_path: Option<String>, now_epoch_ms: u64) -> Result<(), FormatError> {
        let normalized = document_path.and_then(|raw| {
            let trimmed = raw.trim();
            (!trimmed.is_empty()).then(|| trimmed.to_owned())
        });
        let mut updated = self.lease.clone();
        updated.document_path = normalized;
        self.backend.renew_lease(&updated, now_epoch_ms)?;
        updated.acquired_epoch_ms = now_epoch_ms;
        self.lease = updated;
        Ok(())
    }

    /// Release the active writer lease without altering `snapshot.curvebook` or `ops.journal`.
    pub fn release_lease(&mut self) -> Result<(), FormatError> {
        self.backend.release_lease(&self.lease.owner_id)
    }

    /// Restore an evicted stale lease on failed crash recovery when `stale` is `Some`, or release
    /// the active writer lease otherwise.
    pub fn release_or_restore_stale_lease(&mut self, stale: Option<&JournalLockLease>) -> Result<(), FormatError> {
        match stale {
            Some(evicted) => self.backend.restore_evicted_lease(&self.lease.owner_id, evicted),
            None => self.backend.release_lease(&self.lease.owner_id),
        }
    }

    /// Write the final atomic snapshot, clear `ops.journal`, release `curvebook.lock`, and return
    /// the underlying backend.
    pub fn close_cleanly(mut self, final_snapshot_bytes: &[u8]) -> Result<B, FormatError> {
        self.ensure_lease_ownership("close journal cleanly")?;
        let _ = self.publish_snapshot_and_optional_marker(final_snapshot_bytes)?;
        self.backend.clear_journal()?;
        self.backend.clear_snapshot_covered_seq()?;
        self.backend.release_lease(&self.lease.owner_id)?;
        Ok(self.backend)
    }

    /// Consume the journal handle WITHOUT clearing logs or releasing the lock (crash simulation helper).
    pub fn abandon(self) -> B {
        self.backend
    }

    /// Borrow the active lock lease.
    pub fn lease(&self) -> &JournalLockLease {
        &self.lease
    }

    /// Next sequence number to be assigned on [`Self::record_command`], saturating at `u64::MAX` once exhausted.
    pub fn next_seq(&self) -> u64 {
        self.last_seq.saturating_add(1)
    }

    /// Borrow the underlying backend.
    pub fn backend(&self) -> &B {
        &self.backend
    }

    /// Mutably borrow the underlying backend.
    pub fn backend_mut(&mut self) -> &mut B {
        &mut self.backend
    }
}
