use crate::FormatError;

use super::wal::{build_cleaned_journal_bytes, parse_journal_line};
use super::{
    CURRENT_JOURNAL_VERSION, JOURNAL_FILE_NAME, JournalBackend, JournalLimits, JournalOpRecord, JournalRecoveryWarning, SNAPSHOT_MARKER_KEY,
    SnapshotMarkerPayload,
};

pub(super) struct PublishedSnapshotMarker {
    pub(super) seq: u64,
    pub(super) line_bytes: usize,
}

pub(super) struct LazySnapshotDigest<'a> {
    bytes: &'a [u8],
    pub(super) digest: Option<(u64, u32)>,
}

impl<'a> LazySnapshotDigest<'a> {
    pub(super) const fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, digest: None }
    }

    fn len_and_crc(&mut self) -> Option<(u64, u32)> {
        if let Some(cached) = self.digest {
            return Some(cached);
        }
        let len = u64::try_from(self.bytes.len()).ok()?;
        let crc = crc32fast::hash(self.bytes);
        self.digest = Some((len, crc));
        Some((len, crc))
    }
}

pub(super) struct RecoveredJournalState {
    pub(super) snapshot: Option<Vec<u8>>,
    pub(super) snapshot_covered_seq: Option<u64>,
    pub(super) commands: Vec<serde_json::Value>,
    pub(super) seqs: Vec<u64>,
    pub(super) discarded_corrupt_tail_lines: usize,
    pub(super) discarded_corrupt_interior_lines: usize,
    pub(super) warnings: Vec<JournalRecoveryWarning>,
    pub(super) last_seq: u64,
    pub(super) remaining_record_count: usize,
    pub(super) remaining_journal_bytes: usize,
}

struct ParsedRecordSummary {
    seq: u64,
    crc32: u32,
    command_json: serde_json::Value,
}

struct StreamedJournalParse {
    records: Vec<ParsedRecordSummary>,
    discarded_corrupt_tail_lines: usize,
    discarded_corrupt_interior_lines: usize,
    warnings: Vec<JournalRecoveryWarning>,
    prev_seq: u64,
    marker_covered_seq: Option<u64>,
    total_bytes: usize,
}

pub(super) fn build_snapshot_marker_record(seq: u64, covered_seq: u64, snapshot_bytes: &[u8]) -> Result<JournalOpRecord, FormatError> {
    let snapshot_len = u64::try_from(snapshot_bytes.len()).map_err(|_| FormatError::Io(String::from("snapshot length overflow")))?;
    let payload = SnapshotMarkerPayload { covered_seq, snapshot_crc32: crc32fast::hash(snapshot_bytes), snapshot_len };
    let mut map = serde_json::Map::new();
    map.insert(String::from(SNAPSHOT_MARKER_KEY), serde_json::to_value(payload)?);
    JournalOpRecord::new(seq, serde_json::Value::Object(map))
}

fn is_snapshot_marker(command_json: &serde_json::Value) -> bool {
    command_json.as_object().is_some_and(|obj| obj.contains_key(SNAPSHOT_MARKER_KEY))
}

pub(super) fn extract_matching_snapshot_marker(
    command_json: &serde_json::Value,
    snapshot_digest: &mut Option<LazySnapshotDigest<'_>>,
) -> Option<SnapshotMarkerPayload> {
    let obj = command_json.as_object()?;
    let raw_marker = obj.get(SNAPSHOT_MARKER_KEY)?;
    let payload: SnapshotMarkerPayload = serde_json::from_value(raw_marker.clone()).ok()?;
    let (actual_len, actual_crc) = snapshot_digest.as_mut()?.len_and_crc()?;
    if payload.snapshot_len == actual_len && payload.snapshot_crc32 == actual_crc { Some(payload) } else { None }
}

fn flush_pending_bad_line(pending_bad: &mut Option<(usize, String)>, is_tail: bool, state: &mut StreamedJournalParse) {
    let Some((line_no, err_msg)) = pending_bad.take() else {
        return;
    };
    let (kind, bucket) = if is_tail {
        state.discarded_corrupt_tail_lines = state.discarded_corrupt_tail_lines.saturating_add(1);
        ("corrupt_tail_line", "tail")
    } else {
        state.discarded_corrupt_interior_lines = state.discarded_corrupt_interior_lines.saturating_add(1);
        ("corrupt_interior_line", "interior")
    };
    state.warnings.push(JournalRecoveryWarning {
        line: line_no,
        kind: String::from(kind),
        message: format!("quarantined malformed {bucket} journal entry at {JOURNAL_FILE_NAME} line {line_no}: {err_msg}"),
    });
}

