//! Strict `xfail` ledger tracking keyed by `CB-*` audit IDs (`R28.13`).
//!
//! A strict `xfail` asserts that a known open ledger finding *still fails* as documented:
//! - While the bug is open (`probe()` returns `Err(detail)`), the check passes so the rest of the
//!   suite stays green.
//! - The moment the bug is fixed (`probe()` returns `Ok(())`), the check fails loudly (`XPASS`)
//!   so contributors remove the `xfail` and promote the check to a hard regression invariant.

/// Metadata for one tracked open audit-ledger finding.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct XfailEntry {
    /// Canonical audit ledger identifier (for example `"CB-180"`).
    pub id: &'static str,
    /// Concise summary of the open finding and invariant violation.
    pub summary: &'static str,
}

impl XfailEntry {
    /// Construct a new tracked `CB-*` ledger entry.
    #[must_use]
    pub const fn new(id: &'static str, summary: &'static str) -> Self {
        Self { id, summary }
    }
}

/// Return `true` when `id` has canonical `CB-<digits>` ledger form (e.g., `"CB-180"`).
#[must_use]
pub fn is_valid_ledger_id(id: &str) -> bool {
    let Some(digits) = id.strip_prefix("CB-") else {
        return false;
    };
    !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit())
}

/// Evaluate an invariant check against an optional tracked [`XfailEntry`].
///
/// - When `tracked` is `None`, returns `outcome` unchanged.
/// - When `tracked` is `Some(entry)`:
///   - `Err(detail)` with non-empty `detail` -> `Ok(())` (expected open finding still reproduces).
///   - `Ok(())` -> `Err("XPASS [CB-...] ...")` so the suite turns red as soon as the bug is fixed.
///
/// # Errors
/// Returns `Err(String)` when an untracked invariant fails, when a tracked `CB-*` ID is malformed,
/// when an expected failure returned an empty diagnostic, or when a tracked `xfail` unexpectedly passes (`XPASS`).
pub fn evaluate_strict_xfail(outcome: Result<(), String>, tracked: Option<XfailEntry>) -> Result<(), String> {
    let Some(entry) = tracked else {
        return outcome;
    };
    if !is_valid_ledger_id(entry.id) {
        return Err(format!("invalid strict xfail ledger ID `{}` (expected `CB-<digits>`)", entry.id));
    }
    match outcome {
        Err(detail) if !detail.trim().is_empty() => Ok(()),
        Err(_) => Err(format!("strict xfail [{}] returned an empty failure detail", entry.id)),
        Ok(()) => Err(format!(
            "XPASS [{}]: tracked ledger finding `{}` now passes — remove this xfail and promote it to a hard assertion",
            entry.id, entry.summary
        )),
    }
}

/// Run a standalone strict `xfail` probe keyed by a `CB-*` audit ledger ID.
///
/// Fails the test (`XPASS`) as soon as `probe()` returns `Ok(())`.
#[track_caller]
pub fn assert_strict_xfail<F>(entry: XfailEntry, probe: F)
where
    F: FnOnce() -> Result<(), String>,
{
    let result = evaluate_strict_xfail(probe(), Some(entry));
    assert!(result.is_ok(), "{}", result.err().unwrap_or_default());
}

#[cfg(test)]
mod tests {
    use super::{XfailEntry, assert_strict_xfail, evaluate_strict_xfail, is_valid_ledger_id};

    #[test]
    fn ledger_id_validation() {
        assert!(is_valid_ledger_id("CB-180"));
        assert!(is_valid_ledger_id("CB-001"));
        assert!(!is_valid_ledger_id("CB-"));
        assert!(!is_valid_ledger_id("BUG-180"));
        assert!(!is_valid_ledger_id("CB-18a"));
    }

    #[test]
    fn strict_xfail_passes_when_probe_fails() {
        let entry = XfailEntry::new("CB-180", "non-native export overwrites open project path");
        assert_strict_xfail(entry, || Err(String::from("project file overwritten by template")));
    }

    #[test]
    fn strict_xfail_reports_xpass_when_fixed() {
        let entry = XfailEntry::new("CB-180", "non-native export overwrites open project path");
        let err = evaluate_strict_xfail(Ok(()), Some(entry)).err().unwrap_or_default();
        assert!(err.contains("XPASS [CB-180]"), "expected XPASS diagnostic, got: {err}");
    }

    #[test]
    #[should_panic(expected = "XPASS [CB-999]")]
    fn assert_strict_xfail_panics_on_xpass() {
        assert_strict_xfail(XfailEntry::new("CB-999", "synthetic fixed bug"), || Ok(()));
    }
}
