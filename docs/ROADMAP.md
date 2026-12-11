# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items are removed from this file and preserved in git history.

**Baseline (`2026-12-09`):** `v0.1.0-alpha.1` (2026-11-17) and Beta releases `v0.1.0-beta.1`–`v0.1.0-beta.3` (latest `8edde39c`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)) are shipped across GitHub Releases, the Homebrew tap (`R14.4`), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `R8.9`), the official MCP Registry (`io.github.HauserGroup/curvebook@0.1.0-beta.3`, `R14.5`), and `curvebook.org`. All **Beta** gates are complete (`egui 0.37` desktop shell with `65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`, schema `v11`, `15` live-recompute `.prism` designs, modern statistics & publication graphics incl. pure-Rust `.pptx`/`.docx` export, and `R28`–`R31.8` verification, declutter, and shell polish); see [`STATUS.md`](STATUS.md) and git history for completed items.

---

## How to use this file

1. **Pick & claim:** pick an unblocked item from [Order and dependencies](#order-and-dependencies), mark `Status: in progress — claimed: <handle>, YYYY-MM-DD, branch <branch-name>` before branching (claims expire without visible progress per [`CONTRIBUTING.md` §3](../CONTRIBUTING.md#3-claiming-work-in-docsroadmapmd)), and read [`AGENTS.md`](../AGENTS.md), [`pitfalls.md`](pitfalls.md), and [`extending.md`](extending.md).
2. **One item per PR:** scope PRs to one `R<m>.<n>` item, use standard branch prefixes (`feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, `audit/`), and end squash PR titles with `(R<m>.<n>)`. Bug fixes outside planned work use `bugfix/issue-<N>-<slug>` and `Fixes #<N>`.
3. **Checkboxes & completion:** `- [ ]` lines track pending sub-tasks (`cargo xtask pending`); mark `- [x]` only after verification. When the item is finished, set its own line to `Status: done — <PR>` and leave its section in place until the next roadmap tidy. Hour estimates are single-agent notes only.
4. **Edit only your own item:** a feature, bugfix, or audit PR changes only its item's section (its `Owner · Status` line, checkboxes, and notes). It leaves the **Baseline** line, the [Order and dependencies](#order-and-dependencies) table, and other items alone, because every PR rewriting those shared lines made this file the most-conflicted one in integration merges. A maintainer updates them in a separate `docs/` roadmap-tidy PR after a wave or release lands: refresh the Baseline line and the table, remove `done` and dropped items (preserved in git history), fix inbound links, and keep Column 1 keys unique across every table in `ROADMAP.md` and `STATUS.md` (`cargo xtask status`). Planning PRs that add, split, or reorder items may edit the table too.
5. **Architecture rules:** follow [`AGENTS.md`](../AGENTS.md) §3 (headless-first `L0`–`L5` mutations, declarative seams per [`extending.md`](extending.md), typed errors, versioned files with forward-refusal per [`file-formats.md`](file-formats.md), and `curvebook-platform` atomic writes/checked locks/bounded subprocesses).

---

## Order and dependencies

Active tracks grouped by horizon.

| Track | Open items | Depends on | Horizon |
|---|---|---|---|
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | `R17.7`, `R17.9`, `R17.12`, `R10.33` done | Current focus |
| **1.0 signing & desktop QA** | [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa) | Windows/Linux desktops for `R10.24`; Windows signing account for `R8.11` | **1.0 gate** |
| **Post-Beta polish & analysis UX** | [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R26.12`](#r2612-one-click-sensitivity-comparison-does-the-conclusion-hold), [`R24.8`](#r248-nested-table-graphs-no-inferential-bars-from-technical-replicates) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook) | Post-Beta (non-blocking) |
| **Design analysis** | [`R26.15`](#r2615-type-s-errors-and-exaggeration-ratios-in-the-power-tool) | Builds on the power tool (`R8.7`, done) | Post-Beta (non-blocking) |
| **Robust estimation** | [`R26.13`](#r2613-trimmed-means-and-yuens-test), [`R26.14`](#r2614-robust-spread-and-quantiles) | Independent; `R26.13` reuses the bootstrap module (`R26.7`, done) | Post-Beta (non-blocking) |
| **Curve comparison & pharmacology** | [`R26.16`](#r2616-direct-parameter-contrasts-and-pairwise-comparisons-across-fitted-curves), [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves), [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | Builds on `crates/fit` global fitting & operational models | Post-Beta (non-blocking) |
| **MCP & headless automation** | [`R7.5`](#r75-mcp-20-2026-07-28-protocol-readiness) | `R7.3` (done) | Post-Beta (non-blocking) |
| **CI & build infrastructure** | [`R0.28`](#r028-ci-pipeline-latency-trigger-hygiene--workflow-deduplication) | None | Ongoing (non-blocking) |
| **Figure export typography** | [`R32.1`](#r321-one-export-font-in-every-release) → [`R32.2`](#r322-unicode-pdf-fonts-whole-faces) (Unicode PDF) → [`R32.3`](#r323-prove-identical-figure-exports-across-platforms) (cross-OS proof) → [`R32.4`](#r324-subset-embedded-pdf-fonts) (PDF subsets) | Chain in order | Post-Beta (non-blocking) |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Figure style consistency** | [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) → [`R24.5`](#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) · [`R24.6`](#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) · [`R24.7`](#r247-direct-series-labels--advisory-warnings) ([`figure-design.md` §10](figure-design.md#10-known-deviations); heatmap `FD19` & `FD22` in [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)) | `R24.4` first | Post-Beta (non-blocking) |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.3`) are complete; Microsoft Store (`R8.9`) and MCP Registry / Claude Desktop `.mcpb` setup (`R14.5`) are live. **1.0** requires Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)), cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), and a representative macOS manual walkthrough & first-time README check ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)).

---

## Current focus — Lab & office interoperability

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: `R17.7` (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

---

## 1.0 release gate

### R8.11 Windows Authenticode signing (after Beta)
Owner: maintainers · Status: in progress · Was: split from `R8.10` 2026-11-18 · Depends on: maintainer Windows signing account; `R14.1` · Gate: **1.0** · Est. note: 4–8 h + account setup

Beta ships unsigned Windows installers (no `WINDOWS_CERTIFICATE*` / `AZURE_*` secrets exist yet).

- [x] Guarded Windows signing steps in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with `github.event_name != 'schedule'` (2026-11-18).
- [x] Configured protected `release` environment with required reviewer, `main` + `v*` branch/tag policy, `CERTUM_EMAIL`/`CERTUM_TOTP_SECRET`, and `WINDOWS_SIGNING_ENABLED=true`, and wired Certum Code Signing in the Cloud (`CERTUMCLOUD` via pinned `ebourg/jsign`) into `packaging/windows/{sign,package,smoke-test}.ps1` and `.github/workflows/release.yml` (`windows-sign` `max-parallel: 1`, `env:` credential passing, `signtool verify /pa /v` + `Get-AuthenticodeSignature` RFC 3161 checks, and `-RequireSigned` clean-VM smoke verification; 2026-12-10).
- [ ] Migrate existing `APPLE_*` + `KEYCHAIN_PASSWORD` secrets from repository-wide secrets into the protected `release` environment. *(from R8.10)*
- [ ] Run a signed non-Alpha release workflow and verify end-to-end Authenticode signing + RFC 3161 timestamps on `curvebook.exe`, `curvebook-cli.exe`, and both `.msi` (`x64`, `arm64`) installers in CI (`windows-sign` and `smoke-windows -RequireSigned`).
- [ ] Verify on clean Windows 11 `x64`/`arm64` machines ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)) that the signed `.msi` shows the CurveBook publisher, record SmartScreen/Smart App Control behaviour, and update [`releasing.md`](release/releasing.md), [`get-started.md`](reference/get-started.md), and the release-notes template.