fn read_line_bytes_bounded(
    reader: &mut dyn std::io::BufRead,
    line_buf: &mut Vec<u8>,
    max_line_bytes: usize,
    total_bytes: &mut usize,
    max_total_bytes: usize,
) -> Result<bool, FormatError> {
    line_buf.clear();
    let raw_line_cap = max_line_bytes.saturating_add(2);
    loop {
        let available = match reader.fill_buf() {
            Ok(buf) => buf,
            Err(err) if err.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(err) => return Err(FormatError::from(err)),
        };
        if available.is_empty() {
            if line_buf.is_empty() {
                return Ok(false);
            }
            break;
        }
        let (consume_len, found_newline) = match available.iter().position(|&b| b == b'\n') {
            Some(idx) => (idx.saturating_add(1), true),
            None => (available.len(), false),
        };
        *total_bytes = total_bytes
            .checked_add(consume_len)
            .ok_or_else(|| FormatError::JournalLimitExceeded { reason: String::from("journal replay byte count overflow") })?;
        if *total_bytes > max_total_bytes {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` exceeds maximum replay limit ({max_total_bytes} bytes)"),
            });
        }
        if line_buf.len().saturating_add(consume_len) > raw_line_cap {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` line exceeds maximum line limit ({max_line_bytes} bytes)"),
            });
        }
        let chunk = available.get(..consume_len).ok_or_else(|| FormatError::Io(String::from("journal replay read exceeded buffer")))?;
        line_buf.extend_from_slice(chunk);
        reader.consume(consume_len);
        if found_newline {
            break;
        }
    }
    if line_buf.ends_with(b"\n") {
        line_buf.pop();
    }
    if line_buf.ends_with(b"\r") {
        line_buf.pop();
    }
    if line_buf.len() > max_line_bytes {
        return Err(FormatError::JournalLimitExceeded {
            reason: format!("journal `{JOURNAL_FILE_NAME}` line exceeds maximum line limit ({max_line_bytes} bytes)"),
        });
    }
    Ok(true)
}

