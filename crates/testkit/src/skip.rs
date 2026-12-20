//! Skip-or-require policy for tests that need something the machine may lack (an external
//! viewer, a host font, the NIST StRD corpus, loopback sockets).
//!
//! A test that cannot run skips with a reason, and a `CURVEBOOK_REQUIRE_*` variable turns that
//! skip into a failure where the resource is meant to exist (CI sets it where it installs the
//! resource). The variable is three-state, so a typo can never silently disable a requirement:
//!
//! | Value | Meaning |
//! |---|---|
//! | unset, empty, or `0` | skip with a reason |
//! | `1` | required: a missing resource fails the test |
//! | anything else | the test fails, naming the variable and the accepted values |
//!
//! Every skip is printed to `stderr` and, when `CURVEBOOK_SKIP_LOG` names a file, appended to it
//! as one line, because the test runner hides the output of passing tests. CI prints that file in
//! its job summary so a skipped test is visible rather than reported as a plain pass.
//!
//! Governing rule: `docs/development.md` (§Tests & numerical verification).

use std::io::Write as _;

/// Environment variable naming a file that collects one line per skipped test.
pub const SKIP_LOG_ENV: &str = "CURVEBOOK_SKIP_LOG";

/// A resource requirement controlled by one three-state `CURVEBOOK_REQUIRE_*` variable.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirement {
    /// The controlling variable, for example `CURVEBOOK_REQUIRE_CORPUS`.
    pub var: &'static str,
    /// Also require the resource whenever the generic `CI` variable is truthy.
    pub required_in_ci: bool,
}

impl Requirement {
    /// A requirement controlled only by `var`.
    #[must_use]
    pub const fn new(var: &'static str) -> Self {
        Self { var, required_in_ci: false }
    }

    /// A requirement controlled by `var` that is also enforced on every CI run.
    #[must_use]
    pub const fn also_in_ci(var: &'static str) -> Self {
        Self { var, required_in_ci: true }
    }

    /// Whether a missing resource must fail the test.
    ///
    /// # Panics
    /// Panics when the variable holds a value other than empty, `0`, or `1`.
    #[must_use]
    #[track_caller]
    pub fn is_required(self) -> bool {
        let env_req = env_requires(self.var);
        (self.required_in_ci && running_in_ci()) || env_req
    }

    /// Skip the current test because `reason` holds, or fail it if the resource is required.
    ///
    /// Callers return right after this call. The skip is printed and appended to
    /// [`SKIP_LOG_ENV`] when set.
    ///
    /// # Panics
    /// Panics (fails the test) when the resource is required, or when the variable is invalid.
    #[track_caller]
    #[allow(clippy::panic)]
    pub fn skip(self, test: &str, reason: &str) {
        if self.is_required() {
            let by = if self.required_in_ci && running_in_ci() { format!("CI / {}", self.var) } else { self.var.to_owned() };
            panic!("FAIL-CLOSED {test}: {reason} (required by {by})");
        }
        record_skip(test, &format!("{reason} (set {}=1 to require)", self.var));
    }
}

/// Parse one three-state `CURVEBOOK_REQUIRE_*` value: `None`/empty/`0` → `Ok(false)`, `1` → `Ok(true)`.
///
/// # Errors
/// Returns a message naming the variable and the accepted values for any other value.
pub fn parse_requirement(var: &str, value: Option<&str>) -> Result<bool, String> {
    match value.map(str::trim) {
        None | Some("" | "0") => Ok(false),
        Some("1") => Ok(true),
        Some(other) => Err(format!("{var}={other:?} is not a valid value: use 1 to require the resource, or leave it unset (or 0) to allow a skip")),
    }
}

#[track_caller]
#[allow(clippy::panic)]
fn env_requires(var: &str) -> bool {
    let value = std::env::var(var).ok();
    match parse_requirement(var, value.as_deref()) {
        Ok(required) => required,
        Err(msg) => panic!("{msg}"),
    }
}

/// Whether the generic `CI` variable is set to a truthy value (`1`, `true`, or `yes`).
///
/// `CI` is set by the CI platform rather than by CurveBook, so it keeps the platforms' lenient
/// spelling instead of the three-state rule.
#[must_use]
pub fn running_in_ci() -> bool {
    std::env::var("CI").is_ok_and(|v| matches!(v.trim().to_ascii_lowercase().as_str(), "1" | "true" | "yes"))
}

