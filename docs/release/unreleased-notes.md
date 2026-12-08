# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

# CurveBook Beta v0.1.0-beta.3

**Free, open-source software for biostatistics, curve fitting, and scientific graphs. Everything runs locally on your computer — no accounts, no cloud, and zero telemetry.**

`v0.1.0-beta.3` is a hotfix release on top of `v0.1.0-beta.2` that fixes two startup issues (Linux `x86_64` AppImage `glibc` compatibility and unreadable crash-recovery folders on launch) while carrying forward the full Beta 2 upgrade below.

## Hotfix Fixes (since `v0.1.0-beta.2`)

- **Linux (`x86_64`) AppImage compatibility:** Built on Ubuntu 24.04 (`glibc 2.39`) instead of Ubuntu 26.04 (`glibc 2.43`) so the AppImage launches cleanly on Ubuntu 24.04 LTS, Debian 12/13, Fedora, and other mainstream Linux distributions.
- **macOS & desktop startup recovery:** If an unreadable or newer-schema file is present in the crash-recovery folder, CurveBook now preserves the existing recovery data untouched, starts normally in an isolated recovery directory, and shows a plain-language warning instead of failing to open.

---

`v0.1.0-beta.2` introduced a major upgrade to both the day-to-day desktop experience and CurveBook's statistical depth — a calmer, redesigned interface, 10 built-in workflow examples with matching tutorials, a broad suite of modern biostatistics and publication plots, native-reviewed Spanish and Danish translations, and easier ways to install and connect with AI assistants.

