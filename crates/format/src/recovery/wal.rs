use serde::{Deserialize, Serialize};

use crate::FormatError;

use super::{CURRENT_JOURNAL_VERSION, JOURNAL_FILE_NAME, default_v1};

/// Single NDJSON line record in `ops.journal`: `{ "format_version", "seq", "crc32", "command_json" }`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct JournalOpRecord {
    /// Persisted schema version of this journal record (`1` for legacy entries, `2` for canonical).
    #[serde(default = "default_v1")]
    pub format_version: u32,
    /// Monotonically increasing 1-based command sequence number.
    pub seq: u64,
    /// IEEE CRC32 checksum over `seq` and canonical JSON representation of `command_json`.
    pub crc32: u32,
    /// Serialized command payload.
    pub command_json: serde_json::Value,
}

impl JournalOpRecord {
    /// Create a checksummed journal entry for `seq` and `command_json`.
    pub fn new(seq: u64, command_json: serde_json::Value) -> Result<Self, FormatError> {
        let crc32 = compute_record_crc32(seq, &command_json)?;
        Ok(Self { format_version: CURRENT_JOURNAL_VERSION, seq, crc32, command_json })
    }

    /// Reject journal records with unsupported `format_version` (`0` or `> CURRENT_JOURNAL_VERSION`).
    pub fn validate_version(&self) -> Result<(), FormatError> {
        if self.format_version == 0 || self.format_version > CURRENT_JOURNAL_VERSION {
            return Err(FormatError::UnsupportedSchemaVersion { version: self.format_version, max_supported: CURRENT_JOURNAL_VERSION });
        }
        Ok(())
    }

    /// Parse a single JSON journal record string and validate its `format_version`.
    pub fn from_json_str(text: &str) -> Result<Self, FormatError> {
        let record: Self = serde_json::from_str(text)?;
        record.validate_version()?;
        Ok(record)
    }

    /// Compute and validate the record's CRC32 checksum, returning the computed checksum on mismatch.
    pub fn verify_crc(&self) -> Result<(), FormatError> {
        let actual = compute_record_crc32(self.seq, &self.command_json)?;
        if self.crc32 != actual {
            return Err(FormatError::CorruptCrc { entry: format!("{JOURNAL_FILE_NAME}#seq_{}", self.seq), expected: self.crc32, actual });
        }
        Ok(())
    }

    /// Verify raw record CRC first, then migrate older journal records (`format_version == 1`)
    /// to [`CURRENT_JOURNAL_VERSION`] in memory by normalizing retired parameter spellings and
    /// recomputing `crc32` over `(seq, upgraded_command_json)`.
    ///
    /// Returns `Ok(true)` if an upgrade occurred and `Ok(false)` when already at the current version.
    pub fn upgrade_to_current(&mut self) -> Result<bool, FormatError> {
        self.validate_version()?;
        self.verify_crc()?;
        if self.format_version == CURRENT_JOURNAL_VERSION {
            return Ok(false);
        }
        self.upgrade_verified_to_current()?;
        Ok(true)
    }

    pub(super) fn upgrade_verified_to_current(&mut self) -> Result<(), FormatError> {
        let raw_cmd = std::mem::replace(&mut self.command_json, serde_json::Value::Null);
        let upgraded = crate::versioned::upgrade_journal_command_json(raw_cmd, self.format_version, CURRENT_JOURNAL_VERSION)?;
        self.crc32 = compute_record_crc32(self.seq, &upgraded)?;
        self.command_json = upgraded;
        self.format_version = CURRENT_JOURNAL_VERSION;
        Ok(())
    }

    /// Serialize to a single newline-terminated NDJSON line.
    pub fn to_ndjson_line(&self) -> Result<String, FormatError> {
        let mut line = serde_json::to_string(self)?;
        line.push('\n');
        Ok(line)
    }
}

/// Compute the deterministic IEEE CRC32 over `(seq, command_json)`.
pub fn compute_record_crc32(seq: u64, command_json: &serde_json::Value) -> Result<u32, FormatError> {
    let canonical_cmd = serde_json::to_vec(command_json)?;
    Ok(compute_record_crc32_bytes(seq, &canonical_cmd))
}

fn compute_record_crc32_bytes(seq: u64, canonical_cmd_bytes: &[u8]) -> u32 {
    let mut hasher = crc32fast::Hasher::new();
    hasher.update(&seq.to_le_bytes());
    hasher.update(canonical_cmd_bytes);
    hasher.finalize()
}

pub(super) fn encode_journal_op_ndjson_line(seq: u64, command_json: &serde_json::Value) -> Result<String, FormatError> {
    let canonical_cmd = serde_json::to_string(command_json)?;
    let crc32 = compute_record_crc32_bytes(seq, canonical_cmd.as_bytes());
    let mut line = String::with_capacity(canonical_cmd.len().saturating_add(80));
    let _ = std::fmt::Write::write_fmt(
        &mut line,
        format_args!("{{\"format_version\":{CURRENT_JOURNAL_VERSION},\"seq\":{seq},\"crc32\":{crc32},\"command_json\":{canonical_cmd}}}\n"),
    );
    Ok(line)
}

#[derive(Serialize)]
struct BorrowedJournalOpRecord<'a> {
    format_version: u32,
    seq: u64,
    crc32: u32,
    command_json: &'a serde_json::Value,
}

pub(super) fn build_cleaned_journal_bytes(
    seqs: &[u64],
    crcs: &[u32],
    commands: &[serde_json::Value],
    capacity_hint: usize,
) -> Result<Vec<u8>, FormatError> {
    let mut out = Vec::with_capacity(capacity_hint);
    for ((&seq, &crc32), command_json) in seqs.iter().zip(crcs.iter()).zip(commands.iter()) {
        let record = BorrowedJournalOpRecord { format_version: CURRENT_JOURNAL_VERSION, seq, crc32, command_json };
        serde_json::to_writer(&mut out, &record)?;
        out.push(b'\n');
    }
    Ok(out)
}

pub(super) fn parse_journal_line(line_no: usize, raw_line: &[u8]) -> Result<JournalOpRecord, FormatError> {
    let text =
        std::str::from_utf8(raw_line).map_err(|err| FormatError::Json(format!("invalid UTF-8 in {JOURNAL_FILE_NAME} line {line_no}: {err}")))?;

    match serde_json::from_str::<JournalOpRecord>(text) {
        Ok(record) => {
            record.validate_version()?;
            Ok(record)
        }
        Err(err) => {
            if let Ok(value) = serde_json::from_str::<serde_json::Value>(text)
                && let Some(raw_ver) = value.get("format_version").and_then(serde_json::Value::as_u64)
            {
                let version = u32::try_from(raw_ver).unwrap_or(u32::MAX);
                if version == 0 || version > CURRENT_JOURNAL_VERSION {
                    return Err(FormatError::UnsupportedSchemaVersion { version, max_supported: CURRENT_JOURNAL_VERSION });
                }
            }
            Err(FormatError::Json(format!("malformed entry in {JOURNAL_FILE_NAME} line {line_no}: {err}")))
        }
    }
}
