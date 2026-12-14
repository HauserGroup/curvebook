# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items are removed from this file and preserved in git history.

**Baseline (`2026-12-11`):** `v0.1.0-alpha.1` (2026-11-17) and Beta releases `v0.1.0-beta.1`–`v0.1.0-beta.4` (latest `33e69624`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)) are shipped across GitHub Releases (with Developer ID macOS DMG, Certum Cloud Authenticode-signed Windows `x64`/`arm64` MSIs (`R8.11`), and FUSE-free Linux `.tar.gz` archives), the Homebrew tap (`R14.4`), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `R8.9`), the official MCP Registry (`R14.5`), and `curvebook.org`. All **Beta** gates are complete (`egui 0.38` desktop shell with `65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`, schema `v12`, `15` live-recompute `.prism` designs, bundled Liberation Sans 2.1.5 export font with subsetted Unicode Type0 PDF fonts and cross-OS export parity (`R32.1`–`R32.4`), shared `FigureStyle` / 4-group Apply Graph Style, modern statistics & publication graphics incl. pure-Rust `.pptx`/`.docx` export, `R0.28` CI hygiene, `R24.8` nested-table graph honesty, headless `R26.13`–`R26.16`, and `R28`–`R31.8` verification, declutter, and shell polish); see [`STATUS.md`](STATUS.md) and git history for completed items.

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
| **1.0 desktop QA** | [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa) | Windows/Linux desktops for `R10.24` | **1.0 gate** |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | `R17.7`, `R17.9`, `R17.12`, `R10.33` done | Post-Beta (non-blocking) |
| **Post-Beta polish & analysis UX** | [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R31.9`](#r319-contextual-text-toolbar-scientific-text-formatting--toolbarspec-sync), [`R31.10`](#r3110-hover-tooltips-for-grayed-out-items-modal-section-titles--parameter-options), [`R26.12`](#r2612-one-click-sensitivity-comparison-does-the-conclusion-hold) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook) | Post-Beta (non-blocking) |
| **R26.13–R26.16 desktop GUI wiring** | [`R26.19`](#r2619-desktop-gui-controls-and-companion-graph-for-r2613r2616) (**unwired in desktop GUI — must wire before user-facing release**) | Headless `R26.13`–`R26.16` (done) | Post-Beta (non-blocking) |
| **Statistical Philosophy implementation** | [`R33.1`](#r331-report-non-rejecting-assumption-checks-as-information-everywhere)–[`R33.8`](#r338-result-note-quietness-pass) (Wave 1) → [`R33.9`](#r339-guard-saved-results-before-defaults-change)–[`R33.14`](#r3314-rounding-that-follows-each-estimates-uncertainty) (Wave 2) → [`R33.15`](#r3315-optional-study-fields-unit-estimand-and-intent)–[`R33.19`](#r3319-stated-nulls-assumptions-and-reasons-for-defaults) (Wave 3) | `R33.9` before any default change; [scope](statistical-philosophy-scope.md) | Post-Beta (non-blocking) |
| **Curve comparison & independent-run pooling** | [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves) | Builds on `crates/fit` global fitting | Post-Beta (non-blocking) |
| **GPCR pharmacology** | [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | Builds on `crates/fit` operational models; pairs with `R26.17` | Post-Beta (non-blocking) |
| **MCP & headless automation** | [`R7.5`](#r75-mcp-20-2026-07-28-protocol-readiness) | `R7.3` (done) | Post-Beta (non-blocking) |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Figure style consistency** | [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) → [`R24.5`](#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) · [`R24.6`](#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) · [`R24.7`](#r247-direct-series-labels--advisory-warnings) ([`figure-design.md` §10](figure-design.md#10-known-deviations); heatmap `FD19` & `FD22` in [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)) | `R24.4` first | Post-Beta (non-blocking) |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.4`) are complete; Microsoft Store (`R8.9`), Windows Authenticode signing (`R8.11`), and MCP Registry / Claude Desktop `.mcpb` setup (`R14.5`) are live. **1.0** requires cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)) and a representative macOS manual walkthrough ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)).

---

## 1.0 release gate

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

## Statistical Philosophy implementation (R33)

