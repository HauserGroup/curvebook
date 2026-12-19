# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items are removed from this file and preserved in git history.

**Baseline (`2026-12-16`):** `v0.2.0` (`d5020e0e`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)), following `v0.1.0-alpha.1` and Beta releases `v0.1.0-beta.1`–`v0.1.0-beta.5`, is shipped across GitHub Releases (with Developer ID macOS DMG, Certum Cloud Authenticode-signed Windows `x64`/`arm64` MSIs (`R8.11`), and FUSE-free Linux `.tar.gz` archives), the Homebrew tap (`R14.4`), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), `R8.9`), the official MCP Registry (`R14.5`), and `curvebook.org`. All **Beta** gates are complete (`egui 0.38` desktop shell with `65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`, schema `v13` with Welch-first defaults & study provenance, 2× supersampled raster exports & searchable PDF `/ActualText`, embedded `.curvebook` thumbnails, split `--automation-read-root`/`--automation-write-root` MCP confinement, `15` live-recompute `.prism` designs, bundled Liberation Sans 2.1.5 export font with subsetted Unicode Type0 PDF fonts and cross-OS export parity (`R32.1`–`R32.4`), shared `FigureStyle` / 4-group Apply Graph Style, modern statistics & publication graphics incl. pure-Rust `.pptx`/`.docx` export, `R0.28` CI hygiene, `R24.8` nested-table graph honesty, `R24.9` pipeline reuse, headless `R26.13`–`R26.16`, `R7.5` MCP 2.0 readiness, and `R28`–`R31.8` verification, declutter, and shell polish); see [`STATUS.md`](STATUS.md) and git history for completed items.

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
| **Post-Beta polish & analysis UX** | [`R10.65`](#r1065-gui-polish-backlog-from-the-screenshot-loop) (GUI polish inbox), [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R31.9`](#r319-contextual-text-toolbar-scientific-text-formatting--toolbarspec-sync), [`R31.10`](#r3110-hover-tooltips-for-grayed-out-items-modal-section-titles--parameter-options), [`R26.12`](#r2612-one-click-sensitivity-comparison-does-the-conclusion-hold) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook) | Post-Beta (non-blocking) |
| **R26.13–R26.16 desktop GUI wiring** | [`R26.19`](#r2619-desktop-gui-controls-and-companion-graph-for-r2613r2616) (**unwired in desktop GUI — must wire before user-facing release**) | Headless `R26.13`–`R26.16` (done) | Post-Beta (non-blocking) |
| **Statistical Philosophy implementation** | [`R33.1`](#r331-report-non-rejecting-assumption-checks-as-information-everywhere)–[`R33.8`](#r338-result-note-quietness-pass) (Wave 1) → [`R33.9`](#r339-guard-saved-results-before-defaults-change)–[`R33.14`](#r3314-rounding-that-follows-each-estimates-uncertainty) (Wave 2) → [`R33.15`](#r3315-optional-study-fields-unit-estimand-and-intent)–[`R33.19`](#r3319-stated-nulls-assumptions-and-reasons-for-defaults) (Wave 3) | `R33.9` before any default change; [scope](statistical-philosophy-scope.md) | Post-Beta (non-blocking) |
| **Spec-vs-code gap closure** | [`R34.1`](#r341-fix-broken-modal-presets-stubbed-controls-dead-checkboxes-and-picker-aliases)–[`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute) | Independent (`R34.2` before `R34.5` style editors) | Post-Beta (non-blocking) |
| **Audit systemic hardening & ratchet burn-down** | [`R35.1`](#r351-remove-crate-wide-indexing_slicing-allows-in-xtask-and-cratesfit)–[`R35.5`](#r355-self-expiring-allowlist--ratchet-checks) | Independent (builds on PR `#423`) | Post-Beta (non-blocking) |
| **Design Philosophy implementation** | [`R36.1`](#r361-instant-chrome-motion-unified-scrollbars-focus-rings-and-multi-pane-scroll-ownership) (Wave 1, paired with `R10.65`) → [`R36.2`](#r362-pinned-toolbar-outer-landmarks-and-bounded-per-sheet-middle-zone)–[`R36.5`](#r365-dialog-hygiene-i56i59-specialist-staging-and-slip-resistant-destructive-actions) (Wave 2) → [`R36.6`](#r366-bilingual-command-palette-aliases-full-analysisequation-search-and-persistent-descriptions)–[`R36.9`](#r369-cross-locale-en-vs-de-differential-layout-invariant-tests-and-localized-sanity-sweeps) (Wave 3) → [`R36.10`](#r3610-workspace-re-orientation-cues-and-welcome-hub-project-summaries)–[`R36.12`](#r3612-hold-to-engage-canvas-panning-space-drag-and-command-aware-undo-metadata) (Wave 4) | Paired with `R10.65`; [scope](design-philosophy-scope.md) | Post-Beta (non-blocking) |
| **Engine ergonomics & compiler-grade patterns** | [`R37.1`](#r371-defensive-never-and-always-invariant-macros-in-curvebook-math)–[`R37.3`](#r373-early-cutoff-input-fingerprinting-in-reactive-dag-recalculation) · Deferred situational: [`R37.4`](#r374-coverage-mark-branch-assertions-for-subtle-regression-tests)–[`R37.6`](#r376-inline-snapshot-testing-expect-test-for-structured-text-outputs) | Independent | Post-Beta (non-blocking) |
| **Curve comparison & independent-run pooling** | [`R26.17`](#r2617-two-stage-comparison-of-independent-experiment-curves) | Builds on `crates/fit` global fitting | Post-Beta (non-blocking) |
| **GPCR pharmacology** | [`R26.18`](#r2618-gpcr-ligand-bias-workflow-iuphar-review-32) | Builds on `crates/fit` operational models; pairs with `R26.17` | Post-Beta (non-blocking) |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on `R17.12` (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Figure style consistency** | [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) → [`R24.5`](#r245-shared-guides-position-adjustments-raster-snapping--export-preflight) · [`R24.6`](#r246-axis-link-groups-bubble-mapping-excluded-points--bracket-provenance) · [`R24.7`](#r247-direct-series-labels--advisory-warnings) · [`R24.11`](#r2411-xy-error-bar-default-colour-small-n-policy-and-multi-series-legibility) ([`figure-design.md` §10](figure-design.md#10-known-deviations); `FD19` in [`R34.14`](#r3414-sheet-colour-tags-diverging-colour-map-centring-fd19-layout-gutters-and-resultsheet-freezing), `FD22` in [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)) | `R24.4` first | Post-Beta (non-blocking) |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`), **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.5`), and **v0.2.0** are shipped; Microsoft Store (`R8.9`), Windows Authenticode signing (`R8.11`), and MCP Registry / Claude Desktop `.mcpb` setup (`R14.5`) are live. **1.0** requires cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)) and a representative macOS manual walkthrough ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)).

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
Owner: claimed: agent, 2026-12-15, branch feature/R33.1-checklist-pass-to-info · Status: in-progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Finishes `SPD3` for statistical analyses (`SP7.3`); the curve-fitting part is parked with curve fitting.

- [x] **Retire `Pass` on new results:** stop emitting `ChecklistStatus::Pass` in favour of `Info` on all newly calculated results (retain `Pass` only for deserializing reopened legacy projects), and document the rule on `ChecklistStatus` (`crates/doc/src/result/mod.rs`; decision 17).
- [x] **Remaining producers:** one-sample *t* and one-sample ratio *t* normality (`crates/stats/src/two_group/sheet.rs`), Passing–Bablok agreement with *Y* = *X* (`crates/stats/src/regression.rs`), and all remaining `Pass` producers across statistical analyses.
- [x] **Badge and counts:** `trailing_studio/results_interpret.rs`, `dialogs_canvas/workspace_dialogs.rs`, `dialogs_canvas/results_hooks.rs`, and the `[PASS]` marker in `crates/engine/src/methods_report/results.rs`. Reopened results keep their saved checklists.

### R33.2 Intervals for effect sizes presented for inference
Owner: claimed: r33-2-effect-ci, 2026-12-15, branch feature/R33.2-effect-size-cis · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD7` (`SP1.1`, `SP1.3`, `SP1.4`).

- [x] **Audit:** decide which effect sizes are presented for inference and which are descriptive supplements, and document the population quantity and interval method for each before implementing.
- [x] **Parametric:** intervals for paired Cohen's *d*<sub>z</sub> (`crates/stats/src/two_group/parametric.rs`) and one-way ω² (`crates/stats/src/anova/effect_sizes.rs`), with pinned-R oracles in the statistics `core_suite`.
- [x] **Rank-based:** intervals for Cliff's delta and rank-biserial *r* (`two_group/nonparametric.rs`) with an independent oracle, or label them descriptive.
- [x] **Labels:** every standardised effect names its standardiser; contrast results show the estimate and its interval.

### R33.3 Explain letter displays and relabel planned power
Owner: claimed: agent, 2026-12-15, branch feature/R33.3-cld-and-power-labels · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD6` (`SP7.4`) and `SPD8` (`SP11.1`).

- [x] **Letter displays:** a generated caption and methods-report sentence stating that means sharing a letter are not significantly different, naming the test and α (`crates/chart/src/column_grouped/brackets_cld.rs`, `crates/engine/src/methods_report/`); the same in `docs/reference/glossary.md`.
- [x] **Power label:** replace "Achieved power" with "Power at *n* = …" (or *n*<sub>1</sub>/*n*<sub>2</sub>, *N*) in `crates/stats/src/power.rs`, `egui_shell/power_studio.rs`, and `power_wizard.rs`, moving the hard-coded labels into the locale catalog, with a planning-only note.

### R33.4 Uncheckable assumptions and the small-sample note
Owner: claimed: r33-2-effect-ci, 2026-12-15, branch feature/R33.4-uncheckable-assumptions-and-small-n · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `SPD2` (`SP8.3`) and the small-sample half of `SP7.5`.

- [x] **Uncheckable assumptions:** a block in the Assumptions tab and methods report listing independence of experimental units, sampling, replicate level, and for survival the follow-up extent, built as checklist items by the sheet builders (precedent: the pre-summarized input note in `two_group/sheet.rs`).
- [x] **Shared *n* ≤ 5 note:** one helper replacing the scattered small-sample strings, shown in the details drawer only (`SP10.1`).

### R33.5 Note when an exact test cannot reach significance
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.5-exact-unreachable-alpha · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

The unreachable-α half of `SP7.5`.

- [ ] **Smallest attainable *P*:** compute it for exact rank and permutation tests at the observed sample sizes (after any multiplicity correction), and add a factual note when it exceeds α. `D1` oracle against exact null distributions from R.

### R33.6 Report fixed parameters separately from bounds
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.6-fixed-vs-bounded-report · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

`SP6.2`; methods-report text only, no change to fitting.

- [x] **Two sentences:** split the "Parameter constraints and sharing rules" list in `crates/engine/src/methods_report/describe_regression.rs` into fixed parameters (constant, hooked, per-dataset constant) and bounded estimation.

### R33.7 State the unit count on nested graphs
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.7-nested-graph-unit-line · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R24.8` (done) · Gate: post-Beta (non-blocking)

Closes `SPD18` (`SP2.3`).

- [ ] **Legend and report line:** "*n* = 4 mice; points are wells; bars show 95 % CI of unit means", generated from the nested table's unit and the graph's summary level (`crates/chart/src/column_grouped/`, `crates/engine/src/methods_report/accounting.rs`), with chart reference tests updated.

### R33.8 Result-note quietness pass
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.8-result-note-quietness · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.1`, `R33.4` · Gate: post-Beta (non-blocking)

`SP10`.

- [x] **Audit:** each result banner and note (`center_stage/bottom_banner.rs`, `trailing_studio/results_interpret.rs`, `results_view/`) against `SP10.1`–`SP10.3` and [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12): one plain sentence, actionable, dismissed state kept, no prescription after an assumption check.
- [x] **Re-audit** after Wave 3 lands.

### R33.9 Guard saved results before defaults change
Owner: claimed: agent, 2026-12-15, branch feature/R33.9-reopen-rerun-guard · Status: done · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking) · Blocks: `R33.10`–`R33.14`

`SP4.3`, `SP8.1`. Saved files already store `TwoGroupSpec.method`, `OneWayAnovaSpec.method` and `.multiplicity`, and `ErrorBarSpec.metric` without `serde(default)`, so changing a Rust default cannot alter a saved project.

- [x] **Reopen/rerun fixtures:** projects from each schema version reopen with identical stored methods, error bars, and results, and rerun identically on the same platform. Add these fixtures to the existing doc and format suites.
- [x] **Headless defaults:** CLI, MCP, and batch calls that omit `method`, `multiplicity`, or error-bar parameters follow the new defaults (one source of truth with the GUI; decision 16), with release notes, regenerated [`commands.md`](commands.md), and explicit echoing of the resolved settings in output; pin this behaviour with tests.
- [x] **Skipped-when-default fields:** confirm no field written with `skip_serializing_if` changes its default in Wave 2.
- [x] **Resampling seeds:** confirm every bootstrap, permutation, and Monte Carlo path records the seed that ran (bootstrap and two-group permutation already do).

### R33.10 Welch-first unpaired comparisons
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.10-welch-first-schema-v13 · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD14` (`SP4.2`) and `SPD16` (`SP1.3`).

- [x] **Add `OneWayMethod::WelchAnova`:** persisted variant (schema v13) as the single primary omnibus default; keep `BrownForsytheAndWelch` intact for saved projects and explicit opt-in (decision 14), and decide whether `LognormalWelchBf` gets a parallel `LognormalWelch` variant.
- [x] **New analyses default to Welch** in `TwoGroupSpec::default()` and the one-way default, at every creation site (`crates/engine/src/cmd/analysis/compare_groups.rs`, `dialogs_canvas/analysis_catalog.rs`, `stat_anova_modal.rs`, the two-group dialog), plus titles, descriptor, and MCP schema.
- [x] **Fold changes:** suggest the existing log-scale methods (ratio paired *t*, lognormal *t* and ANOVA) for positive multiplicative data, without switching on observed data.
- [x] **"Why this default?"** text with a reviewer-ready sentence (`SP10.4`).

### R33.11 Family-wise follow-up defaults and interval labels
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.11-fwer-defaults-and-ci-labels · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9`, `R33.10` · Gate: post-Beta (non-blocking)

Closes `SPD15` (`SP8.4`) and `SPD17` (`SP8.6`).

- [x] **Defaults by question:** Games–Howell for all pairs and Holm-adjusted Welch tests against a control; Tukey–Kramer and Dunnett when equal variances are chosen; screening and *P*-value stacks keep FDR (`crates/doc/src/analysis/multiplicity.rs`, `crates/stats/src/anova/posthoc.rs`).
- [x] **Labels:** marginal vs. simultaneous intervals, family size, correction and error rate, adjusted flag, *q* values, and the expected number of false positives for unadjusted families.

### R33.12 Points with 95 % CI as the default group graph
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.12-points-95ci-default-graph · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD13` (`SP2.2`).

- [x] **Default:** `ErrorBarMetric::ConfidenceInterval95` over points for new group graphs (`ErrorBarSpec::default()`, `crates/doc/src/graph.rs`); points with a mean or median mark and no bar at *n* ≤ 3 in the default view (`crates/chart/src/column_grouped/`).
- [x] **Docs and tests:** update [`figure-design.md`](figure-design.md) `F4.1` and chart reference tests; graph presets and examples that rely on SD bars keep them explicitly.

### R33.13 User-set equivalence bounds and survival horizons
Owner: claimed: r33-2-effect-ci, 2026-12-15, branch feature/R33.13-equivalence-bounds-and-survival · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD9` (`SP3.5`); `SP1.7`, `SP3.2`.

- [x] **Equivalence:** no ±0.5 prefill in the two-group dialog; optional `reason` on `EquivalenceSpec` (schema v13) carried into the result and methods report.
- [x] **RMST:** new RMST analyses require a horizon; saved analyses keep their data-derived horizon, already labelled in results by `tau_is_default`.
- [x] **Survival summaries:** median survival with its CI beside the hazard ratio.

### R33.14 Rounding that follows each estimate's uncertainty
Owner: claimed: r33-2-effect-ci, 2026-12-15, branch feature/R33.14-se-driven-rounding · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD1` (`SP1.6`).

- [x] **Spec first:** rewrite [`interface-design.md`](interface-design.md#6-micro-copy-and-labels) `I6.10` with the adaptive *P* schedule.
- [x] **Display rounding:** two significant digits on the SE, CI matching the estimate's decimals, three significant digits when no SE exists, applied in result and report formatters; storage, copy, and export keep full precision.

### R33.15 Optional study fields: unit, estimand, and intent
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.15-study-unit-estimand-intent · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD11` (`SP8.1`, `SP8.5`).

- [x] **Fields:** `experimental_unit`, `target_estimand`, and `study_intent` (pre-specified / exploratory, unset by default) on `AnalysisSpec` (schema v13), editable in analysis setup and never required (`SP10.4`).
- [x] **Report:** the methods report states what counted toward *n* even when the labels are blank, marks blank labels as unspecified, and keeps post-selection labels regardless of declared intent.

### R33.16 Pre-specified ROC cutpoint
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.16-prespecified-roc-cutpoint · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.9` · Gate: post-Beta (non-blocking)

Closes `SPD12` (`SP3.2`).

- [x] **Cutpoint:** optional user-entered cutpoint on `RocSpec` (schema v13) with its sensitivity and specificity (`crates/stats/src/roc.rs`).
- [x] **Labels:** the Youden-optimal cutoff labelled exploratory, with an optimism note when `min(n_cases, n_controls) <= 50`.

### R33.17 Exclusion reasons and normalisation records
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.17-exclusion-reasons-and-normalisation · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

`SP5.1`–`SP5.3`, `SPA18`.

- [x] **Reasons:** confirm how exclusion justifications are stored today, then list reasons per group in the methods report (`crates/engine/src/methods_report/accounting.rs`).
- [x] **Normalisation:** record what was divided by what, and add one quiet note on one-sample tests of control-normalised data.

### R33.18 Run-blocked comparisons and mixed-fit flags
Owner: claimed: r33-2-effect-ci, 2026-12-15, branch feature/R33.18-run-blocked-and-singular-reml · Status: in progress · Was: statistical-philosophy plan review 2026-12-13 · Depends on: none; coordinate with `R26.17` · Gate: post-Beta (non-blocking)

`SP3.6`, `SP3.7`.

- [x] **Run-blocked summary:** one value per run and condition, the contrast estimated within runs, individual run contrasts beside the pooled estimate.
- [x] **Mixed-fit flags:** singular or boundary fits flagged on every REML path (one-way, nested, factorial, repeated-measures two-way), without simplifying the model.

### R33.19 Stated nulls, assumptions, and reasons for defaults
Owner: agent · Status: in progress — claimed: agent, 2026-12-15, branch feature/R33.19-stated-nulls-and-default-reasons · Was: statistical-philosophy plan review 2026-12-13 · Depends on: `R33.4`, `R33.10` · Gate: post-Beta (non-blocking)

`SP8.3`, `SP4.1`, `SP10.4`.

- [x] **Per test:** the null hypothesis and supporting assumptions in the details drawer and methods report, sourced from [`reference/analyses.md`](reference/analyses.md); Wilcoxon signed-rank's symmetry assumption on its Hodges–Lehmann interval.
- [x] **Defaults:** a documented reason for every statistical default, surfaced through "Why this default?".

---

## Spec-vs-code gap closure (R34)

Closes concrete bugs, style-cloning and pipeline-cloning gaps, headless-only desktop GUI gaps, accessibility/localization defects, `.pzfx`/`.prism` import drops, and specification drift identified during the 2026-12-14 specification-vs-implementation audit across `docs/` and `crates/*` / `apps/*`. Items are scoped to one pull request each; any change that alters persisted schema follows [`file-formats.md`](file-formats.md#3-adding-a-versionstep-migration--updating-schemas), any new statistical calculation adds `D1` oracles, and new user-facing strings go through `crates/ui-egui/locales/catalog.tsv`.

### R34.1 Fix broken modal presets, stubbed controls, dead checkboxes and picker aliases
Owner: claimed: r34-1, 2026-12-16, branch bugfix/R34.1-modal-presets-and-aliases · Status: done — branch bugfix/R34.1-modal-presets-and-aliases · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Eliminates active UI traps, broken examples, no-op controls, and stale counts found in shipped modals.

- [x] **ODE DSL preset (`fit_modal/model_data.rs`):** Replace the invalid `"d[A]/dt = -k_el * [A]\nY = [A]"` snippet with a valid ODE syntax accepted by `classify_ode_derivative_lhs` (`crates/fit/src/dsl/statements/filters.rs`) and add a regression test proving all three custom DSL preset buttons compile and fit.
- [x] **Contingency 2×2 CI selector (`stats_modals/contingency.rs`, `dialogs_canvas/edit_params.rs`):** Either wire real selectable CI methods (`Woolf`, `Katz`, `Wald`, `Clopper-Pearson`) into `ContingencySpec` and `crates/stats/src/categorical/` with `D1` oracles, or make the CI-method indicator read-only until backed by the engine so clicking it cannot block `OK`/`Apply`.
- [x] **Diagnostic checkboxes on ANOVA & Two-Group modals (`stat_anova_modal.rs`, `stats_modals/stat_params.rs`):** Wire `diag_*` checkboxes into committed `AnalysisSpec` options (or remove dead no-op toggles that `commit_intent` discards).
- [x] **`Analyze Data…` search aliases & stale UI copy (`analyze_picker.rs`, `fit_modal/model_data.rs`, `analysis_catalog.rs`):** Update dead `"stats.survival"` / `"stats.t_test"` aliases and legacy category-ranking IDs to current `ANALYSIS_CATALOG` IDs (`stats.survival_km`, `stats.two_group`, `fit.linear`, `stats.glm`, `stats.corr_matrix`, `stats.pvalue_stack`, `transform.auc`, `stats.frequency_distribution`); update stale copy (`"117+ equations"` → `170`, `"7 FWER/FDR procedures"` → `9`).
- [x] **Minor modal hygiene:** Remove the unselectable `Single` radio on `Grouped` Welcome Hub (`welcome_hub/gallery/mod.rs`), and fix `parse_math_slug` / `math_preset_to_slug` (`transform_modals/transform_values.rs`) for `"arcsin_sqrt"` and distinct molar concentration factors.

### R34.2 Complete Apply Style From and wire unread `FigureStyle` chart roles
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Makes four-group graph style cloning visually complete, consistent with [`figure-design.md`](figure-design.md) `F6.1`, and directly discoverable on graph toolbars.

- [ ] **Wire unread `ResolvedFigureStyle` roles in `crates/chart`:** Connect `error_bar_pt`, `error_cap_width_pt`, `marker_outline_pt`, `spacing_{xs,md,lg,xl}_pt`, and regular-series `marker_diameter_pt` across chart compilers so copying Group 3 and Group 4 roles produces real rendered changes (while preserving `LegacyV1` equivalence within `1e-9 pt`).
- [ ] **Fix `F6.1` target-override preservation & missed fields (`crates/doc/src/graph.rs`):** Stop `apply_style_from_selective` from unconditionally overwriting target series `y_error_bars` overrides from `donor.series.first()`, and copy `y2_axis` styling, `axis.{gap_width_pt, tick_format, tick_angle_deg}`, `legend.{mode, position_pt}`, `x_error_bars`, `ColorChannelMapping::Continuous` ramp, and a configurable marker-shape cycle on `FigureMarkerRole`.
- [ ] **Toolbar discoverability & dialog UX (`tier2_groups.rs`, `graph_modals/apply_style.rs`):** Promote `Apply Style From` out of the `toolbar.graph_options` overflow menu with a distinct icon (ending `IconId::Palette` duplication per [`design-language.md`](design-language.md) §8), wire `ApplyStyleFromState::preview_applied_spec` into the dialog, add a **Reset target overrides** control (`F6.1`), and localize the remaining hardcoded English labels in `apply_style.rs`.
- [ ] **Upgrade figure style command reachability & layouts (`menu_bar.rs`, `cmd/graph/runners.rs`):** Surface `ui.graph.updateFigureStyle` in the `Change` menu (matching `menus/tooltips.rs`) and extend `graph.updateFigureStyle` to upgrade migrated `LayoutSpec::style_profile` from `LegacyV1` to `UnifiedV1` (`F6.5`/`F6.6`) as well as multivariate error bars and `Shape`/`LineOrArrow` annotations.

### R34.3 Apply analysis pipelines to populated tables and cross-file donors
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Extends `sheet.clonePipeline` and `graph.applyStyleFrom` beyond single-project cloning into a new empty table.

- [ ] **Apply pipeline onto an already-populated table (`crates/engine`, `crates/ui-egui`):** Add an undoable engine command and desktop dialog to attach a donor data table's downstream analyses and graphs (and optional layout) onto an existing populated `DataSheet`, validating archetype and column compatibility cleanly without overwriting existing cells.
- [ ] **Cross-file and recent-project donors:** Allow selecting donor pipelines in Welcome Hub / Clone Pipeline and donor graph styles in `Apply Style From` (coordinating with [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)) from another `.curvebook` / `.cbtemplate` file on disk or recent projects.
- [ ] **Clone Options UI completeness (`welcome_hub/gallery/clone_pipeline.rs`):** Expose checkboxes for the already-implemented `clone_clear_column_titles` and `clone_clear_row_titles` fields, and extend subcolumn override beyond raw replicate count `N` to compatible `SubcolumnMode` conversions.

### R34.4 Close figure integrity rules (`F4.5`, `F4.7`, `FD4`, `FD12` desktop preflight) and categorical bubble sizing
Owner: claimed: r34-4, 2026-12-16, branch feature/R34.4-figure-integrity-and-preflight · Status: done — branch feature/R34.4-figure-integrity-and-preflight · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Closes remaining `figure-design.md` integrity and honesty gaps across legends, monochrome print, preflight, and multivariate bubble plots.

- [x] **Dispersion & whisker labelling (`F4.5` `MUST`):** Emit the active error-bar metric (`SD`, `SEM`, `95% CI`, `IQR`, `Range`) and box-plot `WhiskerMethod` in figure legends or subtitles and in `crates/engine/src/methods_report/`.
- [x] **Monochrome line differentiation (`F4.7`):** Differentiate line dash patterns across multiple line series automatically when `PaletteId::MonochromePrint` is active.
- [x] **Eliminate auto-title leak on figure paper (`figure-design.md` §2.1):** Stop `exec_graph_create` (`crates/engine/src/cmd/graph/runners.rs`) from populating `spec.title` with sheet names when `params.title` is omitted for `one_per_data_set` or result-sourced graphs.
- [x] **Desktop Export raster preflight (`FD12`):** Call `preflight_check_scene_for_raster` with the user's chosen `width_px`/`height_px`/`dpi` in `crates/ui-egui/src/dialogs_canvas/mod.rs` instead of `preflight_check_scene` at scale `1.0`.
- [x] **Categorical bubble sizing (`crates/chart/src/multivariate_layout/bubble.rs`):** Map string `Categorical` variables to discrete bubble sizes when bound to `SizeChannelMapping::Variable` instead of dropping every non-numeric cell.
- [x] **Complete `FD4` single-column reference-render harness:** Cover the remaining 12 diagnostic plot kinds in `crates/chart/tests/chart_suite/reference_renders.rs` and wire an existing command to write reviewable reference renders on demand.

### R34.5 Wire headless graphing, layout and export controls into the desktop GUI
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: [`R34.2`](#r342-complete-apply-style-from-and-wire-unread-figurestyle-chart-roles) · Gate: post-Beta (non-blocking)

Surfaces already-implemented `crates/chart` and `crates/engine` visual controls in the Graph Inspector, Layout Composer, and Export dialog.

- [ ] **Figure style, axis linking & advisory controls:** Add UI controls for graph/project `FigureStyle` overrides and reset (`F2.7`), `graph.linkAxes` / `graph.unlinkAxes` (`F5.3`), `LegendSpec::mode` (`DirectIfFits` / `LegendOnly`, `F5.8`), `graph.restoreAdvisories` (`F5.10`), `GraphSpec::hide_excluded_points` (`F4.3`), `LayoutSpec::{share_linked_grid_labels, row_labels, col_labels, keep_own_axis_label_panel_ids}` (`F6.6`), and `BracketLabelMode::Custom` text entry (`F4.6`).
- [ ] **Series & diagnostic inspector options:** Expose `ScatterAndLine::area_fill` (and `graph.setSeries` patch support), `SeriesSpec::x_error_bars`, `KaplanMeierStep::{show_censored_ticks, ci_dashed}`, `PartsOfWhole::show_center_total`, `HistogramSpec::{bin_alignment, show_gaussian_overlay, multi_series_mode, bar_alpha}`, `VolcanoSpec::{pinned_labels, up_color, down_color, ns_color, ns_render_mode}`, `GraphSpec::{forest_include_intercept, forest_ratio_scale}`, and `graph.reorderSeries` for dataset ordering on a graph.
- [ ] **Layout annotations, error-bar ergonomics & export UX:** Add `LayoutSheet` `Draw` shape/line annotations (`tier2_groups.rs`), `ErrorBarMetric::GeometricSd` plus error-bar z-order (`On top / Underneath`), manual capped-line-with-text significance brackets, and EPS vector export plus **Open folder after exporting** / **Restore original defaults** in `export_figure.rs`.

### R34.6 Wire headless transform, simulation and Welcome Hub controls into the desktop GUI
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Bridges the gap between `crates/transform` / `crates/engine` capabilities and desktop transform/Welcome dialogs.

- [ ] **Simulation modals:** Register `AnalysisKind::MonteCarloSimulation` in `ANALYSIS_CATALOG` with a desktop configuration modal, and expose `Column` and `Contingency2x2` modes in `transform_modals/simulate.rs` (currently hardcoded to `XyCurve`).
- [ ] **`TransformValues` & `Transpose` parity (`transform_modals/`):** Expose `interchange_xy` ("Interchange X and Y"), `PharmacologyTransformPreset::Hill`, `"Create a new graph of the results"` checkbox (on both `TransformValues` and `Transpose`), remaining `MathTransformPreset` variants (`Log2`, `Exp`, `Reciprocal`, `Sqrt`, `Square`, `Logit`, `Probit`, `ArcsinSqrt`, `LinearScale`, full molar factors), `zero_x_substitute`, `asymmetric_ci_policy`, and live `HookSource` constant linking.
- [ ] **`Normalize` & `RemoveBaseline` parity:** Expose all 8 `NormalizeAnchor` variants in `normalize.rs` (including `LastRow`, arbitrary `FixedValue`, `ControlColumnMean`, `Hooked`), and expose all 7 `BaselineKind` × 6 `BaselineOperation` variants plus `retain_unselected_columns` in `remove_baseline.rs`.
- [ ] **Import reshape, Extract & Welcome Hub drafts:** Expose `ImportReshapeMode::ByColumns` in the Import Wizard, wire `ExtractRearrangeDraft::row_title_column`, and wire Welcome Hub inputs for `x_title`, factor titles, sequence `start`/`step`/`Geometric`, elapsed-time unit, `MeanSd`/`MeanSem`, and full Column pre-summarized subcolumn modes.

### R34.7 Wire missing core statistics and curve-fitting modal controls and engine completions
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Completes desktop modal access for core statistics/fitting parameters and closes verified numerical specification omissions (`D1`).

- [ ] **Nonlinear Fit modal completeness (`fit_modal/`):** Add parameter picker for `ParameterInvarianceAcrossDatasets` and parameter + constant `c` inputs for `ParameterEqualsTheoretical` in `fit_modal/compare.rs` (replacing hardcoded `first_param` and `1.0`); add ROUT `fdr_q_percent` control in `range_weight.rs`; add per-rule threshold inputs for `FitFlagRules`; expose `WeightingScheme::{GeneralPowerY, InverseX}`, `ParameterScope::PerDatasetConstant`, `y_range_filter`, `plot_x_min`/`plot_x_max`, `replicates_lack_of_fit_test`, and `homoscedasticity_test`.
- [ ] **Statistics & Power modal completeness (`stats_modals/`, `stat_anova_modal.rs`, `power_studio.rs`):** Allow arbitrary confidence levels (including `99.9%`, removing fixed `90/95/99%` and ANOVA `<= 99.5%` limits); expose `DescriptiveSpec::hypothetical_value`; expose missing multiplicity methods (`DunnettT3`, `TamhaneT2`, `NewmanKeuls`, `LinearTrend` in One-Way ANOVA and 8 methods incl. `BenjaminiYekutieliFdr` in Factorial/ANCOVA/KM/Row-*t*); expose `Contingency` (`compute_phi_and_cramers_v`, `expected_proportions`, `null_proportion`, NNT orientation), `CmhSpec` and `CompetingRisksSpec` MV column/status-code pickers, `BlandAltmanSpec` column pickers, `SplineLowessSpec` custom `lowess_fraction` and plot range, `PowerStudio` unequal `allocation_ratio`/`sd_group2`/`target_events`/per-group event probabilities and the remaining 2 correlation power methods, `ChangeDataAnalyzed` retargeting onto analyzable `ResultSheet`s, and persistent `Save as Default` across restarts for ANOVA/Fit modals.
- [ ] **Core engine numerical completions (`D1` oracles):** Add optional Working–Hotelling simultaneous confidence bands on simple linear regression, Clopper–Pearson exact CIs for 2×2 diagnostic metrics, wire `duplicate_pair_repeatability_sd` for Deming regression, allow `HuynhFeldt` primary correction selection on `OneWayMethod::RepeatedMeasures`, and allow optional X-column inclusion in XY Descriptive Statistics.

### R34.8 Complete data table structure, Info sheet creation and live-link UX
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Closes data-table, Info-sheet, and external live-link workflow gaps across `crates/doc`, `crates/engine`, and `crates/ui-egui`.

- [ ] **Info sheets & file constants:** Add `info.create` engine command + `Insert > New Info…` + Navigator creator, and add `FileConstant` variants to `HookSource` (`crates/doc/src/ids.rs`: filename, version, saved date, sheet counts).
- [ ] **Table structure & grid state:** Honor and persist per-sheet `row_titles_expanded` in `data_grid/` (`ColumnTable`), add retroactive `ColumnDesignHint` (`Unpaired` ↔ `Paired`) and `XyTable::x_mode` change commands, add engine/UI setters for `GroupedTable::{three_way_grouping, row_numeric_spacing}`, and either wire or retire the unused `GroupedTable::replicate_stacking` field.
- [ ] **Table editing & menu commands:** Add `Reverse Row Order`, `Create/Fill Series`, `Delete Rows/Columns`, `Edit > Select ▸`, `Edit > Linked Data ▸` submenu (`menu_bar.rs`), header-title propagation on `Edit > Paste Transpose`, and a `(blank)` row + unique-level count footer in `Manage Variables`.
- [ ] **External live-link re-authorization & wizard fidelity:** Add a desktop UI action to re-authorize persisted external CSV/TSV links after reopening a `.curvebook` file (`UnauthorizedExternal` in `cmd/project.rs`), pass `missing_tokens_draft`, `filter_predicate_draft`, and `block_reshape` into live-link specs in `import_wizard/wizard_stages/steps.rs`, support arbitrary 2-column live-link unstacking (`unstack_value_column`), expose thousands-separator parsing in GUI, and persist Import Wizard presets across restarts.

### R34.9 Fix CLI, batch schema, control protocol, `FormatRegistry` and MCP parity gaps
Owner: claimed: r34-9, 2026-12-16, branch bugfix/R34.9-cli-batch-registry-mcp-parity · Status: done — branch bugfix/R34.9-cli-batch-registry-mcp-parity · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Resolves verified automation, registry, and wire-protocol defects across `apps/curvebook-cli`, `crates/format`, `crates/ui-egui`, and `crates/mcp`.

- [x] **Batch & control export bugs:** Fix `info.setNotes` → `info.setNote` typo in `apps/curvebook-cli/src/cmd_run_batch/exec.rs`; allow `.jpeg` extension for `format: "jpg"` in `crates/ui-egui/src/control_io/export_clipboard.rs`.
- [x] **Schema & `FormatRegistry` sync:** Add `jpg`, `jpeg`, and `cbtemplate` to `BATCH_EXPORT_FORMATS` (`crates/format/src/schemas.rs`, regenerating `docs/schemas/batch-v1.schema.json`), expose advanced figure/CSV export options in `BatchExport` and `curvebook-cli convert`/`export`, and register `.cbplate` (`DESC_PLATE_MAP`) and `.jpg` in `FormatRegistry::default_registry()`.
- [x] **Command catalog completeness:** Add `project.openExample` engine command (closing the sole `EngineGap` in `UI_COMMANDS`) and register `app.preferences`, `app.quit`, `file.open`, `file.saveAs`, and `file.openUnpackedDir` in `UI_COMMANDS` using `camelCase` (`docs/command-ids.md`, regenerating `crates/mcp/src/ui_catalog.rs`).
- [x] **MCP 2.0 capability accuracy (`crates/mcp/src/protocol/`):** Omit `io.modelcontextprotocol/tasks` from `server_capabilities_json` when running in `--control-port` / live-attach mode where tasks execute synchronously, add `tasks/list` and `tasks/result`, and add `analyze.run`, `project.new`, and `project.restoreCheckpoint` to `command_id_may_change_sheet_inventory`.

### R34.10 Close `.pzfx` and `.prism` import fidelity drops
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Preserves high-volume metadata currently dropped during `.prism` and `.pzfx` clean-room import in `crates/format`.

- [ ] **`.prism` analysis notes & layouts:** Import `analyses/<uid>/floating_notes/*.json` into `ResultSheet::floating_notes`, and rebuild multi-panel `LayoutSheet`s from `layouts/<uid>/sheet.json` `linkedGraphSheets` when `preview.png` is absent.
- [ ] **`.prism` cell & info metadata:** Preserve `xDataSetFormat == "date_se"` secondary error column, `cellAttributes` (`SCI_NOTATION`, `SECTION_TITLE`), `cellAlignments`, `subColumnTitleType`, `dateTimeConversion.zeroDate`, `pairwiseComparisonsDataUid`, and Info `alertText`.
- [ ] **`.pzfx` formatting metadata:** Preserve `YColumn@Scientific="1"`, rich-text `<U>` (underline) and `<Font Color="#RRGGBB">` in `pzfx/richtext.rs`, and `<XAdvancedColumn>` time display formatting alongside numeric `<XColumn>`.

### R34.11 Close accessibility (`I9.5`, `I3.2`), design-token hygiene and localization sweep gaps
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Fixes verified accessibility, visual-token, and hardcoded-English regressions in `crates/ui-egui` and `apps/curvebook`.

- [ ] **AccessKit tables & modal focus (`interface-design.md` `I9.5`, `I3.2`):** Emit `set_row_index` and `set_column_index` on `data_grid/` cells and headers, add `Role::Grid` / `Role::Row` containers to `data_grid/` and `results_view/`, and restore opener widget focus (`egui::Id`) whenever modals, popovers, or menus close.
- [ ] **UI hygiene & design-token fixes (`I6.8`, `V4.6`, `V4.9`, `V5.1`, `V8.5`, `SP1.2`):** Remove leaked internal command ID `"(ui.zoom.fitSheet)"` from `status_footer.rs`; replace off-scale `12.0 pt` font in `top_chrome/right_group.rs`; replace `" *"` dirty mark and `ui.small_button("×")` in `apps/curvebook/src/gui_window.rs` with `•` and `>= 24×24 pt` close targets; unify scrollbar thickness tokens (`5`/`6`/`7`/`10 pt` drift); replace bare `±` labels (`"±X Error"` in `data_grid/headers.rs`, `"X±Err"` in `welcome_hub/gallery/preview.rs`) per `SP1.2`.
- [ ] **Hardcoded English localization sweep (`localization.md`):** Move remaining hardcoded English UI labels and tooltips into `crates/ui-egui/locales/catalog.tsv` across `top_chrome/tier2_groups.rs`, `status_footer.rs`, `app_modals/preferences.rs` (removing ad-hoc `zh` branch), `leading_dock/`, `top_chrome/right_group.rs`, `app_modals/print.rs`, and `apps/curvebook/src/{mac_menu.rs,gui_window.rs}`, verified by `cargo xtask i18n-report`.
- [ ] **Linux clipboard multi-flavor investigation (`os_integration/clipboard/linux.rs`):** Add multi-flavor vector + bitmap clipboard support on Wayland/X11 where supported, or document the platform limitation explicitly.

### R34.12 Reconcile specification, status and roadmap drift
Owner: agent · Status: done — branch docs/R34.12-reconcile-spec-roadmap-drift · Was: spec-vs-code gap audit 2026-12-14 · Depends on: none · Gate: post-Beta (non-blocking)

Brings tracked specifications, `STATUS.md`, and `ROADMAP.md` back into exact agreement with shipped code.

- [x] **`ROADMAP.md` & `figure-design.md`:** Reconcile `R24.4` and `R24.5` status against landed PRs `#320`/`#349` (leaving remaining gaps tracked under `R34.2`/`R34.4`/`R34.5`); remove obsolete `KaplanMeierStep::show_all_points` from `R24.1`; remove already-shipped PR `#389` AICc/linearization items from Wave 4 Parked; note `R33.1`'s full 46-site `ChecklistStatus::Pass` scope and `R33.2`'s 3 computed-but-dropped effect-size CIs (`glass_delta_ci`, `OneSampleTResult.hedges_g_ci`, `AnovaEffectSizes.cohens_f_ci`) plus factorial ANOVA CIs; update `figure-design.md` §10 and body `*planned*` markers for landed `FD3`, `FD5`–`FD18`, `FD20`, `FD21`, and `FD23`.
- [x] **Format, batch, control & MCP specs:** Update `docs/file-formats.md` and `docs/evidence/interop-format-notes.md` (`CURRENT_SCHEMA_VERSION = 12`, `15` live `.prism` designs, `128 MiB` `.pzfx` disk cap, `LayoutSpec::style_profile` v11→v12 migration, `.jpg`, and updated `xlsx/` and `.prism` exporter directory paths); fix `docs/reference/automation/control-and-batch.md` (remove false inline `csv`/`tsv` claim); fix `docs/control-protocol.md` (`render.pdf` with `path` omits `data_base64`, document 5 additional `doc.export` options); update `docs/mcp.md` (`gui_tools.rs`, `-32602` disabled-toolset error, 7 `gui` tools, `protocol/` path).
- [x] **GUI, workflow & architecture specs:** Update `egui 0.37` → `0.38` across `docs/{architecture,mcp,gui-workflows,implementation/gui-layout-spec,implementation/scripting-and-automation}.md`; remove contradictory WASM determinism claim in `scripting-and-automation.md`; update `docs/gui-workflows.md` for `WF-66`; update `docs/evidence/user-interface.md` (`15` Beta locales, current shortcuts `Cmd+Alt+P`/`Cmd+B`/`Cmd+Shift+L`, current Inspector/Preferences/footer layout, and `280 ms` tooltip delay); remove `Normalize` clamping/stretching claim in `data-tables-and-transforms.md` §5.2 unless implemented; remove non-existent `View/Inspect Project` menu annotation on `project.inspect`.

### R34.13 Wire safe `R23.3`–`R23.6` desktop GUI controls (User Equation Library, constraints and stats options)
Owner: open · Status: todo · Was: spec-vs-code gap audit 2026-12-14 (promoted safe subset from Parked `R23.3`–`R23.6`) · Depends on: none · Gate: post-Beta (non-blocking)

Surfaces already-implemented headless `R23.3`–`R23.6` capabilities that require straightforward modal controls without complex layout risk (leaving the interactive GLM/Cox `ModelFormulaSpec` builder and Theoretical Distribution Plotting UI parked).

- [ ] **User Equation Library & relational constraints (`fit_modal/`):** Add User Equation Library picker, save, clone-from-builtin, and delete controls (`fit.listUserEquations`, `fit.getUserEquation`, `fit.saveUserEquation`, `fit.deleteUserEquation`, `fit.cloneBuiltinEquation`) in `fit_modal/model_data.rs`, and add `NonlinearFitSpec::relational_constraints` rows in `fit_modal/constrain_initial.rs`.
- [ ] **Survival, Factorial, PCA & Clustering modal options (`stats_modals/`):** Expose KM/Cox `event_code`, `censored_code`, `treat_other_as`, and `ratio_median_ci` in `model_formula.rs`; expose Factorial ANOVA `comparison_family_mode`, `preselected_pairs`, and `fit_reml_on_missing`; expose PCA `retention_rule` and `parallel_analysis_seed`; expose Clustering `consensus_optimal_k`, `kmeans_algorithm`, `cluster_direction`, and `cut_height` in `factorial_mv.rs`.
- [ ] **Verification:** Add `catalog.tsv` keys and five-stage `WorkflowRun` desktop tests covering saved user equations and the wired statistical options.

### R34.14 Sheet colour tags, diverging colour-map centring (`FD19`), layout gutters and `ResultSheet` freezing
Owner: claimed: r34-14-workflows, 2026-12-19, branch feat/R34.14-tags-diverging-gutters-result-freeze · Status: done — branch `feat/R34.14-tags-diverging-gutters-result-freeze` · Was: spec-vs-code gap audit 2026-12-14 (promoted safe subset from `R24.1` and `R24.2`) · Depends on: none · Gate: post-Beta (non-blocking)

Lands low-risk visual organization, heatmap honesty, layout spacing, and result-freezing completions.

- [x] **Sheet colour tags (`Sheet::color_tag`):** Add an undoable engine command to assign or clear `Sheet::color_tag` and wire a Highlight Sheet colour picker in the Navigator context menu and `Edit` menu (rendering in Navigator/Gallery and `.pzfx` round-trip already exist).
- [x] **Diverging colour-map centring (`FD19`; `figure-design.md` `F4.13`, `F5.10`):** Store an optional reference `center` (default `0`, `None` for `LegacyV1` graphs under `F2.11`), map diverging ramps symmetrically over `center ± half_width` (with zero-half-width fallback to `0.5` over `center ± 1`), label the centre on diverging colour bars, and align the existing one-sided advisory in `crates/chart/src/advisory.rs` with `center`.
- [x] **Layout gutters (`F6.3`) & reverse legend order:** Support independent row and column grid gutters in `LayoutSpec` / `page_layout.rs` and add a reverse-legend-order toggle in `LegendSpec` / Graph Inspector.
- [x] **`ResultSheet` snapshot freezing:** Add `frozen: bool` to `ResultSheet` (following `DataSheet::frozen`, with forward schema migration), skip frozen result recomputation in `crates/engine/src/dag/recalc.rs` while surfacing clear upstream-changed status, and enable `sheet.freeze`/`sheet.unfreeze` and Freeze UI controls on `ResultSheet` (leaving `GraphSheet` snapshot freezing deferred in `R24.2`).

### R34.15 Linear `ReplicateFitMode`, contingency ratios and safe archive live recompute
Owner: claimed: r34-15, 2026-12-16, branch feature/R34.15-linear-replicates-contingency-ratios · Status: partial (`.prism` corpus promotion deferred pending local `.prism` corpus run) — branch `feature/R34.15-linear-replicates-contingency-ratios` · Was: spec-vs-code gap audit 2026-12-14 (promoted safe subset from `R24.3` and `.prism` interop) · Depends on: none · Gate: post-Beta (non-blocking)

Closes small self-contained statistical parity items (`D1`) and promotes the two deterministic already-mapped `.prism` analysis classes.

- [x] **Linear regression `ReplicateFitMode` (`crates/fit/src/linear.rs`, `fit_modal/`):** Support `Individual` vs `MeanY` replicate fitting on `LinearRegressionSpec` (matching `NonlinearFitSpec::replicate_fit_mode`), with pinned `D1` oracles and a desktop modal toggle.
- [x] **Contingency `1/OR`, percentage sub-tables & large-$N$ fallback (`crates/stats/src/categorical/`):** Report reciprocal odds ratio `1/OR` with inverted CI bounds, emit Row/Column/Total `%` sub-tables, and add automatic Fisher-to-Chi-square fallback with an explicit note when $N > 1{,}000{,}000$, verified with `D1` oracles.
- [ ] **Safe `.prism` live-recompute promotion (`NORMALITY_TESTS`, `NORMALIZE`):** Verify and promote the already-mapped `NORMALITY_TESTS` and `NORMALIZE` designs in `VERIFIED_ANALYSIS_DESIGNS` using the `R25.1`/`R25.6` corpus verification harness (leaving `SURVIVAL`, `NONLINEAR_REGRESSION`, and unmapped classes as read-only snapshots). *(Deferred pending local `.prism` corpus run: `translate_normalize` tests and `"NORMALIZE"` cached `data.csv` diagnostics comparison wired without fabricating corpus evidence.)*

---

## Audit systemic hardening & ratchet burn-down (R35)

Follow-up hardening items distilled from [`docs/audit/ledger.md`](audit/ledger.md) (`CB-831`–`CB-1155`) after the initial preventive gates landed in PR `#423`.

### R35.1 Remove crate-wide indexing_slicing allows in xtask and crates/fit
Owner: open · Status: todo · Was: audit systemic-guards follow-up 2026-12-15 (closes the lint escape behind `CB-899` and `CB-1145`) · Depends on: none · Gate: post-Beta (non-blocking)

Eliminate the crate-wide `#![allow(clippy::indexing_slicing)]` escapes in `xtask` and `crates/fit` so out-of-bounds panics in scanners and built-in model evaluators are caught at compile time.

- [ ] Replace unchecked slice/vec indexing in `xtask/src/` with checked `.get(...)` / iterators, switch `xtask/src/lib.rs` to `#![deny(clippy::indexing_slicing)]`, and remove `"xtask"` from `LEGACY_INDEXING_ALLOWLIST` in `xtask/src/layers/lint_policy.rs`.
- [ ] Replace unchecked slice/vec indexing in `crates/fit/src/` with checked access / iterators, switch `crates/fit/src/lib.rs` to `#![deny(clippy::indexing_slicing)]`, and remove `"crates/fit"` from `LEGACY_INDEXING_ALLOWLIST` in `xtask/src/layers/lint_policy.rs`.
- [ ] Verify with `cargo xtask layers`, `cargo test -p xtask`, `cargo test -p curvebook-fit`, and `cargo clippy -p xtask -p curvebook-fit --all-targets -- -D warnings`.

### R35.2 Migrate remaining raw hover tooltips to ui_kit::show_tooltip
Owner: open · Status: todo · Was: audit systemic-guards follow-up 2026-12-15 (burns down `MAX_RAW_HOVER_TOOLTIPS` from PR `#423`) · Depends on: none · Gate: post-Beta (non-blocking)

Replace the remaining raw `.on_hover_text(` and `.on_disabled_hover_text(` calls in `crates/ui-egui/src/` with token-styled, AccessKit-consistent `ui_kit::show_tooltip` / `ui_kit::show_tooltip_for_control` helpers.

- [ ] Migrate all remaining raw `.on_hover_text(` and `.on_disabled_hover_text(` call sites in `crates/ui-egui/src/` (outside `ui_kit/tooltips.rs`) to `ui_kit::show_tooltip*` (localizing any hardcoded English tooltip strings via `catalog.tsv`).
- [ ] Lower `MAX_RAW_HOVER_TOOLTIPS` in `xtask/src/design_tokens.rs` to `0` and verify with `cargo xtask design-tokens`, `cargo xtask i18n-report`, and `cargo test -p curvebook-ui-egui --lib`.

### R35.3 Replace production document clones in crates/ui-egui with split-field borrows
Owner: open · Status: done — branch refactor/R35.3-remove-document-clone · Was: audit systemic-guards follow-up 2026-12-15 (Pitfall #20 follow-up) · Depends on: none · Gate: post-Beta (non-blocking)

Eliminate remaining production `app.document().clone()` / `app.session.document().clone()` calls in `crates/ui-egui/src/` (especially `control_io/ui_commands/sheet_dialogs.rs` and `host_routing/command_routes.rs`) so interactive and control-driven UI actions do not deep-clone `ProjectDocument` on large workbooks.

- [x] Audit production `.document().clone()` call sites in `crates/ui-egui/src/` and refactor them to borrow `app.session.document()` alongside disjoint mutable UI fields (or read only the needed sheet IDs/scalars).
- [x] Verify with `cargo test -p curvebook-ui-egui --lib` and `cargo test -p curvebook-ui-egui --test ui_shell_suite`.

### R35.4 Burn down ALLOWED_TOO_MANY_ARGS_BASELINE with context structs
Owner: open · Status: todo · Was: audit systemic-guards follow-up 2026-12-15 (burns down `ALLOWED_TOO_MANY_ARGS_BASELINE` from PR `#423`) · Depends on: none · Gate: post-Beta (non-blocking)

Group loose positional parameters into small typed context structs across the remaining baseline files so `ALLOWED_TOO_MANY_ARGS_BASELINE` in `xtask/src/layers/lint_policy.rs` shrinks to zero.

- [ ] Refactor remaining `#[allow(clippy::too_many_arguments)]` functions in `crates/{stats,fit,transform,format,render,pdf,engine,ui-egui}` and `apps/curvebook` into typed context structs, removing each cleaned file from `ALLOWED_TOO_MANY_ARGS_BASELINE` in `xtask/src/layers/lint_policy.rs`.
- [ ] Once empty, remove `ALLOWED_TOO_MANY_ARGS_BASELINE` so `allow(clippy::too_many_arguments)` is strictly forbidden across all production code, verified by `cargo xtask layers` and workspace `clippy`.

### R35.5 Self-expiring allowlist & ratchet checks
Owner: open · Status: todo · Was: Rerun engineering audit follow-up 2026-12-16 · Depends on: none · Gate: post-Beta (non-blocking)

Make static policy allowlists and exemption comments self-expiring so cleaned-up files cannot silently leave stale escape hatches behind.

- [ ] Fail `cargo xtask layers` when any entry in `LEGACY_INDEXING_ALLOWLIST`, `ALLOWED_TOO_MANY_ARGS_BASELINE`, `ALLOWED_RAW_PROCESS_BASELINE`, `ALLOWED_RAW_AMBIENT_FS_BASELINE`, `ALLOWED_UI_IO_BASELINE`, or `xtask/file-size-baseline.tsv` is stale/unused (file no longer exists, no longer triggers the exempted pattern, or is now below the default size cap).
- [ ] Fail `cargo xtask design-tokens` on stale `// design-token-exempt:` comments (no exempted colour/size/font construct on the guarded line) and require a non-empty `: <reason>` suffix on every exemption comment.
- [ ] Reuse `WorkspaceRsCache` and `xtask/src/scan_util.rs` without adding new `xtask` subcommands, and cover stale-entry and missing-reason rejections with `xtask` unit tests.

---

## Design Philosophy implementation (R36)

Brings the shipped desktop interface in line with the adopted [Design Philosophy](design-philosophy.md) and its binding rules in [`design-language.md`](design-language.md) and [`interface-design.md`](interface-design.md); [`design-philosophy-scope.md`](design-philosophy-scope.md) describes what users get from each wave. Concrete visual and chrome defects live in [`gui-polish-inbox.md`](gui-polish-inbox.md) ([`R10.65`](#r1065-gui-polish-backlog-from-the-screenshot-loop)), paired with Wave 1 (`R36.1`), followed by Wave 2 (`R36.2`–`R36.5`), Wave 3 (`R36.6`–`R36.9`), and Wave 4 (`R36.10`–`R36.12`); out-of-scope UX ideas stay under [Parked](#parked). Every item is scoped to one pull request; GUI changes add five-stage `WorkflowRun` or `verify_egui_frame_parity` coverage plus paired `ui_screenshot` and `ui_inspect` checks ([`interface-design.md` §9.1](interface-design.md#91-known-accessibility-failure-modes)), new user-facing strings go through `crates/ui-egui/locales/catalog.tsv`, and command or asset changes pass their `cargo xtask` `--check` gates.

### R36.1 Instant chrome motion, unified scrollbars, focus rings, and multi-pane scroll ownership
Owner: open · Status: done — #508 · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none (paired with `R10.65` #5.1–#5.2) · Gate: post-Beta (non-blocking)

Closes `DPD2`, `DPD5`, and the scroll-ownership half of `ID13` (`DP3`, `DP4.1`, `DP4.4`, `I4.8`, `V2.6`, `V4.9`, `V7.3`, `V9.1`).

- [x] **Unified scrollbars (`V4.9`, `DPD2`):** update `Tokens::platform_scroll_style_for` (`crates/ui-egui/src/egui_shell/tokens.rs`) to paint muted handles (`foreground_color = false`), wire `scroll_bar_hover_thickness` (`egui_shell/layout.rs`) for an `8–10 pt` hover grab over `5–6 pt` resting bars, add a subtle macOS overlay overflow cue or brief reveal on open/resize, and remove per-pane scrollbar overrides (including the `inactive.bg_fill = border` leak) in `egui_shell/leading_dock.rs`, `egui_shell/trailing_studio/mod.rs`, `egui_shell/data_grid/multi_archetype/body.rs`, and `egui_shell/results_view.rs`.
- [x] **Instant chrome motion (`V9.1`, `DPD5`):** apply `.fade_in(false)` / `.animated(false)` (`0 ms` open, no animated scroll-to-selection) across high-frequency popovers, menus, and Command Palette (`egui_shell/command_palette.rs`, `dialogs_canvas/command_palette.rs`).
- [x] **Keyboard-only focus rings (`V2.6`, `V7.3`, `DPD5`):** stop mouse clicks from painting full-pane focus rings in `egui_shell/trailing_studio/mod.rs` (all themes) and `egui_shell/center_stage/mod.rs` (High Contrast), reserving `paint_focus_ring_snapped` for keyboard focus and the 2 pt split-pane header cue.
- [x] **Multi-pane scroll ownership (`I4.8`, `ID13`, `DPD5`):** gate wheel/trackpad scroll handlers in `egui_shell/canvas_view.rs` and frozen grid headers in `egui_shell/data_grid/shared/geometry.rs` on topmost-layer `layer_id_at` hit-testing so scrolling over `FloatingNote` overlays or popovers never hijacks the underlying canvas or grid; verify with unit tests and `ui_screenshot` + `ui_inspect`.

### R36.2 Pinned toolbar outer landmarks and bounded per-sheet middle zone
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: [`R36.1`](#r361-instant-chrome-motion-unified-scrollbars-focus-rings-and-multi-pane-scroll-ownership) · Gate: post-Beta (non-blocking)

Closes `DPD6` and `D19` (`DP2.2`, `V4.8`, `V7.7`, Decision #3).

- [ ] **Three-zone toolbar structure:** refactor `egui_shell/top_chrome/tier2_groups.rs` and `egui_shell/top_chrome/tier2_ribbon.rs` from flat sequential groups into left-pinned global landmarks (`Home`, `File`, `Undo`, `Clipboard`), one bounded contextual middle zone swapping as a unit per sheet type (Data / Info / Results / Graph / Layout), and right-pinned global landmarks (`Export`, `Pane`, `Help`, `Search`).
- [ ] **Coordinate-stable narrow overflow & chevrons:** update `egui_shell/top_bar_fit.rs` so outer landmarks never shift 2D coordinates across sheet switches or window resizes (`1440×900` down to `640×420`), render dropdown chevrons on every collapsed group picker, and verify landmark coordinate invariance with `verify_egui_frame_parity` and `ui_screenshot` + `ui_inspect`.

### R36.3 Labelled non-universal toolbar actions and unified chrome icon family
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: [`R36.2`](#r362-pinned-toolbar-outer-landmarks-and-bounded-per-sheet-middle-zone) · Gate: post-Beta (non-blocking)

Closes `DPD7`, `D20`, `D21`, and `R10.65` #4.1–#4.2 (`DP1`, `DP3`, `V7.7`, `V8.2`, `V8.7`, Decision #1).

- [ ] **Step 1 — `1.0×`/`2.0×` 12-icon A/B legibility check:** render a 12-icon A/B specimen comparing **Material Symbols Rounded `weight 500`** (`@material-symbols/svg-500`, Apache-2.0; `fill=0` Outlined at rest / `fill=1` Filled for `V8.7` selected/open states) against current chrome icons at `1.0×` and `2.0×` across Light, Dark, and High Contrast before migrating the full icon set.
- [ ] **Unified chrome icon migration (`V8.2`, `V8.7`, `D21`):** migrate all chrome icons to Material Symbols Rounded `weight 500` (`fill=0` rest / `fill=1` selected), standardize CurveBook's custom scientific SVGs on the matching `~2`-unit rounded stroke grid on `24×24`, retire Phosphor `assets/ui/icons/base/` and duplicate `*_solid.svg` assets, and update [`ASSETS.md`](../ASSETS.md) and [`ATTRIBUTION.md`](../ATTRIBUTION.md) (`cargo xtask assets`, `cargo xtask licenses`).
- [ ] **Labelled non-universal toolbar actions (`V7.7`, `D20`):** keep universal frequent actions icon-only (`Undo`, `Redo`, `Cut`, `Copy`, `Paste`, `Bold`, `Italic`, `Print`, `Delete`) and pair abstract/domain toolbar actions in `egui_shell/top_chrome/tier2_groups.rs` and `tier2_buttons.rs` with concise localized labels in `crates/ui-egui/locales/catalog.tsv` designed for `2×–3×` expansion (`cargo xtask i18n-report`, `ui_screenshot` + `ui_inspect`).

### R36.4 Menu cognitive-walkthrough cleanup, named sections, and shortcut registry hygiene
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD8` and `ID14` (`DP1`, `DP2.1`, `DP2.2`, `I2.1`, `I2.4`, `I4.3`, Decision #5).

- [ ] **Task-aligned menus & named section headers (`DP1`, `DP2.1`):** audit `Edit`, `Insert`, and `Change` in `crates/ui-egui/src/menus/menu_bar.rs` and `apps/curvebook/src/mac_menu.rs` to separate mixed task categories (eliminating architecture-mirroring groupings) and insert non-interactive named section headers inside long menus.
- [ ] **Depth-2 overflow & accurate `ui.inspect` menu state:** cap narrow-width menu overflow in `egui_shell/top_chrome/menu_parity.rs` at depth `≤ 2` (eliminating 3-level submenus) and replace the hardcoded `"modal dialog is active"` string in `record_menu_popup_response` with accurate popup-menu state reporting.
- [ ] **Shortcut registry & `AltGr` hygiene (`I2.1`, `I2.4`):** seed `file.save_as`, `edit.cut`, and `edit.copy` in `ShortcutRegistry` (`crates/ui-egui/src/menus/shortcuts.rs`) so all host shortcuts flow through the registry, eliminate Windows/Linux `Ctrl+Alt+<letter>` default bindings that clash with European `AltGr` keys, and verify menu/shortcut parity plus `cargo xtask ui-commands --check`.

### R36.5 Dialog hygiene (I5.6–I5.9), specialist staging, and slip-resistant destructive actions
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD9` and `ID15` (`DP3`, `DP4.4`, `DP5`, `I4.5`, `I5.6`–`I5.9`, `V7.4`).

- [ ] **Inline row cap (`I5.7`) & bounded disclosures (`I5.8`):** enforce the `≤ 3` short-option cap for inline horizontal radio/checkbox rows in `egui_shell/form_ctx.rs` and `egui_shell/ui_kit/choices_tabs.rs`, replacing multi-row wrapping option clouds in `egui_shell/stats_modals/two_group.rs`, `egui_shell/stats_modals/stat_params.rs`, `egui_shell/fit_modal/`, and `egui_shell/stat_anova_modal/` with vertical stacks, aligned grids, or dropdowns, and organize expanded `Advanced`/`More` disclosures into small titled sub-groups.
- [ ] **Specialist staging (`I5.6`) & disabled constraint reasons (`I5.9`):** keep the recommended default path visually primary in analysis and curve-fitting dialogs, stage specialist parameters behind disclosures with modified-count badges (zero setup *p*-values), and state the underlying statistical or structural constraint in user-intent wording via tooltip and AccessKit `disabled_reason` on every disabled control.
- [ ] **Slip-resistant destructive actions (`I4.5`, `DP4.4`):** execute `sheet.delete` immediately with Undo on zero-dependent leaf sheets (`egui_shell/leading_dock/context_menu.rs` and command dispatch), keep confirmations only for sheets with downstream dependents without binding bare `Enter` to delete, and fix `Overwrite` vs `Save As` styling in `write_conflict` (`egui_shell/app_modals/unsaved_find.rs`); verify with `WorkflowRun` tests and `ui_screenshot` + `ui_inspect`.

### R36.6 Bilingual command-palette aliases, full analysis/equation search, and persistent descriptions
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD10` and `ID16` (`DP2.3`, `I4.3`, Decisions #1 & #7).

- [ ] **Bilingual alias schema (Decision #7):** add canonical English scientific `aliases` to `UiCommandSpec` (`crates/ui-egui/src/menus/ui_commands.rs`) and paired localized `syn.<id>` rows in `crates/ui-egui/locales/catalog.tsv`, indexing both active-locale vocabulary and canonical English terms together in `crates/ui-egui/src/search_engine.rs`.
- [ ] **Full analysis & equation catalog search:** extend bilingual indexing in `search_engine.rs` and `crates/ui-egui/src/dialogs_canvas/command_palette.rs` to cover every registered analysis in `ANALYSIS_CATALOG` and every built-in equation.
- [ ] **Persistent descriptions & registry sync:** preserve brief command/method descriptions even on ellipsized rows in `crates/ui-egui/src/egui_shell/command_palette.rs`, move duplicated untranslated English disabled-reason strings into `catalog.tsv`, and regenerate `crates/mcp/src/ui_catalog.rs` and [`docs/commands.md`](commands.md) (`cargo xtask ui-commands`, `cargo xtask commands`, `cargo xtask i18n-report`).

### R36.7 In-situ term definitions with visual scent and drill-up reference links
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none (coordinates with / subsumes statistical-dialog Pass 3 scope of [`R31.10`](#r3110-hover-tooltips-for-grayed-out-items-modal-section-titles--parameter-options)) · Gate: post-Beta (non-blocking)

Closes `DPD11` and `ID17` (`DP5`, `I5.10`).

- [ ] **Definition trigger & drill-up widget (`I5.10`):** extend `egui_shell/ui_kit/tooltips.rs` and `egui_shell/ui_kit/choices_tabs.rs` with a subtle, keyboard-reachable visual scent that opens a compact, non-occluding term-definition popover paired with a drill-up link to deeper method reference context.
- [ ] **Statistical term coverage & localization:** author localized definitions in `crates/ui-egui/locales/catalog.tsv` for unfamiliar statistical terms and symbols (*Holm–Šídák*, *Geisser–Greenhouse*, *AICc*, *ROUT Q*, multiplicity radios in `egui_shell/stats_modals/stat_params.rs`, two-group test methods in `egui_shell/stats_modals/two_group.rs`, model-comparison tests and ROUT/weighting schemes in `egui_shell/fit_modal/`, and outlier dialogs); verify hover, keyboard activation, `cargo xtask i18n-report`, and `ui_inspect`.

### R36.8 Data Table non-coercion guardrails and column profiling cues
Owner: r36-8-author · Status: done — claimed: r36-8-author, 2026-12-16, branch feature/R36.8-data-table-non-coercion-profiling · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD12` ([`design-philosophy.md` §1.1](design-philosophy.md#11-the-scientists-work), `DP4`).

- [x] **Non-coercion on edit, paste & import:** make `parse_inline_cell_with_exclusion` (`egui_shell/data_grid/shared/formatting.rs`) and paste/import entry paths respect column roles and `crates/doc/src/cell.rs` typing so `Text` and `Categorical` columns never silently coerce strings (`"Na"`, `"NA"`, `"1e2"`, `"*tag"`, gene-like IDs) into numbers, dates, or exclusions; apply to new edits/imports only so saved project cells never shift.
- [x] **Revision-cached column profiling cues:** compute document-revision-cached per-column profiling summaries (missingness, mixed types, excluded/anomalous markers; zero per-frame full-table scans per [`pitfalls.md` #20](pitfalls.md#20-per-frame-egui-recomputation-full-document-scans-and-heavy-deep-clones)) and surface concise cues in `egui_shell/data_grid/headers.rs` and `egui_shell/trailing_studio/table_selection.rs`, verified with unit and `WorkflowRun` tests.

### R36.9 Cross-locale (en vs de) differential layout invariant tests and localized sanity sweeps
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: [`R36.3`](#r363-labelled-non-universal-toolbar-actions-and-unified-chrome-icon-family), [`R36.5`](#r365-dialog-hygiene-i56i59-specialist-staging-and-slip-resistant-destructive-actions), [`R36.6`](#r366-bilingual-command-palette-aliases-full-analysisequation-search-and-persistent-descriptions) · Gate: post-Beta (non-blocking)

Closes `DPD13` and `ID19` (`DP3`, `I2.4`, `V4.11`, Decision #1).

- [ ] **Differential `en` vs `de` geometry invariants:** extend `crates/ui-egui/tests/ui_shell_suite/zz_overlap_probe.rs` and `crates/ui-egui/tests/ui_shell_suite/i18n_theme.rs` to compare local widget bounding-box geometry between `en` and `de` across core workspaces, inspectors, and modals—detecting container overflow, unexpected sibling row-wrapping, and alignment-stop drift while permitting benign text growth inside spacious containers.
- [ ] **Localized `gui_sanity_sweeps`:** parameterize `crates/ui-egui/tests/ui_shell_suite/gui_sanity_sweeps.rs` to run key shell and modal sweeps in expanded (`de`) and CJK locales alongside `en`, fixing any uncovered truncation or layout drift without loosening assertions.

### R36.10 Workspace re-orientation cues and Welcome Hub project summaries
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none (coordinates with PR `#457` thumbnails and PR `#459` notice history) · Gate: post-Beta (non-blocking)

Closes `DPD14` (`DP6`).

- [ ] **Welcome Hub project summaries:** enrich recent-project entries in `egui_shell/welcome_hub/hero_recent.rs` with concise content and stale summaries (paired with embedded `.curvebook` thumbnails from `#457`) instead of bare filenames.
- [ ] **Reopen stale rollup & situated `Info` cues:** show a quiet, dismissible project-wide stale/change rollup on project reopen (`egui_shell/center_stage/bottom_banner.rs`, `egui_shell/status_footer/links.rs`, coordinating with `#459`) and surface concise situated `Info`-sheet summaries in `egui_shell/leading_dock/` and paired sheets while keeping personal resumption metadata strictly out of shared exports and methods reports.

### R36.11 Spatial 2D canvas reading order, boundary cues, and AccessKit live regions
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD15` and `ID18` (`DP7`, `I9.4`, `I9.6`).

- [ ] **Spatial reading order & boundary/overlap cues (`I9.6`):** emit AccessKit nodes from `egui_shell/canvas_view/layout_hud.rs`, `egui_shell/canvas_view/embedded_objects.rs`, and `egui_shell/canvas_view/graph_overlays.rs` in deterministic top-to-bottom, left-to-right spatial reading order rather than raw Z-order, attach relative position / boundary / overlap cues, and ensure keyboard focus never traps between canvas and Inspector.
- [ ] **AccessKit live regions (`Live::Polite`, `I9.4`, `I9.6`):** add `Live::Polite` live-region announcements in `egui_shell/center_stage/` and `egui_shell/canvas_view/` for async completions and explicit canvas edits (*which* object changed and *how*), surface them in `crates/ui-egui/src/inspect.rs`, and pin both reading order and live announcements with `ui_inspect` tests (`interface-design.md` §9.1).

### R36.12 Hold-to-engage canvas panning (Space-drag) and command-aware Undo metadata
Owner: open · Status: todo · Was: design-philosophy adoption & planning 2026-12-15 · Depends on: none · Gate: post-Beta (non-blocking)

Closes `DPD16` and the hold-to-engage half of `ID13` (`DP4.4`, `I4.8`).

- [ ] **Hold-to-engage `Space`-drag panning (`I4.8`, `DP4.4`):** implement spring-loaded `Space`-drag (A–B–A) panning in `egui_shell/canvas_view.rs` gated behind `ActiveModalKind` and `!ctx.wants_keyboard_input()` ([`pitfalls.md` #21](pitfalls.md#21-egui-consume_key-modal-stealing-and-ovenabled-gating)), keeping view navigation off the document Undo stack and returning immediately to the previous tool on release.
- [ ] **Command-aware Undo metadata (`DP4.4`):** extend `UndoEntryInner` (`crates/engine/src/undo.rs`) and `Session` commit paths (`crates/engine/src/lib.rs`) to store typed action labels and target sheet/object IDs on every undoable entry (preserving CoW sharing per [`pitfalls.md` #28](pitfalls.md#28-undobatch-snapshot-amplification-redundant-recovery-checkpoints-and-non-shared-buffers)), display the active action name in `Edit > Undo` / `Redo` (`crates/ui-egui/src/menus/menu_bar.rs` and macOS menu), and establish the metadata foundation for future object-scoped selective undo.

---

## Engine ergonomics & compiler-grade patterns (R37)

Targeted workspace ergonomics, invariant-checking, and incremental-recalculation patterns inspired by `rust-lang/rust-analyzer` (MIT/Apache-2.0). `R37.1`–`R37.3` are immediate high-ROI improvements; `R37.4`–`R37.6` are situational patterns deferred until a concrete workflow justifies them.

### R37.1 Defensive never! and always! invariant macros in curvebook-math
Owner: agent · Status: done — branch feature/R37-rust-analyzer-patterns · Was: rust-analyzer pattern review 2026-12-16 · Depends on: none · Gate: post-Beta (non-blocking)

Add zero-dependency, OS-free `never!` and `always!` macros in `curvebook-math` (`L0`) that fail loudly via `debug_assert!` in debug/test/fuzz builds while evaluating to a plain `bool` in release builds so callers take safe non-panicking fallbacks.

- [x] Add `crates/math/src/invariant.rs` exporting `never!` and `always!` (supporting bare conditions and formatted context messages) and wire it into `crates/math/src/lib.rs`.
- [x] Add unit tests covering passing invariants and `#[cfg(debug_assertions)]` panic-on-violation checks; verify with `cargo test -p curvebook-math` and `cargo clippy -p curvebook-math --all-targets -- -D warnings`.

### R37.2 Cheap-to-clone SheetId backed by Arc<str>
Owner: agent · Status: done — branch feature/R37-rust-analyzer-patterns · Was: rust-analyzer pattern review 2026-12-16 · Depends on: none · Gate: post-Beta (non-blocking)

Replace `SheetId(String)` with `SheetId(Arc<str>)` in `crates/doc/src/ids.rs` so cloning IDs across DAG edges, `RecalcReport`, `LinkRefreshWarning`, and UI caches is `O(1)` with zero heap allocations, while keeping the JSON/serde wire format and `#![forbid(unsafe_code)]` unchanged.

- [x] Switch `SheetId` to `Arc<str>` with manual `serde::Serialize` (avoiding `serde/rc`), `From<Arc<str>>`, `AsRef<str>`, and `Borrow<str>` for zero-allocation `&str` map/set lookups.
- [x] Verify with `cargo test -p curvebook-doc`, `cargo xtask schemas --check`, and `cargo xtask layers`.

### R37.3 Early-cutoff input fingerprinting in reactive DAG recalculation
Owner: agent · Status: done — branch feature/R37-rust-analyzer-patterns · Was: rust-analyzer pattern review 2026-12-16 · Depends on: none · Gate: post-Beta (non-blocking)

Fingerprint the complete computational inputs of each `UpToDate` `ResultSheet` in a non-persisted `Session`-owned cache so upstream edits that do not alter resolved inputs (notes, color tags, formatting, unanalyzed columns) return `RecomputeOutcome::Unchanged` without re-running expensive fits, ANOVAs, or downstream cascades.

- [x] Add `crates/engine/src/dag/fingerprint.rs` with a deterministic 128-bit input hasher covering `AnalysisSpec`, scoped `source_ds` data, resolved `HookSource` values, origin info constants, and control-normalisation provenance (excluding non-computational metadata).
- [x] Thread `RecalcFingerprintCache` through `Session` and `crates/engine/src/dag/recalc.rs` (clearing on undo, redo, load, and document replace; never cutting off `Dirty`/`Failed`/`Imported`/`ImportedStale`/`MonteCarloEngine`).
- [x] Add unit and integration tests proving early cutoff on non-computational and out-of-scope edits, full recomputation on analyzed-cell/spec/hook/exclusion edits, and clean invalidation across undo/redo.

### R37.4 Coverage-mark branch assertions for subtle regression tests
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational; Pitfall #25) · Depends on: none · Gate: deferred

Opportunistically adopt lightweight coverage marks (`cov_mark` or an internal `curvebook-testkit` helper, zero-cost in release builds) when writing regression tests for subtle numerical guards, statistical fallbacks, or cache-invalidation branches where output assertions alone could pass via an unrelated error path.

- [ ] Revisit when adding regression tests for non-trivial fallback/guard branches in `crates/{stats,fit,engine}`; do not retrofit existing suites.

### R37.5 Resilient error-recovering parser for the equation DSL
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational) · Depends on: none · Gate: deferred

Extend `crates/fit/src/dsl/parser.rs` with recovery token sets and partial `Error` AST nodes so the parser yields a partial syntax tree plus multiple diagnostics on incomplete input instead of stopping at the first syntax error.

- [ ] Trigger when investing in live-as-you-type equation-editor diagnostics, parameter highlighting, or inline autocomplete; preserve strict parser work/memory budgets ([`pitfalls.md` #12](pitfalls.md#12-unbounded-parser-solver-and-control-plane-budgets-and-shutdown-reply-races)).

### R37.6 Inline snapshot testing (expect-test) for structured text outputs
Owner: open · Status: deferred · Was: rust-analyzer pattern review 2026-12-16 (situational) · Depends on: none · Gate: deferred

Adopt `expect-test` (`UPDATE_EXPECT=1`) for inline reviewable snapshots of DSL AST/diagnostic dumps, `methods_report` prose, CLI/MCP JSON envelopes, and `ui.inspect` accessibility trees while keeping all `D1` numerical oracles in pinned external R/Python JSON files.

- [ ] Trigger if maintaining multi-line string assertions in `crates/{fit,engine,mcp,ui-egui}` becomes a recurring friction point in PR diffs.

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

### R10.65 GUI polish backlog from the screenshot loop
Owner: maintainers · Status: in progress (umbrella; each fix is its own PR ending in `(R10.65)`) · Was: GUI polish loop 2026-12-05; Design Philosophy pass 2026-12-13–15 · Depends on: none · Gate: none (post-Beta) · Est. note: 2–6 h per finding

Rough edges in the live GUI and screenshots (layout, styling, labels, controls, navigation; not statistics) are captured and ticked off in the [GUI polish inbox](gui-polish-inbox.md), which keeps fixed findings as the record. Landed so far: #378, #392, #393, #394, #395, #396.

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
Owner: open · Status: todo (Pass 1–2 done in `#391`; Pass 3 deferred) · Was: desktop dialog discoverability scoping 2026-12-13 · Depends on: none · Gate: post-Beta (non-blocking)

Make grayed-out/disabled controls reliably explain why they are unavailable (`I4.7`) and surface concise English-first domain hover tooltips (`U12`) on modal section headings and statistical/fitting/transform/power parameter options (Pass 1 & Pass 2; Pass 3 graph/export/import/inspector modals and `i18n` localization follow-ups remain open). Coordinates with [`R36.7`](#r367-in-situ-term-definitions-with-visual-scent-and-drill-up-reference-links) for visual scent, drill-up reference links (`I5.10`), and remaining statistical term definitions.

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

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 1; deferred post-Beta) · Gate: deferred · Est. note: 40–65 h

- [ ] Extend `AxisSpec` and `Format Axes`: general reversed axis direction, hidden axes paired with L-shaped **Scale Bars**, `First tick` starting offset, independent axis show/hide, separate Major vs. Minor gridlines, tick length, tick prefix/suffix (with sign placement) & manual decimals, `"Show INSTEAD OF regular ticks"`, hooked `AdditionalTick` (`HookSource`), reference-line z-order (`over data`), Origin Placement presets (`Lower-Left/Right`, `Upper-Left/Right`, `Custom (X0, Y0)`), graph aspect presets (`Tall`/`Wide`/`Square`), and `Format Axes > Titles & Fonts`.
- [ ] Extend `GraphSpec` and `Format Graph`: independent plot-area fill & axis color, custom user-defined named Color Schemes, bar/box/violin/shape fill patterns & hatching, per-dataset heterogeneous Grouped bar arrangements, custom bar baseline $\ne 0$, granular bar spacing %, bar/point value annotations, connecting-line `"gap at symbols"`, XY per-dataset row skipping, subset bulk editing (`Select Datasets…`), reset individual point formatting, independent canvas axis-length drag vs. proportional `Resize Graph`, and multi-table compound graph UI (`SeriesSpec::source_sheet_id`). *(Cross-file/recent-donor `ApplyStyleFrom`, `ScatterAndLine::area_fill`, and `Sheet::color_tag` moved to `R34.3`/`R34.5`/`R34.14`.)*
- [ ] Extend Heatmaps, Multivariate graphs, Survival & Post-hoc overlays: heatmap square-cell lock, cell borders, group-separator gaps, 3-stop diverging midpoint, `'×'` missing/excluded marker, and **2D categorical aggregation** (`Count`/`Mean`/`Median`/`SD`/`Sum`); optional box-plot enhancements (notched medians $m \pm 1.58 \times \text{IQR}/\sqrt{n}$ with IQR-bounds guard, $\sqrt{n}$-scaled box widths, embedded mean + 95% CI, and methods-report output of per-group $n$, whisker rule, and quartile method; Krzywinski & Altman, 2014); MV bubble sizing modes (smallest-only/largest-only/categorical, clamp-vs-omit, 3-circle & combined fill+size legends, decoupled grouping & configurable CI level on Confidence Ellipses/Convex Hulls); MV categorical summary lines / error bars / before–after strips; `Format Number at Risk Table`; CLD outside-graph/direction/numeric modes; and `PairwiseBracketSpec` custom prefix & split asterisk/text sizes.
- [ ] Heatmap leaf order and cluster gaps (`figure-design.md` `F4.14`): add optimal leaf ordering (Bar-Joseph, Gifford & Jaakkola, 2001) to `crates/stats/src/multivariate/clustering.rs` under `D1` (citation, edge cases, and a pinned SciPy `optimal_leaf_ordering` oracle in `tests/oracles/`), use it for heatmap rows, columns, and dendrograms with saved projects keeping their order (`F2.11`), draw `4 pt` gaps (or `2 pt` when cells are narrower than `4 pt`) between clusters when a cut height is set (the "group-separator gaps" above), and add the chart tests (closes `FD22`; `FD19` moved to [`R34.14`](#r3414-sheet-colour-tags-diverging-colour-map-centring-fd19-layout-gutters-and-resultsheet-freezing)).

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 6; deferred post-Beta) · Gate: deferred

- [ ] Scope snapshot freezing on graph sheets (`ResultSheet` freezing moved to [`R34.14`](#r3414-sheet-colour-tags-diverging-colour-map-centring-fd19-layout-gutters-and-resultsheet-freezing)).
- [ ] Improve figure layout with shared legends, bulk resize, panel and legend positioning, and ruler guides (separate row/column grid gutters `F6.3` and reverse legend order moved to [`R34.14`](#r3414-sheet-colour-tags-diverging-colour-map-centring-fd19-layout-gutters-and-resultsheet-freezing)).
- [ ] Add paginated Data/Info/Results table printing, pure-black print mode, cell background highlighting, extended raster/vector export formats (CMYK TIFF, 8-bit indexed RGB / PackBits TIFF, Grayscale SVG, multi-page PDF batch bundling, export-time width scaling), and lab standardization (read-only locked teaching-lab prefs, shared lab templates and equation folders, and rich application defaults beyond `settings.md`).

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. In-project pipeline application onto populated tables shipped (`R24.9`); cross-file donors are tracked in [`R34.3`](#r343-apply-analysis-pipelines-to-populated-tables-and-cross-file-donors); revisit a standalone `.cbmethod` format only if labs report a gap.

### R24.3 Workflow specification backlog & full visual parity audit (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 7; deferred post-Beta) · Gate: deferred · Est. note: 16–28 h

- [ ] Write clean-room functional specifications for remaining un-specced Series 02–06 statistical/graphing workflows (contingency `1/OR`, Row/Col/Total `%` sub-tables, $N > 1{,}000{,}000$ fallback, and linear regression `ReplicateFitMode` moved to [`R34.15`](#r3415-linear-replicatefitmode-contingency-ratios-and-safe-archive-live-recompute)).
- [ ] Complete the full visual parity audit beyond the 13-frame pilot across desktop surfaces (`egui 0.38`), recording neutral clean-room findings and triaging any actionable regressions into follow-up items.

### R24.4 Shared figure style, legacy migration & style copy
Owner: open · Status: done — #320 · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: none · Gate: post-Beta (non-blocking)

Give every graph family one shared figure style so sizes, strokes, markers, and spacing match across XY, column, grouped, survival, histogram, multivariate, and diagnostic plots (every `FD` row in [`figure-design.md` §10](figure-design.md#10-known-deviations) closed by `R24.4`). Unify on the values most families already use (`F1.6`) before changing the overall look. Remaining follow-up gaps (unread `ResolvedFigureStyle` roles, target-override preservation, `FD4` diagnostic reference renders, and desktop GUI wiring) are tracked under [`R34.2`](#r342-complete-apply-style-from-and-wire-unread-figurestyle-chart-roles), [`R34.4`](#r344-close-figure-integrity-rules-f45-f47-fd4-fd12-desktop-preflight-and-categorical-bubble-sizing), and [`R34.5`](#r345-wire-headless-graphing-layout-and-export-controls-into-the-desktop-gui).

- [x] Add one figure-style type (type, stroke, marker, and spacing roles from `figure-design.md` §2) shared by `curvebook-doc` and `curvebook-chart`, fold `FigureTypography` into it, and store it on `GraphSpec` per [`file-formats.md`](file-formats.md). Capture the `LegacyV1` profile from today's per-family literals before removing them; have the `11 -> 12` migration stamp `LegacyV1` and defer stored-value override promotion to the undoable **Update to current figure style** command supporting both single-graph and whole-project scope (`F2.11`). Prove it with a `ChartScene` geometry-equivalence test (within `1e-9 pt`) over graphs from every family and a layout page saved by the previous release: before migration, after migration, and after save and reopen.
- [x] Route every graph-family compiler in `crates/chart` through the figure style and delete the per-family size, stroke, and gap literals (core wiring landed in `#320`; remaining unread roles tracked in [`R34.2`](#r342-complete-apply-style-from-and-wire-unread-figurestyle-chart-roles)).
- [x] Make `graph.applyStyleFrom` and its dialog copy the figure style in the four groups of `F6.1` (adding the marks-and-annotations group): carry inheritance over, write explicit overrides when donor and target have different effective inherited defaults (including across graph families within `LegacyV1`), leave the 4th group uncopied when omitted by older selective calls, keep and count target overrides, test each group alone and a full copy, and regenerate `docs/commands.md` and schemas (core 4-group copy landed in `#320`; remaining override-preservation and UI gaps tracked in [`R34.2`](#r342-complete-apply-style-from-and-wire-unread-figurestyle-chart-roles)).
- [x] Change the default canvas for new graphs to single-column width (`252 × 180 pt`, `89 × 63.5 mm`) per `F6.2`, while keeping saved files' stored canvas size under `F2.11` (closes `FD3`).
- [x] Add the canonical single-column reference-render harness (initial harness landed in `#320`; remaining 12 diagnostic plot kinds and on-demand export command tracked in [`R34.4`](#r344-close-figure-integrity-rules-f45-f47-fd4-fd12-desktop-preflight-and-categorical-bubble-sizing)).
- [x] With maintainer approval for the `xtask` change, extend `cargo xtask design-tokens` to scan `crates/chart` with a ceiling that only goes down (`F2.1`) (follow-up enforcement tracked alongside [`R34.2`](#r342-complete-apply-style-from-and-wire-unread-figurestyle-chart-roles)).
- [x] **Verification:** chart-suite tests that two graph families compiled with the same figure style produce identical text sizes and stroke widths for shared roles, and an engine test that `graph.applyStyleFrom` copies every style field.

### R24.5 Shared guides, position adjustments, raster snapping & export preflight
Owner: open · Status: done — #349 · Was: figure design review 2026-12-10 ([`figure-design.md`](figure-design.md)) · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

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

### R24.10 Symlog/asinh scale verification and raincloud marker follow-ups
Owner: claimed: r24-10, 2026-12-16, branch feature/R24.10-symlog-oracles-and-raincloud-markers · Status: done — branch feature/R24.10-symlog-oracles-and-raincloud-markers · Was: code review of `feature/makie-plotting-upgrades` 2026-12-16 · Depends on: none · Gate: post-Beta (non-blocking)

Small follow-ups from reviewing the plotting upgrades branch (Raincloud, symlog/asinh scales, colour-scale bins). None blocks the branch; each is a test-rigour or consistency gap.

- [x] Restore the original absolute `< 1e-12` round-trip tolerance for the pre-existing axis scales in `crates/math/src/lib.rs`, and give `Symlog10`/`Asinh` their own documented relative tolerance, instead of loosening the shared check to `1e-11 * |u|.max(1)` for every scale (`AGENTS.md`: never loosen tolerances on existing tests).
- [x] Add an independent `D1` oracle under `tests/oracles/` for the `Symlog10` and `Asinh` forward and inverse transforms (pinned R or Python, not CurveBook's own formula), covering the linear threshold, both signs, subnormals, and values near `1e308`.
- [x] Draw Raincloud points with the series' marker shape and fill, rather than always `MarkerShape::Circle` in the stroke colour, so marker settings and Apply Graph Style carry over like they do for other column plots.
- [x] Make `ColorScale::Symlog10` (colour mapping, `crates/doc/src/graph/series.rs`) and `AxisScale::Symlog10` use the same transform: one is piecewise and the other is the smooth form, yet both are labelled "Symlog" with a linear threshold. Share one function, or name and document the two separately, and test that a colour bar and an axis with the same threshold put ticks at the same positions.

### R24.11 XY error-bar default colour, small-n policy, and multi-series legibility
Owner: open · Status: open · Was: QA screenshot review 2026-12-18 · Depends on: [`R24.4`](#r244-shared-figure-style-legacy-migration--style-copy) · Gate: post-Beta (non-blocking)

Fix overlapping multi-series XY error-bar clutter spotted during GUI QA screenshots: XY error bars currently default to solid black (`Rgba8::BLACK`) and draw wide `95% CI` bars even for `n ≤ 3` replicates (`t = 4.303`), producing an undifferentiated black fence whenever series overlap near baseline.

- [ ] Default XY error bars with `ErrorBarSpec.color == None` to the active series colour instead of `Rgba8::BLACK` (`crates/chart/src/xy/series.rs`), while preserving black error bars for saved `LegacyV1` figures (`F2.11`) and respecting explicit colour overrides.
- [ ] Align default small-sample (`n ≤ 3`) XY replicate display with [`figure-design.md` `F4.1`](figure-design.md) so default `95% CI` error bars do not blow up via `t_{0.975, df=2} = 4.303` on small-`n` tables, without overriding explicit user-chosen error bars or saved `LegacyV1` graphs.
- [ ] Review XY error-bar stroke/cap proportions and draw order when multiple series share an X coordinate, and update synthetic multi-series assay harness fixtures (`crates/ui-egui/examples/ui_harness_scenes.rs`) so demo replicates reflect realistic spread.
- [ ] **Verification:** chart-suite tests for series-coloured vs explicit-colour XY error bars, `LegacyV1` preservation, and small-`n` XY behaviour, plus a visual QA screenshot pass.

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
- **Remaining niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users (interactive GLM/Cox `ModelFormulaSpec` builder and Theoretical Distribution Plotting UI remain parked; User Equation Library, relational constraints, and everyday KM/Cox/Factorial/PCA/Clustering modal options moved to [`R34.13`](#r3413-wire-safe-r233r236-desktop-gui-controls-user-equation-library-constraints-and-stats-options)); all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute.
- **Unscheduled desktop usability tweaks:** remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- **Statistical Philosophy curve-fitting wave (Wave 4 of the [scope](statistical-philosophy-scope.md#wave-4-curve-fitting-and-doseresponse-parked-until-curve-fitting-unpins)):** parked 2026-12-13 until curve fitting unpins. Covers the ROUT all-points fit (`SPD4`; keep the all-points fit when `OutlierHandling::Eliminate` removes points and report the shift, `crates/fit/src/result.rs`), robust-fit uncertainty (`SPD10`; replace `InferenceAvailability::NotApplicableInRobustMode` after a small-sample 4PL coverage/runtime benchmark, model comparison stays disabled in robust mode), dose–response guardrails (`SP6.1`–`SP6.7`; exact dose 0 on linear-X 4PL/5PL, Sebaugh bend-point notice beside `append_midpoint_extrapolation_checks`), and fit wording (`SPD3` curve-fitting checklists, `SP6.5`, `SP6.6`).
- **Design Philosophy deferred backlog ([scope](design-philosophy-scope.md#out-of-initial-scope-deferred-backlog)):** parked 2026-12-15 so `R36.1`–`R36.12` stay shippable. Covers user-controlled toolbar customization (Decision #4), full object/sheet-scoped selective undo UI (builds on `R36.12`), persistent tweakable Layout alignment guides and hackable Layout substrates, linked cross-panel figure styles and localized style reset (builds on `R24.4`), residual sparklines (routed to the planned Visualisation Philosophy), an optional deleted/replaced analysis history appendix (needs a schema/privacy design note), and Windows/Linux `Alt` menu mnemonics.
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed (`R26.10`).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during `R26.1`; NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars (`R29.12` is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from `R10.33`):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from `R8.9`):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Deferred 2026-12-11 desktop UI & website nitpicks:**
  - Top-toolbar header polish: subtle semantic hover tint on toolbar icons + red/`error_bg` destructive hover (`#44`), and subordinating toolbar group captions (`File`, `Sheet`, …) below clickable action labels (`#45`).
  - Maybe / revisit later: `Open Example` duplication in the `File` toolbar group (`#8`), self-deprecating humor in the homepage `"We know it’s Beta."` callout (`#14a`), and splitting field-level tooltips (on left labels) from statistical enum option-definition tooltips (`#54`).
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling, and external corpus mining:** deferred post-`1.0`.
- **Color, Gradients & Print CMYK (Typst audit, parked 2026-12-16):** ICC-calibrated CMYK conversion (`moxcms` + CC0 Compact-ICC-Profile `CGATS TR 001-1995` replacing device-dependent GCR in `crates/palette/src/space.rs`), PDF `Separation` spot colors, adaptive dyadic bisection for perceptual OkLab/OkLCH gradients in SVG/PDF, and sharp-stop discrete gradients (`Gradient::sharp`). Deferred until journal print-CMYK fidelity, spot inks, or perceptual gradient banding are requested by users.
