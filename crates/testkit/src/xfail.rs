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
    /// Canonical audit ledger identifier (for example `"CB-180"` or `"CB-R28-17-03"`).
    pub id: &'static str,
    /// Stable case key matching a ledger driver's case identifier (`""` for standalone probes).
    pub case_key: &'static str,
    /// Concise summary of the open finding and invariant violation.
    pub reason: &'static str,
}

impl XfailEntry {
    /// Construct a new standalone tracked `CB-*` ledger entry.
    #[must_use]
    pub const fn new(id: &'static str, reason: &'static str) -> Self {
        Self { id, case_key: "", reason }
    }

    /// Construct a keyed tracked `CB-*` ledger entry for use in [`XfailLedger`].
    #[must_use]
    pub const fn keyed(id: &'static str, case_key: &'static str, reason: &'static str) -> Self {
        Self { id, case_key, reason }
    }
}

/// Return `true` when `id` has canonical `CB-<digits>` or `CB-R<digits>-<digits>-...` ledger form
/// (e.g., `"CB-180"` or `"CB-R28-17-03"`).
#[must_use]
pub fn is_valid_ledger_id(id: &str) -> bool {
    let Some(rest) = id.strip_prefix("CB-") else {
        return false;
    };
    if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
        return true;
    }
    let Some(roadmap_rest) = rest.strip_prefix('R') else {
        return false;
    };
    let mut parts = roadmap_rest.split('-');
    let first = parts.next().is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()));
    let mut count = 1usize;
    for part in parts {
        if part.is_empty() || !part.bytes().all(|b| b.is_ascii_digit()) {
            return false;
        }
        count += 1;
    }
    first && count >= 2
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
            entry.id, entry.reason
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

/// Outcome of evaluating a single test case against an [`XfailLedger`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum XfailOutcome {
    /// Case was not in the ledger and passed.
    Passed,
    /// Case was in the ledger and failed as expected.
    ExpectedFailure {
        /// Audit ledger identifier.
        id: &'static str,
        /// Captured failure message.
        detail: String,
    },
    /// Case was not in the ledger and failed.
    UnexpectedFailure {
        /// Captured failure message.
        detail: String,
    },
    /// Case was in the ledger but passed — strict xfail turns red so the ledger stays clean.
    UnexpectedPass {
        /// Audit ledger identifier that can now be removed.
        id: &'static str,
    },
}

/// Strict `xfail` ledger that validates `CB-*` ledger IDs, rejects empty failure diagnostics,
/// and treats unexpected passes as test failures.
#[derive(Debug, Clone, Copy)]
pub struct XfailLedger {
    entries: &'static [XfailEntry],
}

impl XfailLedger {
    /// Construct a new strict ledger from a static slice of [`XfailEntry`] items.
    #[must_use]
    pub const fn new(entries: &'static [XfailEntry]) -> Self {
        Self { entries }
    }

