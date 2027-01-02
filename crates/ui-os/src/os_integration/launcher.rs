use curvebook_doc::{CURVEBOOK_CITATION, SoftwareCitation};

use super::{CandidateOutcome, OsAdapterStatus, OsCommandCandidate, ProcessBounds, StageDirGuard, run_candidate_with_stdio};

/// Canonical CurveBook GitHub issue template chooser URL opened by `app.feedback`.
pub const GITHUB_FEEDBACK_URL: &str = "https://github.com/HauserGroup/curvebook/issues/new/choose";

/// Canonical CurveBook GitHub issues index URL opened from the Help dialog.
pub const GITHUB_ISSUES_URL: &str = "https://github.com/HauserGroup/curvebook/issues";

/// Canonical CurveBook online user manual URL opened from the Help dialog.
pub const MANUAL_WEBSITE_URL: &str = "https://curvebook.org/manual/latest/index.html";

/// Canonical CurveBook releases page URL opened from the About and Help dialogs.
pub const RELEASES_WEBSITE_URL: &str = "https://curvebook.org/releases.html";

/// Canonical CurveBook help email link opened from the About dialog.
pub const HELP_MAILTO_URL: &str = "mailto:jakob@curvebook.org";

/// Windows Settings URI for opening the OS Default Apps panel (`ms-settings:defaultapps`).
pub const WINDOWS_DEFAULT_APPS_URL: &str = "ms-settings:defaultapps";

/// Validate that `url` matches [`GITHUB_FEEDBACK_URL`] exactly.
///
/// Rejects arbitrary origins, query strings, fragments, non-HTTPS schemes, whitespace,
/// quotes, and control characters so URL openers can never act as generic launchers.
///
/// # Errors
/// Returns a descriptive error string when `url` is not equal to [`GITHUB_FEEDBACK_URL`].
pub fn validate_github_issue_url(url: &str) -> Result<(), String> {
    if url == GITHUB_FEEDBACK_URL { Ok(()) } else { Err(format!("external URL must match `{GITHUB_FEEDBACK_URL}` exactly")) }
}

/// Validate that `url` exactly matches an allowlisted CurveBook external URL (`GITHUB_FEEDBACK_URL`,
/// [`CURVEBOOK_CITATION`]'s repository URL, or its minted concept DOI URL when configured).
///
/// # Errors
/// Returns a descriptive error string when `url` is not in the compile-time exact-match allowlist.
pub fn validate_external_url(url: &str) -> Result<(), String> {
    validate_external_url_with_doi(url, CURVEBOOK_CITATION.concept_doi)
}

pub(crate) fn validate_external_url_with_doi(url: &str, concept_doi: Option<&str>) -> Result<(), String> {
    if url == GITHUB_FEEDBACK_URL
        || url == GITHUB_ISSUES_URL
        || url == MANUAL_WEBSITE_URL
        || url == RELEASES_WEBSITE_URL
        || url == CURVEBOOK_CITATION.repository_url
        || url == HELP_MAILTO_URL
        || url == WINDOWS_DEFAULT_APPS_URL
    {
        return Ok(());
    }
    if let Some(doi) = concept_doi.map(str::trim).filter(|d| !d.is_empty())
        && url == SoftwareCitation::doi_url_for(doi)
    {
        return Ok(());
    }
    Err(format!("external URL `{url}` is not on CurveBook's exact-match allowlist"))
}

/// Injectable platform URL opener used by `UiApp` for allowlisted external links.
///
/// Interactive desktop sessions install [`SystemPlatformUrlOpener::live`], while headless and
/// test sessions keep the default [`SystemPlatformUrlOpener::guarded`] or install `StubPlatformUrlOpener`.
pub trait PlatformUrlOpener: std::fmt::Debug + Send + Sync {
    /// Open an allowlisted CurveBook external URL (feedback chooser, citation DOI, or repository)
    /// in the user's browser.
    ///
    /// # Errors
    /// Returns an error if `url` fails [`validate_external_url`] or if an active OS launcher fails.
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String>;
}

/// Production URL opener delegating to the host OS browser launcher (`open` on macOS,
/// `xdg-open` on Unix, PowerShell `Start-Process` via stdin on Windows).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct SystemPlatformUrlOpener {
    allow_live_launch: bool,
}

impl SystemPlatformUrlOpener {
    /// Construct a guarded opener that only launches an OS browser when
    /// `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set (safe default for tests and headless sessions).
    #[must_use]
    pub const fn guarded() -> Self {
        Self { allow_live_launch: false }
    }

    /// Construct a live interactive opener for user-driven desktop windows.
    #[must_use]
    pub const fn live() -> Self {
        Self { allow_live_launch: true }
    }
}