/// Print a skip line and append it to the [`SKIP_LOG_ENV`] file when that variable is set.
///
/// Use this directly only where a helper decides to skip on a condition other than a missing
/// [`Requirement`]; otherwise call [`Requirement::skip`].
pub fn record_skip(test: &str, reason: &str) {
    let line = format!("SKIP {test}: {reason}");
    eprintln!("{line}");
    if let Some(path) = std::env::var_os(SKIP_LOG_ENV).filter(|p| !p.is_empty())
        && let Ok(mut file) = std::fs::OpenOptions::new().create(true).append(true).open(path)
    {
        // One short write per line keeps concurrent test processes from interleaving lines.
        let _ = file.write_all(format!("{line}\n").as_bytes());
    }
}

#[cfg(test)]
mod tests {
    use std::ffi::OsStr;
    use std::process::Command;

    use super::{Requirement, parse_requirement};

    #[test]
    fn a_requirement_value_is_skip_require_or_an_error_never_a_silent_skip() {
        assert_eq!(parse_requirement("V", None), Ok(false));
        assert_eq!(parse_requirement("V", Some("")), Ok(false));
        assert_eq!(parse_requirement("V", Some("0")), Ok(false));
        assert_eq!(parse_requirement("V", Some(" 1 ")), Ok(true));
        for typo in ["true", "yes", "on", "2", "l"] {
            let err = parse_requirement("CURVEBOOK_REQUIRE_X", Some(typo));
            assert!(err.as_ref().is_err_and(|m| m.contains("CURVEBOOK_REQUIRE_X") && m.contains("use 1")), "{typo:?} -> {err:?}");
        }
    }

    #[test]
    fn is_required_validates_env_typo_even_when_ci_is_set() {
        const CHILD_MODE_ENV: &str = "CURVEBOOK_SKIP_STRICT_CHILD_MODE";
        const REQ_VAR: &str = "CURVEBOOK_REQUIRE_STRICT_SKIP_TEST";

        if let Some(mode) = std::env::var_os(CHILD_MODE_ENV) {
            let req = Requirement::also_in_ci(REQ_VAR);
            if mode == OsStr::new("typo_in_ci") {
                let outcome = std::panic::catch_unwind(|| req.is_required());
                let payload = outcome.expect_err("invalid CURVEBOOK_REQUIRE_* must panic even when CI=1");
                let msg = payload.downcast_ref::<String>().map(String::as_str).or_else(|| payload.downcast_ref::<&str>().copied()).unwrap_or("");
                assert!(msg.contains(REQ_VAR) && msg.contains("is not a valid value"), "unexpected panic message: {msg:?}");
            } else if mode == OsStr::new("valid_zero_in_ci") {
                assert!(req.is_required(), "CI=1 with valid 0 must still require when required_in_ci=true");
            } else {
                panic!("unknown child test mode: {mode:?}");
            }
            return;
        }

        let exe = std::env::current_exe().expect("current test executable");

        let typo_out = Command::new(&exe)
            .env(CHILD_MODE_ENV, "typo_in_ci")
            .env("CI", "1")
            .env(REQ_VAR, "true")
            .args(["--exact", "skip::tests::is_required_validates_env_typo_even_when_ci_is_set"])
            .output()
            .expect("spawn child test for typo_in_ci");
        assert!(
            typo_out.status.success(),
            "typo_in_ci child failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&typo_out.stdout),
            String::from_utf8_lossy(&typo_out.stderr)
        );

        let valid_out = Command::new(&exe)
            .env(CHILD_MODE_ENV, "valid_zero_in_ci")
            .env("CI", "1")
            .env(REQ_VAR, "0")
            .args(["--exact", "skip::tests::is_required_validates_env_typo_even_when_ci_is_set"])
            .output()
            .expect("spawn child test for valid_zero_in_ci");
        assert!(
            valid_out.status.success(),
            "valid_zero_in_ci child failed:\nstdout:\n{}\nstderr:\n{}",
            String::from_utf8_lossy(&valid_out.stdout),
            String::from_utf8_lossy(&valid_out.stderr)
        );
    }
}
