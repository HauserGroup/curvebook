# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-12-08`):** `v0.1.0-alpha.1` (2026-11-17) and Beta releases `v0.1.0-beta.1`–`v0.1.0-beta.3` (latest `8edde39c`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273)) are shipped across GitHub Releases, the Homebrew tap ([`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta)), the Microsoft Store ([`9PJ2H7W5LDWJ`](https://apps.microsoft.com/detail/9PJ2H7W5LDWJ), [`R8.9`](history/roadmap/r8.md#r89-windows-msix-packaging--microsoft-store-distribution)), the official MCP Registry (`io.github.HauserGroup/curvebook@0.1.0-beta.3`, [`R14.5`](history/roadmap/r14.md#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta)), and `curvebook.org`. All **Beta** gates are complete (`egui 0.37` desktop shell with `65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`, schema `v11`, `15` live-recompute `.prism` designs, modern statistics & publication graphics incl. pure-Rust `.pptx`/`.docx` export, and `R28`–`R31.6` verification, declutter, and shell polish); see [`STATUS.md`](STATUS.md) and the [archive index](#completed-roadmap-items) for full commit history.

---

## How to use this file

1. **Pick & claim:** pick an unblocked item from [Order and dependencies](#order-and-dependencies), mark `Status: in progress — claimed: <handle>, branch <branch-name>` before branching, and read [`AGENTS.md`](../AGENTS.md), [`pitfalls.md`](pitfalls.md), and [`extending.md`](extending.md).
2. **One item per PR:** scope PRs to one `R<m>.<n>` item, use standard branch prefixes (`feature/`, `bugfix/`, `hotfix/`, `refactor/`, `docs/`, `test/`, `chore/`, `audit/`), and end squash PR titles with `(R<m>.<n>)`. Bug fixes outside planned work use `bugfix/issue-<N>-<slug>` and `Fixes #<N>`.
3. **Checkboxes, archiving & tables:** `- [ ]` lines track pending sub-tasks (`cargo xtask pending`); mark `- [x]` only after verification. Move completed, merged, or dropped items to [`docs/history/roadmap/`](history/roadmap/), update the [archive index](#completed-roadmap-items) and inbound links, and keep Column 1 keys unique across every table in `ROADMAP.md` and `STATUS.md` (`cargo xtask status`). Hour estimates are single-agent notes only.
4. **Architecture rules:** follow [`AGENTS.md`](../AGENTS.md) §3 (headless-first `L0`–`L5` mutations, declarative seams per [`extending.md`](extending.md), typed errors, versioned files with forward-refusal per [`file-formats.md`](file-formats.md), and `curvebook-platform` atomic writes/checked locks/bounded subprocesses).

---

## Order and dependencies

Active tracks grouped by horizon. See [earlier sequencing](history/roadmap.md#earlier-sequencing) for completed waves.

| Track | Open items | Depends on | Horizon |
|---|---|---|---|
| **Audit correctness & hardening (`R30`)** | **P1:** [`R30.10`](#r3010-explicit-nesting-guard-for-f-test-and-likelihood-ratio-model-comparisons), [`R30.11`](#r3011-likelihood-consistent-fitting-or-criteria-gating-for-predicted-response-irls-weighting), [`R30.12`](#r3012-preserve-dirty-state-after-failed-atomic-batch-with-persisted-writes) · **P2–P3:** [`R30.13`](#r3013-atomic-opensave-fingerprinting-unpacked-writer-lock-and-single-pass-save-bookkeeping), [`R30.14`](#r3014-empty-numeric-xlsx-formula-cache-detection-and-native-archive-warning-propagation), [`R30.15`](#r3015-incremental-desktop-command-journaling-for-replayable-edits), [`R30.16`](#r3016-linear-time-sheet-id-indexing-for-dependency-graph-construction) | Independent (`R30.13` builds on [`R30.1`](history/roadmap/r30.md#r301-typed-write-guard-and-file-fingerprints-across-all-save-and-export-entry-points) done) | Current focus (P1 first) |
| **Desktop shell & toolbar icons** | [`R31.7`](#r317-larger-toolbar-cells-and-anchor-buttons), [`R31.8`](#r318-material-glyphs-for-dock-footer-and-navigator-chrome) | [`R31.6`](history/roadmap/r31.md#r316-material-symbols-toolbar-glyphs-3-tone-landmarks-and-tighter-dropdowns) (done) | Current focus |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout) | [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping), [`R17.9`](history/roadmap/r17.md#r179-word-and-powerpoint-export), [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles), [`R10.33`](history/roadmap/r10.md#r1033-live-link-import-reshape-persistence--export-figure-polish) done | Current focus |
| **1.0 signing & desktop QA** | [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa) | Windows/Linux desktops for `R10.24`; Windows signing account for `R8.11` | **1.0 gate** |
| **Post-Beta polish & analysis UX** | [`R30.9`](#r309-macos-finder-open-file-delegate-binding-blocked-upstream), [`R26.12`](#r2612-one-click-sensitivity-comparison-does-the-conclusion-hold) | Independent (`R30.9` blocked on safe `winit`/`eframe` hook) | Post-Beta (non-blocking) |
| **MCP & headless automation** | [`R7.5`](#r75-mcp-20-2026-07-28-protocol-readiness) | [`R7.3`](history/roadmap/r7.md#r73-mcp-workflow-parity-proof--shared-live-window) (done) | Post-Beta (non-blocking) |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`–`v0.1.0-beta.3`) are complete; Microsoft Store ([`R8.9`](history/roadmap/r8.md#r89-windows-msix-packaging--microsoft-store-distribution)) and MCP Registry / Claude Desktop `.mcpb` setup ([`R14.5`](history/roadmap/r14.md#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta)) are live. **1.0** requires Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)), cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), and a representative macOS manual walkthrough & first-time README check ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)). Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md).

---

## Current focus — Audit correctness & hardening (R30)

Findings from the 2026-12-08 engineering review (`2484e814`, `AUD-01`–`AUD-10`), prioritized **P1 → P2 → P3**.

### R30.10 Explicit nesting guard for F-test and likelihood-ratio model comparisons
Owner: open · Status: todo · Priority: **P1** · Was: code audit 2026-12-08 (`AUD-01`) · Depends on: none · Gate: none (post-Beta)

Comparing arbitrary non-nested equation pairs (for example, a straight line versus a one-phase exponential decay) currently emits extra-sum-of-squares *F*-test and likelihood-ratio *p*-values based only on residual degrees of freedom and fit ordering, which do not establish model nesting.

- [ ] **Require explicit nesting (`crates/fit/src/solver/comparison.rs`, `crates/ui-egui/src/egui_shell/fit_modal/compare.rs`):** Require a verified nesting relationship (such as parameter sharing/constraints on the same equation or an explicit nested-pair declaration) before computing extra-sum-of-squares *F*-test or likelihood-ratio *p*-values; reject or withhold those *p*-values for non-nested equation pairs while keeping AICc comparison available.
- [ ] **Verification (`D1`):** Add regression tests in `crates/fit` and desktop fit-modal tests confirming non-nested pairs (straight line vs. one-phase decay) cannot produce *F*-test or LRT *p*-values while valid nested pairs and AICc comparisons continue to match reference values.

### R30.11 Likelihood-consistent fitting or criteria gating for predicted-response IRLS weighting
Owner: open · Status: todo · Priority: **P1** · Was: code audit 2026-12-08 (`AUD-02`) · Depends on: none · Gate: none (post-Beta)

Fixed-weight IRLS updates for predicted-response weighting do not in general maximize the Gaussian likelihood with prediction-dependent variance, so evaluating AICc, BIC, and likelihood-ratio criteria at the IRLS estimates can score a suboptimal likelihood.

- [ ] **Align likelihood and estimator (`crates/fit/src/solver/irls.rs`, `crates/fit/src/diagnostics.rs`):** Either optimize the stated prediction-dependent Gaussian log-likelihood directly when AICc/BIC/LRT are requested, or explicitly withhold likelihood-based criteria (AICc, BIC, LRT) with a typed diagnostic for fixed-weight IRLS mode.
- [ ] **Verification (`D1`):** Add an independent numerical-optimization oracle test (including the synthetic straight-line predicted-response weighting case) verifying either true maximum-likelihood optimality or consistent withholding across engine, methods report, and UI surfaces.

### R30.12 Preserve dirty state after failed atomic batch with persisted writes
Owner: open · Status: todo · Priority: **P1** · Was: code audit 2026-12-08 (`AUD-03`) · Depends on: none · Gate: none (post-Beta)

When an atomic `command_batch` fails after an earlier step wrote to disk (such as `project.save`), rolling back in-memory session state can leave the restored document diverging from the saved file while still reporting clean (`dirty: false`).

- [ ] **Mark divergent restored session dirty (`crates/engine/src/services/batch.rs`):** Retain the persisted-write failure report (`filesystem_side_effects_persisted: true`) and mark the rolled-back session dirty (and invalidate/reconcile saved fingerprint expectations) whenever in-memory project content differs from what was written to disk.
- [ ] **Verification:** Add headless engine and MCP `command_batch` regression tests reproducing the save-then-fail sequence and asserting `dirty: true` when in-memory state diverges from disk.

### R30.13 Atomic open/save fingerprinting, unpacked writer lock, and single-pass save bookkeeping
Owner: open · Status: todo · Priority: **P2–P3** · Was: code audit 2026-12-08 (`AUD-04`, `AUD-05`, `AUD-10`) · Depends on: [`R30.1`](history/roadmap/r30.md#r301-typed-write-guard-and-file-fingerprints-across-all-save-and-export-entry-points) (done) · Gate: none (post-Beta)

Tighten the shared open/save fingerprint and write-guard path so opened bytes, fingerprints, and unpacked directory commits cannot race or perform redundant hashing passes.

- [ ] **Per-project writer lock for unpacked saves (`AUD-04`, `crates/engine/src/path_policy.rs`, `crates/format/src/archive/unpacked.rs`):** Hold a per-project writer lock across reconciliation, external-change fingerprint verification, staging, and atomic commit of `.curvebook.d` unpacked saves so concurrent writers cannot contend over shared staging or recovery state.
- [ ] **Single-snapshot open fingerprint (`AUD-05`, `crates/engine/src/cmd/project.rs`, `crates/engine/src/lib.rs`):** Derive the baseline archive fingerprint directly from the exact bytes read by the project loader rather than capturing a second path-based snapshot after loading.
- [ ] **Eliminate redundant post-save hash pass (`AUD-10`, `crates/engine/src/lib.rs`):** Install the writer-provided fingerprint directly during save bookkeeping instead of rereading and hashing the newly written file before overwriting it with the writer's fingerprint.
- [ ] **Verification:** Add concurrency, external-modification race, and single-pass fingerprint regression tests across packed and unpacked saves/opens.

### R30.14 Empty numeric `.xlsx` formula-cache detection and native archive warning propagation
Owner: open · Status: todo · Priority: **P2–P3** · Was: code audit 2026-12-08 (`AUD-06`, `AUD-07`) · Depends on: [`R17.6`](history/roadmap/r17.md#r176-report-xlsx-formulas-without-stored-results) (done) · Gate: none (post-Beta)

Ensure spreadsheet and native archive loader warnings are never dropped or under-reported.

- [ ] **Fix empty numeric `.xlsx` formula cache accounting (`AUD-06`, `crates/format/src/xlsx.rs`):** Count only usable typed cached values as stored formula results, and emit `MissingCachedValue` warnings when a numeric formula cell has an empty `<v/>` / blank cache that imports as an empty cell.
- [ ] **Propagate native archive loader warnings on desktop open (`AUD-07`, `crates/format/src/registry.rs`, `apps/curvebook/src/desktop_host/file_ops.rs`):** Preserve packed and unpacked native archive loader warnings through `FormatRegistry` adapters and desktop startup / OS-open flows alongside existing engine normalization warnings.
- [ ] **Verification:** Add format-suite regression tests for four-formula `.xlsx` workbooks with empty numeric caches and desktop-host tests verifying native archive loader warnings surface in startup/open banners.

### R30.15 Incremental desktop command journaling for replayable edits
Owner: open · Status: todo · Priority: **P2** · Was: code audit 2026-12-08 (`AUD-08`) · Depends on: [`R17.11`](history/roadmap/r17.md#r1711-keep-desktop-edits-recoverable-when-the-journal-write-fails) (done) · Gate: none (post-Beta)

With crash recovery attached, the desktop intent path currently clones session state and writes a full-project checkpoint after a mutation (~4.49 s median on 1M cells in a test-profile in-memory probe, excluding disk sync and UI snapshot).

- [ ] **Use incremental command journal entries (`apps/curvebook/src/desktop_host/session.rs`):** Append replayable desktop edits to the command journal instead of checkpointing the entire project on the UI thread, preserving rollback-safe error semantics from [`R17.11`](history/roadmap/r17.md#r1711-keep-desktop-edits-recoverable-when-the-journal-write-fails) and reserving full checkpoints for non-replayable boundaries or bounded compaction.
- [ ] **Recovery-enabled perf guard (`crates/ui-egui/tests/anova_and_1m_perf.rs` / `apps/curvebook/tests/`):** Add a desktop performance regression test measuring single-edit latency on a 1M-cell project with crash recovery enabled, plus crash-replay verification of journaled edits.

### R30.16 Linear-time sheet-ID indexing for dependency graph construction
Owner: open · Status: todo · Priority: **P3** · Was: code audit 2026-12-08 (`AUD-09`) · Depends on: none · Gate: none (post-Beta)

Dependency graph construction currently resolves each sheet by linearly scanning sheet vectors, causing quadratic scaling with sheet count (~0.45 ms at 100 sheets, ~3.05 ms at 400 sheets in test-profile probes before analysis runs).

- [ ] **Index sheets once per build (`crates/engine/src/dag/topo.rs`, `crates/doc/src/project.rs`):** Build a single `SheetId` lookup index per graph construction pass and reuse adjacency data where practical to achieve linear-time DAG construction.
- [ ] **Verification:** Add correctness and scaling regression tests in `crates/engine` covering multi-hundred-sheet projects with cross-sheet dependencies and verifying identical topological ordering.

---

## Current focus — Desktop shell placement & navigation (R31)

### R31.7 Larger toolbar cells and anchor buttons
Owner: open · Status: todo · Was: ribbon icon handoff 2026-12-06 · Depends on: [`R31.6`](history/roadmap/r31.md#r316-material-symbols-toolbar-glyphs-3-tone-landmarks-and-tighter-dropdowns) (done) · Gate: none

- [ ] Adopt the handoff's `22 pt` glyphs in `36 pt` cells and `60 × 76 pt` labelled anchor buttons for Save, Paste, and Analyze (`D17`), updating the toolbar grid test, the `F5.3` top-chrome budget, and collapse fitting.

### R31.8 Material glyphs for dock, footer, and navigator chrome
Owner: open · Status: todo · Was: ribbon icon handoff 2026-12-06 · Depends on: [`R31.6`](history/roadmap/r31.md#r316-material-symbols-toolbar-glyphs-3-tone-landmarks-and-tighter-dropdowns) (done) · Gate: none

- [ ] Move the remaining duotone chrome to Material Symbols, then delete `IconPalette::toolbar_duotone`, the duotone registry column, the Solar subset, and the unused Phosphor `*-duotone.svg` files.

---

## Current focus — Lab & office interoperability

### R17.8 Import OpenReadout plate reads with well provenance
Owner: open · Status: todo · Depends on: [`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) (done) · Gate: none (post-Beta)

Start with a single selected endpoint read from a 96- or 384-well plate. OpenReadout decodes the instrument export offline. CurveBook reviews the layout, imports the measurements, and owns the downstream analyses and figures. Each imported sheet represents one plate and read, and each measured cell can be traced to its well after reopening the project.

- [ ] **Pin the handoff.** Verify versioned JSON from OpenReadout's [`info`](https://openreadout.github.io/openreadout/reference/commands/info.html) and [`table`](https://openreadout.github.io/openreadout/reference/commands/table.html) on two export families (one 96-well, one 384-well). Specify the supported envelope version, source fingerprint, plate/table and read selectors, geometry, well ID, raw value, units, optional layout labels, and warnings. Check reported row counts against the fetched rows so truncation cannot look like missing wells. Pass saved JSON into CurveBook and acquire any missing metadata explicitly at export or import.
- [ ] **Map and preview.** Match by canonical well ID (`A1` → `A01`) within the selected plate/read. Preview the geometry, channel or wavelength, units, populated wells, and warnings. Enter or confirm geometry when the export is ambiguous. Reuse `.cbplate` for a reviewed layout with roles, groups, concentrations, and replicates. Show embedded labels alongside the chosen layout and surface conflicts for review. Keep missing or unreadable values empty, preserve measured zeroes, and reject duplicate or out-of-range wells and unsupported schema versions.
- [ ] **Import through the engine.** Reuse the mapping behind `table.importPlateMap` for headless and desktop use. Make confirmation one undoable operation. Preserve raw values and use CurveBook's existing analyses for blank correction or aggregation when chosen. Reuse `PlateCellOrigin` for cell-to-well mapping and persist a sheet-level import record with the source label and fingerprint, OpenReadout tool/schema versions, plate/read selection, units, applied layout, and warnings. Show plate/read alongside the existing **Source well** tooltip. Follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas) for any new persisted fields.
- [ ] **Prove the round trip.** With synthetic JSON fixtures derived from the public contract, verify exact values and source wells for shuffled, sparse 96- and 384-well reads, including the same well ID on different plates or reads. Check rejection before mutation, undo/redo, sorting, stale-origin removal after editing a value, and `.curvebook` save/reopen. Run a headless and a five-stage desktop workflow using the same expected mapping. Smoke-test the two real export families locally and record OpenReadout versions and any fields lost in transit.

Kinetic and spectral reads can follow once the endpoint path is verified. Extend provenance to identify the acquisition point or explicitly selected reduction window before mapping those reads.

---

## 1.0 release gate

### R8.11 Windows Authenticode signing (after Beta)
Owner: maintainers · Status: in progress · Was: split from `R8.10` 2026-11-18 · Depends on: maintainer Windows signing account; [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: **1.0** · Est. note: 4–8 h + account setup

Beta ships unsigned Windows installers (no `WINDOWS_CERTIFICATE*` / `AZURE_*` secrets exist yet).

- [x] Guarded Windows signing steps in [`.github/workflows/release.yml`](../.github/workflows/release.yml) with `github.event_name != 'schedule'` (2026-11-18).
- [ ] Create the protected `release` environment with required reviewers and move Apple + Windows signing credentials into it (never repository-wide secrets; deferred from Beta while all collaborators are admins). *(from R8.10)*
- [ ] Maintainer: set up Windows code signing (Azure Trusted Signing or CA cert with hardware/cloud-held key; prefer OIDC scoped to the `release` environment over stored secrets) and wire the `windows` job to use that environment for non-scheduled, non-Alpha runs.
- [ ] Authenticode-sign `curvebook.exe`, `curvebook-cli.exe`, and every `.msi` (`x64`, `arm64`) with RFC 3161 timestamps, verify every signature in CI (`signtool verify /pa` or `Get-AuthenticodeSignature`), and fail closed when credentials are missing on non-Alpha runs.
- [ ] Verify on clean Windows 11 `x64`/`arm64` machines ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)) that the signed `.msi` shows the CurveBook publisher, record SmartScreen/Smart App Control behaviour, and update [`releasing.md`](release/releasing.md), [`get-started.md`](reference/get-started.md), and the release-notes template.

### R10.24 Windows & Linux desktop GUI smoke QA (1.0 gate)
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, and `R17.3` cross-OS checks 2026-12-02; absorbed `R17.9` `.pptx`/`.docx` desktop smoke-test 2026-12-08) · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Cross-platform render baseline (`R29.14` / `R29.15`):** Linux `1.0×` and `2.0×` renders (`docs/images/*.png` and `1280×800`, `1440×600`, `640×420` across `Light`/`Dark`/`HighContrast`) passed [`design-language.md` §12](design-language.md#12-visual-review-checklist) review in [`R29.14`](history/roadmap/r29.md#r2914-close-out-screenshots-step-counts-and-visual-review), and [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) (`R29.15`) runs green across Linux, macOS, and Windows; review and record the final macOS and Windows `1.0×`/`2.0×` render artifacts as the cross-platform visual baseline.
- [ ] **Windows 11:** run the smoke walkthrough on `x64` from the `.msi` at 100% and 200% scaling (and `arm64` where hardware is available), including interactive vector/bitmap clipboard paste into Word/PowerPoint/Illustrator (from archived [`R17.2`](history/roadmap/r17.md#r172-downstream-vector-and-document-export-interoperability)), opening exported `.pptx`/`.docx` files in PowerPoint/Word/LibreOffice (from archived [`R17.9`](history/roadmap/r17.md#r179-word-and-powerpoint-export)), and an idle Task Manager CPU/GPU sanity check (from archived [`R17.3`](history/roadmap/r17.md#r173-real-hardware-idle-power-and-large-project-responsiveness-pass)).
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling, open exported `.pptx`/`.docx` files in LibreOffice (from archived [`R17.9`](history/roadmap/r17.md#r179-word-and-powerpoint-export)), and run an idle `powertop` / system-monitor sanity check.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 (right-sized for 1.0 on 2026-12-02) · Depends on: [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) (done) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), manual menu-path check (`R10.50`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [x] Verified signed/notarized macOS launch on `v0.1.0-beta.3` (including primary recovery-journal isolation from PR `#243`, 2026-12-08).
- [ ] **Desktop (1.0):** Run and record **10–15 representative end-to-end journeys** on the signed macOS RC build ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), covering each core table archetype, dose-response fit + live cell edit, microplate/AUC import, page layout, real native open/save/export dialogs (including opening exported `.pptx`/`.docx` files from archived [`R17.9`](history/roadmap/r17.md#r179-word-and-powerpoint-export) in Word/PowerPoint/LibreOffice), clipboard paste into Word/PowerPoint/Illustrator, print preview, and crash recovery. File regressions against new `R10` items.
- [x] **README inspection (1.0, from [`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)):** Scored [`README.md`](../README.md) against the [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12) text-applicable U guidelines (`U2`, `U3`, `U5`, `U7`–`U12`), the download-to-first-result path, and terms-before-explanation; applied fixes and recorded the inspection table in [`STATUS.md`](STATUS.md#readme-inspection-r1013) (2026-12-08).

---

## Ongoing polish & deferred backlog

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review
Owner: open · Status: todo (demoted from **1.0** gate to ongoing community review on 2026-12-02) · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Gate: none (ongoing)

**Scope note:** Shipped non-English locales carry honest `[Draft]` markers in the UI picker until reviewed by native speakers; they do not block `1.0`. Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) stays unlikely and unscheduled behind `"en"` fallback in `normalize_beta_gui_locale`.

- [ ] Review remaining shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`; `es` signed off 2026-12-02 in PR #147, `da` signed off 2026-12-02) incrementally with native speakers, apply terminology/scientific-register fixes, remove `[Draft]` markers as each locale is signed off, and update [`docs/evidence/localization.md`](evidence/localization.md).

### R30.9 macOS Finder open-file delegate binding (blocked upstream)
Owner: open · Status: blocked · Was: code audit 2026-12-04 (`CB-183`, sole remaining open finding when `docs/audit/` was retired 2026-12-08) · Depends on: safe `NSApplicationDelegate` hook in `winit` / `eframe` · Gate: none (post-Beta)

The safe startup file queue, URL parser, and warm-launch routing seam landed in [`R30.4`](history/roadmap/r30.md#r304-macos-open-with-and-finder-double-click-handling) (`apps/curvebook/src/mac_menu.rs`), but actual macOS Finder double-click / Open With events (`application:openFile:` / `openURLs:`) cannot be bound while `#![forbid(unsafe_code)]` is enforced and `winit 0.30.13` / `eframe 0.37` expose no safe delegate hook.

- [ ] Bind native macOS `application:openFile:` / `openURLs:` events to the existing `R30.4` intake queue once upstream `winit` / `eframe` exposes a safe hook, and verify cold-launch and warm-launch Finder double-click on a signed macOS bundle.

### R26.12 One-click sensitivity comparison ("Does the conclusion hold?")
Owner: open · Status: todo · Was: post-Beta feature review 2026-12-07 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 1.5–2.5 weeks (ephemeral view) / 3+ weeks (persisted sheet)

A compact side-by-side sensitivity comparison for an existing analysis that answers common peer-review and lab-meeting scrutiny without manually duplicating sheets. Reuses 100% of existing `D1`-verified statistical and fitting engines with explicit, narrow perturbation pairs.

- [ ] **Explicit perturbation pairs:** Support narrow, well-defined sensitivity pairs over an existing analysis: (1) with vs. without excluded points, (2) parametric vs. nonparametric (e.g. Welch *t* ↔ Mann–Whitney), and (3) unweighted OLS vs. $1/Y^2$ weighting vs. robust Cauchy fit.
- [ ] **Ephemeral view first:** Ship as a read-only on-demand comparison command and desktop sheet/panel first (`1.5–2.5` weeks) rather than a persisted `ResultSheet` (`3+` weeks, which would require schema migration, DAG live-recompute wiring, and `R28.17` coherence coverage); revisit persistence only if users ask to save sensitivity tables inside `.curvebook` files.
- [ ] **Apples-to-apples headline extraction:** Define a typed summary schema that aligns comparable headline metrics (effect estimate/center, CI, *p*-value/decision, fit parameters/AICc) across heterogeneous result sheets without conflating incompatible statistics.
- [ ] **Partial-failure resilience:** Handle branches that fail to converge, hit singular matrices, or collapse to zero variance when un-excluding points cleanly—displaying the intact baseline alongside a typed failure reason on the failing branch.
- [ ] **Verification:** Add headless engine comparison tests (including partial-failure and zero-variance cases) and a desktop GUI test exercising the one-click entry point from an existing result sheet.

### R7.5 MCP 2.0 (2026-07-28) protocol readiness
Owner: open · Status: todo · Was: MCP protocol review 2026-12-08 · Depends on: [`R7.3`](history/roadmap/r7.md#r73-mcp-workflow-parity-proof--shared-live-window) (done) · Gate: post-Beta (non-blocking)

Prepare `curvebook-mcp` for the MCP 2.0 (`2026-07-28`) protocol revision while keeping full backwards compatibility with `2024-11-05`–`2025-11-25` stateful `initialize` clients.

- [ ] **Stateless per-request `_meta` protocol versioning:** Parse and validate per-request `_meta` protocol version metadata on incoming JSON-RPC requests and return JSON-RPC error `-32022` (`UnsupportedProtocolVersionError`) when an unsupported revision is requested, while preserving legacy `initialize` version negotiation for `2024-11-05`–`2025-11-25` clients.
- [ ] **`server/discover` capability discovery:** Implement `server/discover` returning `serverInfo`, capabilities, and supported protocol revisions without requiring a stateful `initialize` handshake.
- [ ] **Optional `io.modelcontextprotocol/tasks` extension:** Add opt-in asynchronous task support for long-running analyses, multi-curve fits, and `command_batch` executions (task submission, status/result retrieval, and cooperative cancellation) while keeping synchronous `tools/call` and mid-flight `notifications/progress` intact.
- [ ] **Verification:** Add protocol tests in `crates/mcp` covering stateless `_meta` versioning, `-32022` `UnsupportedProtocolVersionError`, `server/discover`, async task lifecycles, and `2024-11-05`–`2025-11-25` backwards compatibility.

### R24.1 Advanced graph formatting, axes, scale bars, heatmaps & multivariate visuals (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 1; deferred post-Beta) · Gate: deferred · Est. note: 40–65 h

- [ ] Extend `AxisSpec` and `Format Axes`: general reversed axis direction, hidden axes paired with L-shaped **Scale Bars**, `First tick` starting offset, independent axis show/hide, separate Major vs. Minor gridlines, tick length, tick prefix/suffix (with sign placement) & manual decimals, `"Show INSTEAD OF regular ticks"`, hooked `AdditionalTick` (`HookSource`), reference-line z-order (`over data`), Origin Placement presets (`Lower-Left/Right`, `Upper-Left/Right`, `Custom (X0, Y0)`), graph aspect presets (`Tall`/`Wide`/`Square`), and `Format Axes > Titles & Fonts`.
- [ ] Extend `GraphSpec` and `Format Graph`: independent plot-area fill & axis color, custom user-defined named Color Schemes, bar/box/violin/shape fill patterns & hatching, per-dataset heterogeneous Grouped bar arrangements, custom bar baseline $\ne 0$, granular bar spacing %, bar/point value annotations, connecting-line `"gap at symbols"`, XY per-dataset row skipping, subset bulk editing (`Select Datasets…`), reset individual point formatting, independent canvas axis-length drag vs. proportional `Resize Graph`, multi-table compound graph UI (`SeriesSpec::source_sheet_id`), cross-file/recent-donor `ApplyStyleFrom`, and wiring dead visual fields (`ScatterAndLine::area_fill`, `KaplanMeierStep::show_all_points`, `Sheet::color_tag`).
- [ ] Extend Heatmaps, Multivariate graphs, Survival & Post-hoc overlays: heatmap square-cell lock, cell borders, group-separator gaps, 3-stop diverging midpoint, `'×'` missing/excluded marker, and **2D categorical aggregation** (`Count`/`Mean`/`Median`/`SD`/`Sum`); MV bubble sizing modes (smallest-only/largest-only/categorical, clamp-vs-omit, 3-circle & combined fill+size legends, decoupled grouping & configurable CI level on Confidence Ellipses/Convex Hulls); MV categorical summary lines / error bars / before–after strips; `Format Number at Risk Table`; CLD outside-graph/direction/numeric modes; and `PairwiseBracketSpec` custom prefix & split asterisk/text sizes.

### R24.2 Sheet freezing, figure layouts, printing & lab preferences (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 6; deferred post-Beta) · Gate: deferred

- [ ] Scope snapshot freezing on result and graph sheets.
- [ ] Improve figure layout with shared legends, bulk resize, panel and legend positioning, ruler guides, and reverse legend order.
- [ ] Add paginated Data/Info/Results table printing, pure-black print mode, cell background highlighting, extended raster/vector export formats (CMYK TIFF, 8-bit indexed RGB / PackBits TIFF, Grayscale SVG, multi-page PDF batch bundling, export-time width scaling), and lab standardization (read-only locked teaching-lab prefs, shared lab templates and equation folders, and rich application defaults beyond `settings.md`).

General-purpose drawing, Gallery contact sheets, and tiled poster printing are dropped. Reconsider applying a pipeline to populated tables or introducing a `.cbmethod` format only if labs report a gap after using templates and pipeline cloning under [`R10.37`](history/roadmap/r10.md#r1037-simplify-the-core-desktop-workflow).

### R24.3 Workflow specification backlog & full visual parity audit (post-Beta)
Owner: open · Status: deferred · Was: reference-coverage audit 2026-11-26 (Cluster 7; deferred post-Beta) · Gate: deferred · Est. note: 16–28 h

- [ ] Write clean-room functional specifications for remaining un-specced Series 02–06 statistical/graphing workflows (including contingency `1/OR` + Row/Col/Total % sub-tables + $N > 1{,}000{,}000$ automatic Fisher-to-Chi-square fallback, and linear regression `ReplicateFitMode`).
- [ ] Complete the full visual parity audit beyond the 13-frame pilot across desktop surfaces (`egui 0.37`), recording neutral clean-room findings and triaging any actionable regressions into follow-up items.

### Flow cytometry standard files (nice to have at some point)

Read the two open ISAC standards — the FCS data file (3.1 and 3.2) and the Gating-ML 2.0 gating file — and turn a folder of gated samples into an ordinary CurveBook table: one row per sample, with population counts, percentages, and channel statistics next to sample and well metadata. Existing analyses, `.cbplate` layouts, and [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) reshaping take over from there. Single events never become table rows: one file can approach `MAX_SHEET_CELLS` on its own, so FCS files stay outside the project and are referenced by path and fingerprint.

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
Owner: open · Status: deferred · Was: flow-cytometry standards scope 2026-12-03 · Depends on: [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations); builds on [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) well-ID matching · Gate: nice to have (unscheduled) · Est. note: 40–60 h

- [ ] **One engine command** (named per [`command-ids.md`](command-ids.md)) that takes FCS files, a gating file, and chosen statistics, and writes a table with one row per sample: count, % of parent, % of total, mean, median, geometric mean, CV/rCV, and percentiles of a chosen channel (quantile definitions from `crates/stats`), plus sample, well, plate, and date columns from FCS keywords.
- [ ] **Run file by file** on a background worker with progress and cancel; record source fingerprints, FCS versions, and the compensation used; warn when a source file has changed since import.
- [ ] **Join wells to a `.cbplate` layout** through the `R17.8` well-ID matching, so concentration, treatment, and replicate arrive without parsing sample names.
- [ ] **Desktop dialog:** pick the folder and gating file, preview the gate tree and per-sample event counts, choose statistics. Prove it with a headless test and a five-stage `WorkflowRun` desktop test.

---

## Parked

Items explicitly deferred, parked, or unlikely:

- <a id="r11-usable-browser-app"></a>**Browser delivery and parity (`R11`):** unscheduled; the `apps/curvebook-web` placeholder and `wasm32` shims were retired while browser delivery remains parked ([parked proposal](history/roadmap/r11.md)).
- **Virtual workspace folder & unpacked `.curvebook.d/` QoL (`R9.10`–`R9.11`):** existing `VirtualWorkspaceFolder`, `.curvebook.d/` I/O, and named checkpoints remain supported; further QoL work is deferred ([`qol-enhancements.md`](history/qol-enhancements.md)).
- **Layout placeholder frame on graph delete (`R10.32` Slice 2b):** replacing hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame is deferred.
- **Niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users; all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute ([`history/roadmap/r23.md`](history/roadmap/r23.md)).
- **Unscheduled desktop usability tweaks:** changing statistical defaults (`D1`-reviewed), remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review)).
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed ([`R26.10`](history/roadmap/r26.md#r2610-ar1-covariance-for-reml-mixed-models)).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during [`R26.1`](history/roadmap/r26.md#r261-negative-binomial-regression-for-overdispersed-counts); NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars ([`R29.12`](history/roadmap/r29.md#r2912-one-top-bar-on-macos) is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from [`R10.33`](history/roadmap/r10.md#r1033-live-link-import-reshape-persistence--export-figure-polish)):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
- **Native `arm64` Microsoft Store `.msix`/`.msixbundle` and local MSIX test self-signing (deferred from [`R8.9`](history/roadmap/r8.md#r89-windows-msix-packaging--microsoft-store-distribution)):** `x64` Store MSIX (`9PJ2H7W5LDWJ`) runs natively on x64 and via Windows 11 emulation on Windows on Arm, and native `windows-arm64.msi` ships on GitHub Releases; revisit a native `arm64` Store package if Arm Store users request it.
- **Translated READMEs, Plugin SDK / dynamic plugins, multi-project in-window document tabs / multi-window tiling, and external corpus mining:** deferred post-`1.0`.

---

## Completed roadmap items

Each milestone links to its archive file and verification records.

| Milestone archive | Completed items |
|---|---|
| [R0 Align with house principles](history/roadmap/r0.md#r0-align-with-house-principles) | [`R0.1`](history/roadmap/r0.md#r01-governance-agent--contributor-docs)–[`R0.22`](history/roadmap/r0.md#r022-supply-chain-advisory-coverage-and-focused-contributor-guides), [`R0.24`](history/roadmap/r0.md#r024-bounded-tcp-fixtures-and-staged-ci)–[`R0.36`](history/roadmap/r0.md#r036-full-workspace-gap--delta-audit-remediation-beta-gate) (`R0.6`/`R0.14`/`R0.24`/`R0.26`/`R0.28` merged into `R14.1`; `R0.32`–`R0.36` hosted checks folded into `R14.1`; `R0.27` 1.0 walkthrough in `R10.13`) |
| [R1 Workspace, numerical foundations & NIST StRD oracle](history/roadmap/r1.md#r1-workspace-numerical-foundations--nist-strd-oracle) | [`R1.1`](history/roadmap/r1.md#r11-layered-workspace--clean-room-quality-gates)–[`R1.2`](history/roadmap/r1.md#r12-ieee-754-foundations-special-functions-linear-algebra--nist-strd--d1-corpus) |
| [R2 Typed data tables, reactive DAG, persistence & legacy import](history/roadmap/r2.md#r2-typed-data-tables-reactive-dag-persistence--legacy-import) | [`R2.1`](history/roadmap/r2.md#r21-palettes-8-typed-table-archetypes-subcolumns--dependency-links)–[`R2.4`](history/roadmap/r2.md#r24-clean-room-prism--pzfx-project-import-with-authoritative-cell-budget) |
| [R3 Core biostatistics, ANOVA/REML, survival, contingency, ROC & multivariate](history/roadmap/r3.md#r3-core-biostatistics-anovareml-survival-contingency-roc--multivariate) | [`R3.1`](history/roadmap/r3.md#r31-descriptive-statistics-normality-battery-outliers--two-group-tests)–[`R3.7`](history/roadmap/r3.md#r37-cox-ph-exact-ties-per-risk-set-stability--large-span-baptistapike-cis) |
| [R4 Nonlinear regression solver, equation library & custom DSL/ODE](history/roadmap/r4.md#r4-nonlinear-regression-solver-equation-library--custom-dslode) | [`R4.1`](history/roadmap/r4.md#r41-damped-lm-solver-weighting-robustrout-shared-globals-profile-cis--aiccflrt)–[`R4.6`](history/roadmap/r4.md#r46-fitting-method-fidelity-fixes-from-the-d1-citation-pass) |
| [R5 Publication graphing, vector export & Page Layouts](history/roadmap/r5.md#r5-publication-graphing-vector-export--page-layouts) | [`R5.1`](history/roadmap/r5.md#r51-scientific-scene-compiler-rich-typography-nonlinearbroken-axes--brackets)–[`R5.4`](history/roadmap/r5.md#r54-native-binary-os-vector-clipboard-interactive-print-dialogs--live-layout-drag-snap) |
| [R6 Multiple Variables workflows, Calculated Variables & Multifactor ANOVA](history/roadmap/r6.md#r6-multiple-variables-workflows-calculated-variables--multifactor-anova) | [`R6.1`](history/roadmap/r6.md#r61--calculated-variables-role-locking--level-ordering)–[`R6.3`](history/roadmap/r6.md#r63-window-clauses-over-where-order-by-rows--conditional-aggregations) |
| [R7 Headless automation, CLI, `--control`, MCP & performance budgets](history/roadmap/r7.md#r7-headless-automation-cli---control-mcp--performance-budgets) | [`R7.1`](history/roadmap/r7.md#r71-slice-0-headless-cli---control-tcp-jsonl--mcp-server)–[`R7.4`](history/roadmap/r7.md#r74-accessible-mcp-guide-and-minimal-readme) |
| [R8 Desktop & WebAssembly live shell, localization & `1.0` hardening](history/roadmap/r8.md#r8-desktop--webassembly-live-shell-localization--10-hardening) | [`R8.1`](history/roadmap/r8.md#r81-pure-rust-uiapp-shell-software-rgba-compositor-hidpirtl-input--webworkspacehost)–[`R8.10`](history/roadmap/r8.md#r810-signed-macos-installers--download-verification-beta-gate) (`R8.5` merged into `R10.24`; `R8.10` merged), [`R8.13`](history/roadmap/r8.md#r813-older-macos-metal-device-lost-hardening--windows-console-suppression)–[`R8.14`](history/roadmap/r8.md#r814-danish-da-interface-locale) |
| [R9 Post-parity scientific quality-of-life suite](history/roadmap/r9.md#r9-post-parity-scientific-quality-of-life-suite) | [`R9.1`](history/roadmap/r9.md#r91-non-destructive-table-archetype-conversion-qol-1)–[`R9.9`](history/roadmap/r9.md#r99-live-color-vision-deficiency--grayscale-canvas-preview-qol-9), [`R9.12`](history/roadmap/r9.md#r912-categorical--continuous-table-analysis-completions-qol-12), [`R9.14`](history/roadmap/r9.md#r914-experimental-subject-randomization--random-subset-sampling-qol-14), [`R9.16`](history/roadmap/r9.md#r916-live-best-fit-tex-equation-annotations-equations-only-qol-16)–[`R9.17`](history/roadmap/r9.md#r917-extended-multivariable-clustering-glm--statistical-graphing-gui_only-acceptance-suite-qol-17); dropped `R9.13`, `R9.15` |
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.62`](history/roadmap/r10.md#r1062-fonts-and-text-sizes-that-look-right-in-the-app-and-in-graphs) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide)–[`R12.19`](history/roadmap/r12.md#r1219-search-box-on-every-page-and-the-live-search) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)–[`R14.8`](history/roadmap/r14.md#r148-capture-a-beta-compatibility-baseline) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.40`](history/roadmap/r16.md#r1640-reconcile-and-archive-landed-streamlining-items) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping), [`R17.9`](history/roadmap/r17.md#r179-word-and-powerpoint-export)–[`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (`R17.2`/`R17.3`/`R17.9` external checks folded into `R10.24`/`R10.13`; `R17.4` external trial folded into `R14.5`) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.6`](history/roadmap/r23.md#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) *(niche desktop GUI forms in `R23.3`–`R23.6` deferred)* |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.6`](history/roadmap/r25.md#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) |
| [R26 Modern statistical methods](history/roadmap/r26.md#r26-modern-statistical-methods) | [`R26.1`](history/roadmap/r26.md#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.11`](history/roadmap/r26.md#r2611-publication-grade-volcano-plots-at-omics-scale-optional) |
| [R27 Interface declutter](history/roadmap/r27.md#r27-interface-declutter) | [`R27.1`](history/roadmap/r27.md#r271-one-home-per-action-inventory-and-duplicate-control-guard)–[`R27.8`](history/roadmap/r27.md#r278-highlighted-buttons-keep-settings-turn-off-what-is-on-and-restore-styles-when-switching-back) |
| [R28 Verification guards](history/roadmap/r28.md#r28-verification-guards) | [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran)–[`R28.21`](history/roadmap/r28.md#r2821-all-entry-points-fix-checklist-and-desktop-os-smoke-qa-rows) |
| [R29 A calm, tidy desktop](history/roadmap/r29.md#r29-a-calm-tidy-desktop) | [`R29.1`](history/roadmap/r29.md#r291-graphs-open-fitted-to-their-pane-and-the-zoom-readout-tells-the-truth)–[`R29.15`](history/roadmap/r29.md#r2915-three-platform-renders-for-every-visual-change) |
| [R30 Audit P1 & high-impact correctness fixes](history/roadmap/r30.md#r30-audit-p1--high-impact-correctness-fixes) | [`R30.1`](history/roadmap/r30.md#r301-typed-write-guard-and-file-fingerprints-across-all-save-and-export-entry-points)–[`R30.8`](history/roadmap/r30.md#r308-startup-error-dialog-deduplication-and-headless-display-guard) |
| [R31 Desktop shell placement & navigation](history/roadmap/r31.md#r31-desktop-shell-placement--navigation) | [`R31.1`](history/roadmap/r31.md#r311-docs-first-shell-placement--design-language-amendment)–[`R31.6`](history/roadmap/r31.md#r316-material-symbols-toolbar-glyphs-3-tone-landmarks-and-tighter-dropdowns) |
