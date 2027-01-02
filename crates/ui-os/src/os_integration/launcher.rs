use curvebook_doc::{CURVEBOOK_CITATION, SoftwareCitation};

use super::{CandidateOutcome, OsAdapterStatus, OsCommandCandidate, ProcessBounds, StageDirGuard, run_candidate_with_stdio};

/// Canonical CurveBook GitHub issue template chooser URL opened by `app.feedback`.
pub const GITHUB_FEEDBACK_URL: &str = "https://github.com/HauserGroup/curvebook/issues/new/choose";

/// Canonical CurveBook GitHub issues index URL opened from the Help dialog.
pub const GITHUB_ISSUES_URL: &str = "https://github.com/HauserGroup/curvebook/issues";

/// Canonical CurveBook online user manual base URL for allowlisted topic deep-links.
pub const MANUAL_BASE_URL: &str = "https://curvebook.org/manual/latest/";

/// Canonical CurveBook online user manual URL opened from the Help dialog.
pub const MANUAL_WEBSITE_URL: &str = "https://curvebook.org/manual/latest/index.html";

/// Compile-time metadata for an allowlisted CurveBook online manual deep-link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ManualTopicSpec {
    /// Typed topic identifier.
    pub topic: ManualTopic,
    /// Full allowlisted HTTPS URL (`https://curvebook.org/manual/latest/<page>.html#<anchor>`).
    pub url: &'static str,
    /// Published HTML page path relative to `manual/latest/` (e.g. `"analyses/column.html"`).
    pub page_rel_html: &'static str,
    /// Heading/section HTML `id` anchor on `page_rel_html` (without leading `#`).
    pub anchor: &'static str,
    /// Source repository Markdown path under `docs/reference/`.
    pub source_doc: &'static str,
}

macro_rules! define_manual_topics {
    (
        $(
            $(#[$meta:meta])*
            $variant:ident => {
                page_rel_html: $page_rel_html:literal,
                anchor: $anchor:literal,
                source_doc: $source_doc:literal,
            }
        ),* $(,)?
    ) => {
        /// Compile-time allowlisted online manual deep-link topics for in-app statistical
        /// definitions, Method Reference cards, and results interpretation links.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum ManualTopic {
            $(
                $(#[$meta])*
                $variant,
            )*
        }

        /// Exhaustive compile-time table of allowlisted CurveBook online manual deep-links.
        ///
        /// Verified fail-closed by `cargo xtask docs-site --check` so every page and `#anchor`
        /// resolves to a real published heading under `docs/reference/`.
        pub const MANUAL_TOPIC_URLS: &[ManualTopicSpec] = &[
            $(
                ManualTopicSpec {
                    topic: ManualTopic::$variant,
                    url: concat!("https://curvebook.org/manual/latest/", $page_rel_html, "#", $anchor),
                    page_rel_html: $page_rel_html,
                    anchor: $anchor,
                    source_doc: $source_doc,
                },
            )*
        ];

        impl ManualTopic {
            /// Return the exact allowlisted HTTPS deep-link URL for this manual topic.
            #[must_use]
            pub const fn url(self) -> &'static str {
                match self {
                    $(
                        Self::$variant => concat!("https://curvebook.org/manual/latest/", $page_rel_html, "#", $anchor),
                    )*
                }
            }

            /// Return the full [`ManualTopicSpec`] entry for this manual topic.
            #[must_use]
            pub const fn spec(self) -> ManualTopicSpec {
                match self {
                    $(
                        Self::$variant => ManualTopicSpec {
                            topic: Self::$variant,
                            url: concat!("https://curvebook.org/manual/latest/", $page_rel_html, "#", $anchor),
                            page_rel_html: $page_rel_html,
                            anchor: $anchor,
                            source_doc: $source_doc,
                        },
                    )*
                }
            }
        }
    };
}