impl PlatformUrlOpener for SystemPlatformUrlOpener {
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String> {
        open_allowlisted_external_url(url, self.allow_live_launch)
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
struct StubUrlOpenerInner {
    urls: Vec<String>,
    available: bool,
}

/// In-memory [`PlatformUrlOpener`] test double recording allowlisted URL launches with zero OS side effects.
#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone)]
pub struct StubPlatformUrlOpener {
    inner: std::sync::Arc<curvebook_platform::sync::RwLock<StubUrlOpenerInner>>,
}

#[cfg(any(test, feature = "test-support"))]
impl Default for StubPlatformUrlOpener {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(any(test, feature = "test-support"))]
impl StubPlatformUrlOpener {
    fn with_available(lock_name: &'static str, available: bool) -> Self {
        Self { inner: std::sync::Arc::new(curvebook_platform::sync::RwLock::named(lock_name, StubUrlOpenerInner { urls: Vec::new(), available })) }
    }

    /// Construct an available URL opener stub.
    #[must_use]
    pub fn new() -> Self {
        Self::with_available("ui.stub_url_opener", true)
    }

    /// Construct an unavailable URL opener stub that still records submitted allowlisted URLs.
    #[must_use]
    pub fn unavailable() -> Self {
        Self::with_available("ui.stub_url_opener.unavailable", false)
    }

    /// Return all captured URLs in submission order.
    #[must_use]
    pub fn captured_urls(&self) -> Vec<String> {
        self.inner.read_or_recover().map(|guard| guard.urls.clone()).unwrap_or_default()
    }

    /// Return the most recently captured URL, if any.
    #[must_use]
    pub fn last_url(&self) -> Option<String> {
        self.inner.read_or_recover().ok().and_then(|guard| guard.urls.last().cloned())
    }

    /// Clear all captured URLs.
    pub fn clear(&self) {
        if let Ok(mut guard) = self.inner.write_or_recover() {
            guard.urls.clear();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
impl PlatformUrlOpener for StubPlatformUrlOpener {
    fn open_external_url(&self, url: &str) -> Result<OsAdapterStatus, String> {
        validate_external_url(url)?;
        let mut guard = self.inner.write_or_recover().map_err(|err| err.to_string())?;
        guard.urls.push(url.to_owned());
        if guard.available {
            Ok(OsAdapterStatus::submitted("stub-browser", format!("captured {} URL bytes", url.len())).with_text(Some(url.to_owned())))
        } else {
            Ok(OsAdapterStatus::unavailable("stub-browser", "stubbed browser launcher marked unavailable"))
        }
    }
}

#[cfg(any(target_os = "windows", test))]
pub(super) fn build_windows_url_opener_candidate(stage_dir: &std::path::Path) -> Result<OsCommandCandidate, String> {
    const PS_OPEN_URL: &str =
        "$url = [Console]::In.ReadToEnd().Trim()\nif (-not [string]::IsNullOrWhiteSpace($url)) { Start-Process -FilePath $url }\n";
    let ps1_path = stage_dir.join("open_url.ps1");
    curvebook_platform::write_atomic(&ps1_path, PS_OPEN_URL.as_bytes()).map_err(|err| format!("failed to stage PowerShell URL launcher: {err}"))?;
    Ok(OsCommandCandidate::from_args(
        "powershell",
        vec![
            String::from("-NoProfile"),
            String::from("-NonInteractive"),
            String::from("-ExecutionPolicy"),
            String::from("Bypass"),
            String::from("-File"),
            ps1_path.to_string_lossy().into_owned(),
        ],
    ))
}

/// Validate `url` against [`validate_github_issue_url`] and open it in the
/// host OS browser when `allow_live_launch` is `true` or `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set.
///
/// # Errors
/// Returns an error if `url` fails allowlist validation or if spawning the host launcher fails.
pub fn open_github_issue_url(url: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    validate_github_issue_url(url)?;
    open_allowlisted_external_url(url, allow_live_launch)
}

/// Validate `url` against [`validate_external_url`] and open it in the host OS browser when
/// `allow_live_launch` is `true` or `CURVEBOOK_ALLOW_OS_GUI_DIALOG` is set.
///
/// # Errors
/// Returns an error if `url` fails allowlist validation or if spawning the host launcher fails.
pub fn open_allowlisted_external_url(url: &str, allow_live_launch: bool) -> Result<OsAdapterStatus, String> {
    validate_external_url(url)?;
    if !allow_live_launch && std::env::var_os("CURVEBOOK_ALLOW_OS_GUI_DIALOG").is_none() {
        return Ok(OsAdapterStatus::unavailable("os-browser", "browser launch disabled in headless/test mode; open the URL manually"));
    }

    #[cfg(target_os = "macos")]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) =
        (OsCommandCandidate::from_args("/usr/bin/open", vec![url.to_owned()]), None, None);
    #[cfg(all(unix, not(target_os = "macos")))]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) =
        (OsCommandCandidate::from_args("xdg-open", vec![url.to_owned()]), None, None);
    #[cfg(target_os = "windows")]
    let (candidate, stdin_payload, _stage_guard): (OsCommandCandidate, Option<&[u8]>, Option<StageDirGuard>) = {
        let stage_dir = StageDirGuard::create("open-url")?;
        let cand = build_windows_url_opener_candidate(stage_dir.path())?;
        (cand, Some(url.as_bytes()), Some(stage_dir))
    };

    match run_candidate_with_stdio(&candidate, stdin_payload, ProcessBounds::default(), false)? {
        CandidateOutcome::Completed(_output) => {
            Ok(OsAdapterStatus::submitted(candidate.program, "opened allowlisted CurveBook URL in default browser").with_text(Some(url.to_owned())))
        }
        CandidateOutcome::NotFound => Ok(OsAdapterStatus::unavailable(candidate.program, "OS browser launcher not found; open the URL manually")),
    }
}