**[Download for your computer at curvebook.org](https://curvebook.org/#downloads)**, or pick an installer from **Assets** below. On macOS, you can also install or upgrade via Homebrew (`brew upgrade --cask hausergroup/tap/curvebook`), and on Windows you can install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ).

---

## Action Needed (CLI & MCP Automation Users)

- **Deprecated command parameter aliases removed from live automation** — Live CLI commands, MCP tool calls, and `--control` requests no longer accept the legacy parameter aliases that emitted deprecation warnings in `v0.1.0-beta.1`, and now reject them with a `bad_input` error. Update your scripts, MCP clients, and `--control` integrations before upgrading to use the canonical `snake_case` parameter names listed by `curvebook-cli commands`. Saved `.curvebook` project files, crash-recovery journals, and `curvebook.batch.v1` scripts continue to open and replay without changes. See the [CLI reference](https://curvebook.org/manual/latest/automation/cli.html), [MCP server reference](https://curvebook.org/manual/latest/automation/mcp.html), and [Control protocol and batch reference](https://curvebook.org/manual/latest/automation/control-and-batch.html).

---

## A Calmer, Faster Desktop Workspace

- **Redesigned shell and visual hierarchy:**
  - Cleaner 10-menu bar, captioned toolbar with crisp Material Symbols icons, optional **Compact Toolbar** mode, and a structured status bar with true zoom readouts.
  - Modern switches and tick sliders, unified top chrome on macOS, two-color graph thumbnails, and per-plot icons in the Project Navigator.
  - Inline **Graph Type** and **Palette** popover galleries right in the graph toolbar.
- **Sharper typography and faster rendering:**
  - Graph text now renders with native OS system fonts for clean publication typography.
  - Dense scatter plots and stroked markers render noticeably faster, with XY plot clipping fixed.
  - Graphs and layouts auto-fit cleanly across split panes.
- **Better printing and slide export:**
  - Ordinary **Copy** on any figure places a slide-ready bundle on your clipboard.
  - Open your operating system's native print dialog directly from the Print modal.
  - Polished **Export Figure** controls with clean width presets and grayscale options.

---

## Learn by Doing: 10 Built-In Workflow Examples & Tutorials

- **Unified Welcome Hub examples:**
  - Open 10 editable, realistic lab projects — including 4PL dose-response, Kaplan–Meier survival, ANOVA, linear regression, and more — directly from the Welcome Hub to explore or adapt to your own data.
- **Matching step-by-step tutorials:**
  - Every example pairs with a dedicated walkthrough on [curvebook.org/tutorials.html](https://curvebook.org/tutorials.html), complete with full-site search so you can jump straight to any method or dialog.

---

## New Statistical Methods & Publication Graphics

- **Modern publication plot types:**
  - **Bootstrap estimation plots:** Gardner–Altman and Cumming multi-group layouts (shared control, paired/repeated, and adjacent pairs) with BCa half-violins.
  - **Omics-scale volcano plots:** Scales to 20,000+ points with natural-unit thresholds, automatic non-overlapping label repulsion, leader lines, pinned gene/hit labels, and hybrid vector/300-DPI output.
  - **Scientific color palettes:** Built-in perceptually uniform **Crameri** colormaps and **ColorBrewer** categorical palettes.
- **Expanded biostatistics:**
  - **Equivalence testing (TOST):** Two one-sided tests for one-sample, paired, and unpaired (Student and Welch) comparisons with raw or standardized bounds and plain-language decisions.
  - **Bayes factors for *t*-tests:** Default JZS Bayes factors (`BF10`, `BF01`, `log10 BF`) with Cauchy prior scale presets and robustness curves.
  - **Bootstrap confidence intervals:** Deterministic percentile and BCa resampling for mean/median differences, Hedges' *g*, Cliff's delta, and descriptive medians.
  - **Overdispersed counts & nonparametric rank tests:** Negative Binomial (NB2) regression and the Brunner–Munzel unequal-variance rank test (with studentized permutation).
  - **Survival, ROC, mixed models & multiplicity:** Restricted mean survival time (RMST) for Kaplan–Meier curves, Newcombe score confidence intervals for ROC AUC, AR(1) residual covariance with AIC/BIC comparison in REML mixed models, and Hochberg & Hommel *p*-value adjustments.
  - **More analyses in the desktop UI:** Two-way repeated-measures ANOVA sphericity options, Row Statistics, and Fraction of Total are now available directly through menus and dialogs.
- **Independent verification:**
  - Statistical, fitting, and transform routines have been re-verified against pinned independent R and Python reference scripts with expanded null-calibration and invariance checks.

---

## Smoother Everyday Lab Workflows

- **Clearer analysis setup and annotations:**
  - Every **Analyze** menu entry opens its settings dialog before creating results, with localized hover help for multiple-comparison and confidence-interval choices.
  - Curve fits draw directly on linked XY graphs with inspector controls, and pairwise significance brackets now live under **Annotations** with one-click actions.
- **Smarter tables, reshaping, and undo:**
  - **Extract & Rearrange** for long-format tables with explicit variable roles, plus persistent live-link import reshapes and missing-value sentinels.
  - Edit subcolumn and replicate modes directly in Convert Table Format and the Table Inspector, and spot excluded source cells at a glance on result sheets.
  - Repeated small inspector tweaks group into a single Undo step.
- **Stronger `.prism` import & safer file handling:**
  - Five additional imported `.prism` analysis designs now recompute live on open.
  - Sheets with dependents ask for confirmation before deletion, **Open a File** remembers recent files and folders, macOS **Open With** works natively, and unsaved work stays recoverable even if a crash-recovery journal write fails.

---

## Languages, Accessibility & Ecosystem

- **Native-reviewed translations:**
  - **Spanish (`es`)** and **Danish (`da`)** have completed native-speaker scientific review and are no longer marked `[Draft]`, and inspector labels are now translated across locales.
- **Accessibility improvements:**
  - Better keyboard navigation in results tables and the Project Navigator tree, clearer per-window notices, and accessible labels on excluded-cell badges.
- **Easier installation & AI assistant integration:**
  - Install and update on macOS via **Homebrew** (`brew install --cask hausergroup/tap/curvebook`) and on Windows via the **Microsoft Store**.
  - Download one-click **`.mcpb` bundles** to connect CurveBook with compatible AI assistants.
  - Streamlined **About / Cite CurveBook** dialog with the project's **Zenodo concept DOI** (`10.5281/zenodo.24687273`).

---

## Known Issues

- **Unsigned Windows Beta `.msi` installers:** The standalone Windows `x64` and `arm64` `.msi` installers ship unsigned during Beta, so Microsoft Defender SmartScreen shows an unknown-publisher warning (and Windows 11 Smart App Control blocks unsigned installers in enforcement mode). Workaround: install from the [Microsoft Store](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), or verify `SHA256SUMS.txt` and the GitHub build attestation and select **More info → Run anyway** in SmartScreen. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **Draft translations:** Interface translations other than English, Spanish, and Danish carry a `[Draft]` label in **View › Set UI Locale** until native-speaker scientific review is complete. Workaround: switch back to English, Spanish, or Danish if a label looks unclear. See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).

---

## Downloads & Verification

| Your computer | File |
| --- | --- |
| Mac (Apple silicon or Intel) | `curvebook-0.1.0-beta.3-macos-universal.dmg` |
| Windows (most PCs) | `curvebook-0.1.0-beta.3-windows-x64.msi` |
| Windows on Arm | `curvebook-0.1.0-beta.3-windows-arm64.msi` |
| Linux (Intel/AMD) | `curvebook-0.1.0-beta.3-linux-x86_64.AppImage` |
| Linux on Arm | `curvebook-0.1.0-beta.3-linux-aarch64.AppImage` |
| FreeBSD (command line and MCP only) | `curvebook-0.1.0-beta.3-freebsd-x86_64.tar.gz` |

Every file is built and published by GitHub Actions with SHA-256 checksums (`SHA256SUMS.txt`), a CycloneDX SBOM (`curvebook-0.1.0-beta.3.cdx.json`), `THIRD-PARTY-LICENSES.html`, and signed GitHub build attestations:

```sh
# Check the checksum (macOS: use `shasum -a 256 -c` instead)
sha256sum -c --ignore-missing SHA256SUMS.txt

# Verify the GitHub Actions build attestation
gh attestation verify <file> --repo HauserGroup/curvebook \
  --signer-workflow HauserGroup/curvebook/.github/workflows/release.yml
```

> **Open source, built from scratch, no telemetry.**
> Dual-licensed under **MIT OR Apache-2.0**. Bug reports, scientific validation, and feedback are welcome at **[github.com/HauserGroup/curvebook/issues](https://github.com/HauserGroup/curvebook/issues)**.