Brings the shipped product in line with the adopted [statistical specification](statistical-philosophy.md); [`statistical-philosophy-scope.md`](statistical-philosophy-scope.md) says what users get from each wave. Items run in wave order: Wave 1 (`R33.1`–`R33.8`) changes no persisted fields; Wave 2 (`R33.9`–`R33.14`) starts with the `R33.9` guard, and its first item that persists a new field or enum variant bumps the document schema to v13 (later items in the same release extend that migration); Wave 3 (`R33.15`–`R33.19`) follows. Curve-fitting work stays under [Parked](#parked). Every item that changes calculations adds `D1` oracle cases; every item that changes the GUI adds a five-stage `WorkflowRun` test plus `ui_screenshot` and `ui_inspect` ([`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes)); new user-facing strings go through `crates/ui-egui/locales/catalog.tsv`.

### R33.1 Report non-rejecting assumption checks as information everywhere
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Finishes `SPD3` for statistical analyses (`SP7.3`); the curve-fitting part is parked with curve fitting.

- [ ] **Retire `Pass` on new results:** stop emitting `ChecklistStatus::Pass` in favour of `Info` on all newly calculated results (retain `Pass` only for deserializing reopened legacy projects), and document the rule on `ChecklistStatus` (`crates/doc/src/result/mod.rs`; decision 17).
- [ ] **Remaining producers:** one-sample *t* and one-sample ratio *t* normality (`crates/stats/src/two_group/sheet.rs`), Passing–Bablok agreement with *Y* = *X* (`crates/stats/src/regression.rs`), and all remaining `Pass` producers across statistical analyses.
- [ ] **Badge and counts:** `trailing_studio/results_interpret.rs`, `dialogs_canvas/workspace_dialogs.rs`, `dialogs_canvas/results_hooks.rs`, and the `[PASS]` marker in `crates/engine/src/methods_report/results.rs`. Reopened results keep their saved checklists.

### R33.2 Intervals for effect sizes presented for inference
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD7` (`SP1.1`, `SP1.3`, `SP1.4`).

- [ ] **Audit:** decide which effect sizes are presented for inference and which are descriptive supplements, and document the population quantity and interval method for each before implementing.
- [ ] **Parametric:** intervals for paired Cohen's *d*<sub>z</sub> (`crates/stats/src/two_group/parametric.rs`) and one-way ω² (`crates/stats/src/anova/effect_sizes.rs`), with pinned-R oracles in the statistics `core_suite`.
- [ ] **Rank-based:** intervals for Cliff's delta and rank-biserial *r* (`two_group/nonparametric.rs`) with an independent oracle, or label them descriptive.
- [ ] **Labels:** every standardised effect names its standardiser; contrast results show the estimate and its interval.

### R33.3 Explain letter displays and relabel planned power
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD6` (`SP7.4`) and `SPD8` (`SP11.1`).

- [ ] **Letter displays:** a generated caption and methods-report sentence stating that means sharing a letter are not significantly different, naming the test and α (`crates/chart/src/column_grouped/brackets_cld.rs`, `crates/engine/src/methods_report/`); the same in `docs/reference/glossary.md`.
- [ ] **Power label:** replace "Achieved power" with "Power at *n* = …" (or *n*<sub>1</sub>/*n*<sub>2</sub>, *N*) in `crates/stats/src/power.rs`, `egui_shell/power_studio.rs`, and `power_wizard.rs`, moving the hard-coded labels into the locale catalog, with a planning-only note.

### R33.4 Uncheckable assumptions and the small-sample note
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD2` (`SP8.3`) and the small-sample half of `SP7.5`.

- [ ] **Uncheckable assumptions:** a block in the Assumptions tab and methods report listing independence of experimental units, sampling, replicate level, and for survival the follow-up extent, built as checklist items by the sheet builders (precedent: the pre-summarized input note in `two_group/sheet.rs`).
- [ ] **Shared *n* ≤ 5 note:** one helper replacing the scattered small-sample strings, shown in the details drawer only (`SP10.1`).

### R33.5 Note when an exact test cannot reach significance
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

The unreachable-α half of `SP7.5`.

- [ ] **Smallest attainable *P*:** compute it for exact rank and permutation tests at the observed sample sizes (after any multiplicity correction), and add a factual note when it exceeds α. `D1` oracle against exact null distributions from R.

### R33.6 Report fixed parameters separately from bounds
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

`SP6.2`; methods-report text only, no change to fitting.

- [ ] **Two sentences:** split the "Parameter constraints and sharing rules" list in `crates/engine/src/methods_report/describe_regression.rs` into fixed parameters (constant, hooked, per-dataset constant) and bounded estimation.

### R33.7 State the unit count on nested graphs
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R24.8` (done) · Gate: post-Beta (non-blocking)

Closes `SPD18` (`SP2.3`).

- [ ] **Legend and report line:** "*n* = 4 mice; points are wells; bars show 95 % CI of unit means", generated from the nested table's unit and the graph's summary level (`crates/chart/src/column_grouped/`, `crates/engine/src/methods_report/accounting.rs`), with chart reference tests updated.

### R33.8 Result-note quietness pass
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.1`, `R33.4` · Gate: post-Beta (non-blocking)

`SP10`.

- [ ] **Audit:** each result banner and note (`center_stage/bottom_banner.rs`, `trailing_studio/results_interpret.rs`, `results_view/`) against `SP10.1`–`SP10.3` and [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12): one plain sentence, actionable, dismissed state kept, no prescription after an assumption check.
- [ ] **Re-audit** after Wave 3 lands.

### R33.9 Guard saved results before defaults change
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking) · Blocks: `R33.10`–`R33.14`

`SP4.3`, `SP8.1`. Saved files already store `TwoGroupSpec.method`, `OneWayAnovaSpec.method` and `.multiplicity`, and `ErrorBarSpec.metric` without `serde(default)`, so changing a Rust default cannot alter a saved project.

- [ ] **Reopen/rerun fixtures:** projects from each schema version reopen with identical stored methods, error bars, and results, and rerun identically on the same platform. Add these fixtures to the existing doc and format suites.
- [ ] **Headless defaults:** CLI, MCP, and batch calls that omit `method`, `multiplicity`, or error-bar parameters follow the new defaults (one source of truth with the GUI; decision 16), with release notes, regenerated [`commands.md`](commands.md), and explicit echoing of the resolved settings in output; pin this behaviour with tests.
- [ ] **Skipped-when-default fields:** confirm no field written with `skip_serializing_if` changes its default in Wave 2.
- [ ] **Resampling seeds:** confirm every bootstrap, permutation, and Monte Carlo path records the seed that ran (bootstrap and two-group permutation already do).

### R33.10 Welch-first unpaired comparisons
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD14` (`SP4.2`) and `SPD16` (`SP1.3`).

- [ ] **Add `OneWayMethod::WelchAnova`:** persisted variant (schema v13) as the single primary omnibus default; keep `BrownForsytheAndWelch` intact for saved projects and explicit opt-in (decision 14), and decide whether `LognormalWelchBf` gets a parallel `LognormalWelch` variant.
- [ ] **New analyses default to Welch** in `TwoGroupSpec::default()` and the one-way default, at every creation site (`crates/engine/src/cmd/analysis/compare_groups.rs`, `dialogs_canvas/analysis_catalog.rs`, `stat_anova_modal.rs`, the two-group dialog), plus titles, descriptor, and MCP schema.
- [ ] **Fold changes:** suggest the existing log-scale methods (ratio paired *t*, lognormal *t* and ANOVA) for positive multiplicative data, without switching on observed data.
- [ ] **"Why this default?"** text with a reviewer-ready sentence (`SP10.4`).

### R33.11 Family-wise follow-up defaults and interval labels
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9`, `R33.10` · Gate: post-Beta (non-blocking)

Closes `SPD15` (`SP8.4`) and `SPD17` (`SP8.6`).

- [ ] **Defaults by question:** Games–Howell for all pairs and Holm-adjusted Welch tests against a control; Tukey–Kramer and Dunnett when equal variances are chosen; screening and *P*-value stacks keep FDR (`crates/doc/src/analysis/multiplicity.rs`, `crates/stats/src/anova/posthoc.rs`).
- [ ] **Labels:** marginal vs. simultaneous intervals, family size, correction and error rate, adjusted flag, *q* values, and the expected number of false positives for unadjusted families.

### R33.12 Points with 95 % CI as the default group graph
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD13` (`SP2.2`).

- [ ] **Default:** `ErrorBarMetric::ConfidenceInterval95` over points for new group graphs (`ErrorBarSpec::default()`, `crates/doc/src/graph.rs`); points with a mean or median mark and no bar at *n* ≤ 3 in the default view (`crates/chart/src/column_grouped/`).
- [ ] **Docs and tests:** update [`figure-design.md`](figure-design.md) `F4.1` and chart reference tests; graph presets and examples that rely on SD bars keep them explicitly.

### R33.13 User-set equivalence bounds and survival horizons
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD9` (`SP3.5`); `SP1.7`, `SP3.2`.

- [ ] **Equivalence:** no ±0.5 prefill in the two-group dialog; optional `reason` on `EquivalenceSpec` (schema v13) carried into the result and methods report.
- [ ] **RMST:** new RMST analyses require a horizon; saved analyses keep their data-derived horizon, already labelled in results by `tau_is_default`.
- [ ] **Survival summaries:** median survival with its CI beside the hazard ratio.

### R33.14 Rounding that follows each estimate's uncertainty
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD1` (`SP1.6`).

- [ ] **Spec first:** rewrite [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10` with the adaptive *P* schedule.
- [ ] **Display rounding:** two significant digits on the SE, CI matching the estimate's decimals, three significant digits when no SE exists, applied in result and report formatters; storage, copy, and export keep full precision.

### R33.15 Optional study fields: unit, estimand, and intent
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD11` (`SP8.1`, `SP8.5`).

- [ ] **Fields:** `experimental_unit`, `target_estimand`, and `study_intent` (pre-specified / exploratory, unset by default) on `AnalysisSpec` (schema v13), editable in analysis setup and never required (`SP10.4`).
- [ ] **Report:** the methods report states what counted toward *n* even when the labels are blank, marks blank labels as unspecified, and keeps post-selection labels regardless of declared intent.

### R33.16 Pre-specified ROC cutpoint
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD12` (`SP3.2`).

- [ ] **Cutpoint:** optional user-entered cutpoint on `RocSpec` (schema v13) with its sensitivity and specificity (`crates/stats/src/roc.rs`).
- [ ] **Labels:** the Youden-optimal cutoff labelled exploratory, with an optimism note when `min(n_cases, n_controls) <= 50`.

### R33.17 Exclusion reasons and normalisation records
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

`SP5.1`–`SP5.3`, `SPA18`.

- [ ] **Reasons:** confirm how exclusion justifications are stored today, then list reasons per group in the methods report (`crates/engine/src/methods_report/accounting.rs`).
- [ ] **Normalisation:** record what was divided by what, and add one quiet note on one-sample tests of control-normalised data.

### R33.18 Run-blocked comparisons and mixed-fit flags
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none; coordinate with `R26.17` · Gate: post-Beta (non-blocking)

`SP3.6`, `SP3.7`.

- [ ] **Run-blocked summary:** one value per run and condition, the contrast estimated within runs, individual run contrasts beside the pooled estimate.
- [ ] **Mixed-fit flags:** singular or boundary fits flagged on every REML path (one-way, nested, factorial, repeated-measures two-way), without simplifying the model.

### R33.19 Stated nulls, assumptions, and reasons for defaults
Owner: open · Status: todo · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.4`, `R33.10` · Gate: post-Beta (non-blocking)

`SP8.3`, `SP4.1`, `SP10.4`.

- [ ] **Per test:** the null hypothesis and supporting assumptions in the details drawer and methods report, sourced from [`reference/analyses.md`](reference/analyses.md); Wilcoxon signed-rank's symmetry assumption on its Hodges–Lehmann interval.
- [ ] **Defaults:** a documented reason for every statistical default, surfaced through "Why this default?".

---

## Post-Beta & deferred backlog

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: `R17.7` (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review
Owner: open · Status: todo (demoted from **1.0** gate to ongoing community review on 2026-12-02) · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Gate: none (ongoing)

**Scope note:** Shipped non-English locales carry honest `[Draft]` markers in the UI picker until reviewed by native speakers; they do not block `1.0`. Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) stays unlikely and unscheduled behind `"en"` fallback in `normalize_beta_gui_locale`.

- [ ] Review remaining shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`; `es` signed off 2026-12-02 in PR #147, `da` signed off 2026-12-02) incrementally with native speakers, apply terminology/scientific-register fixes, remove `[Draft]` markers as each locale is signed off, and update [`docs/localization.md`](localization.md) and [`docs/STATUS.md`](STATUS.md).

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in `R30.4` (`apps/curvebook/src/mac_menu.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.37` expose no safe delegate hook.

- [ ] Bind native macOS `application:openFile:` / `openURLs:` events to the existing `R30.4` intake queue once upstream `winit` / `eframe` exposes a safe hook, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R31.9 Contextual `Text` toolbar, scientific text formatting & toolbar/spec sync
Owner: open · Status: todo · Was: desktop shell sanity check 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Keep the Graph/Layout toolbar uncluttered when no text object is selected, unlock scientific text-formatting controls (`x²`, `x₂`, Greek/scientific symbols) without adding idle width, restore clear `Import` / `Export` group labels on data tables, and sync the tracked layout spec with the current shell.

- [ ] **Contextual `Text` group collapse (`crates/ui-egui`):** When no text annotation or editable title is selected on a `GraphSheet` or `LayoutSheet`, collapse the `Text` toolbar group into a single compact `Text ▾` button (~44 pt) instead of six grayed-out buttons; expand automatically to the full formatting group whenever a text object is selected or edited. Preserve deterministic narrow-viewport overflow and zero `Role::ScrollBar` / chrome overlaps down to `640 × 420 pt`.
- [ ] **Superscript, subscript & scientific symbol picker (`crates/doc`, `crates/engine`, `crates/render`, `crates/ui-egui`):** Add headless-backed superscript (`x²`) and subscript (`x₂`) formatting controls to the expanded `Text` group (updating `UI_COMMANDS` and regenerating `crates/mcp/src/ui_catalog.rs` and `docs/commands.md`) and a compact Greek/scientific symbol popover (`μ`, `α`, `β`, `γ`, `Δ`, `±`, `°`, `≤`, `≥`, `×`, `χ`, `²`, `³`) in the `Write` group for inserting into active labels/annotations, verified in both on-screen and exported SVG/PDF text output.
- [ ] **Split `Transfer` back into `Import` and `Export` (`crates/ui-egui`):** Replace the hardcoded English `"Transfer"` toolbar group on structured and multiple-variable `DataSheet`s with separate localized `Import` and `Export` captioned groups (`menu.file.import`, `menu.file.export`, matching §15.1a and `gui-layout-spec.md`). Keep `Print` inside the 2×2 `Export` block on `GraphSheet`/`LayoutSheet`, and keep `Home` + `Pane`.
- [ ] **Expanded `Family` pane by default (`crates/ui-egui`):** Default `family_open = true` on new/loaded projects so the connected lineage (`Data → Analysis → Graph → Layout`) is visible at the bottom of the leading dock without requiring discovery, while respecting user collapse state and narrow-height floors (`>= 420 pt`).
- [ ] **`Arrange` group on `GraphSheet` (`crates/doc`, `crates/engine`, `crates/ui-egui`):** Add headless-backed annotation alignment and stacking-order commands (`Bring to Front`, `Bring Forward`, `Send Backward`, `Send to Back`, and horizontal/vertical alignment for graph text boxes, shapes, and callouts) and surface the `Arrange` toolbar group on `GraphSheet` (updating `UI_COMMANDS`, `docs/commands.md`, and `crates/mcp/src/ui_catalog.rs`).
- [ ] **Sync tracked specs & reference screenshots:** Update `docs/implementation/gui-layout-spec.md` (§3.1, §3.2, §4.2, §7) to reflect the current `Edit`/`Change` menu placement, `Export`+`Print` grouping, contextual `Text` group, Graph `Arrange`, expanded `Family` default, and simplified `#324` status footer; refresh `docs/images/reference-workspace-*.png` via `cargo xtask screenshots` and verify with `cargo xtask ci quick` and `ui_inspect` / `ui_screenshot`.

### R31.10 Hover tooltips for grayed-out items, modal section titles & parameter options
Owner: open · Status: in progress — claimed: agent, 2026-12-13, branch feature/R31.10-modal-disabled-tooltips · Was: desktop dialog discoverability scoping 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Make grayed-out/disabled controls reliably explain why they are unavailable (`I4.7`) and surface concise English-first domain hover tooltips (`U12`) on modal section headings and statistical/fitting/transform/power parameter options (Pass 1 & Pass 2; Pass 3 graph/export/import/inspector modals and `i18n` localization follow-ups remain open).

- [x] **Disabled-hover fix & `FormCtx` primitives (`crates/ui-egui`):** Fix disabled-widget hover detection in `ui_kit/tooltips.rs` (`TooltipMode::ModalAlwaysOpen` and open `Order::Foreground` popups where `resp.hovered()` is `false` for `ui.add_enabled(false, ...)` controls), eliminate shortcut-only echo on enabled menu items, and add `section_title_with_tooltip`, `modal_radio_with_tooltip`, `modal_checkbox_with_tooltip`, and `modal_disclosure_with_tooltip` in `FormCtx`.
- [x] **Pass 1 — Disabled menu/submenu reasons & `Analyze Data` modal:** Add missing `disabled_reason` tooltips on disabled submenu triggers and `Split Comparison` variants in `menu_parity.rs`; wire `ANALYSIS_CATALOG.summary` onto every analysis radio and add section-title + `All Data Sets` tooltips (`Columns to analyze`, category headings, etc.) in `analyze_picker.rs`.
- [x] **Pass 2 — Stats, Fit, Transform & Power parameter modals:** Add concise domain hover tooltips to section titles, disclosures, and non-obvious parameter options across `stat_anova_modal.rs`, `stats_modals/*`, `fit_modal/*`, `transform_modals/*`, and `power_studio.rs`, ensuring disabled controls always expose actionable `disabled_reason` tooltips.
- [x] **Verification & spec sync:** Document domain-help tooltips on modal section headers and parameter options in `docs/design-language.md` §7, add unit tests for disabled-hover tooltips and `FormCtx` helpers, and verify with `cargo test`, `gui_sanity_sweeps`, `clippy -D warnings`, and `cargo xtask status`.
- [ ] **Follow-up (Pass 3 — deferred):** Graph/Export/Import/App/Inspector modal section & parameter tooltips (`graph_modals/*`, `app_modals/*`, `import_wizard/*`, `trailing_studio/*`) and `i18n` localization keys in `catalog.tsv`.

### R26.12 One-click sensitivity comparison ("Does the conclusion hold?")
Owner: open · Status: todo · Was: post-Beta feature review 2026-12-07 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1.5–2.5 weeks (ephemeral view) / 3+ weeks (persisted sheet)

A compact side-by-side sensitivity comparison for an existing analysis that answers common peer-review and lab-meeting scrutiny without manually duplicating sheets. Reuses 100% of existing `D1`-verified statistical and fitting engines with explicit, narrow perturbation pairs.

- [ ] **Explicit perturbation pairs & estimand labelling:** Support narrow, well-defined sensitivity pairs over an existing analysis: (1) with vs. without excluded points (same estimand), (2) parametric vs. nonparametric (e.g. Welch *t* ↔ Mann–Whitney — explicitly labelled as comparing *different* target estimands: mean difference vs. rank-based shift / stochastic dominance), and (3) unweighted OLS vs. $1/Y^2$ weighting vs. robust Cauchy fit (same model parameters under different error models). State clearly in the view whether each branch holds the target estimand fixed or asks a different question.
- [ ] **Ephemeral view first:** Ship as a read-only on-demand comparison command and desktop sheet/panel first (`1.5–2.5` weeks) rather than a persisted `ResultSheet` (`3+` weeks, which would require schema migration, DAG live-recompute wiring, and `R28.17` coherence coverage); revisit persistence only if users ask to save sensitivity tables inside `.curvebook` files.
- [ ] **Apples-to-apples headline extraction:** Define a typed summary schema that aligns comparable headline metrics (effect estimate/center, CI, *p*-value/decision, fit parameters/AICc) across heterogeneous result sheets without conflating incompatible statistics.
- [ ] **Partial-failure resilience:** Handle branches that fail to converge, hit singular matrices, or collapse to zero variance when un-excluding points cleanly—displaying the intact baseline alongside a typed failure reason on the failing branch.
- [ ] **Verification:** Add headless engine comparison tests (including partial-failure and zero-variance cases) and a desktop GUI test exercising the one-click entry point from an existing result sheet.

### R26.19 Desktop GUI controls and companion graph for R26.13–R26.16
Owner: open · Status: todo · Was: split from headless `R26.13`–`R26.16` landing 2026-12-11 · Depends on: `R26.13`–`R26.16` (headless done) · Gate: post-Beta (non-blocking)

**Reminder:** `R26.13`–`R26.16` are implemented headlessly (CLI, MCP, engine, schemas, methods report) but currently have **only compile-keeping match arms** in `crates/ui-egui` and are **not reachable from desktop GUI dialogs**. Wire all desktop GUI controls, live readouts, companion graph, localization, and five-stage `WorkflowRun` verification before advertising them as desktop features.

- [ ] **`R26.13` (Trimmed means & Yuen's test):** Descriptive Stats trimmed-mean checkbox + trimming % input; Two-Group Yuen & Paired Yuen radios + trimming % + paired estimand selector (`WithinPairDifferences` / `MarginalTrimmedMeans`); One-Way ANOVA Trimmed Means segment + trimming %; Analyze catalog keywords.
- [ ] **`R26.14` (Robust spread, Harrell–Davis quantiles & shift function):** Descriptive Stats robust-spread checkbox (MAD, *S*<sub>n</sub>, *Q*<sub>n</sub> labelled as data spread, not precision); Harrell–Davis quantile radio; Two-Group Shift Function radio.
- [ ] **`R26.15` (Design analysis / retrodesign):** `PowerWizard` "assumed true effect (from outside this study)" single-value/range input + source label, live Type S / exaggeration readouts, and companion graph (Type S & exaggeration vs. power/sample size, reference line at 1, planned-design marker).
- [ ] **`R26.16` (Direct curve parameter contrasts):** `fit_modal/compare.rs` pairwise family selector (vs. control / all pairs), control picker, and Holm / unadjusted / BH-FDR toggle.
- [ ] **Shared wiring & verification:** `modal_predicates.rs` rules, `locales/catalog.tsv` (`cargo xtask i18n-report`), `ui_commands.rs` / `ui_catalog.rs` regeneration (`cargo xtask ui-commands`), and five-stage `WorkflowRun` GUI tests.
- [ ] **Optional oracle follow-up (if third-party R/Python packages are ever allowed):** add independent external-package cross-checks for `R26.13` paired Yuen / trimmed one-way ANOVA / studentized bootstrap-*t* (currently verified via 50-digit `mpmath` + Wilcox 2017 formulas) and `R26.14` shift-function simultaneous bootstrap bands / Harrell–Davis BCa CIs / live *S*<sub>n</sub>/*Q*<sub>n</sub> package check (currently verified via published Rousseeuw & Croux 1993 values + SciPy point deciles). (`R26.15` and `R26.16` already have complete independent external oracles via SciPy and base R 4.6.1.)

### R26.17 Two-stage comparison of independent-experiment curves
Owner: open · Status: todo · Was: statistical-philosophy curve-comparison review 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Support the standard bench workflow of running *n* = 3–4 independent dose–response experiments per condition without pooling raw points across experiments (pseudoreplication, `SPA6`; Lazic et al., 2018) and without requiring a full nonlinear mixed-effects (NLME) engine.

- [ ] **Per-experiment parameter extraction:** Provide a clean headless engine command and UI action to fit one curve per independent experiment and extract a chosen parameter (e.g. `LogEC50`, `Emax`, `HillSlope`) into a linked Column or Paired/Blocked summary comparison where each independent experiment is *n* = 1 unit (`SP3.1`, `SP6.1`).
- [ ] **Reporting & log-scale back-transformation:** For log-scale potency parameters (`LogEC50` / `LogIC50` / `LogKd`), compare on the log scale and report geometric means and fold-change ratios with back-transformed asymmetric CIs (`SP6.1`; Christopoulos, 1998).
- [ ] **Run screening:** Show one row per run and condition with the tested concentrations, parameter estimate and CI where available, and fit status. For potency, show the estimate and interval against the tested concentration range so extrapolation is visible. Keep every run visible, including failed, `Ambiguous`, or excluded fits (`SP6.3`, `SPA24`). [Jiang & Kopp-Schneider, 2015, Fig. 6](statistical-philosophy-sources.md#jiang-and-kopp-schneider-2015-averaging-ec50-across-experiments)
- [ ] **Pooling decisions:** Let the scientist choose which runs or matched run pairs contribute and select a supported pooling method. Fit flags and run counts inform that choice. If a selected run lacks an estimate required by the chosen method, show that the pooled result is unavailable for that selection. Report the pooling method, contributing independent *n*, and included and excluded runs with any recorded reasons. Keep the small-*n* Details note at *n* ≤ 5 (`SP5.1`, `SP5.2`, `SP7.5`).
- [ ] **Verification & wiring:** Add headless engine round-trip tests for paired and unpaired independent-run curves, including an ambiguous fit. Verify in the GUI that the screening view retains flagged and excluded runs and that the pooled result and methods report reflect the scientist’s selection. Register through the [`extending.md`](extending.md) seams.

### R26.18 GPCR ligand-bias workflow (IUPHAR Review 32)
Owner: open · Status: todo · Was: pharmacology triage of Kolb et al. (2022) & Kenakin et al. (2012), 2026-12-11 · Depends on: none · Gate: post-Beta (non-blocking)

Provide an end-to-end GPCR biased-signalling workflow following the NC-IUPHAR / COST ERNEST consensus guidelines (Kolb et al., 2022, *British Journal of Pharmacology* 179(14), 3651–3674, doi:10.1111/bph.15811) and the Black–Leff transduction-coefficient framework (Kenakin, Watson, Muniz-Medina, Christopoulos & Novick, 2012, *ACS Chemical Neuroscience* 3, 193–203, doi:10.1021/cn200111m), building on CurveBook's existing Black–Leff operational models (`operational_model_agonist`, `operational_model_depletion_log` in `crates/fit/src/library/pharma.rs`) so pharmacology labs do not need external spreadsheet templates or ad-hoc full-agonist constraints. Ship as a dedicated GPCR pharmacology analysis rather than extra toggles on generic 4PL/5PL dialogs.

- [ ] **Direct transduction-coefficient parameterization & `E_m` identifiability:** Add a numerically stable `log R = log(τ / K_A)` reparameterization of the Black–Leff operational model (Kolb et al., §6.2.1b; Kenakin et al., 2012, Appendix 1 Eq. A2, p. 201) that defaults to **fixing or globally sharing system maximum `E_m`** (e.g. from a known maximal stimulant or shared full-agonist plateau) and flags free-`E_m` fits as nearly unidentifiable/skewed (Kenakin et al., 2012, p. 201), eliminating full-agonist non-identifiability (no arbitrary `K_A = 100 × EC50` workaround) and yielding direct profile-likelihood CIs on `log(τ / K_A)` (`SP6.1`, `SP6.8`).
- [ ] **Error-propagated bias-factor table & multi-run pooling:** Compute both the minimal model `ΔΔlog(Emax / EC50)` (Kolb et al., §6.2.1a; Ehlert, 2008) and the receptor-density-invariant operational-model `ΔΔlog(τ / K_A)` (Kolb et al., §6.2.1b; Kenakin et al., 2012, Figs. 2–3), plus the back-transformed bias factor `10^(ΔΔlog)` with propagated 95 % CIs relative to a user-chosen reference ligand (supporting an optional separate `Emax` reference ligand, Kolb et al., §3.1.2d). When pooling `log(τ / K_A)` across replicate plates/runs (Kenakin et al., 2012, Appendix 2 Eq. A3–A9, p. 202; pairs with `R26.17`), support plate blocking when plate effects are present (`SP3.1`, decision 13) and Welch/Satterthwaite degrees of freedom when variances differ (`SP4`). Automatically flag Hill slopes departing from 1 on `ΔΔlog(Emax / EC50)` (§6.2.1a) and flag low-efficacy / `Ambiguous` weak partial agonists where high `R²` masks unstable parameter SEs (Kolb et al., §7.1, p. 3664, `SP6.3`).
- [ ] **Bias plots & CI visualisations:** Add a companion qualitative equimolar **Bias Plot** of Pathway 2 (%) vs. Pathway 1 (%) at matched concentrations for each ligand with the reference curve as visual benchmark (Kolb et al., Fig. 2, p. 3657; Kenakin et al., 2012, Fig. 8, p. 198, noting best readability within ~10–100× bias), plus a `Δlog(τ / K_A)` and `ΔΔlog(τ / K_A)` 95 % CI summary plot (Kenakin et al., 2012, Fig. 7, p. 198).
- [ ] **IUPHAR-aligned methods-report block:** Record the bias classification (`benchmark-bias`, `pathway-bias`, `physiology-bias`, `pathway-preference`, or `modality bias`; Kolb et al., §3.1 Table 1), reference ligand(s), how `E_m` was fixed or shared, and a structured summary table of `Emax`, `EC50` (`pEC50`), Hill slopes, and `log(τ / K_A)` with CIs (Kolb et al., §6.2.2, §8.1.2 Table 3).
- [ ] **Oracles (`D1`) & wiring:** Reproduce both the Kolb et al. Box 1 worked example (p. 3664: five κ-opioid ligands — Salvinorin A reference, GR 89696, ICI 199,441, RB 48, RB 64 — across G protein and Arrestin pathways, bias factors 1.0, 3.6, 3.2, 26, 72) and the Kenakin et al. (2012) Table 3 CCR5 IP1 vs. internalization example (p. 197: CCL3 reference, CCL4 7.8×, CCL5 21×, CCL3L1 23.7× with 95 % CIs), plus an independent `scipy` oracle for direct `log(τ / K_A)` operational fits and error propagation; test edge cases (free vs. fixed `E_m`, weak partial agonist with flat curve, non-unit Hill slope, missing/unmatched concentrations on bias plot, `NaN`/`±Inf`); register through [`extending.md`](extending.md) seams.

### R7.5 MCP 2.0 (2026-07-28) protocol readiness
Owner: claimed: antigravity, 2026-12-11, branch feature/R7.5-mcp-2-0-readiness · Status: in-progress · Was: MCP protocol review 2026-12-08 · Depends on: `R7.3` (done) · Gate: post-Beta (non-blocking)

Prepare `curvebook-mcp` for the MCP 2.0 (`2026-07-28`) protocol revision while keeping full backwards compatibility with `2024-11-05`–`2025-11-25` stateful `initialize` clients.

- [x] **Stateless per-request `_meta` protocol versioning:** Parse and validate per-request `_meta` protocol version metadata on incoming JSON-RPC requests and return JSON-RPC error `-32022` (`UnsupportedProtocolVersionError`) when an unsupported revision is requested, while preserving legacy `initialize` version negotiation for `2024-11-05`–`2025-11-25` clients.
- [x] **`server/discover` capability discovery:** Implement `server/discover` returning `serverInfo`, capabilities, and supported protocol revisions without requiring a stateful `initialize` handshake.
- [x] **Optional `io.modelcontextprotocol/tasks` extension:** Add opt-in asynchronous task support for long-running analyses, multi-curve fits, and `command_batch` executions (task submission, status/result retrieval, and cooperative cancellation) while keeping synchronous `tools/call` and mid-flight `notifications/progress` intact.
- [x] **Verification:** Add protocol tests in `crates/mcp` covering stateless `_meta` versioning, `-32022` `UnsupportedProtocolVersionError`, `server/discover`, async task lifecycles, and `2024-11-05`–`2025-11-25` backwards compatibility.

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

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. Reconsider introducing a `.cbmethod` file format only if labs report a gap after using templates, pipeline cloning (`R10.37`), and in-project pipeline application ([`R24.9`](#r249-apply-analysis-and-graph-pipeline-to-populated-tables)).

### R24.9 Apply analysis and graph pipeline to populated tables
Owner: agent · Status: in progress — claimed: agent, 2026-12-14, branch feature/R24.9-apply-pipeline · Was: split from `R24.2` 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Apply a donor data table's live downstream analysis, graph, and optional layout pipeline onto one or more already-populated data tables of the same archetype in a single undoable step.

- [x] Add `sheet.applyPipeline` engine command reusing `ConversionColPlan` (positional + `MultipleVariables` header-name matching) and `clone_family` downstream helpers, with series reconciliation, donor override cleanup, optional `reset_manual_axis_limits` and `replace_uninitialized_graphs`, and structured warnings.
- [x] Add `ui.applyPipeline.open` modal, original solid wizard-hat toolbar icon under the `Analysis` header group, `Analyze › Apply Pipeline From…` menu item, `View › Gallery` Data-sheet batch button, and 17-locale `catalog.tsv` strings.
- [x] Regenerate `docs/commands.md` and `crates/mcp/src/ui_catalog.rs`, update user/implementation docs, and add engine unit/core-suite tests plus a five-stage `WorkflowRun` desktop test.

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
Owner: open · Status: in progress · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Remove duplicated guide and placement plumbing in `crates/chart`, normalize filled marker and arrow geometry, snap orthogonal raster strokes cleanly in `crates/render`, and account for raster export scale in preflight (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.5`).

- [x] Retire the duplicate `survival_cat::shared::draw_legend_entries` adapter and right-gutter margin logic so every family calls `scales::render_legend_with_placement` and the single `draw_colorbar` directly, and share tick/axis-chrome drawing as well as tick values (closes `FD8`).
- [x] Move side-by-side, stacked, and beeswarm placement (including estimation-plot `compute_beeswarm_x_offsets`) into one position-adjustment module used by every family, and route multivariate scatter/bubble point labels (`multivariate.rs`) through `scales::label_layout::place_repelled_labels` with an overlap test (`F3.7`) (closes `FD9`).
- [x] Snap straight horizontal and vertical strokes to whole device pixels in raster exports (PNG, TIFF, JPEG) and `curvebook-render` (`F2.10`), coordinating fill edges on filled-and-stroked bars/boxes, with raster tests for an integer width (`1 pt` at `72 dpi`) and a fractional width (`1 pt` at `300 dpi`, drawn `4 px`) that each cover whole pixels with no partially covered edge pixels, and a diagonal line that stays anti-aliased (closes `FD10`).
- [x] Include the raster export scale (`min(scale_x, scale_y)` from `width_px`, `height_px`, and `dpi` for PNG, TIFF, and JPEG) in `preflight_check_scene` (`F2.3`), with a test that a `360 pt` scene exported `750 px` wide at `300 dpi` reports an `8.5 pt` label as `4.25 pt` and a non-uniform vertical squash is also caught (closes `FD12`).
- [x] Scale filled polygon shapes in `build_marker_path` (`crates/chart/src/markers.rs`) to match the circle's visual area (`πr²`, preserving inscribed sizing under the `F2.11` legacy profile), remove `MarkerShape::Star` from multivariate `GROUP_SHAPES`, and add a chart test verifying equal-area marker bounds (closes `FD20`).
- [x] Arrows (`F2.12`): add the `arrow` and `leader` roles, draw annotation and PCA arrows through one shared routine with heads sized from stem width (`5.5 × 4.5` stem widths) and the stem stopped at the head base, add an optional width to `GraphAnnotation::LineOrArrow` (absent in saved files keeps `1.25 pt`, `F2.11`), and add the chart test (closes `FD21`).

### R24.6 Axis link groups, bubble mapping, excluded points & bracket provenance
Owner: open · Status: done · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Implement the honest-default and integrity rules that touch data mapping, linked axes, grid edge labelling, cross-panel visual vocabulary, panel reading order, exclusions, line gaps, colour-map lightness, and custom bracket labels (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.6`). Can be landed in two PRs: **`R24.6a`** (data/series honesty: `FD5`, `FD13`, `FD14`, `FD17`, `FD18`) and **`R24.6b`** (multi-panel layouts: `FD6`, `FD15`, `FD16`, `FD23`).

- [x] Implement the `F5.1` bubble mapping (positive, negative, zero, missing or excluded, minimum size) and its bubble size guide as one shared function used by marks and the guide, with a chart test for each case (closes `FD5`).
- [x] Add axis link groups per `F5.3` (matching transform and breaks, group-wide manual limits, opt-out, recompute on data change, and post-join edit/delete/duplicate lifecycle), on by default for graphs created with `one_per_data_set`, with tests that a new observation in one panel extends every member and that mismatched axes are refused (closes `FD6`).
- [x] Label layout grids once per `F6.6`: drop repeated axis titles and tick labels from inner panels on linked axes, add one axis title per row or column of panels, add user-set row and column labels, keep plot areas unchanged, allow a per-panel opt-out, and keep saved pages as they are (`F2.11`), with layout tests (closes `FD23`; needs the axis link groups above).
- [x] Add layout-level `label → (colour, marker)` resolution per `F6.4` at layout compilation time (trimmed case-sensitive label match, explicit per-series overrides win, non-mutating across layouts) with tests for column-order invariance, overrides, renames, and multi-layout isolation (closes `FD15`; prerequisite for shared layout legends in `R24.2`).
- [x] Assign automatic layout panel letters in reading order per `F6.5` (row-banded top-to-bottom, left-to-right, preserving `badge_override` and legacy stored order under `F2.11`) with layout tests for dragged panel reordering, sub-point vertical offsets, and manual overrides (closes `FD16`).
- [x] Draw excluded points as distinct marks that stay out of summaries, error bars, and fits (`F4.3`), audit every graph family for how it treats exclusions, and test it (closes `FD13`).
- [x] Break XY summary-mean connecting lines at missing, excluded, and hidden rows (`F4.9`, walking `active_x_rows` and flushing runs in `collect_xy_runs_and_hidden_warnings`, while keeping legacy bridging under `F2.11`), with chart tests for missing/excluded Y cells and hidden rows (closes `FD17`).
- [x] Mark custom bracket labels (`BracketLabelMode::Custom`) as typed text in the inspector, methods report, and export preflight (`F4.6`) (closes `FD14`).
- [x] Colour-map lightness (`F4.10`, `F4.11`): extend the palette lightness test to every sequential map step by step, add a mirrored-lightness test for diverging maps, and label PuOr as unbalanced and Berlin as dark-centre in the inspector picker (closes `FD18`).

### R24.7 Direct series labels & advisory warnings
Owner: open · Status: done · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Add direct line-end series labelling and dismissible advisory design warnings (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.7`).

- [x] Add direct series labels at line ends for graphs with two to four line or curve series: nudge colliding labels apart vertically before falling back to the legend, and keep placed direct labels movable on the canvas (closes `FD7`).
- [x] Add the advisory `ChartWarning` checks (more than `8` colour-coded categories or exceeding the active palette's distinct colour count, `3+` simultaneous non-positional encodings, overplotting, alphabetical ordering, angle encodings, one-sided diverging colour maps, box plots with `n < 5`, and bar charts on log or broken value axes; Krzywinski & Altman, 2014), shown apart from error warnings and dismissible per graph (closes `FD11`).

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
- **Unscheduled desktop usability tweaks:** remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- **Statistical Philosophy curve-fitting wave (Wave 4 of the [scope](statistical-philosophy-scope.md#wave-4-curve-fitting-and-doseresponse-parked-until-curve-fitting-unpins)):** parked 2026-12-13 until curve fitting unpins. Covers the ROUT all-points fit (`SPD4`; keep the all-points fit when `OutlierHandling::Eliminate` removes points and report the shift, `crates/fit/src/result.rs`), robust-fit uncertainty (`SPD10`; replace `InferenceAvailability::NotApplicableInRobustMode` after a small-sample 4PL coverage/runtime benchmark, model comparison stays disabled in robust mode), dose–response guardrails (`SP6.1`–`SP6.7`; exact dose 0 on linear-X 4PL/5PL, Sebaugh bend-point notice beside `append_midpoint_extrapolation_checks`), and fit wording (`SPD3` curve-fitting checklists, `SP6.5`, `SP6.6`, `SP7.3`; replace `"tested whether ... using AICc"` in `describe_regression.rs`, extend display-only warnings in `transform_values.rs` beyond Lineweaver–Burk to Eadie–Hofstee, Hanes–Woolf, and Scatchard).
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed (`R26.10`).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during `R26.1`; NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars (`R29.12` is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from `R10.33`):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from `R8.9`):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Deferred 2026-12-11 desktop UI & website nitpicks (`docs/nitpicks-2026-12-11.md`):**
  - Top-toolbar header polish: subtle semantic hover tint on toolbar icons + red/`error_bg` destructive hover (`#44`), and subordinating toolbar group captions (`File`, `Sheet`, …) below clickable action labels (`#45`).
  - Maybe / revisit later: `Open Example` duplication in the `File` toolbar group (`#8`), self-deprecating humor in the homepage `"We know it’s Beta."` callout (`#14a`), and splitting field-level tooltips (on left labels) from statistical enum option-definition tooltips (`#54`).
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling, and external corpus mining:** deferred post-`1.0`.