fn stream_and_parse_journal(
    reader: &mut dyn std::io::BufRead,
    limits: JournalLimits,
    snapshot: Option<&[u8]>,
) -> Result<StreamedJournalParse, FormatError> {
    let mut state = StreamedJournalParse {
        records: Vec::new(),
        discarded_corrupt_tail_lines: 0,
        discarded_corrupt_interior_lines: 0,
        warnings: Vec::new(),
        prev_seq: 0,
        marker_covered_seq: None,
        total_bytes: 0,
    };
    let max_physical_lines = limits.max_records.saturating_mul(4).saturating_add(1024);
    let mut line_buf = Vec::new();
    let mut physical_line_no = 0usize;
    let mut non_empty_lines = 0usize;
    let mut pending_bad: Option<(usize, String)> = None;
    let mut snapshot_digest = snapshot.map(LazySnapshotDigest::new);

    while read_line_bytes_bounded(reader, &mut line_buf, limits.max_line_bytes, &mut state.total_bytes, limits.max_bytes)? {
        physical_line_no = physical_line_no.saturating_add(1);
        if physical_line_no > max_physical_lines {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` line count exceeds maximum replay limit ({max_physical_lines} lines)"),
            });
        }
        if line_buf.is_empty() || line_buf.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        non_empty_lines = non_empty_lines.saturating_add(1);
        if non_empty_lines > limits.max_records {
            return Err(FormatError::JournalLimitExceeded {
                reason: format!("journal `{JOURNAL_FILE_NAME}` record count exceeds maximum replay limit ({} records)", limits.max_records),
            });
        }
        flush_pending_bad_line(&mut pending_bad, false, &mut state);

        let mut record = match parse_journal_line(physical_line_no, &line_buf) {
            Ok(record) => record,
            Err(err @ FormatError::UnsupportedSchemaVersion { .. }) => return Err(err),
            Err(err) => {
                pending_bad = Some((physical_line_no, err.to_string()));
                continue;
            }
        };

        // CRITICAL CRC ORDERING: verify CRC32 against the raw persisted v1 payload FIRST,
        // then upgrade v1 aliases to canonical v2 spellings and recompute in-memory CRC32.
        record.verify_crc()?;
        if record.format_version < CURRENT_JOURNAL_VERSION {
            record.upgrade_verified_to_current()?;
        }
        if record.seq == 0 || record.seq <= state.prev_seq {
            return Err(FormatError::InvalidJournal {
                reason: format!("non-monotonic journal sequence {} after {} at line {physical_line_no}", record.seq, state.prev_seq),
            });
        }
        state.prev_seq = record.seq;
        if let Some(marker) = extract_matching_snapshot_marker(&record.command_json, &mut snapshot_digest) {
            state.marker_covered_seq = Some(state.marker_covered_seq.map_or(marker.covered_seq, |existing| existing.max(marker.covered_seq)));
        }
        state.records.push(ParsedRecordSummary { seq: record.seq, crc32: record.crc32, command_json: record.command_json });
    }

    flush_pending_bad_line(&mut pending_bad, true, &mut state);
    Ok(state)
}

pub(super) fn recover_journal_contents<B: JournalBackend>(backend: &mut B, limits: JournalLimits) -> Result<RecoveredJournalState, FormatError> {
    let snapshot = backend.read_snapshot()?;
    let backend_covered_seq = match snapshot.as_deref() {
        Some(bytes) => backend.read_snapshot_covered_seq_for(bytes)?,
        None => None,
    };
    let mut reader: Box<dyn std::io::BufRead + '_> = match backend.open_journal_stream(limits.max_bytes)? {
        Some(stream) => stream,
        None => {
            let raw_journal = backend.read_journal_bytes()?;
            if raw_journal.len() > limits.max_bytes {
                return Err(FormatError::JournalLimitExceeded {
                    reason: format!(
                        "journal `{JOURNAL_FILE_NAME}` size ({} bytes) exceeds maximum replay limit ({} bytes)",
                        raw_journal.len(),
                        limits.max_bytes
                    ),
                });
            }
            Box::new(std::io::Cursor::new(raw_journal))
        }
    };

    let parsed = stream_and_parse_journal(&mut *reader, limits, snapshot.as_deref())?;
    drop(reader);

    let effective_covered_seq = match (backend_covered_seq, parsed.marker_covered_seq) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    };

    let mut commands = Vec::with_capacity(parsed.records.len());
    let mut seqs = Vec::with_capacity(parsed.records.len());
    let mut kept_crcs = Vec::with_capacity(parsed.records.len());
    let mut stripped_covered_records = false;
    let covered_floor = effective_covered_seq.unwrap_or(0);

    for record in parsed.records {
        if is_snapshot_marker(&record.command_json) || record.seq <= covered_floor {
            stripped_covered_records = true;
            continue;
        }
        commands.push(record.command_json);
        seqs.push(record.seq);
        kept_crcs.push(record.crc32);
    }

    let total_discarded = parsed.discarded_corrupt_tail_lines.saturating_add(parsed.discarded_corrupt_interior_lines);
    let remaining_journal_bytes = if total_discarded > 0 || stripped_covered_records {
        if seqs.is_empty() {
            if backend.clear_journal().is_err() {
                backend.replace_journal_bytes_atomic(&[])?;
            }
            0
        } else {
            let cleaned_bytes = build_cleaned_journal_bytes(&seqs, &kept_crcs, &commands, parsed.total_bytes)?;
            let len = cleaned_bytes.len();
            backend.replace_journal_bytes_atomic(&cleaned_bytes)?;
            len
        }
    } else {
        parsed.total_bytes
    };

    let last_seq = parsed.prev_seq.max(covered_floor);
    let remaining_record_count = commands.len();
    Ok(RecoveredJournalState {
        snapshot,
        snapshot_covered_seq: effective_covered_seq,
        commands,
        seqs,
        discarded_corrupt_tail_lines: parsed.discarded_corrupt_tail_lines,
        discarded_corrupt_interior_lines: parsed.discarded_corrupt_interior_lines,
        warnings: parsed.warnings,
        last_seq,
        remaining_record_count,
        remaining_journal_bytes,
    })
}

pub(super) struct CompactedJournalStats {
    pub(super) remaining_record_count: usize,
    pub(super) remaining_journal_bytes: usize,
}

/// Strip already-covered records (`seq <= covered_seq` and snapshot markers) from `ops.journal`
/// while preserving any newer uncheckpointed commands (`seq > covered_seq`) atomically.
pub(super) fn compact_covered_journal_records<B: JournalBackend>(
    backend: &mut B,
    limits: JournalLimits,
    covered_seq: u64,
) -> Result<CompactedJournalStats, FormatError> {
    let mut reader: Box<dyn std::io::BufRead + '_> = match backend.open_journal_stream(limits.max_bytes)? {
        Some(stream) => stream,
        None => {
            let raw_journal = backend.read_journal_bytes()?;
            if raw_journal.len() > limits.max_bytes {
                return Err(FormatError::JournalLimitExceeded {
                    reason: format!(
                        "journal `{JOURNAL_FILE_NAME}` size ({} bytes) exceeds maximum replay limit ({} bytes)",
                        raw_journal.len(),
                        limits.max_bytes
                    ),
                });
            }
            Box::new(std::io::Cursor::new(raw_journal))
        }
    };
    let parsed = stream_and_parse_journal(&mut *reader, limits, None)?;
    drop(reader);
    if !parsed.warnings.is_empty() {
        return Err(FormatError::InvalidJournal {
            reason: format!("refusing to compact `{JOURNAL_FILE_NAME}` while {} recovery warning(s) remain unacknowledged", parsed.warnings.len()),
        });
    }

    let mut commands = Vec::with_capacity(parsed.records.len());
    let mut seqs = Vec::with_capacity(parsed.records.len());
    let mut kept_crcs = Vec::with_capacity(parsed.records.len());
    for record in parsed.records {
        if is_snapshot_marker(&record.command_json) || record.seq <= covered_seq {
            continue;
        }
        commands.push(record.command_json);
        seqs.push(record.seq);
        kept_crcs.push(record.crc32);
    }

    if seqs.is_empty() {
        backend.clear_journal()?;
        return Ok(CompactedJournalStats { remaining_record_count: 0, remaining_journal_bytes: 0 });
    }
    let cleaned_bytes = build_cleaned_journal_bytes(&seqs, &kept_crcs, &commands, parsed.total_bytes)?;
    let remaining_journal_bytes = cleaned_bytes.len();
    backend.replace_journal_bytes_atomic(&cleaned_bytes)?;
    Ok(CompactedJournalStats { remaining_record_count: commands.len(), remaining_journal_bytes })
}