    /// Look up an entry by `case_key`.
    #[must_use]
    pub fn find(&self, case_key: &str) -> Option<&'static XfailEntry> {
        self.entries.iter().find(|e| e.case_key == case_key)
    }

    /// Evaluate a case result against the ledger using [`is_valid_ledger_id`] and
    /// [`evaluate_strict_xfail`].
    #[must_use]
    pub fn evaluate(&self, case_key: &str, result: Result<(), String>) -> XfailOutcome {
        let Some(entry) = self.find(case_key) else {
            return match result {
                Ok(()) => XfailOutcome::Passed,
                Err(detail) => XfailOutcome::UnexpectedFailure { detail },
            };
        };
        if !is_valid_ledger_id(entry.id) {
            return XfailOutcome::UnexpectedFailure { detail: format!("invalid strict xfail ledger ID `{}` (expected `CB-<digits>`)", entry.id) };
        }
        match result {
            Err(detail) => match evaluate_strict_xfail(Err(detail.clone()), Some(*entry)) {
                Ok(()) => XfailOutcome::ExpectedFailure { id: entry.id, detail },
                Err(err) => XfailOutcome::UnexpectedFailure { detail: err },
            },
            Ok(()) => XfailOutcome::UnexpectedPass { id: entry.id },
        }
    }

    /// Collect strict-xfail errors for one suite: every `UnexpectedFailure` or `UnexpectedPass`, every
    /// ledger entry under `case_prefix` that no evaluated outcome matched (a renamed or retired case would
    /// otherwise leave its entry unchecked forever, `CB-1108`), and every duplicated ledger `case_key`.
    #[must_use]
    pub fn outcome_errors(&self, outcomes: &[(&str, XfailOutcome)], case_prefix: &str) -> Vec<String> {
        let mut errors = Vec::new();
        for (idx, entry) in self.entries.iter().enumerate() {
            if self.entries.iter().take(idx).any(|e| e.case_key == entry.case_key) {
                errors.push(format!("DUPLICATE XFAIL [{}] ({}): each case_key may appear in the ledger once", entry.case_key, entry.id));
            }
            if entry.case_key.starts_with(case_prefix) && !outcomes.iter().any(|(key, _)| *key == entry.case_key) {
                errors.push(format!(
                    "STALE XFAIL [{}] ({}): no case with this key was evaluated; update the key or remove the entry",
                    entry.case_key, entry.id
                ));
            }
        }
        for (case_key, outcome) in outcomes {
            match outcome {
                XfailOutcome::Passed | XfailOutcome::ExpectedFailure { .. } => {}
                XfailOutcome::UnexpectedFailure { detail } => {
                    errors.push(format!("FAIL [{case_key}]: {detail}"));
                }
                XfailOutcome::UnexpectedPass { id } => {
                    errors.push(format!("STRICT XFAIL PASSED [{case_key}] ({id}): remove `{id}` from xfail ledger now that it is fixed"));
                }
            }
        }
        errors
    }

    /// Assert that the suite whose case keys start with `case_prefix` has no [`Self::outcome_errors`]:
    /// every outcome is `Passed` or `ExpectedFailure` and every ledger entry under the prefix was evaluated.
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn assert_outcomes(&self, outcomes: &[(&str, XfailOutcome)], case_prefix: &str, suite_label: &str) {
        let errors = self.outcome_errors(outcomes, case_prefix);
        if !errors.is_empty() {
            panic!("{suite_label}: {} failure(s):\n{}", errors.len(), errors.join("\n"));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{XfailEntry, XfailLedger, XfailOutcome, assert_strict_xfail, evaluate_strict_xfail, is_valid_ledger_id};

    #[test]
    fn ledger_id_validation() {
        assert!(is_valid_ledger_id("CB-180"));
        assert!(is_valid_ledger_id("CB-001"));
        assert!(is_valid_ledger_id("CB-R28-17-03"));
        assert!(!is_valid_ledger_id("CB-"));
        assert!(!is_valid_ledger_id("CB-R"));
        assert!(!is_valid_ledger_id("BUG-180"));
        assert!(!is_valid_ledger_id("CB-18a"));
    }

    #[test]
    fn ledger_rejects_invalid_id_and_empty_failure_detail() {
        static BAD_ENTRIES: &[XfailEntry] =
            &[XfailEntry::keyed("BAD-1", "bad_id", "invalid"), XfailEntry::keyed("CB-180", "empty_err", "empty detail")];
        let ledger = XfailLedger::new(BAD_ENTRIES);
        assert!(matches!(
            ledger.evaluate("bad_id", Err(String::from("boom"))),
            XfailOutcome::UnexpectedFailure { ref detail } if detail.contains("invalid strict xfail ledger ID")
        ));
        assert!(matches!(
            ledger.evaluate("empty_err", Err(String::from("   "))),
            XfailOutcome::UnexpectedFailure { ref detail } if detail.contains("empty failure detail")
        ));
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