### R10.24 Windows & Linux desktop GUI smoke QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, and `R17.3` cross-OS checks 2026-12-02; absorbed `R17.9` `.pptx`/`.docx` desktop smoke-test 2026-12-08) · Depends on: `R14.1` (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Cross-platform render baseline (`R29.14` / `R29.15`):** Linux `1.0×` and `2.0×` renders (`docs/images/*.png` and `1280×800`, `1440×600`, `640×420` across `Light`/`Dark`/`HighContrast`) passed [`design-language.md` §12](design-language.md#12-visual-review-checklist) review in `R29.14`, and [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) (`R29.15`) runs green across Linux, macOS, and Windows; review and record the final macOS and Windows `1.0×`/`2.0×` render artifacts as the cross-platform visual baseline.
- [ ] **Windows 11:** run the smoke walkthrough on `x64` from the `.msi` at 100% and 200% scaling (and `arm64` where hardware is available), including interactive vector/bitmap clipboard paste into Word/PowerPoint/Illustrator (from `R17.2`), opening exported `.pptx`/`.docx` files in PowerPoint/Word/LibreOffice (from `R17.9`), and an idle Task Manager CPU/GPU sanity check (from `R17.3`).
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling, open exported `.pptx`/`.docx` files in LibreOffice (from `R17.9`), and run an idle `powertop` / system-monitor sanity check.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 (right-sized for 1.0 on 2026-12-02) · Depends on: `R10.25`, `R14.1` (done) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), manual menu-path check (`R10.50`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [x] Verified signed/notarized macOS launch on `v0.1.0-beta.3` (including primary recovery-journal isolation from PR `#243`, 2026-12-08).
- [ ] **Desktop (1.0):** Run and record **10–15 representative end-to-end journeys** on the signed macOS RC build (`R14.1`) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), covering each core table archetype, dose-response fit + live cell edit, microplate/AUC import, page layout, real native open/save/export dialogs (including opening exported `.pptx`/`.docx` files from `R17.9` in Word/PowerPoint/LibreOffice), clipboard paste into Word/PowerPoint/Illustrator, print preview, and crash recovery. File regressions against new `R10` items.
- [x] **README inspection (1.0, from `R0.27`):** Scored [`README.md`](../README.md) against the [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12) text-applicable U guidelines (`U2`, `U3`, `U5`, `U7`–`U12`), the download-to-first-result path, and terms-before-explanation, and applied fixes (2026-12-08).

---

## Ongoing polish & deferred backlog

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review
Owner: open · Status: todo (demoted from **1.0** gate to ongoing community review on 2026-12-02) · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Gate: none (ongoing)

**Scope note:** Shipped non-English locales carry honest `[Draft]` markers in the UI picker until reviewed by native speakers; they do not block `1.0`. Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) stays unlikely and unscheduled behind `"en"` fallback in `normalize_beta_gui_locale`.

