# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-12-04`):** `v0.1.0-alpha.1` (2026-11-17) and `v0.1.0-beta.1` (2026-11-30, `9b69691`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273), Homebrew tap [`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta)) are shipped; all **Beta** gates are complete. The `egui 0.37` desktop GUI (`65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`), `.pzfx`/`.prism` interop (`15` live-recompute designs, `R25.5` Probe Set E, schema `v11` project merging), `R23` analytical breadth, `R26.1`–`R26.11` modern statistical methods & graphics (`ec77630`, `6f4f857`), `R28.1` methods-report fallback & null-boundary checks (`e900a9f`), `R10.43`–`R10.55` usability & Studio i18n fixes (`3999652`), `R10.59`–`R10.62` design specs, modern chrome, typography & controls (`28fcab7`, `4cf1a741`), `R27.1`–`R27.8` desktop interface declutter & screenshots (`4cf1a741`), `R29.1`–`R29.15` calm, tidy desktop overhaul ([`r29.md`](history/roadmap/r29.md#r29-a-calm-tidy-desktop)), `R12.15` tutorial, `R17.10`–`R17.11` undo grouping & recovery-journal rollback (`b8e9df1`), the complete `R16.1`–`R16.40` streamlining & test-compaction track (`924` Rust files, `661,885` SLOC = `430,727` prod / `230,353` test, `4,025` tests + `18` proptests via `cargo xtask stats --exact`, `77` files ≥ 2,000 lines after `R16.37` splits and [`R16.38`](history/roadmap/r16.md#r1638-measure-then-decide-on-splitting-ui-egui) timings closeout), WASM retirement (`bceb57b`), the 2026-12-02 PR/hotspot audit (`b4ec4f4`) and 2026-12-03 oracle/Wave 2 audit remediation (`a96e7a9`, `2ef7666`), `R14.5` `.mcpb` packaging, and the live Pages site (`curvebook.org`) are on `main`.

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
| **Desktop usability & docs finish** | [`R10.56`](#r1056-keyboard-navigation-and-accessible-cells-in-results-tables)–[`R10.58`](#r1058-desktop-notices-that-stay-with-their-project-and-work-with-screen-readers) | [`R10.44`](history/roadmap/r10.md#r1044-settings-first-analyze-flow-usability-u3)–[`R10.55`](history/roadmap/r10.md#r1055-translate-studio-inspector-labels-and-catch-silent-english-fallbacks), [`R10.59`](history/roadmap/r10.md#r1059-make-the-design-specs-exact-single-sourced-and-checkable)–[`R10.62`](history/roadmap/r10.md#r1062-fonts-and-text-sizes-that-look-right-in-the-app-and-in-graphs), [`R27.1`](history/roadmap/r27.md#r271-one-home-per-action-inventory-and-duplicate-control-guard)–[`R27.8`](history/roadmap/r27.md#r278-highlighted-buttons-keep-settings-turn-off-what-is-on-and-restore-styles-when-switching-back), [`R29.1`](history/roadmap/r29.md#r291-graphs-open-fitted-to-their-pane-and-the-zoom-readout-tells-the-truth)–[`R29.15`](history/roadmap/r29.md#r2915-three-platform-renders-for-every-visual-change), [`R12.15`](history/roadmap/r12.md#r1215-tutorial-first-desktop-getting-started-page-and-tutorial-writing-rule), [`R17.10`](history/roadmap/r17.md#r1710-group-repeated-small-edits-into-one-undo-step)–[`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (done) | Current focus |
| **Audit P1 & correctness fixes (`R30`)** | [`R30.1`](#r301-typed-write-guard-and-file-fingerprints-across-all-save-and-export-entry-points) (write guard & fingerprints), [`R30.2`](#r302-analytic-off-scale-line-clipping-and-hidden-point-warnings-in-xy-charts) (off-scale XY clipping), [`R30.3`](#r303-typed-comparison-bracket-target-identity-source-fingerprinting-and-effective-alpha-stars) (bracket identity, fingerprints & stars), [`R30.4`](#r304-macos-open-with-and-finder-double-click-handling) (macOS Open With; GUI), [`R30.5`](#r305-design-faithful-monte-carlo-bootstrap-resampling) (bootstrap unit), [`R30.6`](#r306-preserve-subject-identity-and-prevent-slot-shift-collisions-in-tidy-long-import) (tidy-long identity), [`R30.7`](#r307-second-launch-isolated-recovery-journal-fallback) (second launch; desktop) | Independent except `R30.7` after `R30.1`; pairs with `R28` guards (`R30.3` ∥ `R28.19`, `R30.5` → `R28.15`, `R30.6` → `R28.18`) | Current focus |
| **Verification guards (`R28`)** | [`R28.3`](#r283-oracle-rules-in-developmentmd-and-cimd) (pilot & rules) → [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit) (testkit loader) → [`R28.6`](#r286-move-stats-oracles-to-case-files) ∥ [`R28.7`](#r287-move-math-fit-transform-chart-and-engine-oracles-to-case-files) (migrate & close `D1` gaps; both also after [`R28.5`](#r285-inventory-and-classify-every-oracle-value) inventory) → [`R28.8`](#r288-regenerate-under-pinned-versions-and-reconcile) (regenerate) → [`R28.11`](#r2811-weekly-oracle-regeneration-workflow) (weekly workflow); [`R28.9`](#r289-generated-case-sets-for-high-risk-routines) after `R28.4`; [`R28.10`](#r2810-relation-tests-that-need-no-oracle) after `R28.4` and `R28.5`; [`R28.12`](#r2812-oracle-source-guard-in-cargo-xtask-citations) case-file check after `R28.4`, full comment & gap guard after `R28.6` and `R28.7`; plus audit preventive guards [`R28.13`](#r2813-stateful-sessionexecute-project-invariant-fuzzer)–[`R28.21`](#r2821-all-entry-points-fix-checklist-and-desktop-os-smoke-qa-rows) (`R28.16` after `R28.15`) | Builds on [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran)–[`R28.2`](history/roadmap/r28.md#r282-r-461-oracles-and-glm-dfbetas-with-pearson-residuals) (done) | Current focus |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout), [`R17.9`](#r179-word-and-powerpoint-export) (`.docx`/`.pptx`), [`R10.33`](#r1033-live-link-import-reshape-persistence--export-figure-polish) | Independent; [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) done | Current focus |
| **1.0 signing, QA & MCP publish** | [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta) | Next public release for `R14.5`; Windows/Linux desktops for `R10.24` | **1.0 gate** |
| **Microsoft Store (MSIX)** | [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution) | Packaging independent; submission needs `R10.13`, `R10.24` | Separate channel |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Flow cytometry standard files** | [`R17.13`](#r1713-read-fcs-31-and-32-flow-cytometry-files) (FCS) → [`R17.14`](#r1714-compensation-and-cytometry-display-transforms) (transforms) → [`R17.15`](#r1715-read-gating-ml-20-gates-and-assign-events-to-populations) (Gating-ML) → [`R17.16`](#r1716-population-statistics-tables-from-fcs-files-and-a-gating-file) (statistics tables) | Chain in order; `R17.16` builds on [`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (done) and [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) | Nice to have at some point |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`) are complete. **1.0** requires Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)), cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), a representative macOS manual walkthrough & first-time README check ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)), and MCP Registry publication ([`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta)). Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md).

---

## Current focus — Desktop usability, docs & undo polish

### R10.56 Keyboard navigation and accessible cells in results tables
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 14–20 h

A results cell's AccessKit name is its value alone, or `R{n}C{m}` when empty (`record_result_cell_meta` in `crates/ui-egui/src/egui_shell/results_view.rs`), so a screen reader hears a number without its row or column. The table has no arrow-key handling (only `Ctrl+PageUp`/`PageDown` to switch tabs), so selection and range copy need a pointer. Which rows are visible after collapsing sections is worked out separately in the render loop, `visible_row_index_for_raw_row`, and `expand_section_containing_row`.

**Files:** `crates/ui-egui/src/egui_shell/results_view.rs`, `crates/ui-egui/src/dialogs_canvas/` (`copy_result_table_to_clipboard`), `crates/ui-egui/src/lib.rs` (`copy_active_result_selection_tsv`).

- [ ] Add one visible-row mapping (raw row index plus section flag, honouring collapsed sections) and use it for drawing, Find scrolling, and keyboard movement, deleting the separate copies.
- [ ] Add keyboard navigation: arrow keys, `Shift`+arrow range extension, `Home`/`End`, and `PageUp`/`PageDown`, moving by visible row and scrolling the target cell into view.
- [ ] Expose table semantics through AccessKit (`accesskit_node_builder`, as in `widgets.rs`): column and row header roles, row and column indices, a cell label combining column header, row label, and value, and the selected state.
- [ ] Copy the selected range in visible-row terms. Decide and record whether hidden rows inside a collapsed section are copied (recommended: no, copy what is shown).
- [ ] Test through a human-path test: a keyboard range selection across a scroll boundary, copied and checked against the headless result. Add a unit check of the AccessKit cell and header labels.

### R10.57 Project Navigator tree: Left/Right keys and expanded state
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 8–12 h

`handle_navigator_keyboard` in `crates/ui-egui/src/egui_shell/leading_dock.rs` handles only Up and Down, and moves the active sheet, so section headers cannot take keyboard focus and Left/Right do nothing. Section headers report `WidgetInfo::selected(Role::TreeItem, …, !collapsed)`, so assistive technology hears "selected" when a section is open. Collapse state is split between `app.nav.folders[].collapsed` (sections) and the dock-local `nested_collapsed_parents` (nested sheets).

**Files:** `crates/ui-egui/src/egui_shell/leading_dock.rs`, the `app.nav` navigator model, `UiIntent::ToggleNavigatorSection`.

- [ ] Hold section and nested-sheet expansion in one tree state (recommended: move `nested_collapsed_parents` into `app.nav`), and use it for drawing the disclosure triangle, keyboard handling, and accessibility.
- [ ] Add a Navigator focus cursor that can rest on a section header or a sheet; only landing on a sheet changes the active sheet. Right expands a collapsed item or moves to its first child; Left collapses an expanded item or moves to its parent.
- [ ] Report expansion with AccessKit `set_expanded` on section headers and nested parents (as in `widgets.rs`), and stop reporting it as selection.
- [ ] Test through a human-path test that walks headers and sheets by keyboard, collapses and expands a section, and checks the AccessKit expanded state.

### R10.58 Desktop notices that stay with their project and work with screen readers
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 8–12 h

A save failure, analysis failure, or export warning should stay with the project that produced it, and the user should be able to hear, copy, or dismiss it without losing their place. Today the desktop keeps one notice for the whole app (`status_banner`, `status_banner_remediation`, `status_banner_copied_text` in `apps/curvebook/src/gui_window.rs`), cleared on every window switch (`on_active_window_switched`) and before every menu dispatch. Each window's `UiApp` holds a second copy (`canvas_dialogs.status_banner`) that `adopt_figure_export_warning` moves into the app-wide one each frame. After a batch, the current text is passed back through the setter even when nothing new happened, which resets **Copied**. Severity is guessed from a text prefix, colours are fixed RGB values, and a fixed analysis is matched by message prefix. The Dismiss button's accessible name is "×", and nothing is announced.

**Files:** `apps/curvebook/src/gui_window.rs`, `apps/curvebook/src/desktop_host/mod.rs`, `crates/ui-egui/src/dialogs_canvas/` (`canvas_dialogs` notice state), `crates/ui-egui/src/egui_shell/{welcome_hub.rs,status_footer.rs}`, `crates/ui-egui/src/inspect.rs`.

- [ ] **One notice per window.** Keep a single per-window notice on `UiApp` (where the Welcome Hub and `ui.inspect` already read it), and delete the app-wide fields and the per-frame `adopt_*` move. The status footer stops drawing it outside the Welcome Hub (keeping the `R0.36` no-duplicate rule). Every setter takes the window that started the action (menu actions, native file dialogs, GUI intent batches, clipboard, drag-and-drop). Graphics-device errors use a separate notice owned by the host.
- [ ] **Lifetime.** A newer notice replaces the current one for that window, **Dismiss** clears it, and a successful retry clears only the failure it resolved. Switching windows, opening menus, and unrelated successful actions leave it in place. The Welcome Hub's inline file-open and template errors keep working.
- [ ] **Notice value.** Event ID, severity (info, warning, error) set where the notice is created, message, optional recovery text, and an optional operation or result-sheet key for clearing on retry. Clean export summary = info, export with warnings = warning, failed save or analysis = error. Theme tokens replace the fixed colours; keep the "first error plus localized count of more" format. Publish only on a new outcome, so a re-published notice no longer resets **Copied**.
- [ ] **Announcements and actions.** One AccessKit live node carrying message and recovery text: polite for summaries and warnings, assertive for failures that block the requested action. Key it to the event ID so a repaint or returning to a window stays silent, while a repeated failure with the same text is announced again. **Copy** and **Dismiss** use their localized labels as accessible names; Copy includes the recovery text; Dismiss returns focus to the previous control if it still exists.
- [ ] **Tests (three, extending existing suites).** A two-window host test in `apps/curvebook/src/gui_window/tests.rs` (an export warning in one window and a save failure in the other survive switching; dismissing one leaves the other). Extend `status_banner_toast_surfaces_remediation_multi_error_batch_and_localized_actions` to check severity per outcome, retry clearing, and the AccessKit output (one live node, silent on repaint, fresh on repeat, Copy/Dismiss names). Extend `failed_nonlinear_fit_unblocks_parameters_and_toast_stays_above_modal_and_copyable` to check Copy and Dismiss are reachable by keyboard while Parameters is open.
- Out of scope: a history or queue of several notices per window, macOS Notification Center delivery, and a recorded VoiceOver walkthrough (an optional spot check after merge).

---

## Current focus — Audit P1 & high-impact correctness fixes (R30)

High-ROI correctness fixes prioritized from the 2026-12-03/04 code audit (`docs/audit/2026-12-03-ledger.md`) to stop silent data loss, corrupted saves, and wrong published figures. Findings `CB-179`–`CB-188` referenced below should be appended to `docs/audit/2026-12-03-ledger.md` when claimed. Broad structural rewrites (full typed-status migration and full link-ownership refactoring) remain deferred until these targeted slices land. Items `R30.4` and `R30.7` are strictly desktop-GUI/OS-shell work; `R30.1`–`R30.3`, `R30.5`, and `R30.6` are headless core (`platform`, `doc`, `stats`, `transform`, `engine`, `chart`) with thin UI wiring where noted.

### R30.1 Typed write guard and file fingerprints across all save and export entry points
Owner: open · Status: todo · Was: code audit 2026-12-03/04 (`CB-089`, `CB-179`, `CB-180`, `CB-181`) · Depends on: none · Gate: none · Est. note: 12–20 h

Save and export paths can overwrite an open project with another format, clear the unsaved flag on non-native exports, or silently clobber external file changes because overwrite checks are not enforced at one shared write boundary.

**Files:** `crates/platform/src/`, `crates/engine/src/{cmd/project.rs,services/formats.rs}`, `crates/mcp/src/`, `apps/curvebook/src/gui_window.rs`, `crates/ui-egui/src/`.

- [ ] Add a typed write guard with file-identity/mtime/content fingerprints at the single `curvebook-platform` / `curvebook-engine` write choke point so desktop save, CLI, headless MCP, and live-attach MCP all enforce identical overwrite and external-modification checks.
- [ ] Refuse overwriting the open project with another format and ensure export or Save As to another format never clears the open project's dirty state (`CB-089`, `CB-179`–`CB-181`).
- [ ] Surface typed write-conflict errors cleanly in `ui-egui` / `apps/curvebook` with explicit overwrite confirmation only when intentional.
- [ ] Add regression tests covering external modification detection, cross-format overwrite refusal, dirty-flag preservation, and all four save/export entry points.

### R30.2 Analytic off-scale line clipping and hidden-point warnings in XY charts
Owner: open · Status: todo · Was: code audit 2026-12-04 (`CB-188`) · Depends on: none · Gate: none · Est. note: 6–10 h

When a user sets a manual axis range on an XY graph, off-scale points can drop connecting line segments instead of clipping cleanly at the plot boundary, leaving misleading gaps in every export format.

**Files:** `crates/chart/src/xy/mod.rs`, `crates/chart/tests/`.

- [ ] Project out-of-range XY line vertices without dropping them and without using `map_clamped` (which bends slopes along axis borders); clip segments analytically (Liang–Barsky / Cohen–Sutherland against `plot_rect` per axis segment, respecting broken-axis gaps from `CB-131` and guarding non-positive log-axis values or extreme outliers so SVG/PDF/EMF/PNG backends never receive huge or non-finite coordinates).
- [ ] Suppress off-scale point markers while keeping clipped connecting line segments, and emit a structured hidden-point `ChartWarning`.
- [ ] Add automated headless tests across SVG, PDF, EMF, and PNG exports covering manual axis ranges, broken axes, and log-axis clipping.

### R30.3 Typed comparison-bracket target identity, source fingerprinting, and effective-alpha stars
Owner: open · Status: todo · Was: code audit 2026-12-03 (`CB-107`, `CB-158`, `CB-160`, `CB-061`, `CB-062`) · Depends on: none · Gate: none · Est. note: 12–18 h

`find_matched_index` in `brackets_cld.rs` falls back to matching a flat synthetic comparison index against grouped bar keys, drawing two-way ANOVA brackets between the wrong bars (`CB-107`). Live brackets, CLD overlays, opt-in fit summary cards (`CB-061`), and live figure tables (`CB-062`) also look up results by ID without verifying source identity (`CB-158`), and summary stars hardcode a 5% threshold instead of the comparison's effective alpha (`CB-160`).

**Files:** `crates/doc/src/{graph.rs,result.rs}`, `crates/stats/src/anova/`, `crates/engine/src/cmd/analysis/`, `crates/chart/src/column_grouped/brackets_cld.rs`, `crates/chart/tests/`.

- [ ] Give `PairwiseComparisonRecord` / `PairwiseBracketSpec` typed target identity (column index vs `(row, col)` cell vs unplottable marginal main effect) and remove the raw synthetic-index fallback in `find_matched_index`.
- [ ] Bind live brackets, CLD overlays, fit summary cards, and live figure tables to `(source_sheet_id, analysis_fingerprint)` so retargeting or removing a selected tab invalidates or warns instead of drawing another study's marks or silently substituting a different tab (`CB-158`, `CB-061`, `CB-062`).
- [ ] Compute bracket significance stars from the comparison record's effective rejection threshold rather than hardcoded 5% (`CB-160`).
- [ ] Verify with `ChartScene` assertions on two-way Grouped ANOVA (Interleaved and Separated arrangements), `analysis.retargetData`, and 95% → 99% confidence changes.

### R30.4 macOS Open With and Finder double-click handling
Owner: open · Status: todo · Was: code audit 2026-12-04 (`CB-183`) · Depends on: none · Gate: none · Est. note: 4–8 h

Strictly desktop-GUI / macOS OS-shell work: double-clicking a project file in Finder or using macOS Open With can silently open an empty window because the macOS open-file delegate event is not wired into startup and active-window routing.

**Files:** `apps/curvebook/src/{mac_menu.rs,gui_window.rs,main.rs}`, `docs/release/desktop-smoke-qa.md`.

- [ ] Wire the macOS `application:openFile:` / `openURLs:` delegate hook with a startup queue for cold launches before session/window initialization completes.
- [ ] Handle warm-launch open requests cleanly: open in a new window or trigger the unsaved-changes prompt (`CB-018`) rather than silently discarding dirty edits.
- [ ] Verify manually on macOS (cold launch, warm launch clean, warm launch dirty) and record in `docs/release/desktop-smoke-qa.md`.

### R30.5 Design-faithful Monte Carlo bootstrap resampling
Owner: open · Status: todo · Was: code audit 2026-12-03 (`CB-078`) · Depends on: none · Gate: none · Est. note: 8–14 h

The Monte Carlo bootstrap resamples each column independently on paired tables, resamples whole rows (dropping or duplicating factor levels) on Grouped tables, and resamples replicates jointly without resampling units on Nested tables (`CB-078`).

**Files:** `crates/stats/src/` (Monte Carlo / bootstrap), `crates/engine/src/`, `crates/stats/tests/core_suite/`.

- [ ] Resample the experimental unit each design implies: whole subjects (rows) for paired Column and Multiple Variables tables; replicates within each row × column cell (or subjects for repeated measures) for Grouped tables; and units followed by replicates within units for Nested tables.
- [ ] Verify with `D1` oracle tests that the bootstrap mean of paired *t* and Grouped row-factor *F* stays near the observed statistics, and register the design checks in `R28.15`.

### R30.6 Preserve subject identity and prevent slot-shift collisions in tidy-long import
Owner: open · Status: todo · Was: code audit 2026-12-03 (`CB-115`) · Depends on: none · Gate: none · Est. note: 8–12 h

Tidy-long import has two misaligned-subject bugs: `pivot_tidy_to_column` ignores `rec.replicate` and appends values in file order, scrambling paired observations; and Grouped imports shift duplicate subject readings into adjacent subcolumns belonging to other subjects (`CB-115`).

**Files:** `crates/transform/src/`, `crates/engine/src/cmd/`, `crates/engine/tests/core_suite/`.

- [ ] Align rows by `rec.replicate` subject identity in `pivot_tidy_to_column` for Column targets, reporting duplicate subject × group entries clearly.
- [ ] On Grouped targets, stop shifting duplicate subject readings into another subject's subcolumn slot; preserve subject-to-subcolumn mapping or emit a typed error/warning when collisions occur.
- [ ] Add regression tests confirming paired *t* and repeated-measures ANOVA recover exact subject differences after scrambled and duplicate tidy-long imports.

### R30.7 Second-launch isolated recovery journal fallback
Owner: open · Status: todo · Was: code audit 2026-12-04 (`CB-182`) · Depends on: [`R30.1`](#r301-typed-write-guard-and-file-fingerprints-across-all-save-and-export-entry-points) · Gate: none · Est. note: 4–8 h

Strictly desktop-app work: launching a second desktop instance fails when the primary recovery lease is already held, even though `--new-instance` already supports an isolated journal.

**Files:** `apps/curvebook/src/`, `crates/format/src/recovery.rs`, `docs/release/desktop-smoke-qa.md`.

- [ ] When the primary recovery lease is held at launch, fall back to an isolated per-instance recovery journal instead of refusing startup.
- [ ] Define crash-recovery rules for multiple isolated journals so concurrent sessions never cross-replay or silently discard edits, and show a clear concurrent-instance notice when opening a `.cbk` already open elsewhere (relying on `R30.1` write fingerprints to block silent clobber).

---

## Current focus — Verification guards (R28)

[`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran) and [`R28.2`](history/roadmap/r28.md#r282-r-461-oracles-and-glm-dfbetas-with-pearson-residuals) are done. `R28.3`–`R28.12` replace hand-copied oracle literals with checked, regenerable oracle data.

**Background (oracle review, 2026-12-04).** Many `D1` expected values were copied by hand from one-off R or Python runs into Rust literals. The inputs live twice (in the script, if there is one, and in the test), package versions are rarely recorded, and a provenance comment is the only link back to the source. Several hundred R- and Python-derived values have no committed script, and they mix R 4.5.2 and R 4.6.1. The three existing JSON oracle files are read by three different hand-written parsers. Some "oracles" are base-arithmetic transcriptions of the formula under test, so they share its mistakes. Some Python checks use packages outside a small, well-established set. Nothing reruns the oracles, so drift goes unnoticed until someone rebuilds a call by hand.

**Rules (`2026-12-04`).** `R28.3` writes these into [`development.md`](development.md#tests--numerical-verification); later items apply them.

1. **Kinds of evidence.** Every expected value has one kind:
   - `certified`: NIST StRD certified values.
   - `published`: a value from a paper, a published table or a worked example (for example the NIST/SEMATECH e-Handbook `GEAR.DAT` examples), with its citation.
   - `tool`: a black-box call to a routine someone else implemented and validated (for example `qnorm`, `t.test`, `nlme::lme`, `scipy.stats.barnard_exact`).
   - `exact`: exact or high-precision arithmetic (mpmath, Python `fractions`/`Decimal`) using a method different from CurveBook's.
   - `regression`: pins current behaviour only.

   A base-arithmetic transcription of the implementation's own formula (for example `sum(w*y)/sum(w)`), or exact arithmetic that follows the same steps, is a white-box mirror. It can only be `regression` and never satisfies `D1`; it carries a derivation note instead of a tool name.
2. **Allowed tools.** R: base R and CRAN packages locked in [`rproj.toml`](../rproj.toml)/[`rproj.lock`](../rproj.lock). Python: the standard library plus `scipy`, `statsmodels` and `mpmath` as the default set, pinned through PEP 723 metadata (exact `==` pins, pinned `requires-python`, `[tool.uv] exclude-newer`) and run with `uv run --script`. Other Python packages (`pingouin`, `scikit-learn`, `scikit-posthocs`, `networkx`) are excluded by default unless a narrowly scoped, documented PEP 723 exception is retained until an independent replacement exists. Before settling this rule in `R28.3`, run a clean-environment pilot of the existing R-to-Python generator pipeline to populate the currently empty CRAN package lists in `rproj.lock` and decide whether existing generator dependencies (such as `pandas` in `r23_transform_oracles.py` and `scikit-learn` for clustering indices) are locked or replaced. The reason is maturity and a small, pinned surface, not licence: running GPL tools as black boxes is fine.
3. **One source of truth.** Oracle data lives in per-module JSON case files under `crates/<crate>/tests/oracles/<module>.json`. Each case holds `id`, `kind`, `source` (script and section, NIST dataset, citation, or derivation note), `inputs`, `settings`, and one or more named **assertions** (sharing the case's `inputs` and `settings`, each with its own `expected` value and comparator/tolerance; a single-assertion shorthand is allowed when a case checks one value). Values support scalars, vectors, matrices, exact boolean/integer/enum outcomes, and explicit non-finite outcomes (`NaN`, `+Inf`, `-Inf`). Each file records its `generator` and the interpreter and package `versions`. Generator scripts read inputs from the case file and write expected values and `versions` back. Tests load cases through one testkit loader and keep no copied literals.
4. **Tolerances and comparators.** Each assertion stores its exact comparator and tolerance — `abs` (absolute), `rel` (expected-relative), `approx` (combined absolute + relative), `lre`, `ulp`, `exact` (booleans, integers, flags, enums), or non-finite — justified by the precision the method and the reference tool can reach. Loosening a tolerance or weakening a comparator shows up in the data diff and still needs a stated reason ([`AGENTS.md`](../AGENTS.md) testing rule 4).
5. **Disagreements.** When two oracles for the same value disagree beyond tolerance, stop and record it. Exact arithmetic breaks ties for special functions. Never resolve a disagreement by choosing whichever oracle CurveBook already matches.
6. **Value-preserving migration.** Moving a test to case files carries every literal over bit-for-bit with the same comparator and tolerance, and the PR's migration ledger verifies for each old assertion its new case/assertion id, decoded value bits, comparator, and tolerance. Migration PRs change no expected value; differences found by regenerating land in separate PRs with their cause. A real defect gets its own `issue_<N>_*` fix.
7. **No shipped-behaviour change.** `curvebook-testkit` stays a dev-dependency, generators are local or CI-only, and the regeneration workflow never gates a pull request or a release. Behaviour changes only through the bug fixes this track uncovers.
8. **No hardcoded counts** ([pitfall #2](pitfalls.md#2-hardcoded-headline-counts-going-stale)). Inventories and gap lists live in PR descriptions, not in the repository.

Out of scope for `R28`: running R or Python in the required pull-request gate, any R or Python dependency of the shipped app, and the `palette` colormap data (provenance recorded in `ASSETS.md` instead).

### R28.3 Oracle rules in development.md and ci.md
Owner: jsture · Status: in progress — claimed: jsture, branch chore/R28.3-oracle-rules-and-pilot · Was: oracle review 2026-12-04 · Depends on: none · Gate: none · Est. note: 4–6 h

Clean-environment tooling pilot plus docs. Settles the locked generator dependencies and turns the R28 rules into the contributor rule that every later item follows.

**Files:** `rproj.toml`, `rproj.lock`, `docs/development.md`, `docs/ci.md`.

- [x] **Clean-environment pilot first.** Run the existing R-to-Python generator pipeline (`crates/{fit,stats,transform}/tests/reference/*.R` and `*.py`, including `r23_transform_oracles.py`) in a clean environment (`rig` + `uv run --script`) before settling rule 2. Populate the required CRAN packages in `rproj.toml`/`rproj.lock` (currently empty `packages = []`), and decide for every non-default Python dependency (`pandas` in `r23_transform_oracles.py`, `scikit-learn` clustering metrics in `stats_blackbox_python_oracles.py`) whether it is locked under PEP 723 or scheduled for an independent replacement.
- [x] Replace the "Oracle provenance scripts" and "R oracle version" bullets in [`development.md` § Tests & numerical verification](development.md#tests--numerical-verification) with rules 1–6: the evidence kinds and the white-box mirror rule, the pilot-verified allowed tools and narrow-exception policy, case files as the single source of truth, per-assertion comparators and tolerances, disagreements, and value-preserving migration.
- [x] Document the case-file schema (fields, `kind` values, named per-assertion expectations, comparators `abs`/`rel`/`approx`/`lre`/`ulp`/`exact`/non-finite, and tolerances) and how to rerun generators: `rig run --rscript -f …` for R and `uv run --script …` for Python, then review the `git diff` of the case files.
- [x] Add a Python upgrade procedure that mirrors the R one: bump `exclude-newer` and the `==` pins deliberately, rerun every generator, compare, and update pins and case files in one change.
- [x] State that published values, NIST StRD values and derivation notes (including `exact` and hand-derived cases) are valid sources without a script, and that a test whose outside-software values have no case file gets one when it is next touched.
- [x] Add an "Oracle regeneration" section to [`ci.md`](ci.md) describing the weekly workflow from `R28.11`, its drift-comparison mode, and that it is not a required check.

### R28.4 Case-file loader and generator helpers in testkit
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.3`](#r283-oracle-rules-in-developmentmd-and-cimd) · Gate: none · Est. note: 8–12 h

**Files:** `crates/testkit/src/oracle.rs` (new), `crates/testkit/src/lib.rs`, `crates/testkit/Cargo.toml`, `crates/testkit/reference/oracle_io.{R,py}` (new), the three tests that parse JSON today, `crates/{fit,stats,transform}/tests/reference/r23_*_oracles.json`.

- [ ] Add `curvebook_testkit::oracle`: typed `CaseFile`, `Case`, `Assertion`, `Kind`, `ExpectedValue` (scalars, vectors, matrices, booleans/integers/enums, and explicit non-finite `NaN`/`+Inf`/`-Inf`), and `Comparator` (`abs`, expected-relative `rel`, combined `approx`, `lre`, `ulp`, `exact`, non-finite) read with `serde_json` from `include_str!` text, rejecting unknown fields, unknown kinds, missing sources and duplicate case or assertion ids with typed errors. Support sharing one case's `inputs` and `settings` across named assertions with distinct comparators (for example Barnard exact checking `p_value` with `rel`, `nuisance_pi` with `abs`, and `used_asymptotic_fallback` with `exact`).
- [ ] Add `assert_case` / `assert_assertion` (and helpers for scalars, vectors, matrices, exact flags/integers, and non-finite outcomes) built on the existing `metrics::{assert_close, assert_rel_close, assert_approx_eq, assert_lre_at_least, assert_ulp_le}`, preserving each comparator's exact semantics with failure messages that name the file, case id, and assertion name.
- [ ] Add shared generator I/O for R and Python (`oracle_io.R`, `oracle_io.py`): read a case file's inputs, write outputs with full precision (`%.17g`, encoding non-finite values explicitly), write interpreter and package versions, and leave every other field untouched so diffs stay small.
- [ ] Replace the three hand-written JSON readers (`JsonParser` in `lognormal_anova_kmeans_oracles.rs`, `MiniJson` in `d1_r23_6_fit_oracles.rs`, `serde_json` in `d1_formula_and_reduction.rs`) with the loader, and move the `r23_*_oracles.json` files to the case-file schema under `tests/oracles/` with a migration ledger verifying decoded value bits, comparator, and tolerance for every assertion (rule 6).
- [ ] Verify: loader unit tests for malformed, hostile, non-finite, exact, multi-comparator, and duplicate input; the three migrated suites pass unchanged.

### R28.5 Inventory and classify every oracle value
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.3`](#r283-oracle-rules-in-developmentmd-and-cimd) · Gate: none · Est. note: 4–6 h

Produces the worklist for `R28.6`–`R28.10`. The inventory lives in the PR description, not in the repository (rule 8).

- [ ] Find every outside-software or derived expected value in `crates/{math,stats,fit,transform,chart,engine}`, including `src/` unit tests and module headers:
  - `grep -rnE '(oracle|Provenance)[^:]*: *R [0-9]' --include='*.rs' crates`
  - `grep -rnE '\bR [45]\.[0-9]\.[0-9]|computed (in|with|by) R\b' --include='*.rs' crates`
  - `grep -rniE '\b(scipy|statsmodels|mpmath|pingouin|scikit|sklearn|networkx|python [0-9])' --include='*.rs' crates`
- [ ] Record each as test file, test name, call or derivation, current literal, comparator/tolerance, and kind (rule 1), and note whether a committed script reproduces it.
- [ ] Mark white-box mirrors. Each one either gets a derivation note and the `regression` kind, or is flagged for a real oracle.
- [ ] List every public `D1` routine in `crates/{math,stats,fit,transform}` that has **zero evidence** or **only `regression` evidence**, as input to `R28.6`, `R28.7`, `R28.10`, and the closeout check in `R28.12`.

### R28.6 Move stats oracles to case files
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit), [`R28.5`](#r285-inventory-and-classify-every-oracle-value) · Gate: none · Est. note: 12–18 h, one PR per group of test modules

**Files:** `crates/stats/tests/core_suite/*`, `crates/stats/src/**` unit tests with inline oracles, `crates/stats/tests/reference/*`, `crates/stats/tests/oracles/*` (new).

- [ ] Migrate in order of risk: mixed models and REML; survival and Cox; GLMs and negative binomial; MANOVA, CMH and competing risks; post-hoc tests and multiplicity; then the remaining modules.
- [ ] Give each test module one domain-named generator (or a section of an existing domain script), never `rNN_*`, wave or audit names. Rename or merge the `r18_*`/`r23_*` and overlapping scripts as they are touched.
- [ ] Drop `pingouin`, `scikit-posthocs` and `networkx` checks (rule 2) only after confirming each affected value keeps an independent allowed source, and handle clustering metrics without downgrading to white-box mirrors:
  - Tamhane T2: Welch t-tests with a Šidák adjustment in R or `scipy`.
  - Dunn's test: rank sums via `scipy.stats`.
  - Silhouette: `cluster::silhouette`.
  - Calinski–Harabasz and Davies–Bouldin: do **not** replace with base-R formula transcriptions (those are white-box mirrors and count only as `regression` under rule 1). Replace with an independent CRAN package implementation (verified under `rproj.lock`) or a published worked example, or retain a narrowly pinned `scikit-learn` PEP 723 exception until an independent replacement exists.
  - Piepho maximal letter sets: the published Piepho (2004) example.
  - Games–Howell: already covered by the R generator.
- [ ] **Close `stats` `D1` coverage gaps.** For every public `stats` routine flagged by `R28.5` as having zero evidence or only `regression` evidence, add an independent `D1` reference (`certified`, `published`, `tool`, or independent `exact`) in a case file; if no independent reference exists, document an explicit, reasoned waiver paired with `R28.10` relation/identity tests.
- [ ] Apply rule 6 throughout. Each PR's migration ledger verifies old assertion → case/assertion id, decoded value bits, comparator, and tolerance.

### R28.7 Move math, fit, transform, chart and engine oracles to case files
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit), [`R28.5`](#r285-inventory-and-classify-every-oracle-value) · Gate: none · Est. note: 10–15 h, one PR per crate

**Files:** `crates/{math,fit,transform}/tests/**`, `crates/{math,fit,transform}/src/**` unit tests with inline oracles, `crates/chart/tests/chart_suite/*`, `crates/chart/src/**` unit tests, `crates/engine/tests/core_suite/*`, `crates/chart/Cargo.toml`.

- [ ] Same pattern as `R28.6`, crate by crate. Values from published tables (for example studentized range, Dunnett, Bessel and survival-power tables) become `published` cases with their citations. Follow the `R28.3` pilot decision for `r23_transform_oracles.py`'s `pandas` window-semantics reference (either locked under PEP 723 or replaced with an independent non-pandas reference).
- [ ] Add `curvebook-testkit` to `crates/chart` as a dev-dependency for the chart oracles.
- [ ] Record the `palette` colormap provenance in `ASSETS.md` instead of moving it to case files.
- [ ] **Close `math`, `fit`, and `transform` `D1` coverage gaps.** For every public `D1` routine in those crates flagged by `R28.5` as having zero evidence or only `regression` evidence, add an independent `D1` reference (`certified`, `published`, `tool`, or independent `exact`) in a case file; if no independent reference exists, document an explicit, reasoned waiver paired with `R28.10` relation/identity tests.
- [ ] Apply rule 6 throughout, including the migration ledger verifying decoded value bits, comparator, and tolerance.

### R28.8 Regenerate under pinned versions and reconcile
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.6`](#r286-move-stats-oracles-to-case-files), [`R28.7`](#r287-move-math-fit-transform-chart-and-engine-oracles-to-case-files) · Gate: none · Est. note: 4–8 h plus any defects found

- [ ] Regenerate every case file under the pinned R (`rproj.toml`/`rproj.lock`) and the PEP 723 pins.
- [ ] Where both R and `scipy`/`statsmodels` implement a routine, compute both in the generator and flag any disagreement (rule 5).
- [ ] For every value that moves beyond its tolerance, record the cause in the PR: a version change, wrong inputs, or a CurveBook defect. Defects get their own `issue_<N>_*` fix; tolerances are not loosened to absorb differences.

### R28.9 Generated case sets for high-risk routines
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit) · Gate: none · Est. note: 8–12 h

Hand-picked cases miss the inputs that break routines. Seeded generators cover many inputs per routine in one oracle run.

- [ ] Add seeded case generators that cover random sizes, ties, unbalanced designs and near-degenerate inputs.
- [ ] Start with probability distributions and special functions, making the 2026-12-03 audit's distribution sweep permanent. Then cover two-group, ANOVA and nonparametric tests, GLMs and survival.
- [ ] Keep committed case files small and diffable. Run larger sets in the slower suites alongside the NIST StRD tests rather than in the quick test path.

### R28.10 Relation tests that need no oracle
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit), [`R28.5`](#r285-inventory-and-classify-every-oracle-value) · Gate: none · Est. note: 8–12 h

Relations cannot go stale and cannot mirror the implementation. They back up the point values.

- [ ] Add small testkit helpers and per-family checks for:
  - invariance under scaling, shifting, row order and group relabelling;
  - agreement between methods (Welch equals Student with equal variances and sizes; Tukey with two groups equals the *t*-test);
  - limits (Student *t* approaches the normal as df grows);
  - interval and *p*-value duality;
  - mathematical identities;
  - seeded null false-positive-rate and interval-coverage simulations.
- [ ] Extend the `R28.1` duality and null-boundary checks rather than duplicating them.
- [ ] Prioritise the public `D1` routines listed by `R28.5` as having zero evidence or only `regression` evidence, providing the behavioural backing required for any routine that carries an explicit `D1` waiver.

### R28.11 Weekly oracle regeneration workflow
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.8`](#r288-regenerate-under-pinned-versions-and-reconcile) · Gate: none · Est. note: 4–6 h

**Files:** `.github/workflows/oracles.yml` (new), the action-pinning test allowlist, `docs/ci.md`.

- [ ] Add `oracles.yml` only after `R28.8` has reconciled the pinned baseline, triggered by a weekly `schedule` and by `workflow_dispatch`, with `permissions: contents: read` and SHA-pinned actions. It installs the pinned R and locked CRAN packages (`rproj.toml`/`rproj.lock`), and `uv`, and runs every generator.
- [ ] Define and implement the drift check explicitly rather than failing on raw float byte diffs (for example ~2.5e-14 BLAS/platform jitter in the R stage of `transform`): compare regenerated numeric outputs against the committed case files using an explicit drift tolerance (reporting sub-tolerance float jitter separately as informational, and failing on beyond-tolerance numerical drift, missing/extra cases, or exact/non-finite mismatches), unless the workflow runs in a fixed container image where canonical byte-for-byte reproducibility is verified.
- [ ] Keep it out of the required `ci.yml` gate. A failure means drift to investigate, not a blocked pull request.
- [ ] Add the workflow to the action-pinning test allowlist and describe its drift-check mode in `ci.md`.

### R28.12 Oracle source guard in cargo xtask citations
Owner: open · Status: todo · Was: oracle review 2026-12-04 · Depends on: [`R28.4`](#r284-case-file-loader-and-generator-helpers-in-testkit) (stage 1: case-file validation); [`R28.6`](#r286-move-stats-oracles-to-case-files), [`R28.7`](#r287-move-math-fit-transform-chart-and-engine-oracles-to-case-files) (stage 2: suite-wide source-comment & gap guard) · Gate: none · Est. note: 4–6 h

Maintainer-approved on 2026-12-04 under [`AGENTS.md`](../AGENTS.md) §3 architecture rule 8: extend the existing scan, add no subcommand. Because `cargo xtask citations` runs in the required `policy` CI stage (including on docs-only PRs), enforcement rolls out in two stages so legacy comments cannot break CI mid-migration.

**Files:** `xtask/src/citations.rs`, reusing `xtask/src/scan_util.rs`.

- [ ] **Stage 1 (after `R28.4`):** validate every committed `tests/oracles/*.json` case file, failing when a case has a missing or unknown `kind`, an empty `source`, an unknown comparator, or a `tool` source whose generator script does not exist.
- [ ] **Stage 2 (after `R28.6` and `R28.7`):** scan tests and `src/` test modules in `crates/{math,stats,fit,transform,chart,engine}` and fail when an oracle comment names no case file, NIST dataset, citation, or derivation note (preserving the documented derivation-note path for `exact` and hand-derived cases).
- [ ] **Closeout criterion for `D1` coverage gaps (stage 2):** report every public `D1` routine in `crates/{math,stats,fit,transform}` with **zero evidence** or **only `regression` evidence**, and fail closed unless each has non-`regression` evidence or an explicit, reasoned allowlist entry (matching `xtask/src/citations.rs`'s existing allowlist pattern) backed by `R28.10` relation tests.
- [ ] Keep net `xtask` line growth as small as possible by reusing the existing lexer and scan helpers.

### R28.13 Stateful Session::execute project-invariant fuzzer
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 · Depends on: [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran) (done) · Gate: none · Est. note: 18–26 h

Guards the largest P1 cluster in the audit ledger (`CB-001`, `CB-007`, `CB-009`, `CB-028`, `CB-032`, `CB-034`, `CB-038`, `CB-048`, `CB-050`, `CB-059`, `CB-063`, `CB-155`, `CB-157`–`CB-159`, `CB-166`).

**Files:** `crates/engine/tests/core_suite/`, `crates/testkit/src/`.

- [ ] Build a model-based `proptest` in `crates/engine/tests/core_suite/` generating 5–15 step `Session::execute` sequences mixing cell edits, clipboard paste, CSV/linked import, archetype conversion, column rename, row insert/delete, analysis retarget/update, link refresh, project merge, and save/reload from a different working directory.
- [ ] Assert a project-wide invariant checker after every command: manual cells outside a link's exact written footprint are untouched; formulas, graph series, brackets, fit cards, and live tables never silently rebind; no `UpToDate` sheet depends on a `Dirty`, `Failed`, or blocked upstream; no `Failed` sheet retains cached bootstrap/result outputs; non-native saves/exports preserve dirty state; and operations reporting lossless preserve values, exclusions, links, and formatting.
- [ ] Track any newly exposed open ledger findings as strict `xfail` entries keyed by `CB-*` IDs so the suite runs green on everything else and turns red as soon as a tracked bug is fixed.

### R28.14 Strict wire contracts, MCP parity, and UI-to-engine option-effectivity sweeps
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 · Depends on: none · Gate: none · Est. note: 10–16 h

Guards wire drift, silent unknown keys, live-vs-headless divergence, and dead dialog controls (`CB-051`, `CB-079`, `CB-080`, `CB-089`–`CB-105`, `CB-123`, `CB-138`, `CB-146`, `CB-147`, `CB-154`, `CB-156`, `CB-168`, `CB-174`, `CB-178`).

**Files:** `crates/engine/tests/core_suite/`, `crates/mcp/tests/`, `crates/ui-egui/tests/`.

- [ ] Add an unknown-key and invalid-enum rejection sweep over all `122` registered engine commands and all MCP tools (`#[serde(deny_unknown_fields)]` at wire boundaries).
- [ ] Add a headless vs live-attach MCP response-schema parity test running a canonical script across both transports (`CB-091`).
- [ ] Add an option-effectivity sweep toggling every exposed boolean/enum knob on `AnalysisSpec` and every control in `stats_modals` on matching fixtures and asserting the resulting `AnalysisSpec` and/or `ResultSheet` changes (with a minimal explicit allowlist only for true display-only flags).

### R28.15 Statistical null-calibration, symmetry, TOST, and bootstrap-unit oracle
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 (`CB-006`, `CB-010`, `CB-057`, `CB-064`, `CB-078`) · Depends on: [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran) (done) · Gate: none · Est. note: 10–14 h

Test-only statistical calibration oracle in `curvebook-testkit` covering directional tests, TOST boundary rates, and bootstrap resampling units before enabling rank tests in `R28.16`.

**Files:** `crates/testkit/src/`, `crates/stats/tests/core_suite/`, `crates/engine/tests/core_suite/`.

- [ ] Add a `curvebook-testkit` oracle helper that enumerates all group/sign assignments (small `n`, both untied and tied) or runs seeded Monte Carlo (larger `n`) under exchangeable or symmetric nulls.
- [ ] Assert exact null rejection rates `<= alpha` on exact permutation/sign-flip paths (and documented Monte Carlo bounds separating asymptotic approximations), exact `Greater` ↔ `Less` group-swap symmetry (respecting `BrunnerMunzel` `p = P(A < B) + 0.5*P(A = B)` polarity), and one-sample reflection symmetry (`2*mu0 - x` additive; `mu0^2 / x` multiplicative).
- [ ] Include TOST null-boundary rejection checks (`CB-010`), bootstrap experimental-unit checks (`CB-078`, gated/activated alongside `R30.5`), and a `Session::execute` smoke pass covering `effective_alternative()`, `LognormalWelchT`, and `OneSampleRatioT`.
- [ ] Land green on parametric *t*, Welch, lognormal, Brunner–Munzel, and TOST first; verify locally that adding rank tests fails today (`CB-064`), then enable them in `R28.16`.

### R28.16 Pre-specified AlternativeHypothesis for rank tests and lognormal kernels
Owner: open · Status: todo · Was: code audit 2026-12-03 (`CB-064`, `CB-066`) · Depends on: [`R28.15`](#r2815-statistical-null-calibration-symmetry-tost-and-bootstrap-unit-oracle) · Gate: none · Est. note: 10–16 h

Closes `CB-064`: rank tests still accept `two_tailed: bool` and choose the smaller tail from observed data, inflating null false positives (~9% at nominal 5%).

**Files:** `crates/stats/src/{two_group/nonparametric.rs,two_group/sheet.rs,column.rs,common.rs,lognormal.rs}`, `crates/doc/src/analysis.rs`, `crates/engine/src/{cmd/analysis/compare_groups.rs,methods_report/describe_groups.rs}`, `crates/ui-egui/src/egui_shell/stats_modals/{two_group.rs,stat_params.rs}`, `docs/commands.md`, `docs/schemas/`, `docs/reference/`.

- [ ] Replace `two_tailed: bool` with `AlternativeHypothesis` (banning bool tail arguments on internal rank kernels) in `mann_whitney_u`, `mann_whitney_u_with_method`, `wilcoxon_matched_pairs`, `paired_sign_test`, `one_sample_wilcoxon`, `wilcoxon_exact_p`, and `exact_two_group_rank_sum_p`, and add `_with_alternative` variants for `one_sample_ratio_t_test` and `lognormal_welch_t_test`.
- [ ] Delete every observed-direction tail branch; preserve `Greater` ↔ `Less` symmetry across `na > nb` swaps and exact DP cell budgets via complementary `1 - P(stat < obs)` evaluation; and use signed continuity correction matching R's `wilcox.test` in asymptotic branches.
- [ ] Route `effective_alternative()` to all rank tests (keeping `TwoGroupSpec` schema unchanged), emit a checklist note when legacy `alternative: None, two_tailed: false` (including `.prism` imports) maps to `Greater`, and label two-sided CIs explicitly on one-sided result sheets (`CB-066`).
- [ ] Replace the "Two-tailed P value" checkbox with the 3-way `AlternativeHypothesis` selector for rank methods in `two_group.rs` (while hiding/disabling tail selection for strictly two-sided `KolmogorovSmirnov`), update `stat_params.rs`, `describe_groups.rs`, and `docs/reference`, regenerate schemas/commands (`cargo xtask commands`, `schemas`), and enable rank tests in `R28.15`.

### R28.17 Sub-method metamorphic and internal-coherence harness
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 (`CB-002`, `CB-003`, `CB-016`, `CB-020`, `CB-066`, `CB-070`, `CB-071`, `CB-084`, `CB-104`, `CB-112`, `CB-113`, `CB-134`, `CB-135`, `CB-145`, `CB-151`, `CB-171`, `CB-172`, `CB-177`, `CB-178`) · Depends on: [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran) (done) · Gate: none · Est. note: 24–36 h

Dev-only metamorphic + internal-coherence suite in `curvebook-testkit` driven through `Session::execute` using typed `ResultSheet::lookup_scalar` assertions rather than display-string matching.

**Files:** `crates/testkit/src/{lib.rs,metamorphic.rs}`, `crates/engine/tests/core_suite/`.

- [ ] Build `testkit::metamorphic` and one `engine` `core_suite` driver running `Session::execute` with an applicability table keyed by `(AnalysisKindId, scenario/sub-method)`, guarded by exhaustiveness checks on all `33` `AnalysisKindId::ALL` variants and core method enums (`TwoGroupMethod`, `OneWayMethod`, `ContingencyMethod`, `CorrelationMethod`, and key `NonlinearRegression` equations including `polynomial_2`/`polynomial_3`).
- [ ] Cover two-tier tame + stress-scale relations: `Shift Y`, `Scale Y` (up to `2^900` / `1e-200`), `Shift X` (`1990`, `45_000`, `1e6`, `1.7e9`), `Row permutation`, `Group swap`, split `Empty row insertion` (no-op) vs `Empty interior AR(1) timepoint` (lag increases), and `Raw replicates <-> Mean/SD/N` equivalence (`CB-070`, `CB-071`).
- [ ] Add a universal `ResultSheet` internal-coherence pass: `P < alpha` vs matching CI agreement, `AIC`/`BIC` vs reported log-likelihood and `k` (`CB-135`), finite-sample rank/permutation `P > 0` (`CB-171`), self-correlation diagonal sanity (`CB-172`), `methods_report` status honesty for `Failed`/`Imported` sheets (`CB-112`, `CB-113`), and error classification accuracy (`CB-104`, `CB-178`).
- [ ] Record any failing open findings as strict `xfail` ledger entries (`CB-*`), and start by landing the high-leverage slice (`TwoGroupMethod`, `OneWayMethod`, regression equations, `Raw <-> Mean/SD/N`) before filling all `33` kinds.

### R28.18 Data-ingestion and locale equivalence matrix
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 (`CB-038`–`CB-040`, `CB-042`, `CB-074`, `CB-075`, `CB-087`, `CB-088`, `CB-115`–`CB-119`, `CB-125`, `CB-126`, `CB-143`, `CB-175`, `CB-176`) · Depends on: none · Gate: none · Est. note: 8–14 h

Guards parser, exclusion, subject-alignment, and locale-number divergence across CurveBook's multiple ingestion and export/re-import code paths.

**Files:** `crates/engine/tests/core_suite/`, `crates/format/tests/`.

- [ ] Construct one canonical hostile fixture (quoted numbers, `+`/`-`/`=`/`@` labels, thousands separators, comma decimals, excluded cells with reasons, dates, blank rows, paired subject IDs) and push it through typed edit, clipboard paste, `importCsv`, `pasteLink`, tidy-long, plate-map, and CSV/`.pzfx` export → re-import in both `en-US` and `de-DE` locales.
- [ ] Assert identical `DataSheet` values, cell types, exclusion flags/notes, and subject alignment across paths (or an explicit warning where lossy), marking known-open findings with strict `xfail` ledger IDs.

### R28.19 Semantic ChartScene fidelity assertions
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 (`CB-015`, `CB-023`, `CB-060`, `CB-065`, `CB-107`–`CB-110`, `CB-121`, `CB-123`, `CB-136`–`CB-142`, `CB-158`, `CB-160`, `CB-161`, `CB-188`) · Depends on: none · Gate: none · Est. note: 12–18 h

Guards data-to-visual correctness on pre-raster `ChartScene` primitives and metadata, catching wrong-bar brackets, sign flips, and clipped lines that pixel snapshots miss or over-couple.

**Files:** `crates/chart/tests/`.

- [ ] Add semantic `ChartScene` assertions verifying: bracket endpoints align with named `PairwiseComparison` bar centers and stars reflect effective `alpha`; linked vs unlinked estimation plots agree on contrast sign/magnitude and survive horizontal ↔ vertical rotation; hiding an observation removes its marker, error bar, and line vertex; non-default aspect ratios and layout orientations propagate into rendered bounds; and off-scale XY line segments clip analytically at `plot_rect` without slope distortion.

### R28.20 Narrow runtime P-value method metadata and Spearman exact permutation P
Owner: open · Status: todo · Was: code audit 2026-12-03 (`CB-171`, `CB-004`, `CB-005` follow-up) · Depends on: none · Gate: none · Est. note: 8–12 h

Replaces fragile `"Exact P used"` cell scraping in `methods_report` with structured runtime P-value method metadata where methods can fall back or vary, paired with fixing Spearman correlation's small-`n` exact permutation *P* bug (`CB-171`).

**Files:** `crates/stats/src/{multivariate/correlation.rs,two_group/nonparametric.rs,anova/nonparametric.rs,column.rs,roc.rs}`, `crates/engine/src/methods_report/`.

- [ ] Add structured P-value method metadata only on tests whose method varies at runtime (Mann–Whitney, Wilcoxon, KS, Kruskal–Wallis, Brunner–Munzel, ROC, Contingency, Spearman) so `describe_groups.rs` reads typed metadata instead of scraping display cells, keeping fixed-method tests unchanged to avoid unnecessary golden-file churn.
- [ ] Implement exact/permutation Spearman *P* values for small `n` (including `|rho| = 1`, never returning `P = 0` on finite samples; `CB-171`) and validate against R `cor.test(method = "spearman")`.

### R28.21 All-entry-points fix checklist and desktop OS smoke-QA rows
Owner: open · Status: todo · Was: code audit preventive review 2026-12-04 · Depends on: none · Gate: none · Est. note: 2–4 h

Process and manual-QA guardrails preventing partial fixes (`CB-038`, `CB-039`, `CB-048`, `CB-057` → `CB-064`, `CB-089` → `CB-180`) and covering OS behaviors automated unit tests cannot observe.

**Files:** `.claude/skills/fix-issue/SKILL.md`, `.claude/skills/land-roadmap-item/SKILL.md`, `docs/release/desktop-smoke-qa.md`.

- [ ] Add a 4-row entry-point fan-out checklist to `.claude/skills/fix-issue/SKILL.md` and `.claude/skills/land-roadmap-item/SKILL.md`: (1) stat/option enum variants + `stats_modals` + `methods_report` + engine params, (2) typed edit + paste + `importCsv` + `pasteLink` + tidy-long + plate-map + `.pzfx`/`.prism` import, (3) desktop UI + CLI + headless MCP + live-attach MCP save/export, and (4) direct edit + refresh + archetype conversion + retarget + merge + save/reload.
- [ ] Add OS/windowing rows to `docs/release/desktop-smoke-qa.md` for Finder double-click (app closed, open clean, open dirty), two windows on one project, and opening/saving a read-only project or folder.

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

### R17.9 Word and PowerPoint export
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: none (post-Beta) · Est. note: 20–32 h

Scientists move figures and results into manuscripts and slide decks. Today that means exporting images one at a time or using ordinary figure Copy (`edit.copy`). This item writes `.docx` and `.pptx` files directly.

- [ ] **Slides (`.pptx`).** Export selected graphs and layouts as one slide each, with the sheet title as an optional slide title and a 16:9 or 4:3 slide size. Embed each figure as a vector EMF picture (`crates/render/src/emf.rs`) with a PNG fallback so it stays sharp when resized.
- [ ] **Documents (`.docx`).** Export selected figures with numbered captions, results sheets as native Word tables, and the methods paragraph from `methods_report.rs` as ordinary paragraphs. Keep the styling plain so it adopts the journal or lab template it is pasted into.
- [ ] **Build it in pure Rust from the public spec.** Write the minimal package parts from ECMA-376 (Office Open XML) using the existing ZIP writer (`crates/format/src/zip.rs`). Don't base templates on files saved by office applications. Keep output deterministic (fixed timestamps and part order, so the same project gives byte-identical files), and save through `curvebook-platform` atomic writes. Figures stay pictures; editable native office charts are out of scope.
- [ ] **Engine first, then GUI.** Add `export` commands per [`command-ids.md`](command-ids.md) with typed errors for empty selections and oversized output, regenerate `docs/commands.md` and the schemas, then add File ▸ Export entries and extend an export human-path workflow test.
- [ ] **Verify.** Test that every required part, content type, and relationship is present and well-formed, that output is byte-identical across runs, and that the existing ZIP reader opens it. Smoke-test locally in LibreOffice, Word, and PowerPoint (combining with the interactive clipboard paste check from archived [`R17.2`](history/roadmap/r17.md#r172-downstream-vector-and-document-export-interoperability)) and record results under `docs/evidence/`.

### R10.33 Live-link import reshape persistence & Export Figure polish
Owner: open · Status: todo · Was: import/export spec audit 2026-11-24 (trimmed 2026-12-04; legacy text-import flags, OS file-watcher, and 1-bit/BMP export moved to [Parked](#parked)) · Depends on: [`R10.29`](history/roadmap/r10.md#r1029-desktop-import-and-export-gaps-beta-gate) (done) · Gate: post-Beta · Est. note: 7–11 h

- [ ] Persist `missing_sentinels`, `filter_pattern`, `ByRows` (`values_per_row` + `wrap_after_rows` for 96/384-well plate reshapes), and `ByColumns` stacking in `ImportFilterSpec` / `ImportPlacementSpec` (`crates/doc/src/links.rs`, `crates/transform/src/import.rs`) with a forward migration and regenerated schemas so block/plate reshapes work on live-linked imports as well as static pastes.
- [ ] Complete practical `Export Figure` options (`crates/ui-egui/src/egui_shell/app_modals/export_figure.rs`, `crates/render/`, `crates/platform/`): `Grayscale` color space, `JPG` raster output, `Save as default`, and `Open folder after export` *(alpha-channel `transparent_bg` export for SVG/PNG/TIFF already landed)*.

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
Owner: maintainers · Status: in progress · Was: Beta GUI scope review 2026-11-18 (absorbed `R8.5`, `R17.2`, and `R17.3` cross-OS checks 2026-12-02) · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) (done) · Gate: **1.0**

- [x] Defined the smoke walkthrough in [`desktop-smoke-qa.md`](release/desktop-smoke-qa.md) and scoped FreeBSD as Tier 2 CLI-only (2026-11-18).
- [ ] **Cross-platform render baseline (`R29.14` / `R29.15`):** Linux `1.0×` and `2.0×` renders (`docs/images/*.png` and `1280×800`, `1440×600`, `640×420` across `Light`/`Dark`/`HighContrast`) passed [`design-language.md` §12](design-language.md#12-visual-review-checklist) review in [`R29.14`](history/roadmap/r29.md#r2914-close-out-screenshots-step-counts-and-visual-review); final macOS and Windows `1.0×`/`2.0×` renders await triggering [`.github/workflows/renders.yml`](../.github/workflows/renders.yml) (`R29.15`) after push to attach here as the cross-platform visual baseline.
- [ ] **Windows 11:** run the smoke walkthrough on `x64` from the `.msi` at 100% and 200% scaling (and `arm64` where hardware is available), including interactive vector/bitmap clipboard paste into Word/PowerPoint/Illustrator (from archived [`R17.2`](history/roadmap/r17.md#r172-downstream-vector-and-document-export-interoperability)) and an idle Task Manager CPU/GPU sanity check (from archived [`R17.3`](history/roadmap/r17.md#r173-real-hardware-idle-power-and-large-project-responsiveness-pass)).
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling, plus an idle `powertop` / system-monitor sanity check.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 (right-sized for 1.0 on 2026-12-02) · Depends on: [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) (done) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), manual menu-path check (`R10.50`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [ ] **Desktop (1.0):** Run and record **10–15 representative end-to-end journeys** on the signed macOS RC build ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), covering each core table archetype, dose-response fit + live cell edit, microplate/AUC import, page layout, real native open/save/export dialogs, clipboard paste into Word/PowerPoint/Illustrator, print preview, and crash recovery. File regressions against new `R10` items.
- [ ] **README inspection (1.0, from [`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)):** Score [`README.md`](../README.md) against an inspection checklist: the [`interface-design.md` §11](interface-design.md#11-usability-guidelines-u1u12) U guidelines that apply to text, the steps from download to a first result, and any term used before it is explained. Record the result and fixes in [`STATUS.md`](STATUS.md). No user test is required (replaces the earlier first-time-reader walkthrough, 2026-12-03).

### R14.5 MCP Bundle (`.mcpb`) and MCP Registry listing (post-Beta)
Owner: maintainers · Status: in progress (packaging, release-scan, and registry metadata landed in `4a901c7`; post-release publish & desktop client verification open; absorbed `R17.4` external client trial 2026-12-02) · Was: Maintainer request 2026-11-24 · Depends on: [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) · Gate: **1.0** · Est. note: 2–4 h

- [x] Add an `.mcpb` packaging template (`manifest.json` with `server.type: "binary"`, `args: ["mcp", "--workdir", "${user_config.workdir}"]`, `user_config` directory picker, attributed icon) and build per-platform `.mcpb` archives in `release.yml` reusing signed platform CLI binaries.
- [x] Extend `cargo xtask release-scan`, `SHA256SUMS.txt`, and Sigstore attestations to unpack, verify, and attest `.mcpb` ZIPs.
- [x] Add `server.json` discovery metadata (`packaging/mcpb/server.json.in`, rendered from a release's `SHA256SUMS.txt`) and document one-click install in [`mcp-for-beginners.md`](mcp-for-beginners.md).
- [ ] After the next public release, publish to the official MCP Registry (procedure in [`releasing.md`](release/releasing.md)) and run an end-to-end live-LLM verification inside desktop MCP clients (e.g., Claude Desktop, Cursor, Codex; from archived [`R17.4`](history/roadmap/r17.md#r174-live-llm-mcp-usability-trials-and-ergonomics-fixes)) on macOS, Windows, and Linux.

---

## Separate channels & deferred backlog

### R8.9 Windows MSIX packaging & Microsoft Store distribution
Owner: maintainers · Status: in progress · Was: Windows distribution planning (2026-11-16) · Gate: Store channel (non-blocking)

Store identity (`JakobSture.CurveBook`, `packaging/windows/store-identity.json`) is registered, hosted x64 Store package construction passed ([run `44301984148`](https://github.com/HauserGroup/curvebook/actions/runs/44301984148)), and [`docs/privacy.html`](privacy.html) is ready locally; builds/checks run on GitHub-hosted Windows runners.

- [x] Documented Store vs. self-signing ([`windows-signing.md`](release/windows-signing.md)), recorded Partner Center identity, verified hosted x64 Store MSIX construction (`MakeAppx` in run `44301984148`), and wrote [`privacy.html`](privacy.html).
- [ ] Finish Rust `xtask` MSIX packaging (`curvebook-platform` bounded subprocesses & atomic writes) for all supported architectures and optional bundle, staging desktop + CLI binaries, attributed icons, and licence notices without bundled fonts while keeping MSI outputs intact.
- [ ] Finalize the desktop package manifest with Partner Center identity, stable publisher, Store-compatible version mapping, document associations, and a tested CLI execution alias for MCP clients (keeping dev identity separate).
- [ ] Add opt-in test self-signing mode alongside Store-submission mode (manual `workflow_dispatch` Windows job creating an ephemeral runner cert, trusting only the public `.cer` for that disposable session, with no private keys published).
- [ ] Verify MSIX on GitHub-hosted Windows runners (manifest, signature/publisher, install/launch, CLI/MCP, open/save/export, upgrade/uninstall, MSI coexistence, app data outside read-only package dir, and WACK where supported).
- [ ] Add MSIX build/validation artefacts, checksums, and browser-dispatch download instructions to release CI (zero telemetry/egress; Store delivers updates; test signing kept separate from public releases).
- [ ] Complete Partner Center registration, listing/screenshots/privacy disclosures, certification submission, and record the published Store URL and a verified Store update (maintainer action).

### R8.12 Desktop RTL GUI mirroring & native-speaker translation review (1.0 gate)
Owner: open · Status: todo (demoted from **1.0** gate to ongoing community review on 2026-12-02) · Was: localization & GUI spec audit 2026-11-24; RTL scope revised 2026-11-27 · Gate: none (ongoing)

**Scope note:** Shipped non-English locales carry honest `[Draft]` markers in the UI picker until reviewed by native speakers; they do not block `1.0`. Arabic (`ar`) and Hebrew (`he`) desktop GUI mirroring (along with `fa`/`ur`) stays unlikely and unscheduled behind `"en"` fallback in `normalize_beta_gui_locale`.

- [ ] Review remaining shipped non-English LTR/CJK `[Draft]` locales in `catalog.tsv` (`de`, `fr`, `it`, `nl`, `pl`, `pt-BR`, `ru`, `tr`, `ja`, `ko`, `zh-CN`, `zh-TW`; `es` signed off 2026-12-02 in PR #147, `da` signed off 2026-12-02) incrementally with native speakers, apply terminology/scientific-register fixes, remove `[Draft]` markers as each locale is signed off, and update [`docs/evidence/localization.md`](evidence/localization.md).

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
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)).
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; AR(1) is landed ([`R26.10`](history/roadmap/r26.md#r2610-ar1-covariance-for-reml-mixed-models)).
- **Zero-inflated and hurdle count models (ZIP/ZINB/hurdle, Lambert 1992):** deferred 2026-12-03 during [`R26.1`](history/roadmap/r26.md#r261-negative-binomial-regression-for-overdispersed-counts); NB2 negative binomial regression is landed.
- **Custom Windows title bar (`R29` follow-up):** a merged title bar on Windows (caption buttons on the trailing side) is deferred; Windows and Linux keep native title bars ([`R29.12`](history/roadmap/r29.md#r2912-one-top-bar-on-macos) is macOS-only).
- **Offline manual search in the Command Palette (`R10.64`):** parked 2026-12-04; the palette already indexes sheets, analyses, built-in equations, columns, and all commands with plain-language summaries, while website manual search lives on `curvebook.org` (`R12.18`–`R12.19`). Avoids expanding the desktop OS URL-launcher allowlist, handing off from an offline search to online browser links, and mixing English-only manual hits into the 17-locale palette.
- **Legacy text-import flags, OS file-watcher, and 1-bit/BMP export (trimmed from [`R10.33`](#r1033-live-link-import-reshape-persistence--export-figure-polish)):** parked 2026-12-04. Niche `ImportWizard` text-slicing flags (`skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere`, `decimateCols`, `renameTableMode`, `<Info>`/`<Notes>` tags), `1-bit Monochrome` / `BMP` raster formats, and background OS file-watching (`autoUpdateOnChange`) add UI and cross-OS complexity for legacy workflows better served by `.xlsx`, OpenReadout (`R17.8`), long-format Extract & Rearrange (`R17.12`), vector PDF/SVG or TIFF/PNG export, and explicit Refresh Links (`project.recalculate`). Reconsider a non-destructive focus-time mtime banner ("Source file changed — Reload") only if users ask.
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
| [R8 Desktop & WebAssembly live shell, localization & `1.0` hardening](history/roadmap/r8.md#r8-desktop--webassembly-live-shell-localization--10-hardening) | [`R8.1`](history/roadmap/r8.md#r81-pure-rust-uiapp-shell-software-rgba-compositor-hidpirtl-input--webworkspacehost)–[`R8.8`](history/roadmap/r8.md#r88-clean-room-28-workflow-gui_only-acceptance-suite) (`R8.5` merged into `R10.24`), [`R8.10`](history/roadmap/r8.md#r810-signed-macos-installers--download-verification-beta-gate) *(merged)*, [`R8.13`](history/roadmap/r8.md#r813-older-macos-metal-device-lost-hardening--windows-console-suppression)–[`R8.14`](history/roadmap/r8.md#r814-danish-da-interface-locale) |
| [R9 Post-parity scientific quality-of-life suite](history/roadmap/r9.md#r9-post-parity-scientific-quality-of-life-suite) | [`R9.1`](history/roadmap/r9.md#r91-non-destructive-table-archetype-conversion-qol-1)–[`R9.9`](history/roadmap/r9.md#r99-live-color-vision-deficiency--grayscale-canvas-preview-qol-9), [`R9.12`](history/roadmap/r9.md#r912-categorical--continuous-table-analysis-completions-qol-12), [`R9.14`](history/roadmap/r9.md#r914-experimental-subject-randomization--random-subset-sampling-qol-14), [`R9.16`](history/roadmap/r9.md#r916-live-best-fit-tex-equation-annotations-equations-only-qol-16)–[`R9.17`](history/roadmap/r9.md#r917-extended-multivariable-clustering-glm--statistical-graphing-gui_only-acceptance-suite-qol-17); dropped `R9.13`, `R9.15` |
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.32`](history/roadmap/r10.md#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics), [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate)–[`R10.55`](history/roadmap/r10.md#r1055-translate-studio-inspector-labels-and-catch-silent-english-fallbacks), [`R10.59`](history/roadmap/r10.md#r1059-make-the-design-specs-exact-single-sourced-and-checkable)–[`R10.62`](history/roadmap/r10.md#r1062-fonts-and-text-sizes-that-look-right-in-the-app-and-in-graphs) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide)–[`R12.19`](history/roadmap/r12.md#r1219-search-box-on-every-page-and-the-live-search) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)–[`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta), [`R14.6`](history/roadmap/r14.md#r146-alpha-to-beta-project-upgrade-test)–[`R14.8`](history/roadmap/r14.md#r148-capture-a-beta-compatibility-baseline) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.40`](history/roadmap/r16.md#r1640-reconcile-and-archive-landed-streamlining-items) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping), [`R17.10`](history/roadmap/r17.md#r1710-group-repeated-small-edits-into-one-undo-step)–[`R17.12`](history/roadmap/r17.md#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (`R17.2`/`R17.3` external checks folded into `R10.24`/`R17.9`; `R17.4` external trial folded into `R14.5`) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.6`](history/roadmap/r23.md#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) *(niche desktop GUI forms in `R23.3`–`R23.6` deferred)* |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.6`](history/roadmap/r25.md#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) |
| [R26 Modern statistical methods](history/roadmap/r26.md#r26-modern-statistical-methods) | [`R26.1`](history/roadmap/r26.md#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.11`](history/roadmap/r26.md#r2611-publication-grade-volcano-plots-at-omics-scale-optional) |
| [R27 Interface declutter](history/roadmap/r27.md#r27-interface-declutter) | [`R27.1`](history/roadmap/r27.md#r271-one-home-per-action-inventory-and-duplicate-control-guard)–[`R27.8`](history/roadmap/r27.md#r278-highlighted-buttons-keep-settings-turn-off-what-is-on-and-restore-styles-when-switching-back) |
| [R28 Verification guards](history/roadmap/r28.md#r28-verification-guards) | [`R28.1`](history/roadmap/r28.md#r281-methods-report-states-the-method-that-actually-ran)–[`R28.2`](history/roadmap/r28.md#r282-r-461-oracles-and-glm-dfbetas-with-pearson-residuals) |
| [R29 A calm, tidy desktop](history/roadmap/r29.md#r29-a-calm-tidy-desktop) | [`R29.1`](history/roadmap/r29.md#r291-graphs-open-fitted-to-their-pane-and-the-zoom-readout-tells-the-truth)–[`R29.15`](history/roadmap/r29.md#r2915-three-platform-renders-for-every-visual-change) |