define_manual_topics! {
    /// Multiple-comparison procedures (Tukey, Dunnett, Holm–Šídák, BH/BY/BKY FDR, etc.).
    MultipleComparisons => {
        page_rel_html: "analyses.html",
        anchor: "multiple-comparisons",
        source_doc: "docs/reference/analyses.md",
    },
    /// Two-group and one-sample comparisons (Welch, Student, Mann–Whitney, Wilcoxon, TOST, BF, Bootstrap).
    TwoGroupComparison => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-two-group-comparison",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// One-way ANOVA and nonparametric equivalents (Welch, Ordinary, RM, Kruskal–Wallis, Friedman).
    OneWayAnova => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-one-way-anova",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Nested t-test and nested one-way ANOVA (REML / Kenward–Roger).
    NestedComparison => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-nested-comparison",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Bland–Altman method comparison.
    BlandAltman => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-bland-altman",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// ROC curve analysis (DeLong AUC, Youden cutoff).
    RocCurve => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-roc-curve",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Levene / Brown–Forsythe variance homogeneity test.
    LeveneTest => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-levene-test",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Analyze a stack of P values (FDR / FWER adjustment).
    PValueStack => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-p-value-stack",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Statistical power and sample size.
    PowerAnalysis => {
        page_rel_html: "analyses/column.html",
        anchor: "analysis-power-analysis",
        source_doc: "docs/reference/analyses/column.md",
    },
    /// Two-way, three-way, and multifactor ANOVA / REML.
    FactorialAnova => {
        page_rel_html: "analyses/grouped.html",
        anchor: "analysis-factorial-anova",
        source_doc: "docs/reference/analyses/grouped.md",
    },
    /// Multiple row-wise t-tests and nonparametric tests.
    MultipleRowTTests => {
        page_rel_html: "analyses/grouped.html",
        anchor: "analysis-multiple-row-t-tests",
        source_doc: "docs/reference/analyses/grouped.md",
    },
    /// Survival analysis (Kaplan–Meier, log-rank, Cox PH, RMST).
    Survival => {
        page_rel_html: "analyses/survival.html",
        anchor: "analysis-survival",
        source_doc: "docs/reference/analyses/survival.md",
    },
    /// Competing-risks cumulative incidence (Aalen–Johansen & Gray's test).
    CompetingRisks => {
        page_rel_html: "analyses/survival.html",
        anchor: "analysis-competing-risks",
        source_doc: "docs/reference/analyses/survival.md",
    },
    /// Contingency tables, proportions, odds/risk ratios, and rater agreement.
    Contingency => {
        page_rel_html: "analyses/contingency.html",
        anchor: "analysis-contingency",
        source_doc: "docs/reference/analyses/contingency.md",
    },
    /// Stratified 2x2xK Cochran–Mantel–Haenszel test.
    CochranMantelHaenszel => {
        page_rel_html: "analyses/contingency.html",
        anchor: "analysis-cochran-mantel-haenszel",
        source_doc: "docs/reference/analyses/contingency.md",
    },
    /// Simple and Deming linear regression.
    LinearRegression => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-linear-regression",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Nonlinear regression and custom equations.
    NonlinearRegression => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-nonlinear-regression",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Simple logistic regression.
    SimpleLogisticRegression => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-simple-logistic-regression",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Passing–Bablok regression.
    PassingBablok => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-passing-bablok",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Fit spline / LOWESS curve.
    FitSplineLowess => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-fit-spline-lowess",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Area under the curve (AUC).
    AreaUnderCurve => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-area-under-curve",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Curve calculus (differentiate, integrate, smooth).
    CurveCalculus => {
        page_rel_html: "analyses/xy-regression.html",
        anchor: "analysis-curve-calculus",
        source_doc: "docs/reference/analyses/xy-regression.md",
    },
    /// Generalized linear models (linear, logistic, Poisson, Negative Binomial).
    GeneralizedLinearModel => {
        page_rel_html: "analyses/multivariate.html",
        anchor: "analysis-generalized-linear-model",
        source_doc: "docs/reference/analyses/multivariate.md",
    },
    /// Multivariate analysis (PCA, PCR, correlation, clustering, MICE).
    Multivariate => {
        page_rel_html: "analyses/multivariate.html",
        anchor: "analysis-multivariate",
        source_doc: "docs/reference/analyses/multivariate.md",
    },
    /// Analysis of covariance (ANCOVA).
    Ancova => {
        page_rel_html: "analyses/multivariate.html",
        anchor: "analysis-ancova",
        source_doc: "docs/reference/analyses/multivariate.md",
    },
    /// One-way MANOVA.
    Manova => {
        page_rel_html: "analyses/multivariate.html",
        anchor: "analysis-manova",
        source_doc: "docs/reference/analyses/multivariate.md",
    },
    /// Column descriptive statistics, normality, and one-sample tests.
    DescriptiveStats => {
        page_rel_html: "analyses/descriptive.html",
        anchor: "analysis-descriptive-stats",
        source_doc: "docs/reference/analyses/descriptive.md",
    },
    /// Outlier detection (Grubbs and ROUT).
    OutlierDetection => {
        page_rel_html: "analyses/descriptive.html",
        anchor: "analysis-outlier-detection",
        source_doc: "docs/reference/analyses/descriptive.md",
    },
    /// Frequency distribution.
    FrequencyDistribution => {
        page_rel_html: "analyses/descriptive.html",
        anchor: "analysis-frequency-distribution",
        source_doc: "docs/reference/analyses/descriptive.md",
    },
    /// Data transforms, reshaping, and simulation.
    Transforms => {
        page_rel_html: "analyses/transforms.html",
        anchor: "analysis-transform",
        source_doc: "docs/reference/analyses/transforms.md",
    },
    /// Row statistics (replicate summaries).
    RowStatistics => {
        page_rel_html: "analyses/transforms.html",
        anchor: "analysis-row-statistics",
        source_doc: "docs/reference/analyses/transforms.md",
    },
    /// Fraction of total (Wilson / Clopper–Pearson proportion CIs).
    FractionOfTotal => {
        page_rel_html: "analyses/transforms.html",
        anchor: "analysis-fraction-of-total",
        source_doc: "docs/reference/analyses/transforms.md",
    },
    /// Monte Carlo simulation.
    MonteCarloSimulation => {
        page_rel_html: "analyses/transforms.html",
        anchor: "analysis-monte-carlo-simulation",
        source_doc: "docs/reference/analyses/transforms.md",
    },
    /// Curve fitting methods and estimation objectives (LS, Poisson deviance, Robust Cauchy, ROUT).
    FittingMethods => {
        page_rel_html: "fitting.html",
        anchor: "fitting-methods",
        source_doc: "docs/reference/fitting.md",
    },
    /// Curve fitting weighting schemes and replicate summary moments.
    FittingWeighting => {
        page_rel_html: "fitting.html",
        anchor: "weighting-and-moments",
        source_doc: "docs/reference/fitting.md",
    },
    /// Curve fitting parameter scopes, bounds, and dynamic hooks.
    FittingParameterScopes => {
        page_rel_html: "fitting.html",
        anchor: "parameter-scopes",
        source_doc: "docs/reference/fitting.md",
    },
    /// Curve fitting parameter uncertainty, profile-likelihood CIs, Hougaard skewness, and diagnostics.
    FittingUncertainty => {
        page_rel_html: "fitting.html",
        anchor: "uncertainty-and-diagnostics",
        source_doc: "docs/reference/fitting.md",
    },
    /// Nonlinear model comparison (Extra sum-of-squares F, AICc, LRT) and interpolation.
    FittingModelComparison => {
        page_rel_html: "fitting.html",
        anchor: "comparison-and-interpolation",
        source_doc: "docs/reference/fitting.md",
    },
    /// Custom equation DSL and first-order ODE models.
    FittingCustomDsl => {
        page_rel_html: "fitting.html",
        anchor: "custom-dsl-and-ode",
        source_doc: "docs/reference/fitting.md",
    },
    /// Solver and fitting defaults.
    FittingDefaults => {
        page_rel_html: "fitting.html",
        anchor: "fitting-defaults",
        source_doc: "docs/reference/fitting.md",
    },
    /// Why CurveBook avoids a default P < 0.05 dichotomy.
    InterpretingNoDichotomy => {
        page_rel_html: "interpreting-results.html",
        anchor: "why-no-default-dichotomy",
        source_doc: "docs/reference/interpreting-results.md",
    },
    /// Interpreting effect sizes and confidence/compatibility intervals.
    InterpretingEffectSizeAndCi => {
        page_rel_html: "interpreting-results.html",
        anchor: "effect-size-and-ci",
        source_doc: "docs/reference/interpreting-results.md",
    },
    /// Reading exact P values and Shannon S-values (bits of surprisal).
    InterpretingPValuesAndSValues => {
        page_rel_html: "interpreting-results.html",
        anchor: "p-values-and-s-values",
        source_doc: "docs/reference/interpreting-results.md",
    },
    /// Reading raw P, adjusted P, and FDR q values.
    InterpretingMultiplicityPAndQ => {
        page_rel_html: "interpreting-results.html",
        anchor: "multiplicity-p-and-q",
        source_doc: "docs/reference/interpreting-results.md",
    },
    /// Why CurveBook defaults to Welch's tests for unpaired comparisons.
    DefaultsWelch => {
        page_rel_html: "defaults.html",
        anchor: "welch-unpaired",
        source_doc: "docs/reference/defaults.md",
    },
    /// Follow-up families and multiplicity control defaults.
    DefaultsMultiplicity => {
        page_rel_html: "defaults.html",
        anchor: "multiplicity",
        source_doc: "docs/reference/defaults.md",
    },
    /// Repeated-measures ANOVA Greenhouse–Geisser sphericity correction default.
    DefaultsGreenhouseGeisser => {
        page_rel_html: "defaults.html",
        anchor: "greenhouse-geisser",
        source_doc: "docs/reference/defaults.md",
    },
    /// Mixed-effects and nested models: REML and Kenward–Roger defaults.
    DefaultsRemlKenwardRoger => {
        page_rel_html: "defaults.html",
        anchor: "reml-kenward-roger",
        source_doc: "docs/reference/defaults.md",
    },
    /// Nonlinear curve fits: profile-likelihood confidence intervals default.
    DefaultsProfileLikelihood => {
        page_rel_html: "defaults.html",
        anchor: "profile-likelihood",
        source_doc: "docs/reference/defaults.md",
    },
    /// Focused Descriptive Statistics without a normality gate.
    DefaultsDescriptive => {
        page_rel_html: "defaults.html",
        anchor: "descriptive-defaults",
        source_doc: "docs/reference/defaults.md",
    },
    /// Numeric P values, S-values, and 95% confidence defaults.
    DefaultsPValuesAndConfidence => {
        page_rel_html: "defaults.html",
        anchor: "p-values-and-confidence",
        source_doc: "docs/reference/defaults.md",
    },
    /// Glossary terms A–C.
    GlossaryAC => {
        page_rel_html: "glossary.html",
        anchor: "glossary-a-c",
        source_doc: "docs/reference/glossary.md",
    },
    /// Glossary terms D–L.
    GlossaryDL => {
        page_rel_html: "glossary.html",
        anchor: "glossary-d-l",
        source_doc: "docs/reference/glossary.md",
    },
    /// Glossary terms M–Z.
    GlossaryMZ => {
        page_rel_html: "glossary.html",
        anchor: "glossary-m-z",
        source_doc: "docs/reference/glossary.md",
    },
}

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
/// [`MANUAL_TOPIC_URLS`], [`CURVEBOOK_CITATION`]'s repository URL, or its minted concept DOI URL
/// when configured).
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
        || MANUAL_TOPIC_URLS.iter().any(|entry| entry.url == url)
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