- [ ] Review remaining shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`; `es` signed off 2026-12-02 in PR #147, `da` signed off 2026-12-02) incrementally with native speakers, apply terminology/scientific-register fixes, remove `[Draft]` markers as each locale is signed off, and update [`docs/localization.md`](localization.md) and [`docs/STATUS.md`](STATUS.md).

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in `R30.4` (`apps/curvebook/src/mac_menu.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.37` expose no safe delegate hook.

- [ ] Bind native macOS `application:openFile:` / `openURLs:` events to the existing `R30.4` intake queue once upstream `winit` / `eframe` exposes a safe hook, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R26.12 One-click sensitivity comparison ("Does the conclusion hold?")
Owner: open · Status: todo · Was: post-Beta feature review 2026-12-07 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1.5–2.5 weeks (ephemeral view) / 3+ weeks (persisted sheet)

A compact side-by-side sensitivity comparison for an existing analysis that answers common peer-review and lab-meeting scrutiny without manually duplicating sheets. Reuses 100% of existing `D1`-verified statistical and fitting engines with explicit, narrow perturbation pairs.

- [ ] **Explicit perturbation pairs & estimand labelling:** Support narrow, well-defined sensitivity pairs over an existing analysis: (1) with vs. without excluded points (same estimand), (2) parametric vs. nonparametric (e.g. Welch *t* ↔ Mann–Whitney — explicitly labelled as comparing *different* target estimands: mean difference vs. rank-based shift / stochastic dominance), and (3) unweighted OLS vs. $1/Y^2$ weighting vs. robust Cauchy fit (same model parameters under different error models). State clearly in the view whether each branch holds the target estimand fixed or asks a different question.
- [ ] **Ephemeral view first:** Ship as a read-only on-demand comparison command and desktop sheet/panel first (`1.5–2.5` weeks) rather than a persisted `ResultSheet` (`3+` weeks, which would require schema migration, DAG live-recompute wiring, and `R28.17` coherence coverage); revisit persistence only if users ask to save sensitivity tables inside `.curvebook` files.
- [ ] **Apples-to-apples headline extraction:** Define a typed summary schema that aligns comparable headline metrics (effect estimate/center, CI, *p*-value/decision, fit parameters/AICc) across heterogeneous result sheets without conflating incompatible statistics.
- [ ] **Partial-failure resilience:** Handle branches that fail to converge, hit singular matrices, or collapse to zero variance when un-excluding points cleanly—displaying the intact baseline alongside a typed failure reason on the failing branch.
- [ ] **Verification:** Add headless engine comparison tests (including partial-failure and zero-variance cases) and a desktop GUI test exercising the one-click entry point from an existing result sheet.

### R24.8 Nested-table graphs: no inferential bars from technical replicates
Owner: open · Status: todo · Was: statistical-philosophy triage of Lord et al. (2020), 2026-12-10 · Depends on: none · Gate: post-Beta (non-blocking)

A column or grouped graph of a nested table summarises the unit means when a group has two or more biological units, but falls back to every technical value when a group has only one (`extract_nested_items` in `crates/chart/src/column_grouped/mod.rs`). Mean ± SEM or CI is then computed from technical replicates, which describes how well the replicates were made rather than the experiment, and no warning is shown (`SPA6`, `SPA7` in [`statistical-philosophy.md`](statistical-philosophy.md#22-practices-curvebook-should-make-harder)). Box and violin plots also switch silently between unit means and technical values at five units.

- [ ] With a single experimental unit in a group, draw no inferential (SEM or CI) bar from technical replicates and add a chart warning that the group has *n* = 1 unit.
- [ ] Do not silently mix unit-level and technical-replicate-level box or violin distributions side by side on the same axis: keep every group on the same summary level (or draw raw unit points for groups below the box/violin threshold) and state the summary level in the graph's warnings/legend.
- [ ] **Verification:** chart-suite tests for one, two, and five units per group, covering bar with SEM, bar with CI, box, and violin.

### R26.13 Trimmed means and Yuen's test
Owner: open · Status: todo · Was: statistical-philosophy review 2026-12-10 · Depends on: none · Gate: post-Beta (non-blocking)

Add trimmed means as an estimator for comparing groups whose data are skewed or heavy-tailed, with Yuen's test and its interval as the two-group comparison. They are offered as options beside the existing methods; no default changes.

- [ ] **Estimators:** trimmed mean (default 20 % trimmed from each end, user-settable below 50 %), Winsorized variance, and the trimmed mean's standard error (Tukey & McLaughlin, 1963) as column statistics.
- [ ] **Two groups:** Yuen's test for unpaired groups with Welch-type degrees of freedom and a confidence interval for the difference in trimmed means (Yuen, 1974), and the paired comparison of trimmed means (Wilcox, *Introduction to Robust Estimation and Hypothesis Testing*, 4th ed., 2017). Compare candidate bootstrap intervals (e.g. studentized bootstrap-*t*, expanded percentile, or percentile with `type = 6` quantiles and `r ≥ 10,000` resamples; Hesterberg, 2015) against the analytic trimmed-mean interval before choosing which to offer, checking both overall coverage and misses in each tail at CurveBook's typical small group sizes (including skewed and unequal-spread groups). For paired designs, resample whole pairs and state whether the target estimand is the trimmed mean of within-pair differences or the difference between marginal trimmed means.
- [ ] **More than two groups:** heteroscedastic one-way ANOVA on trimmed means (Wilcox, 2017).
- [ ] **Reporting:** the result and methods report state the trimming proportion and how many values were trimmed from each group, and say that trimmed population means are compared, not means.
- [ ] **Edge cases (`D1`):** too few values left after trimming, zero Winsorized variance, ties, `NaN`/`±Inf`, empty groups; 0 % trimming must reproduce Welch's *t* test.
- [ ] **Oracles:** `scipy.stats.trim_mean` and `scipy.stats.ttest_ind(trim=…)` (allowed Python tools) for the estimator and Yuen's test. For the paired and ANOVA versions, an R package such as `WRS2` may be added to `rproj.toml` as a black-box oracle only; it is GPL-licensed, so its code is never read or translated ([`clean-room.md`](clean-room.md)).
- [ ] **Wiring:** register through the seams in [`extending.md`](extending.md) (analysis spec, engine command, schema, UI command, generated files).

### R26.14 Robust spread and quantiles
Owner: open · Status: todo · Was: statistical-philosophy review 2026-12-10 · Depends on: none · Gate: post-Beta (non-blocking)

Add robust measures of spread and quantile estimators to column statistics, and a way to compare two groups across their whole distribution rather than at one summary. Offered as options; no default changes.

- [ ] **Robust spread:** median absolute deviation, unscaled and scaled to estimate σ under normality (Hampel, 1974), and the *S*<sub>n</sub> and *Q*<sub>n</sub> estimators (Rousseeuw & Croux, 1993), labelled as describing the data, not the precision of an estimate.
- [ ] **Quantiles:** the Harrell–Davis quantile estimator (Harrell & Davis, 1982) as an option for the median and quartiles, with a bootstrap interval through the existing bootstrap module.
- [ ] **Comparing distributions:** a shift function giving the difference between two groups at each decile, with simultaneous intervals (Doksum, 1974), as a result table that a graph can later draw.
- [ ] **Edge cases (`D1`):** `n` below each estimator's minimum, all-tied data (zero MAD), `NaN`/`±Inf`, empty columns.
- [ ] **Oracles:** `scipy.stats.median_abs_deviation` and `scipy.stats.mstats.hdquantiles` (allowed Python tools); published values or an independent black-box implementation for *S*<sub>n</sub>, *Q*<sub>n</sub>, and the shift function.
- [ ] **Wiring:** register through the seams in [`extending.md`](extending.md).

### R26.15 Type S errors and exaggeration ratios in the power tool
Owner: open · Status: todo · Was: statistical-philosophy SP11, 2026-12-10 · Depends on: `R8.7` (done) · Gate: post-Beta (non-blocking)

Extend the power tool so that planning a study reports, beside power, the probability that a significant result has the wrong sign (Type S error rate) and the expected factor by which a significant estimate overstates the true effect (exaggeration ratio), following Gelman & Carlin (2014, *Perspectives on Psychological Science* 9, 641–651).

- [ ] **Quantities & sampling model:** for an assumed true effect *D*, its fixed design standard error *s*, α, and degrees of freedom `df`, follow Gelman & Carlin's (2014, Appendix & Note 2) shifted central-*t* sampling model ($\hat{D} = D + s \cdot T_{\text{df}}$, rejecting when $|\hat{D}| > s \cdot t_{1-\alpha/2, \text{df}}$): compute power and the Type S rate in closed form from `curvebook_math::dist` central-*t* CDF tails, and compute the exaggeration ratio $E[|\hat{D}| \mid |\hat{D}| > s \cdot t_{1-\alpha/2, \text{df}}] / |D|$ deterministically by 1-D numerical integration over the truncated central-*t* tails (never by Monte Carlo simulation).
- [ ] **Scope:** start with the *t*-test families (unpaired, paired, one-sample) and simple linear regression's slope; add others only where the sampling distribution of the estimate is available.
- [ ] **Input rule:** *D* is the user's assumption, entered as a value or a range of plausible values; the tool shows the quantities across that range. The tool never fills *D* from a result sheet's own estimate; label the input "assumed true effect (from outside this study)".
- [ ] **Edge cases (`D1`):** *D* = 0 (both Type S error—no true direction—and exaggeration ratio are undefined: report both as undefined), *D* < 0 (by symmetry, using $|D|$ in the denominator), power near α, very large df (converging to the normal limit), `NaN`/`±Inf`, *s* ≤ 0.
- [ ] **Oracles:** the published values (*D* = 2.8, *s* = 1: power 0.80, Type S 1.2 × 10⁻⁶, exaggeration 1.12; *D* = 2, *s* = 8.1: power 0.06, Type S 0.24; Gelman & Carlin, pp. 643 and 646, normal case), and an independent `scipy` numerical integration for finite df. The paper's R function is a simulation and is not used as an oracle or translated.
- [ ] **Reporting:** results and the methods report name the assumed effect and its source as entered by the user; the generated sentence is of the form "if the true difference is …, a significant result would have the wrong sign with probability … and would overstate the difference by about … on average".
- [ ] **Graph:** beside the existing power curve, offer a companion graph of the Type S rate and the exaggeration ratio against power (or against sample size) for the assumed effect, after Gelman & Carlin's Fig. 2 (p. 644), with a reference line at an exaggeration of 1. Mark the planned design on both curves.
- [ ] **Wiring:** extend the existing power analysis spec, engine command, schema, and desktop dialog through the seams in [`extending.md`](extending.md); regenerate derived files.

### R26.16 Direct parameter contrasts and pairwise comparisons across fitted curves
Owner: open · Status: todo · Was: statistical-philosophy curve-comparison review 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Extend `crates/fit` curve comparison so it leads with the estimated parameter difference and its CI (`SP1`, `SP6.4`) rather than only an omnibus *F*/*P* value, and supports compact pairwise contrasts when 3+ curves are compared (`SP8.4`).

- [ ] **Direct two-curve parameter contrast:** Report `Δθ = θ_B − θ_A` with its 95 % CI (and back-transformed fold-change ratio with asymmetric CI for log-scale potency parameters such as `LogEC50` / `LogIC50`, `SP6.1`) computed from the **joint global fit** (preferring profile-likelihood CIs where available, `SP6.8`, never a naive separate-fit Wald *t* test on asymptotic SEs).
- [ ] **Pairwise contrasts for 3+ curves:** When comparing ≥ 3 curves in a global fit, offer a compact pairwise-contrasts section/tab matching the family to the question (`SP8.4`: each curve vs. a designated control, or all pairs) with Holm/FWER adjustment by default, unadjusted and FDR one click away, and the family size and error rate stated in the result and methods report.
- [ ] **Edge cases (`D1`):** singular/unidentifiable parameters (`Ambiguous` curves omit invalid contrast CIs, `SP6.3`), non-parallel curves where relative potency depends on response level (`SP6.2`), `NaN`/`±Inf`, shared vs. unshared nuisance parameters.
- [ ] **Oracles & wiring:** verify joint contrasts and profile CIs against `drc::compParm` / `lmtest` / `scipy` in `fit_suite`; register through [`extending.md`](extending.md) seams.

### R26.17 Two-stage comparison of independent-experiment curves
Owner: open · Status: todo · Was: statistical-philosophy curve-comparison review 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Support the standard bench workflow of running *n* = 3–4 independent dose–response experiments per condition without pooling raw points across experiments (pseudoreplication, `SPA6`; Lazic et al., 2018) and without requiring a full nonlinear mixed-effects (NLME) engine.

- [ ] **Per-experiment parameter extraction:** Provide a clean headless engine command and UI action to fit one curve per independent experiment and extract a chosen parameter (e.g. `LogEC50`, `Emax`, `HillSlope`) into a linked Column or Paired/Blocked summary comparison where each independent experiment is *n* = 1 unit (`SP3.1`, `SP6.1`).
- [ ] **Reporting & log-scale back-transformation:** For log-scale potency parameters (`LogEC50` / `LogIC50` / `LogKd`), compare on the log scale and report geometric means and fold-change ratios with back-transformed asymmetric CIs (`SP6.1`; Christopoulos, 1998).
- [ ] **Guardrails:** Flag or exclude `Ambiguous` / poorly constrained individual curves (`SP6.3`, `SPA24`) before pooling their parameters, carry the small-*n* Details note at *n* ≤ 5 (`SP7.5`), and record which curves were included or excluded in the methods report (`SP5.1`, `SP5.2`).
- [ ] **Verification & wiring:** add headless engine round-trip tests (paired and unpaired independent-run curves, including an ambiguous-curve case) and a GUI workflow test; register through [`extending.md`](extending.md) seams.

### R26.18 GPCR ligand-bias workflow (IUPHAR Review 32)
Owner: open · Status: todo · Was: pharmacology triage of Kolb et al. (2022), 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Provide an end-to-end GPCR biased-signalling workflow following the NC-IUPHAR / COST ERNEST consensus guidelines (Kolb et al., 2022, *British Journal of Pharmacology* 179(14), 3651–3674, doi:10.1111/bph.15811), building on CurveBook's existing Black–Leff operational models (`operational_model_agonist`, `operational_model_depletion_log` in `crates/fit/src/library/pharma.rs`) so pharmacology labs do not need external spreadsheet templates or ad-hoc full-agonist constraints. Ship as a dedicated pharmacology analysis rather than extra toggles on generic 4PL/5PL dialogs.

- [ ] **Direct transduction-coefficient parameterization:** Add a `log R = log(τ / K_A)` reparameterization of the Black–Leff operational model (Kolb et al., §6.2.1b; Kenakin, 2015) with global sharing of system maximum `E_m` and Hill slope `n` where specified, eliminating full-agonist non-identifiability (no arbitrary `K_A = 100 × EC50` workaround) and yielding direct profile-likelihood CIs on `log(τ / K_A)` (`SP6.1`, `SP6.8`).
- [ ] **Error-propagated bias-factor table:** Compute both the minimal model `ΔΔlog(Emax / EC50)` (§6.2.1a, Ehlert, 2008) and the refined operational-model `ΔΔlog(τ / K_A)` (§6.2.1b), plus the back-transformed bias factor `10^(ΔΔlog)` with propagated uncertainty relative to a user-chosen reference ligand (supporting an optional separate `Emax` reference ligand, §3.1.2d). Automatically flag Hill slopes departing from 1 on `ΔΔlog(Emax / EC50)` (§6.2.1a) and flag low-efficacy / `Ambiguous` weak partial agonists where high `R²` masks unstable parameter SEs (§7.1, p. 3664, `SP6.3`). Pair cleanly with `R26.17` when pooling `Δlog` / `ΔΔlog` values across independent runs.
- [ ] **Equimolar bias plot:** Add a companion qualitative bias plot of Pathway 2 (%) vs. Pathway 1 (%) at matched concentrations for each ligand with the reference curve as visual benchmark (Kolb et al., Fig. 2, p. 3657; §6.2.1c).
- [ ] **IUPHAR-aligned methods-report block:** Record the bias classification (`benchmark-bias`, `pathway-bias`, `physiology-bias`, `pathway-preference`, or `modality bias`; §3.1 Table 1), reference ligand(s), assay system maximum `E_m`, and a structured summary table of `Emax`, `EC50` (`pEC50`), Hill slopes, and `log(τ / K_A)` with CIs (§6.2.2, §8.1.2 Table 3).
- [ ] **Oracles (`D1`) & wiring:** Reproduce the Kolb et al. Box 1 worked example (p. 3664: five κ-opioid ligands — Salvinorin A reference, GR 89696, ICI 199,441, RB 48, RB 64 — across G protein and Arrestin pathways, bias factors 1.0, 3.6, 3.2, 26, 72) plus an independent `scipy` oracle for direct `log(τ / K_A)` operational fits and error propagation; test edge cases (weak partial agonist with flat curve, non-unit Hill slope, missing/unmatched concentrations on bias plot, `NaN`/`±Inf`); register through [`extending.md`](extending.md) seams.

### R7.5 MCP 2.0 (2026-07-28) protocol readiness
Owner: open · Status: todo · Was: MCP protocol review 2026-12-08 · Depends on: `R7.3` (done) · Gate: post-Beta (non-blocking)

Prepare `curvebook-mcp` for the MCP 2.0 (`2026-07-28`) protocol revision while keeping full backwards compatibility with `2024-11-05`–`2025-11-25` stateful `initialize` clients.

- [ ] **Stateless per-request `_meta` protocol versioning:** Parse and validate per-request `_meta` protocol version metadata on incoming JSON-RPC requests and return JSON-RPC error `-32022` (`UnsupportedProtocolVersionError`) when an unsupported revision is requested, while preserving legacy `initialize` version negotiation for `2024-11-05`–`2025-11-25` clients.
- [ ] **`server/discover` capability discovery:** Implement `server/discover` returning `serverInfo`, capabilities, and supported protocol revisions without requiring a stateful `initialize` handshake.
- [ ] **Optional `io.modelcontextprotocol/tasks` extension:** Add opt-in asynchronous task support for long-running analyses, multi-curve fits, and `command_batch` executions (task submission, status/result retrieval, and cooperative cancellation) while keeping synchronous `tools/call` and mid-flight `notifications/progress` intact.
- [ ] **Verification:** Add protocol tests in `crates/mcp` covering stateless `_meta` versioning, `-32022` `UnsupportedProtocolVersionError`, `server/discover`, async task lifecycles, and `2024-11-05`–`2025-11-25` backwards compatibility.

### R0.28 CI pipeline latency, trigger hygiene & workflow deduplication
Owner: open · Status: todo · Was: CI architecture review 2026-12-10 · Depends on: none · Gate: none (ongoing)

Follow-up improvements from the 2026-12-10 CI architecture audit (after landing cache-save gating, `prune-caches` release-prefix coverage, `restore-cache: 'false'` on non-compiling jobs, and `dtolnay/rust-toolchain` SHA alignment).

- [ ] **Decouple label toggles from full CI cancellations:** remove `labeled`/`unlabeled` from `.github/workflows/ci.yml` (moving `perf`-label release-performance triggers to a dedicated workflow like `renders.yml` or equivalent) so adding unrelated labels (`bug`, `renders`, `docs`) never cancels and restarts a running 25-minute CI pipeline.
- [ ] **Reduce Dependabot / lockfile runner amplification:** scope heavy packaging workflows (`flatpak.yml`, `windows-store.yml`, `freebsd`, `windows-arm64`) so routine `Cargo.lock` PRs do not trigger 40+ minute packaging builds on every dependency bump (Cargo Dependabot weekly cadence and cooldown were landed in `#310`).
- [ ] **Single source of truth for release-performance filters & toolchain version:** move the inline `-E` nextest filter duplicated across `ci.yml` (`release-performance`) and `release.yml` into `xtask` (`cargo xtask ci release-performance`) or a named filterset in `.config/nextest.toml`, and derive or validate the pinned Rust toolchain version across workflows from `rust-toolchain.toml` instead of hardcoding `1.99.1` across workflow files.
- [ ] **Extract duplicated setup boilerplate:** replace the copy-pasted `apt-get` retry loops (`ci-setup`, `packaging-lint.yml`, `flatpak.yml`, `release.yml`) and WiX v5 setup blocks (`ci.yml`, `packaging-lint.yml`, `release.yml`) with small composite actions under `.github/actions/`.
- [ ] **Reduce critical-path latency & evaluate cross-OS PR/nightly coverage:** profile the ~14-minute `build` job (archive compression/upload vs. compile time and `policy`'s `xtask` feature rebuilds), rebalance the 4 `tests` shards (currently ~45% skew between `3/4` and `4/4`), and evaluate adding a lightweight nightly macOS/Windows `cargo check` or unit-test run outside `release.yml`.

### R32.1 One export font in every release
Owner: open · Status: todo · Was: export font review 2026-12-10 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1 week

Figure exports depend on the build platform because one build-time list, `curvebook_text::BUNDLED_FONTS`, is both the Linux interface face and the figure face. Linux releases lay out figures with Inter widths and embed the whole Inter Variable file with stroked bold and slanted italic. macOS and Windows releases use the Core-14 Helvetica tables and reference unembedded standard-14 Helvetica. Raster output and the canvas preview draw glyphs from host fonts. `--ttf-font` reaches only the PDF writer, after `compile_graph` / `compile_layout` have already placed ticks, sized legends and wrapped annotations with other widths. CI never stages the bundled font, so the shipped Linux export path is untested.

Separate interface and export fonts and ship one export font, Liberation Sans 2.x (SIL OFL 1.1; Regular, Bold, Italic, Bold Italic), in every release. Its Latin widths match the existing Helvetica tables. Liberation 1.x is GPL with a font exception and must not be staged. Interface fonts stay as [`design-language.md` V5.8](design-language.md) describes and never affect exports. Greek and math text keeps using standard-14 Symbol in PDFs only until [`R32.2`](#r322-unicode-pdf-fonts-whole-faces) lands. A per-graph font picker is out of scope: offering host fonts would bring back per-machine differences, so any later picker must offer only bundled fonts or fonts embedded in the project.

**Reproducibility guarantee.** For one CurveBook release and one project, every figure export (SVG, PDF, PNG, TIFF, JPEG, EMF, and figures inside `.pptx` / `.docx`) uses the same fonts, glyphs and layout on every platform, for text within the **covered repertoire**: the characters in the pinned Liberation Sans 2.x faces (which cover Latin, full Greek, Cyrillic, punctuation, arrows, and all 31 scientific and mathematical symbols in `SYMBOL_FALLBACK_RANGES`: `° ± ² ³ · × ÷ Δ α β γ μ σ χ – — … ← ↑ → ↓ − ∙ ∞ ≈ ≠ ≤ ≥ ▲ ▼ ●`). `CurveBook Symbols` (`build_symbol_fallback_truetype_font` in `crates/text/src/metrics.rs`) emits solid-rectangle placeholder contours for egui only and is **never** used in exports. Editable SVG and EMF (and editable-SVG/EMF figure modes inside `.pptx` / `.docx`) emit identical markup/records, but cannot guarantee viewer rendering without font substitution; the docs state this and point to PDF, outlined or embedded SVG, or PNG when visual parity must match. Text outside the covered repertoire (for example CJK, Arabic, Hebrew, or UI dingbats such as `✓`/`✗`) is explicitly platform-dependent.

- [ ] **Separate roles.** Add a `ui` / `export` role column to `fonts/manifest.txt`; `crates/text/build.rs` emits `UI_FONTS` and `EXPORT_FONTS` under the existing `bundled-fonts` feature. egui font assembly reads only `UI_FONTS`. `CURVEBOOK_FONTS_REQUIRED=1` requires the export role on all platforms and the UI role on Linux only. Warn from `build.rs` when `CURVEBOOK_FONTS_DIR` is set without an export face, without adding warnings to the font-free CI build.
- [ ] **One pinned font source.** Stage the same four Liberation Sans 2.x files in every CI and release build from one upstream release archive whose SHA-256 is recorded in one place, instead of apt on Linux and a download elsewhere: a matching version string can still mean different font bytes, and those bytes are embedded in PDF and SVG. One shared staging script verifies the checksum, OFL and version 2.x (from the font's own `name` table) and the role manifest, and accepts a pre-fetched local archive/directory so offline builds never require network access. Cover every release path explicitly: Linux `.deb` / AppImage and CLI tarball, Flatpak (`packaging/linux/flatpak/org.curvebook.CurveBook.yml`, declaring the pinned archive + SHA-256 in `sources:` because `CARGO_NET_OFFLINE=true`), macOS `.dmg` and Homebrew, Windows MSI / ARM64 MSI / Microsoft Store, the FreeBSD CLI (`packaging/freebsd/package.sh`), and `.mcpb` (passing `--font-licenses-dir` on macOS and Windows as well as Linux). Remove the `CURVEBOOK_FONTS_DIR` / `CURVEBOOK_FONTS_REQUIRED` scrubbing from `packaging/macos/package.sh` and `packaging/windows/package.ps1` without exposing signing credentials. Keep `cargo xtask ci` offline. Ship the OFL text in every package.
- [ ] **Resolve typography before scene compilation.** Pass one export typography selection (the export faces, or a `--ttf-font` face, plus the fallback chain below) into `compile_graph` and `compile_layout`, and hand the same selection to every writer, so ticks, legends, wrapping and drawing use the same widths. Cover nested layout panels and multipage exports. Latin widths come from the export font when present, otherwise the Core-14 tables; a relation test checks its Helvetica-range widths against the tables within rounding. Greek and math stay measured with the Symbol tables only until [`R32.2`](#r322-unicode-pdf-fonts-whole-faces) embeds them in PDF (closing the temporary raster/outlined-SVG Greek/math width mismatch before the cross-OS proof). `--ttf-font` is export-only on both CLI and desktop; the canvas preview uses the export faces and does not reflect `--ttf-font`.
- [ ] **Missing-glyph policy.** Resolve each character through: the selected export face (or `--ttf-font` face), then—only for characters outside the covered repertoire—the runtime `CURVEBOOK_FONTS_DIR`, host fonts, and built-in clean-room stroke outlines (`crates/text/src/glyph_paths.rs`), never `CurveBook Symbols`. Today `CURVEBOOK_FONTS_DIR` ranks first; for exports the export face ranks first. Record every host or runtime-folder fallback, and a missing export font, on the export result. Load the export font set once at start-up and check the canvas change against the human-path workflow latency budget; regenerate affected reference screenshots.
- [ ] **Embed the faces used.** PDFs embed whole copies of only the export faces a figure uses, through the existing `/FontFile2` path, with real Bold and Italic instead of stroke and slant. SVG keeps editable text with `font-family="Liberation Sans, Arial, Helvetica, sans-serif"`; `embed_fonts` embeds only the export faces used and emits explicit `font-weight` (`400`/`700`) and `font-style` (`normal`/`italic`) descriptors on each `@font-face` rule so static faces resolve properly. EMF (`normalize_emf_font_family` in `crates/render/src/emf/handles.rs`) documents its explicit family choice (`"Arial"`, metrically identical to Liberation Sans and universal on Windows/Office, or `"Liberation Sans"`). Builds without the export font keep today's Core-14 output.
- [ ] **Prove it.** Fixtures: a custom test font generated in code with the existing SFNT builder (no committed binary), with widths different enough to change tick placement and annotation wrapping, checked for identical widths at compile and draw time across a nested layout and a multipage PDF; a fallback fixture mixing covered Liberation Sans scientific symbols (verifying zero fallback) and uncovered characters (such as `✓`/`✗`, CJK and RTL text), checking that existing CJK and RTL rendering is preserved and that host/runtime fallbacks are recorded. Add a CI job that stages the font through the shared staging script; keep the font-free job and its baselines unchanged.
- [ ] **Update docs.** [`graphing-and-layouts.md`](implementation/graphing-and-layouts.md) §7 (the guarantee, covered repertoire and fallback order), the font notes in `docs/reference/troubleshooting.md` (which still say no fonts are bundled), [`development.md#fonts`](development.md#fonts) (which says `CURVEBOOK_FONTS_DIR` is build-time only, though it is also read at runtime), editable-SVG and EMF portability limits in the figure export reference, a V5.8 cross-reference, `ASSETS.md`, `ATTRIBUTION.md`, `NOTICE`, and release notes describing the one-time change in figure typeface.

### R32.2 Unicode PDF fonts (whole faces)
Owner: open · Status: todo · Was: export font review 2026-12-10 · Depends on: [`R32.1`](#r321-one-export-font-in-every-release) · Gate: post-Beta (non-blocking) · Est. note: 2–3 days

After `R32.1`, PDFs embed whole export faces for WinAnsi Latin text, while Greek and math text still uses unembedded standard-14 Symbol (which viewers substitute differently across operating systems). Moving Greek and math into the embedded export font before [`R32.3`](#r323-prove-identical-figure-exports-across-platforms) eliminates that platform dependency, closes the temporary `R32.1` Greek/math width mismatch in raster and outlined-SVG exports, and keeps encoding verification separate from subsetting ([`R32.4`](#r324-subset-embedded-pdf-fonts)) so a subsetting fault can't hide an encoding fault.

- [ ] **Whole-font `Type0` / `CIDFontType2` with `ToUnicode`.** Write embedded export-font text as `Type0` / `CIDFontType2` with `Identity-H`, an explicit code-to-glyph mapping and a `ToUnicode` CMap, embedding whole faces, and replace both the WinAnsi simple TrueType font and the standard-14 Symbol path in builds with the export font.
- [ ] **Single Greek/math width source.** Measure Greek and math with the export font's widths across scene compilation and every writer from then on; their layout changes once and matches PDF, SVG, and raster output identically.
- [ ] **Prove rendering and text extraction.** Verify fixtures with mixed Latin and Greek, combining marks, scientific symbols, and several styles across pages, in Acrobat, Preview and pdf.js, and by import into a vector editor, plus PDF structure tests confirming every embedded font carries a `ToUnicode` CMap and no standard-14 references remain.

### R32.3 Prove identical figure exports across platforms
Owner: open · Status: todo · Was: export font review 2026-12-10 · Depends on: [`R32.1`](#r321-one-export-font-in-every-release), [`R32.2`](#r322-unicode-pdf-fonts-whole-faces) · Gate: post-Beta (non-blocking) · Est. note: 2–3 days

Show that release builds on Linux, macOS and Windows meet the full `R32.1` + `R32.2` guarantee (including Greek and math in PDF). `renders.yml` today runs only on manual dispatch or `renders`-labelled PRs, and its path filter covers only `apps/curvebook` and `crates/ui-egui`. Exact byte comparison is also brittle at first: `crates/chart` calls standard float functions (`sin`, `cos`, `log10`) that use each platform's maths library and can differ in the last digit.

- [ ] **Run on export-relevant changes.** Run the gate on every PR touching `crates/text`, `crates/chart`, `crates/render`, `crates/svg`, `crates/pdf`, the export services in `crates/engine`, `packaging/`, the font staging script or the workflow itself, without needing a label. Build with the shared staging script, the same path release builds use.
- [ ] **Fixture set.** Graphs and a multipage layout covering axis titles, rotated labels, legends, super- and subscripts, log scales, Greek and math, Liberation Sans scientific symbols, and the `R32.1` fallback fixture.
- [ ] **Compare by mode.** Exactly: font identity (embedded font hashes and names), extracted text, glyph IDs and drawing operators. Within a documented tolerance: coordinates. Rendered pixels within a documented tolerance for modes that promise visual parity (PDF, outlined SVG, PNG, TIFF, JPEG). Editable SVG and EMF (and editable-SVG/EMF modes inside `.pptx` / `.docx`): identical markup/records only, with their viewer-substitution limits stated. Fail with the fixture, mode and first difference.
- [ ] **Tighten later.** Record any coordinate differences found; move to exact comparison once they are understood, or use a pure-Rust maths implementation for export geometry if they are not.

### R32.4 Subset embedded PDF fonts
Owner: open · Status: todo · Was: export font review 2026-12-10 · Depends on: [`R32.2`](#r322-unicode-pdf-fonts-whole-faces), [`R32.3`](#r323-prove-identical-figure-exports-across-platforms) · Gate: post-Beta (non-blocking) · Est. note: 2–3 days

Shrink PDF exports by subsetting the bundled Liberation Sans faces once whole-font Unicode PDFs (`R32.2`) and the cross-OS export gate (`R32.3`) are proven green.

- [ ] **Subset only the bundled export faces.** Embed only the glyphs used, plus `.notdef` and composite-glyph components, with an `ABCDEF+` name prefix, using the `subsetter` crate after checking its licence and auditing any `unsafe` in `subsetter` and its transitive dependencies, under a memory and work budget. Subsetting renumbers glyphs and, per the crate's docs, drops the font's `cmap`, so check both the PDF's code-to-glyph mapping and its `ToUnicode` mapping against the new glyph IDs. Keep embedding user `--ttf-font` files whole, so third-party code never parses untrusted user-supplied fonts. Confirm against the OFL FAQ that subset naming is fine for the reserved name "Liberation".
- [ ] **Rerun the full proof.** Rerun the `R32.2` fixtures, viewer checks and the `R32.3` cross-OS gate with subsetting on, plus PDF structure tests: every font embedded with `ToUnicode`, no standard-14 references, and subsets contain only used glyphs.

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 1; deferred post-Beta) · Gate: deferred · Est. note: 40–65 h

- [ ] Extend `AxisSpec` and `Format Axes`: general reversed axis direction, hidden axes paired with L-shaped **Scale Bars**, `First tick` starting offset, independent axis show/hide, separate Major vs. Minor gridlines, tick length, tick prefix/suffix (with sign placement) & manual decimals, `"Show INSTEAD OF regular ticks"`, hooked `AdditionalTick` (`HookSource`), reference-line z-order (`over data`), Origin Placement presets (`Lower-Left/Right`, `Upper-Left/Right`, `Custom (X0, Y0)`), graph aspect presets (`Tall`/`Wide`/`Square`), and `Format Axes > Titles & Fonts`.
- [ ] Extend `GraphSpec` and `Format Graph`: independent plot-area fill & axis color, custom user-defined named Color Schemes, bar/box/violin/shape fill patterns & hatching, per-dataset heterogeneous Grouped bar arrangements, custom bar baseline $\ne 0$, granular bar spacing %, bar/point value annotations, connecting-line `"gap at symbols"`, XY per-dataset row skipping, subset bulk editing (`Select Datasets…`), reset individual point formatting, independent canvas axis-length drag vs. proportional `Resize Graph`, multi-table compound graph UI (`SeriesSpec::source_sheet_id`), cross-file/recent-donor `ApplyStyleFrom`, and wiring dead visual fields (`ScatterAndLine::area_fill`, `KaplanMeierStep::show_all_points`, `Sheet::color_tag`).
- [ ] Extend Heatmaps, Multivariate graphs, Survival & Post-hoc overlays: heatmap square-cell lock, cell borders, group-separator gaps, 3-stop diverging midpoint, `'×'` missing/excluded marker, and **2D categorical aggregation** (`Count`/`Mean`/`Median`/`SD`/`Sum`); optional box-plot enhancements (notched medians $m \pm 1.58 \times \text{IQR}/\sqrt{n}$ with IQR-bounds guard, $\sqrt{n}$-scaled box widths, embedded mean + 95% CI, and methods-report output of per-group $n$, whisker rule, and quartile method; Krzywinski & Altman, 2014); MV bubble sizing modes (smallest-only/largest-only/categorical, clamp-vs-omit, 3-circle & combined fill+size legends, decoupled grouping & configurable CI level on Confidence Ellipses/Convex Hulls); MV categorical summary lines / error bars / before–after strips; `Format Number at Risk Table`; CLD outside-graph/direction/numeric modes; and `PairwiseBracketSpec` custom prefix & split asterisk/text sizes.
- [ ] Diverging colour-map centring (`figure-design.md` `F4.13`, `F5.10`): store a reference `center` (default `0`, `None` for legacy graphs under `F2.11`), map diverging ramps symmetrically over `center ± half_width` (with zero-half-width fallback to `0.5` over `center ± 1`), label the centre on diverging colour bars, and emit the one-sided advisory when `all values ≥ center` or `all values ≤ center` (closes `FD19`).
- [ ] Heatmap leaf order and cluster gaps (`figure-design.md` `F4.14`): add optimal leaf ordering (Bar-Joseph, Gifford & Jaakkola, 2001) to `crates/stats/src/multivariate/clustering.rs` under `D1` (citation, edge cases, and a pinned SciPy `optimal_leaf_ordering` oracle in `tests/oracles/`), use it for heatmap rows, columns, and dendrograms with saved projects keeping their order (`F2.11`), draw `4 pt` gaps (or `2 pt` when cells are narrower than `4 pt`) between clusters when a cut height is set (the "group-separator gaps" above), and add the chart tests (closes `FD22`).

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 6; deferred post-Beta) · Gate: deferred

- [ ] Scope snapshot freezing on result and graph sheets.
- [ ] Improve figure layout with shared legends, bulk resize, panel and legend positioning, separate row/column grid gutters (`F6.3`), ruler guides, and reverse legend order.
- [ ] Add paginated Data/Info/Results table printing, pure-black print mode, cell background highlighting, extended raster/vector export formats (CMYK TIFF, 8-bit indexed RGB / PackBits TIFF, Grayscale SVG, multi-page PDF batch bundling, export-time width scaling), and lab standardization (read-only locked teaching-lab prefs, shared lab templates and equation folders, and rich application defaults beyond `settings.md`).

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. Reconsider applying a pipeline to populated tables or introducing a `.cbmethod` format only if labs report a gap after using templates and pipeline cloning under `R10.37`.

### R24.3 Workflow specification backlog & full visual parity audit (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 7; deferred post-Beta) · Gate: deferred · Est. note: 16–28 h

- [ ] Write clean-room functional specifications for remaining un-specced Series 02–06 statistical/graphing workflows (including contingency `1/OR` + Row/Col/Total % sub-tables + $N > 1{,}000{,}000$ automatic Fisher-to-Chi-square fallback, and linear regression `ReplicateFitMode`).
- [ ] Complete the full visual parity audit beyond the 13-frame pilot across desktop surfaces (`egui 0.37`), recording neutral clean-room findings and triaging any actionable regressions into follow-up items.

### R24.4 Shared figure style, legacy migration & style copy
Owner: open · Status: todo · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: none · Gate: post-Beta (non-blocking)

Give every graph family one shared figure style so sizes, strokes, markers, and spacing match across XY, column, grouped, survival, histogram, multivariate, and diagnostic plots (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.4`). Unify on the values most families already use (`F1.6`) before changing the overall look.

- [ ] Add one figure-style type (type, stroke, marker, and spacing roles from `figure-design.md` §2) shared by `curvebook-doc` and `curvebook-chart`, fold `FigureTypography` into it, and store it on `GraphSpec` per [`file-formats.md`](file-formats.md). Capture the `LegacyV1` profile from today's per-family literals before removing them; have the `11 -> 12` migration stamp `LegacyV1` and defer stored-value override promotion to the undoable **Update to current figure style** command supporting both single-graph and whole-project scope (`F2.11`). Prove it with a `ChartScene` geometry-equivalence test (within `1e-9 pt`) over graphs from every family and a layout page saved by the previous release: before migration, after migration, and after save and reopen.
- [ ] Route every graph-family compiler in `crates/chart` through the figure style and delete the per-family size, stroke, and gap literals (closes `FD1`).
- [ ] Make `graph.applyStyleFrom` and its dialog copy the figure style in the four groups of `F6.1` (adding the marks-and-annotations group): carry inheritance over, write explicit overrides when donor and target have different effective inherited defaults (including across graph families within `LegacyV1`), leave the 4th group uncopied when omitted by older selective calls, keep and count target overrides, test each group alone and a full copy, and regenerate `docs/commands.md` and schemas (closes `FD2`).
- [ ] Change the default canvas for new graphs to single-column width (`252 × 180 pt`, `89 × 63.5 mm`) per `F6.2`, while keeping saved files' stored canvas size under `F2.11` (closes `FD3`).
- [ ] Add the canonical single-column reference-render harness (one canonical figure per graph family at single-column width, regenerated by an existing command) and verify preflight is clean on every reference render (closes `FD4`).
- [ ] With maintainer approval for the `xtask` change, extend `cargo xtask design-tokens` to scan `crates/chart` with a ceiling that only goes down (`F2.1`).
- [ ] **Verification:** chart-suite tests that two graph families compiled with the same figure style produce identical text sizes and stroke widths for shared roles, and an engine test that `graph.applyStyleFrom` copies every style field.

### R24.5 Shared guides, position adjustments, raster snapping & export preflight
Owner: open · Status: todo · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Remove duplicated guide and placement plumbing in `crates/chart`, normalize filled marker and arrow geometry, snap orthogonal raster strokes cleanly in `crates/render`, and account for raster export scale in preflight (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.5`).

- [ ] Retire the duplicate `survival_cat::shared::draw_legend_entries` adapter and right-gutter margin logic so every family calls `scales::render_legend_with_placement` and the single `draw_colorbar` directly, and share tick/axis-chrome drawing as well as tick values (closes `FD8`).
- [ ] Move side-by-side, stacked, and beeswarm placement (including estimation-plot `compute_beeswarm_x_offsets`) into one position-adjustment module used by every family, and route multivariate scatter/bubble point labels (`multivariate.rs`) through `scales::label_layout::place_repelled_labels` with an overlap test (`F3.7`) (closes `FD9`).
- [ ] Snap straight horizontal and vertical strokes to whole device pixels in raster exports (PNG, TIFF, JPEG) and `curvebook-render` (`F2.10`), coordinating fill edges on filled-and-stroked bars/boxes, with raster tests for an integer width (`1 pt` at `72 dpi`) and a fractional width (`1 pt` at `300 dpi`, drawn `4 px`) that each cover whole pixels with no partially covered edge pixels, and a diagonal line that stays anti-aliased (closes `FD10`).
- [ ] Include the raster export scale (`min(scale_x, scale_y)` from `width_px`, `height_px`, and `dpi` for PNG, TIFF, and JPEG) in `preflight_check_scene` (`F2.3`), with a test that a `360 pt` scene exported `750 px` wide at `300 dpi` reports an `8.5 pt` label as `4.25 pt` and a non-uniform vertical squash is also caught (closes `FD12`).
- [ ] Scale filled polygon shapes in `build_marker_path` (`crates/chart/src/markers.rs`) to match the circle's visual area (`πr²`, preserving inscribed sizing under the `F2.11` legacy profile), remove `MarkerShape::Star` from multivariate `GROUP_SHAPES`, and add a chart test verifying equal-area marker bounds (closes `FD20`).
- [ ] Arrows (`F2.12`): add the `arrow` and `leader` roles, draw annotation and PCA arrows through one shared routine with heads sized from stem width (`5.5 × 4.5` stem widths) and the stem stopped at the head base, add an optional width to `GraphAnnotation::LineOrArrow` (absent in saved files keeps `1.25 pt`, `F2.11`), and add the chart test (closes `FD21`).

### R24.6 Axis link groups, bubble mapping, excluded points & bracket provenance
Owner: open · Status: todo · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Implement the honest-default and integrity rules that touch data mapping, linked axes, grid edge labelling, cross-panel visual vocabulary, panel reading order, exclusions, line gaps, colour-map lightness, and custom bracket labels (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.6`). Can be landed in two PRs: **`R24.6a`** (data/series honesty: `FD5`, `FD13`, `FD14`, `FD17`, `FD18`) and **`R24.6b`** (multi-panel layouts: `FD6`, `FD15`, `FD16`, `FD23`).

- [ ] Implement the `F5.1` bubble mapping (positive, negative, zero, missing or excluded, minimum size) and its bubble size guide as one shared function used by marks and the guide, with a chart test for each case (closes `FD5`).
- [ ] Add axis link groups per `F5.3` (matching transform and breaks, group-wide manual limits, opt-out, recompute on data change, and post-join edit/delete/duplicate lifecycle), on by default for graphs created with `one_per_data_set`, with tests that a new observation in one panel extends every member and that mismatched axes are refused (closes `FD6`).
- [ ] Label layout grids once per `F6.6`: drop repeated axis titles and tick labels from inner panels on linked axes, add one axis title per row or column of panels, add user-set row and column labels, keep plot areas unchanged, allow a per-panel opt-out, and keep saved pages as they are (`F2.11`), with layout tests (closes `FD23`; needs the axis link groups above).
- [ ] Add layout-level `label → (colour, marker)` resolution per `F6.4` at layout compilation time (trimmed case-sensitive label match, explicit per-series overrides win, non-mutating across layouts) with tests for column-order invariance, overrides, renames, and multi-layout isolation (closes `FD15`; prerequisite for shared layout legends in `R24.2`).
- [ ] Assign automatic layout panel letters in reading order per `F6.5` (row-banded top-to-bottom, left-to-right, preserving `badge_override` and legacy stored order under `F2.11`) with layout tests for dragged panel reordering, sub-point vertical offsets, and manual overrides (closes `FD16`).
- [ ] Draw excluded points as distinct marks that stay out of summaries, error bars, and fits (`F4.3`), audit every graph family for how it treats exclusions, and test it (closes `FD13`).
- [ ] Break XY summary-mean connecting lines at missing, excluded, and hidden rows (`F4.9`, walking `active_x_rows` and flushing runs in `collect_xy_runs_and_hidden_warnings`, while keeping legacy bridging under `F2.11`), with chart tests for missing/excluded Y cells and hidden rows (closes `FD17`).
- [ ] Mark custom bracket labels (`BracketLabelMode::Custom`) as typed text in the inspector, methods report, and export preflight (`F4.6`) (closes `FD14`).
- [ ] Colour-map lightness (`F4.10`, `F4.11`): extend the palette lightness test to every sequential map step by step, add a mirrored-lightness test for diverging maps, and label PuOr as unbalanced and Berlin as dark-centre in the inspector picker (closes `FD18`).

### R24.7 Direct series labels & advisory warnings
Owner: open · Status: todo · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Add direct line-end series labelling and dismissible advisory design warnings (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.7`).

- [ ] Add direct series labels at line ends for graphs with two to four line or curve series: nudge colliding labels apart vertically before falling back to the legend, and keep placed direct labels movable on the canvas (closes `FD7`).
- [ ] Add the advisory `ChartWarning` checks (more than `8` colour-coded categories or exceeding the active palette's distinct colour count, `3+` simultaneous non-positional encodings, overplotting, alphabetical ordering, angle encodings, one-sided diverging colour maps, box plots with `n < 5`, and bar charts on log or broken value axes; Krzywinski & Altman, 2014), shown apart from error warnings and dismissible per graph (closes `FD11`).

### Flow cytometry standard files (nice to have at some point)

Read the two open ISAC standards — the FCS data file (3.1 and 3.2) and the Gating-ML 2.0 gating file — and turn a folder of gated samples into an ordinary CurveBook table: one row per sample, with population counts, percentages, and channel statistics next to sample and well metadata. Existing analyses, `.cbplate` layouts, and `R17.12` reshaping take over from there. Single events never become table rows: one file can approach `MAX_SHEET_CELLS` on its own, so FCS files stay outside the project and are referenced by path and fingerprint.

Out of scope: drawing or editing gates, automatic compensation from single-stain controls, clustering, event-level dot or density plots, writing FCS or Gating-ML, and proprietary analysis-workspace files. Read the published specifications only; never read or adapt copyleft cytometry packages ([`licences.md`](licences.md), [`clean-room.md`](clean-room.md)), and keep third-party product names out of code and copy. Real-instrument FCS files (for example from FlowRepository) belong in a gitignored local corpus after a per-dataset licence check; committed fixtures are synthetic or redistributable.

### R17.13 Read FCS 3.1 and 3.2 flow cytometry files
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: none · Gate: nice to have (unscheduled) · Est. note: 30–45 h

Specifications: Spidlen et al., *Cytometry A* 2010;77(1):97–100 (FCS 3.1) and *Cytometry A* 2021;99(1):100–102 (FCS 3.2, `doi:10.1002/cyto.a.24225`). FCS 3.2 adds per-parameter data types that older readers cannot handle.

- [ ] **Bytes to typed data in `crates/format`.** Parse HEADER, primary and supplemental TEXT (first-byte delimiter, doubled-delimiter escapes), `$BEGINDATA`/`$ENDDATA` when header offsets are zero, and multiple data sets via `$NEXTDATA`. Decode `$DATATYPE` `I`/`F`/`D` in both `$BYTEORD` orders, `$PnB` widths, `$PnR` integer masking, `$PnE`/`$PnG` amplification, and 3.2 `$PnDATATYPE`. Accept FCS 2.0 and 3.0 files that still appear in the wild; refuse unknown versions with a typed error.
- [ ] **Metadata.** Expose channel names and stains (`$PnN`/`$PnS`, 3.2 `$PnTYPE`/`$PnANALYTE`), event count, acquisition date, `$PLATEID`/`$WELLID`, and the spillover matrix (`$SPILLOVER` plus older keyword spellings, recorded as such).
- [ ] **Hostile input.** Bounds-check every offset, require `$TOT` × `$PAR` × bytes to match the data segment, cap memory, and decode in chunks rather than reading multi-GB files whole. Add `proptest!` cases for truncated, overlapping, and inconsistent segments.

### R17.14 Compensation and cytometry display transforms
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) · Gate: nice to have (unscheduled) · Est. note: 25–40 h

- [ ] **Compensation (`D1`).** Apply a spillover matrix through the existing `crates/math/src/linalg` solvers; report singular or ill-conditioned matrices as typed errors. Keep negative compensated values.
- [ ] **Transforms (`D1`, `crates/transform`).** Linear, log, arcsinh, logicle (Parks, Roederer & Moore, *Cytometry A* 2006;69(6):541–551; Moore & Parks, *Cytometry A* 2012;81(4):273–277), hyperlog (Bagwell, *Cytometry A* 2005;64(1):34–42), and channel ratios, each with an inverse where the standard defines one. Cover zero, negative, saturated, `NaN`, and `±Inf` events.
- [ ] **Oracles.** Validate against the ISAC Gating-ML 2.0 compliance data and the logicle reference values; optionally cross-check against a permissively licensed implementation. Document tolerances.

### R17.15 Read Gating-ML 2.0 gates and assign events to populations
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) · Gate: nice to have (unscheduled) · Est. note: 35–50 h

Specification: Spidlen, Moore & ISAC Data Standards Task Force, *Cytometry A* 2015;87(7):683–687 (`doi:10.1002/cyto.a.22690`).

- [ ] **Parse with the existing `quick-xml`.** Rectangle (including one-sided ranges), polygon, ellipsoid, quadrant, and Boolean gates; parent hierarchy; per-dimension compensation (file matrix, embedded matrix, or none) and transformation references; ratio dimensions. Reject unknown elements and cyclic or dangling parents with typed errors.
- [ ] **Evaluate membership exactly as specified,** including boundary inclusion, and pass the ISAC compliance suite's expected per-event results.
- [ ] **Persist the gating file** as a small versioned source record with a fingerprint (forward migration and regenerated schemas). Test early against Gating-ML exported by common analysis tools, which may write only a subset of gate types.

### R17.16 Population statistics tables from FCS files and a gating file
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations); builds on `R17.12` and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) well-ID matching · Gate: nice to have (unscheduled) · Est. note: 40–60 h

- [ ] **One engine command** (named per [`command-ids.md`](command-ids.md)) that takes FCS files, a gating file, and chosen statistics, and writes a table with one row per sample: count, % of parent, % of total, mean, median, geometric mean, CV/rCV, and percentiles of a chosen channel (quantile definitions from `crates/stats`), plus sample, well, plate, and date columns from FCS keywords.
- [ ] **Run file by file** on a background worker with progress and cancel; record source fingerprints, FCS versions, and the compensation used; warn when a source file has changed since import.
- [ ] **Join wells to a `.cbplate` layout** through the `R17.8` well-ID matching, so concentration, treatment, and replicate arrive without parsing sample names.
- [ ] **Desktop dialog:** pick the folder and gating file, preview the gate tree and per-sample event counts, choose statistics. Prove it with a headless test and a five-stage `WorkflowRun` desktop test.

---

## Parked

Items explicitly deferred, parked, or unlikely:

- <a id="r11-usable-browser-app"></a>**Browser delivery and parity (`R11`):** unscheduled; the `apps/curvebook-web` placeholder and `wasm32` shims were retired while browser delivery remains parked.
- **Virtual workspace folder & unpacked `.curvebook.d/` QoL (`R9.10`–`R9.11`):** existing `VirtualWorkspaceFolder`, `.curvebook.d/` I/O, and named checkpoints remain supported; further QoL work is deferred.
- **Layout placeholder frame on graph delete (`R10.32` Slice 2b):** replacing hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame is deferred.
- **Niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users; all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute.
- **Unscheduled desktop usability tweaks:** changing statistical defaults (`D1`-reviewed), remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed (`R26.10`).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during `R26.1`; NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars (`R29.12` is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from `R10.33`):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from `R8.9`):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling, and external corpus mining:** deferred post-`1.0`.
