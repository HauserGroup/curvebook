# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-12-02`):** `v0.1.0-alpha.1` (2026-11-17) and `v0.1.0-beta.1` (2026-11-30, `9b69691`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273), Homebrew tap [`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta)) are shipped; all **Beta** gates are complete. The `egui 0.37` desktop GUI (`65 / 65` five-stage workflows, `17` locales incl. Danish), `.pzfx`/`.prism` interop (`15` live-recompute designs, schema `v9` project merging), `R23` analytical breadth, `R26.8` *p*-value adjustments, `R10.43`–`R10.50` usability fixes, `R14.5` `.mcpb` packaging, and the live Pages site (`curvebook.org`) are on `main`.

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
| **Desktop usability & docs finish** | [`R10.51`](#r1051-pairwise-significance-brackets-in-annotations-and-one-click-from-anova-results)–[`R10.57`](#r1057-project-navigator-tree-leftright-keys-and-expanded-state), [`R17.11`](#r1711-keep-desktop-edits-recoverable-when-the-journal-write-fails) (recovery journal) | [`R10.44`](#r1044-settings-first-analyze-flow-usability-u3)–[`R10.45`](#r1045-one-footer-for-analysis-parameter-dialogs-usability-u3), [`R12.15`](#r1215-tutorial-first-desktop-getting-started-page-and-tutorial-writing-rule), [`R17.10`](#r1710-group-repeated-small-edits-into-one-undo-step) (done) | Current focus |
| **Desktop & engine maintainability** | [`R16.25`](#r1625-finish-the-typed-command-cutover)–[`R16.38`](#r1638-measure-then-decide-on-splitting-ui-egui), [`R16.40`](#r1640-reconcile-and-archive-landed-streamlining-items) | [`R16.22`](history/roadmap/r16.md#r1622-typed-engine-command-enum-and-in-process-execution-path)–[`R16.24`](history/roadmap/r16.md#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host) (done); `R16.25` stage 1 & `R16.26` first; `R16.30` after `R16.28` + `R16.37a`; `R16.31` after `R16.29`; `R16.32` after `R16.25`; `R16.33`/`R16.34` after `R16.27`; `R16.38` last; `R16.40` next (`R16.25`–`R16.37` landed but not yet archived) | Current focus |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout), [`R17.9`](#r179-word-and-powerpoint-export) (`.docx`/`.pptx`), [`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options) | Independent | Current focus |
| **Modern statistical methods** | [`R26.1`](#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.6`](#r266-bayes-factors-for-t-tests), [`R26.9`](#r269-newcombe-score-interval-for-the-roc-auc)–[`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models); optional [`R26.7`](#r267-bootstrap-estimation-plots-optional) | `R26.7` needs `R26.5` | Current focus |
| **1.0 signing, QA & MCP publish** | [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta) | Next public release for `R14.5`; Windows/Linux desktops for `R10.24` | **1.0 gate** |
| **Microsoft Store (MSIX)** | [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution) | Packaging independent; submission needs `R10.13`, `R10.24` | Separate channel |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`) are complete. **1.0** requires Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)), cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), a representative macOS manual walkthrough & first-time README check ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)), and MCP Registry publication ([`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta)). Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md).

---

## Current focus — Desktop usability, docs & undo polish

### R10.44 Settings-first Analyze flow (usability U3)
Owner: maintainers · Status: done · Was: U3 scoping 2026-12-01 (first inspection: U3 **Not met**) · Depends on: [`R10.43`](history/roadmap/r10.md#r1043-inspection-based-usability-guidelines) (done) · Gate: none · Est. note: 8–12 h

**Decision (maintainer, 2026-12-01): settings-first.** Every Analyze entry opens its pre-filled parameters dialog, and nothing is created until the user commits it. Today only **Nonlinear Regression (Curve Fit)** works this way (`should_defer_nonlinear_create`); every other entry runs immediately on catalog defaults. Run-first was rejected.

**Scope:** `egui_shell/dialog_actions.rs` (`should_defer_nonlinear_create`, `stage_pending_nonlinear_create`), `dialogs_canvas/edit_params.rs` (`commit_intent`), the control-API copy in `control_io/host_routing.rs`, and the tests they affect.

- [x] Generalise the pending-create path from nonlinear fits to every Analyze entry, keeping atomic undo and the duplicate-analysis prompt.
- [x] Update tests that count result sheets right after the picker's **OK** (`run_analyze_entry` already handles pending-create) and the `inspect_bridge.rs` / `transform_modals.rs` unit tests; verify `human_wf_suite` (`65/65`) and `ci quick`.

### R10.45 One footer for analysis parameter dialogs (usability U3)
Owner: maintainers · Status: done · Was: U3 scoping 2026-12-01 · Depends on: [`R10.44`](#r1044-settings-first-analyze-flow-usability-u3) · Gate: none · Est. note: 6–10 h

**Problem.** Four dialogs build their own footers with six labels for two jobs (**Fit Curve**, **Run Analysis**, **OK**; **Update Fit**, **Update Analysis**, **Apply**), and `stat_params.rs` and `stat_anova_modal.rs` swap which button says **Update Analysis**.

**Scope:** one footer builder in `ui_kit`, used by `fit_modal.rs`, `stat_anova_modal.rs`, `stats_modals/stat_params.rs`, and `transform_modals.rs`. Other dialogs and the dialog bodies are untouched ([`R16.23`](history/roadmap/r16.md#r1623-unified-self-recording-widget-kit-and-formctx) landed `FormCtx`; [`R16.28`](#r1628-forms-pilot-two-group-statistics)/[`R16.30`](#r1630-forms-rollout) migrate bodies onto declarative builders).

- [x] Record the rule in [`interface-design.md`](interface-design.md#analysis-parameter-dialog-footers): footer order `Cancel · [Save as Default] · [Method Reference] · [Apply] · Primary`; create = **Run Analysis**; edit = **Apply** (keeps the dialog open) and **OK** (commits and closes).
- [x] Add the builder (compact and wide layouts, keeping `modal.ok` / `modal.apply` / `modal.cancel` widget IDs), move the four dialogs onto it, and retire `fit.commit.create`, `fit.commit.update`, and `anova.update_analysis` with their locale strings.
- [x] Add one test that restricts these four footers to the agreed labels; verify `ci quick` and `i18n-report`.

### R10.51 Pairwise significance brackets in Annotations and one-click from ANOVA results
Owner: open · Status: todo · Was: Cognitive Walkthrough & Information Scent sweep 2026-12-02 ([`interface-design.md` §6](interface-design.md#6-streamlined-cognitive-walkthrough-polson-et-al-1992-spencer-2000)) · Depends on: none · Gate: none · Est. note: 4–6 h

After running One-Way ANOVA with Tukey (Key Task 2), the Result sheet only links to **View Source Data** and **View Graph**, and on the graph **Pairwise Significance & CLD** is tucked under the **Legend** tab (`render_legends_tab`) rather than **Annotations**, where clicking **Brackets** only sets the display mode without attaching brackets from the ANOVA result.

- [ ] Move **Pairwise Significance & CLD** from `render_legends_tab` to `render_annotations_tab` (`crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/legends_annotations_canvas.rs`) and add a one-click **Auto-Add Brackets** action when a linked result sheet has `pairwise_comparisons`.
- [ ] Add an **Add Brackets to Graph** ghost action to the Result link bar (`crates/ui-egui/src/egui_shell/results_view.rs`) whenever `!rs.pairwise_comparisons.is_empty()` and a linked graph exists.
- [ ] Extend a Column ANOVA + Tukey `WorkflowRun` test to add significance brackets from the Result sheet / Annotations tab and verify rendered brackets.

### R10.52 Dependent-sheet delete confirmation from Menu Bar and Command Palette
Owner: open · Status: todo · Was: Cognitive Dimensions sweep 2026-12-02 ([`interface-design.md` §5](interface-design.md#5-cognitive-dimensions-check-green--petre-1996)) · Depends on: none · Gate: none · Est. note: 3–5 h

Deleting a sheet via the Navigator context menu opens `NavigatorDeleteConfirmState` listing downstream dependents (`collect_downstream_dependents`), whereas deleting the same sheet via the Menu Bar (`menus/menu_bar.rs`) or Command Palette (`egui_shell/command_palette.rs`) dispatches `sheet.delete` directly without showing cascading dependents (Hidden Dependencies, U3/U6).

- [ ] Route Menu Bar and Command Palette `sheet.delete` actions through `NavigatorDeleteConfirmState` whenever `collect_downstream_dependents(doc, &sheet_id)` is non-empty, matching Navigator context-menu deletion.
- [ ] Add a GUI shell test verifying that deleting a Data sheet with downstream Results/Graphs from the Menu Bar or Command Palette opens the dependent-sheet confirmation dialog before mutating.

### R10.53 Post-creation subcolumn and replicate mode editing
Owner: open · Status: todo · Was: Cognitive Dimensions sweep 2026-12-02 ([`interface-design.md` §5](interface-design.md#5-cognitive-dimensions-check-green--petre-1996)) · Depends on: none · Gate: none · Est. note: 8–14 h

`y_subcolumn_mode` / `subcolumn_mode` (Single vs. Raw Replicates *N* vs. Mean/SD/N vs. Mean/SEM/N) can only be chosen at table creation (`sheet.createData`). `Convert Table Format` (`import_wizard.rs`) switches `TableKind` only, forcing users who need to add or change replicates after entering data to recreate the table and relink analyses and graphs (Premature Commitment, Viscosity).

- [ ] Add an engine command `table.setSubcolumnMode` (`crates/engine/src/cmd/table/`) that reshapes an existing XY, Column, or Grouped table's subcolumn/replicate layout in place—preserving existing values into subcolumns `0..k`, refusing lossy truncation unless explicitly confirmed, supporting atomic undo, and regenerating `docs/commands.md` and JSON schemas.
- [ ] Expose a **Subcolumns / Replicates** selector (with live lossy-drop preview) inside `Convert Table Format` (`crates/ui-egui/src/egui_shell/import_wizard.rs`) and the Table inspector (`crates/ui-egui/src/egui_shell/trailing_studio/table_selection.rs`), disabling both when `ds.frozen` is true.
- [ ] Verify lossless expand, guarded shrink, undo/redo, and downstream graph/analysis recalculation through engine tests and a `WorkflowRun` test.

### R10.54 Excluded source-cell indicator on downstream result sheets
Owner: open · Status: todo · Was: Cognitive Dimensions sweep 2026-12-02 ([`interface-design.md` §5](interface-design.md#5-cognitive-dimensions-check-green--petre-1996)) · Depends on: none · Gate: none · Est. note: 2–4 h

The status footer only reports `Excl=N` for the active cell selection on a `DataSheet`. Downstream `ResultSheet`s give no visible cue that points in their upstream source table are excluded, hiding an analysis-affecting dependency (Hidden Dependencies).

- [ ] Cache total excluded-cell count per source `DataSheet` (keyed by `mutation_seq`) and display a neutral indicator pill (e.g., `3 excluded in source`) beside **View Source Data** in `crates/ui-egui/src/egui_shell/results_view.rs` and in `crates/ui-egui/src/egui_shell/trailing_studio/table_selection.rs` whenever the count is non-zero.
- [ ] Add a UI parity test confirming the indicator appears when an upstream cell is excluded and clears when restored.

### R10.55 Translate Studio inspector labels and catch silent English fallbacks
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 6–10 h

The i18n coverage test passes while parts of the graph inspector stay in English in every locale. `ui_kit::choice_row_with_tooltip` draws `ChoiceRowSpec::label` without translating it, and `widgets::subheader` passes its text to `i18n::tr_or`, which returns the text unchanged when it is not a catalog key. On 2026-12-03, **Number at Risk**, **Palette**, **Grouped Arrangement**, **Symbol**, **Orientation**, **Data points**, **Fitted curve overlay**, and **Show symbols** had no entry in `crates/ui-egui/locales/catalog.tsv`, and `trailing_studio/` held about 62 literal `label: "…"` call sites. The coverage test in `crates/ui-egui/src/i18n/tests.rs` also pins catalog, command, and locale totals, so every new key forces unrelated test edits.

**Files:** `crates/ui-egui/src/egui_shell/trailing_studio/{graph_inspector/*,page_layout.rs}`, `crates/ui-egui/src/egui_shell/{ui_kit.rs,widgets.rs}`, `crates/ui-egui/src/i18n.rs`, `crates/ui-egui/src/i18n/tests.rs`, `crates/ui-egui/locales/catalog.tsv`.

- [ ] Move the literal labels in `graph_inspector/data_tab.rs` (starting with the survival **Number at Risk** toggle) into catalog keys, then the other `graph_inspector/*` files and `page_layout.rs`. Every new key needs all locale columns: reviewed `es` and `da` text, and `[Draft]` text for the rest (see [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)).
- [ ] Replace the pinned totals in `i18n/tests.rs` with values derived from `LOCALES`, `all_keys()`, `cmd::registry()`, and `UI_COMMANDS`. Keep the duplicate-key, missing-translation, and command-label coverage checks.
- [ ] Add a guard so this cannot recur unnoticed. Recommended: in test-support builds, record every `tr_or` / label lookup that misses the catalog, render the Studio inspector panels under `de` in `r15_shell_suite`, and assert no misses. Typing Studio labels as catalog keys is the stricter follow-up; record which was chosen.
- [ ] Verify `cargo xtask i18n-report` and the affected shell and human-path suites.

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

### R12.15 Tutorial-first desktop getting-started page and tutorial writing rule
Owner: maintainers · Status: done (tutorial, writing rules, and workflow guides landed in `ace4869`; cropped per-step screenshots and **File › Save** human-path test completed in PR #148) · Was: Maintainer request 2026-12-01 · Depends on: [`R12.2`](history/roadmap/r12.md#r122-example-workflow-guides), [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide) (done) · Gate: none

- [x] Add evidence-based page-type and tutorial rules (T1–T11, with citations) to [`documentation-design.md` §3](documentation-design.md#3-tutorial-rules-t1t11) (originally `extending.md` § Writing a tutorial).
- [x] Rewrite [`desktop-gui.md`](reference/desktop-gui.md) as a single-dataset tutorial (create XY table → paste → 4PL fit → exclude an outlier → export PDF → save project) whose steps cite passing `WorkflowRun` tests and whose expected values come from an engine run of the page dataset; retitle it in the manual sitemap and update inbound link text.
- [x] Apply the how-to rules (T4, T7, T10) to the five [`workflows/`](reference/workflows/) guides: goal plus prerequisites, small action-plus-result steps, on-screen labels checked against the UI source, each step citing its `WorkflowRun` test, and steps no test performs removed (CLI/MCP sections and datasets unchanged).
- [x] Add cropped per-step screenshots (rule T8) via `cargo xtask screenshots`.
- [x] Add a human-path test for **File › Save** so the tutorial can teach saving directly (`desktop_tutorial_dose_response_exclude_export_and_file_save`).

### R17.10 Group repeated small edits into one undo step
Owner: maintainers · Status: done · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: none (post-Beta) · Est. note: 4–8 h

Drags and typed values already save once per gesture, and multi-step commands collapse through `Session::execute_atomic_group`. The gap is controls that save on every key press or click, so a burst of small nudges leaves one undo step per press.

- [x] Fix [HauserGroup/curvebook#125](https://github.com/HauserGroup/curvebook/issues/125): arrow keys on number spinners (`handle_chip_keyboard` in `crates/ui-egui/src/egui_shell/unit_spinners.rs`) show each step immediately but save once, on `Enter`, focus loss, or a short pause. A pending value must still be saved, never dropped, when the panel closes or the selection changes.
- [x] Check the desktop GUI for other controls that save on every press or click (steppers, +/− buttons, keyboard moves of annotations or layout items) and buffer them the same way. List what was found and changed in the PR.
- [x] Test through a human-path test: several presses, then one Undo restores the original value and one Redo restores the final value.
- Out of scope (decided 2026-12-01): time-window grouping inside the engine undo stack. Its interactions with redo, save state, crash-recovery replay, and MCP/CLI callers carry too much risk for the gain.

### R17.11 Keep desktop edits recoverable when the journal write fails
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: [`R17.10`](#r1710-group-repeated-small-edits-into-one-undo-step) (done) · Gate: none · Est. note: 12–18 h

The desktop host applies an edit first and writes the crash-recovery journal second, so a failed journal write leaves the edit visible in memory but not recoverable after a crash. This happens on all three desktop paths: menu commands (`execute_and_journal` / `execute_typed_and_journal` in `apps/curvebook/src/desktop_host/mod.rs`), GUI intent batches (`commit_all_if_settled` followed by `record_ui_mutation_checkpoint` in `apps/curvebook/src/gui_window.rs`), and live control requests (`apply_control_journal_steps`). The engine already rolls back on journal failure (`Session::execute_and_record`, `execute_typed_and_record`, and `execute_atomic_group` in `crates/engine/src/lib.rs`), but the desktop host does not use it.

**Files:** `apps/curvebook/src/{desktop_host/mod.rs,desktop_host/file_ops.rs,gui_window.rs,live_control.rs}`, `crates/ui-egui/src/lib.rs` (`UiApp::execute_command` / `execute_typed`), `crates/ui-egui/src/egui_shell/trailing_studio/mod.rs` (buffered small edits).

- [ ] Route menu commands through the engine's journal-aware execution, adding a `UiApp` entry point that takes the journal so `mutation_seq`, the batch undo log, and recent files only advance when the journal write succeeds.
- [ ] Commit each GUI intent batch and its journal checkpoint as one rollback scope that also restores `UiApp`-level state. Apply the same rule to live control requests.
- [ ] Keep a buffered small edit (`R17.10` spinners and steppers) pending when its flush fails to journal, so the next pause, `Enter`, or focus change retries it instead of dropping it.
- [ ] Test through a human-path test with an injected failing `JournalBackend`: nudge a spinner, then check the document is unchanged, an error banner shows, and the value commits once the backend recovers. Add host-level tests for the menu and control paths.

---

## Current focus — Codebase streamlining

**Baseline & hypothesis (`2026-12-02`, snapshot `8d5ac3c`):** ~654k Rust code LOC (~193k in `tests/`, 63 files ≥ 2,000 lines); [`R16.22`](history/roadmap/r16.md#r1622-typed-engine-command-enum-and-in-process-execution-path)–[`R16.24`](history/roadmap/r16.md#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host) (`3051995`) landed typed commands, `FormCtx`, and shared control dispatch while adding ~2k lines where new layers still wrap old ones. Itemized removals account for ~3–4.5k lines (command shims, form builders, aliases, dead code); test re-homing and consolidations add an unknown amount on top (**20–35k LOC overall is a hypothesis**, to be updated after pilots [`R16.28`](#r1628-forms-pilot-two-group-statistics) and [`R16.29`](#r1629-test-pilot-engine-methods-report-tests)). Primary goals: one way to build forms, one way to define commands, tests organized by topic, and smaller files with clear owners.

**Sequencing:** Land Foundations ([`R16.25`](#r1625-finish-the-typed-command-cutover) Stage 1, [`R16.26`](#r1626-measure-and-report-savings)) first; run [`R16.27`](#r1627-remove-confirmed-dead-code-and-leftovers-from-the-hybrid-shell-and-wasm), pilots ([`R16.28`](#r1628-forms-pilot-two-group-statistics), [`R16.29`](#r1629-test-pilot-engine-methods-report-tests)), [`R16.35`](#r1635-one-copy-of-each-shared-helper), [`R16.36`](#r1636-slim-xtask), and [`R16.37`](#r1637-split-oversized-modules-by-responsibility)c in parallel; gate [`R16.30`](#r1630-forms-rollout) on `R16.28` + per-family `R16.37a`, [`R16.31`](#r1631-re-home-legacy-tests-and-modules) on `R16.29`, [`R16.32`](#r1632-retire-deprecated-wire-parameter-aliases) on `R16.25`, and [`R16.33`](#r1633-one-import-state-model)/[`R16.34`](#r1634-shared-control-framing-and-sheet-resolution) on `R16.27` (before `R16.37b`); finish with [`R16.38`](#r1638-measure-then-decide-on-splitting-ui-egui).

### R16.25 Finish the typed command cutover
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.22`](history/roadmap/r16.md#r1622-typed-engine-command-enum-and-in-process-execution-path) (done) · Gate: none · Est. note: 12–18 h

[`R16.22`](history/roadmap/r16.md#r1622-typed-engine-command-enum-and-in-process-execution-path) introduced `EngineCommand`, but `CommandSpec` still keeps a parallel `command_specs!` registration table, legacy `run_*` shims (~109 on 2026-12-02), and an `unreachable!` arm in `crates/engine/src/cmd/command.rs:255` violating the zero-panic rule.

**Files:** `crates/engine/src/cmd/{command.rs,mod.rs,*}`, engine command tests, `docs/extending.md`, `docs/architecture.md`, `docs/commands.md`, `docs/schemas/*.schema.json`.

- [ ] **Stage 1 (Zero-panic & caller cleanup):** Replace `unreachable!` in `crates/engine/src/cmd/command.rs:255` with a typed error or compile-time-exhaustive dispatch; trace all `CommandSpec::run` callers and route remaining test callers through the typed execution path; update [`extending.md`](extending.md) and [`architecture.md`](architecture.md) to document the single typed command seam.
- [ ] **Stage 2 (Single registration & shim removal):** Fold `command_specs!` metadata into `define_engine_commands!` and delete redundant registration fields; derive `CommandSpec::run` from `decode_wire(id, raw)?.execute(ctx)` and remove the legacy `run_*` shims while keeping custom `*_schema` override slots and explicit required `path_policy` declarations.
- [ ] Pilot Stage 2 on one command family first, then migrate the rest; diff regenerated `docs/schemas/*.schema.json` and `docs/commands.md` against the base revision's committed copies (`cargo xtask commands --check`, `cargo xtask schemas --check`) and verify `cargo xtask ci quick --transitive`.

### R16.26 Measure and report savings
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: none · Gate: none · Est. note: 3–5 h

`cargo xtask stats --exact` currently reports raw crate totals without distinguishing production code from test code, so moving inline `#[cfg(test)]` modules into sibling `tests.rs` files distorts prod/test counts and PRs lack a consistent way to report simplification.

**Files:** `xtask/src/stats.rs`, `.github/pull_request_template.md`.

- [ ] Add a production-vs-test split to `cargo xtask stats --exact` in `xtask/src/stats.rs`, classifying `tests/`, `benches/`, `src/**/tests.rs`, `src/**/*_tests.rs`, and inline `#[cfg(test)]` bodies as test lines, and add a unit test verifying inline-to-sibling test moves are prod/test-count neutral.
- [ ] Add a concise PR template line for the `tokei` delta plus "what got simpler"; judge savings per completed migration with no per-crate LOC ratchet.

### R16.27 Remove confirmed dead code and leftovers from the hybrid shell and WASM
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.24`](history/roadmap/r16.md#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host) (done), WASM retirement (`bceb57b`) · Gate: none · Est. note: 6–10 h

Post-cutover `ui-egui` and `apps/curvebook` still carry unconstructed `UiIntent` variants, `#[allow(dead_code)]` widget helpers, hybrid coexistence test scaffolding, and browser-host routing leftovers from before `bceb57b`.

**Files:** `crates/ui-egui/src/{egui_shell/ui_kit.rs,inspect_bridge.rs,control_io/host_routing.rs,menus/menu_bar.rs,os_integration.rs,i18n/}`, `apps/curvebook/src/{live_control.rs,desktop_host/routing.rs}`, `crates/ui-egui/tests/`.

- [ ] Trace all consumers and public API surfaces before deleting anything: remove the never-constructed `UiIntent` variants (6 on 2026-12-02) and their executor arms, and carry forward integration-test coverage onto live paths before deleting the test-only variants (`CommitImportWizard`, `GridNavigate`, `ResolveDuplicateAnalysis`; 3 on 2026-12-02).
- [ ] Remove `#[allow(dead_code)]` helpers in `ui_kit.rs`, forwarding shims in `live_control.rs`, and test-only `HybridCoexistenceDecision` fields/helpers in `inspect_bridge.rs` while keeping `modal_surface` dispatch, identity, and precedence intact.
- [ ] Sweep remaining `bceb57b` browser-host leftovers in `control_io/host_routing.rs`, `desktop_host/routing.rs`, `menus/menu_bar.rs`, and `os_integration.rs`.
- [ ] Audit unused i18n keys (accounting for dynamic `format!` key prefixes) and verify `cargo xtask i18n-report`; keep `compare_pzfx_data_layer` public for `xtask/src/interop_corpus.rs`.

### R16.28 Forms pilot: two-group statistics
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 (deferred from [`R16.23`](history/roadmap/r16.md#r1623-unified-self-recording-widget-kit-and-formctx)) · Depends on: [`R16.25`](#r1625-finish-the-typed-command-cutover) (Stage 1), [`R16.26`](#r1626-measure-and-report-savings) · Gate: none · Est. note: 8–12 h

[`R16.23`](history/roadmap/r16.md#r1623-unified-self-recording-widget-kit-and-formctx) landed `FormCtx` but deferred declarative form builders, leaving parameter dialogs with hand-coded draft mutation and repetitive radio/checkbox/stepper layout code.

**Files:** `crates/ui-egui/src/egui_shell/{form_ctx.rs,stats_modals/two_group.rs,stats_modals/helpers.rs}`.

- [ ] Add scoped `AnalysisSpec` draft mutation (`edit_analysis_draft`) and typed declarative builders (`radio_grid`, `segmented_row`, `check_list`, `stepper_row`) onto `FormCtx` in `crates/ui-egui/src/egui_shell/form_ctx.rs`.
- [ ] Migrate `crates/ui-egui/src/egui_shell/stats_modals/two_group.rs` onto the new builders, delete retired local helpers, and verify settled `FrameInspectMeta` parity across `r15_shell_suite`, `human_wf_suite`, `design-tokens`, and `i18n-report`.
- [ ] Record a short pilot exit note with the before/after line delta, "how to add a field" pattern, and updated rollout estimate for [`R16.30`](#r1630-forms-rollout).

### R16.29 Test pilot: engine methods-report tests
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.25`](#r1625-finish-the-typed-command-cutover) (Stage 1), [`R16.26`](#r1626-measure-and-report-savings) · Gate: none · Est. note: 6–10 h

Wave- and audit-named files in `crates/engine/tests/core_suite/` scatter methods-report and observation-accounting tests by history rather than behaviour, duplicating fixtures and `assert_close` helpers.

**Files:** `crates/engine/tests/core_suite/`, `crates/testkit/src/{metrics.rs,harness.rs}`, `xtask/src/layers.rs`, `docs/evidence/`.

- [ ] Group methods-report and observation-accounting tests in `crates/engine/tests/core_suite/` by behaviour, move shared fixtures and `assert_close` helpers into `crates/testkit/src/{metrics,harness}.rs`, and table-drive uniform cases.
- [ ] Retire only proven same-input/same-assertion duplicates, naming the surviving test in the PR; keep every `D1` oracle, invariant, and citation intact without loosening tolerances.
- [ ] Drop matching `GRANDFATHERED_LEGACY_TEST_FILES` rows in `xtask/src/layers.rs`, update affected `docs/evidence/` links, verify `cargo xtask layers` and `cargo xtask status`, and record the migration checklist for [`R16.31`](#r1631-re-home-legacy-tests-and-modules).

### R16.30 Forms rollout
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.28`](#r1628-forms-pilot-two-group-statistics), per-family [`R16.37`](#r1637-split-oversized-modules-by-responsibility)a splits · Gate: none · Est. note: 24–40 h

Once the [`R16.28`](#r1628-forms-pilot-two-group-statistics) builders are proven on `two_group.rs`, the remaining modal and inspector families still duplicate imperative widget/inspection layout code and call public `ui_kit::render_modal_*` helpers directly.

**Files:** `crates/ui-egui/src/egui_shell/{stat_anova_modal.rs,stats_modals/*,fit_modal.rs,analyze_picker.rs,power_studio.rs,factorial_mv.rs,graph_modals/*,app_modals.rs,trailing_studio/*,ui_kit.rs}`.

- [ ] Migrate `stat_anova_modal.rs` and the remaining `stats_modals/*` modules onto `FormCtx` declarative builders (one modal family per PR, after its [`R16.37`](#r1637-split-oversized-modules-by-responsibility)a split).
- [ ] Migrate `fit_modal.rs`, `analyze_picker.rs`, `power_studio.rs`, and `factorial_mv.rs` onto the same builders.
- [ ] Migrate `graph_modals/*`, `app_modals.rs`, and `trailing_studio/*`, then make `ui_kit::render_modal_*` private to `FormCtx` so new forms have only one entry point.
- [ ] Verify `r15_shell_suite`, `human_wf_suite`, `cargo xtask design-tokens`, and `cargo xtask i18n-report` on each family PR.

### R16.31 Re-home legacy tests and modules
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 (supersedes draft `R21.5`) · Depends on: [`R16.29`](#r1629-test-pilot-engine-methods-report-tests) · Gate: none · Est. note: 24–40 h

Grandfathered allowlists in `xtask/src/layers.rs` still carry wave- and audit-named test files (`GRANDFATHERED_LEGACY_TEST_FILES`, 238 entries on 2026-12-02) and legacy source modules, hiding overlap and leaving new tests without clear domain homes.

**Files:** workspace `tests/*_suite/` modules, `crates/testkit/`, `crates/ui-egui/src/` legacy modules, `xtask/src/layers.rs`, `docs/evidence/`, `docs/gui-workflows.md`.

- [ ] Finish `crates/testkit/` helper deduplication surfaced by [`R16.29`](#r1629-test-pilot-engine-methods-report-tests).
- [ ] Re-home `GRANDFATHERED_LEGACY_TEST_FILES` into domain-named modules of each crate's single integration suite (one crate or crate group per PR, cleanest to most coupled: `engine` → `stats` → `fit` → `chart` → `format`/`transform` → `cli`/`mcp` → small crates/`xtask` → `apps/curvebook` → `ui-egui`), retiring only proven same-input/same-assertion duplicates naming the surviving test and leaving reserved binaries untouched.
- [ ] Rename wave-named source modules in `GRANDFATHERED_LEGACY_SRC_FILES` and `GRANDFATHERED_LEGACY_SRC_MODS` after what they contain, delete all three allowlists once empty so `cargo xtask layers` rejects new wave-named files outright, and update moved test citations in `docs/evidence/` and `docs/gui-workflows.md`.

### R16.32 Retire deprecated wire parameter aliases
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 (follow-up to [`R16.5`](history/roadmap/r16.md#r165-retire-duplicate-parameter-spellings-after-the-egui-cutover)) · Depends on: [`R16.25`](#r1625-finish-the-typed-command-cutover) · Gate: none · Est. note: 6–10 h

[`R16.5`](history/roadmap/r16.md#r165-retire-duplicate-parameter-spellings-after-the-egui-cutover) gave live wire callers one release of deprecation warnings for retired parameter spellings; removing live wire aliases simplifies command decoding while persisted journal and batch migrations must stay intact.

**Files:** `crates/engine/src/cmd/params.rs`, `crates/doc/src/param_spellings.rs`, `crates/format/src/versioned.rs`, `docs/commands.md`, `docs/schemas/*.schema.json`, `docs/mcp.md`, engine/format tests.

- [ ] Name the released version that carried the `R16.5` deprecation warnings and document the wire-alias removal in the release notes.
- [ ] Remove `x-deprecated-aliases` and wire `DeprecationScope` handling in `crates/engine/src/cmd/params.rs`; simplify flat `crates/doc/src/param_spellings.rs` ladders only where doing so improves clarity; keep journal-v1 / `curvebook.batch.v1` normalization in `crates/format/src/versioned.rs:261` and persisted `#[serde(alias = ...)]` attributes intact.
- [ ] Add a dual-path compatibility test covering CLI / MCP / `--control` rejection of retired spellings vs. journal-v1 and batch-v1 replay (including analysis-kind-dependent spelling and checksum-before-migration verification), and regenerate `docs/commands.md` and `docs/schemas/*.schema.json` (`--check`).

### R16.33 One import-state model
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.27`](#r1627-remove-confirmed-dead-code-and-leftovers-from-the-hybrid-shell-and-wasm) · Gate: none · Est. note: 8–12 h

Import and paste-special UI state is split across `ImportPasteState`, `ImportPasteWizardState`, and `SpreadsheetImportPreviewState`, with wizard state leaking into `grid_view.rs` and duplicating preview, cancel, and commit logic.

**Files:** `crates/ui-egui/src/egui_shell/{import_wizard.rs,import_preview.rs,grid_view.rs}`, `crates/ui-egui/src/dialogs_canvas/`.

- [ ] Trace paste, preview, cancel, and commit transitions across `ImportPasteState`, `ImportPasteWizardState`, and `SpreadsheetImportPreviewState`.
- [ ] Move wizard state out of `grid_view.rs` and unify all three structs onto one import-state model and single commit path; verify import/paste workflows in `r15_shell_suite` and `human_wf_suite`.

### R16.34 Shared control framing and sheet resolution
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.27`](#r1627-remove-confirmed-dead-code-and-leftovers-from-the-hybrid-shell-and-wasm) · Gate: none · Est. note: 6–10 h

Headless `control_io.rs` and live `apps/curvebook/src/live_control.rs` each implement their own bounded JSONL line reader, and sheet-ID resolution (`resolve_renderable_sheet_id`) is duplicated in three places (on 2026-12-02).

**Files:** `crates/ui-egui/src/control_io.rs`, `apps/curvebook/src/live_control.rs`, sheet-resolution call sites in `crates/ui-egui/` and `crates/engine/`.

- [ ] Share one bounded line reader between `crates/ui-egui/src/control_io.rs` and `apps/curvebook/src/live_control.rs`, verifying disconnect, oversized-line rejection, clean shutdown, and zero-idle-repaint (`r17_3_idle_repaint`, `control_loopback`); decide separately whether to merge the accept loop.
- [ ] In a separate PR, collapse the duplicated copies of `resolve_renderable_sheet_id` (3 on 2026-12-02) into one shared helper at the lowest owning layer.

### R16.35 One copy of each shared helper
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.25`](#r1625-finish-the-typed-command-cutover) (Stage 1), [`R16.26`](#r1626-measure-and-report-savings) · Gate: none · Est. note: 10–16 h

Small numerical, formatting, and validation helpers remain duplicated across crates, `crates/fit/src/tex_format.rs` maintains a parallel TeX lookup table outside model registrations, and fit library evaluators repeat input-checking prologues.

**Files:** `crates/math/src/`, `crates/stats/src/`, `crates/fit/src/{tex_format.rs,library/}`, `crates/doc/src/`, `crates/chart/src/`, `crates/engine/src/`.

- [ ] Consolidate each shared helper into a single copy at the lowest layer: type-6 quantile in `curvebook-math`, sig-fig/number formatting, *p*-value formatting, finite-sorted slice helpers, JSON finite-number parsing, and `MultiplicityMethod::is_pairwise_adjustment()`.
- [ ] Move TeX equation templates onto model registrations in `crates/fit/src/library/` and retire the parallel lookup table in `crates/fit/src/tex_format.rs` with golden output parity.
- [ ] Pilot one shared input-checking prologue on a single `crates/fit/src/library/` family, verifying `D1` tolerances and degenerate-input tests stay unchanged.

### R16.36 Slim `xtask`
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.25`](#r1625-finish-the-typed-command-cutover) (Stage 1), [`R16.26`](#r1626-measure-and-report-savings) · Gate: none · Est. note: 6–10 h

`xtask` duplicates directory-scanning loops across policy checks and Markdown-table parsing across status/pending/assets, while `interop_corpus.rs` carries bespoke readers and `docs/architecture.md:65` carries a stale `xtask` description.

**Files:** `xtask/src/{scan_util.rs,brands.rs,cleanroom.rs,telemetry.rs,secrets.rs,status.rs,pending.rs,assets.rs,interop_corpus.rs,zip_read.rs,text_decode.rs}`, `xtask/Cargo.toml`, `docs/architecture.md`.

- [ ] Share one scan core in `xtask/src/scan_util.rs` across `brands`, `cleanroom`, `telemetry`, and `secrets`, and one Markdown-table helper across `status`, `pending`, and `assets`.
- [ ] Gate `xtask/src/interop_corpus.rs` behind its own opt-in Cargo feature, reusing `curvebook-format` only where behaviour matches; enforce the rule that `xtask/Cargo.toml` adds no new non-optional workspace dependencies beyond `curvebook-platform` (keeping `zip_read.rs` and `text_decode.rs` for the default build).
- [ ] Fix the stale `xtask` description in [`docs/architecture.md`](architecture.md) (line 65 on 2026-12-02) and verify `cargo xtask ci policy`.

### R16.37 Split oversized modules by responsibility
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: **37a** before each [`R16.30`](#r1630-forms-rollout) family; **37b** after [`R16.27`](#r1627-remove-confirmed-dead-code-and-leftovers-from-the-hybrid-shell-and-wasm)/[`R16.33`](#r1633-one-import-state-model)/[`R16.34`](#r1634-shared-control-framing-and-sheet-resolution); **37c** independent (`ui_kit.rs` after `R16.30`) · Gate: none · Est. note: 18–28 h

Sixty-three files were ≥ 2,000 lines on 2026-12-02 (`8d5ac3c`), making ownership ambiguous and causing avoidable merge conflicts across unrelated modals, control handlers, and tests. Split via pure `git diff -M` moves with zero behaviour changes.

**Files:** `crates/ui-egui/src/egui_shell/`, `crates/ui-egui/src/{control_io.rs,inspect_bridge.rs}`, `crates/engine/src/methods_report.rs`, `crates/format/src/archive.rs`, inline `#[cfg(test)]` blocks > 400 lines.

- [ ] **37a (Pre-`R16.30` modal splits):** Split `app_modals.rs`, `transform_modals.rs`, `fit_modal.rs`, and `stats_modals/nested_misc.rs` by responsibility before each family's `R16.30` migration.
- [ ] **37b (Post-cleanup shell/control splits):** Split `control_io.rs`, `import_wizard.rs`, `grid_view.rs`, and `inspect_bridge.rs` after `R16.27`, `R16.33`, and `R16.34` settle their boundaries.
- [ ] **37c (Independent splits & review queue):** Split `crates/engine/src/methods_report.rs`, `crates/format/src/archive.rs`, `ui_kit.rs` (after `R16.30`), and inline `#[cfg(test)]` modules > 400 lines into sibling `tests.rs` files; triage the remaining ≥ 2,000-line file review queue.

### R16.38 Measure, then decide on splitting `ui-egui`
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.30`](#r1630-forms-rollout), [`R16.33`](#r1633-one-import-state-model), [`R16.34`](#r1634-shared-control-framing-and-sheet-resolution), [`R16.37`](#r1637-split-oversized-modules-by-responsibility) · Gate: none · Est. note: 4–6 h (measurement) + conditional split

`curvebook-ui-egui` is the largest crate in the workspace, but splitting crates adds cross-crate API friction and should only happen if incremental compile/link times remain painful after streamlining.

**Files:** `crates/ui-egui/`, `docs/architecture.md`, `xtask/src/layers.rs`.

- [ ] Measure clean and incremental rebuild plus test-link times after touching one modal file (before and after `R16.30`–`R16.37`) and record the timings and threshold decision.
- [ ] If incremental compile/link times remain above threshold, extract `curvebook-ui-kit` first, then control/OS integration, then grid/import, updating [`docs/architecture.md`](architecture.md) and `xtask/src/layers.rs`; otherwise close with the recorded numbers.

### R16.40 Reconcile and archive landed streamlining items
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 1–2 h

Commits for [`R16.25`](#r1625-finish-the-typed-command-cutover)–[`R16.37`](#r1637-split-oversized-modules-by-responsibility) (`702e14c` through `ecb628f`) are on `main`, but every one of those items is still marked `todo` here. Readers and agents may pick up work that is already done, and [`R16.38`](#r1638-measure-then-decide-on-splitting-ui-egui) looks blocked when it is not. (`R16.39` is reserved on the open `docs/roadmap-r16-39` branch.)

**Files:** `docs/ROADMAP.md`, `docs/history/roadmap/r16.md`, inbound links to the archived anchors.

- [ ] Check each `R16.25`–`R16.37` checkbox against `main`, marking `[x]` with the landing commit only where the code confirms it (for example, `xtask/src/layers.rs` still referenced `GRANDFATHERED` allowlists on 2026-12-03, which `R16.31` set out to delete). Carry any unfinished sub-task into a new follow-up item.
- [ ] Move the completed items to `docs/history/roadmap/r16.md`, update the archive index, the Order and dependencies table, the streamlining baseline note, and inbound links, then verify `cargo xtask status` and `cargo xtask pending`.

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

### R10.33 Advanced Import/Paste Special live-link persistence & Export Figure options
Owner: open · Status: in progress · Was: import/export spec audit 2026-11-24 · Depends on: [`R10.29`](history/roadmap/r10.md#r1029-desktop-import-and-export-gaps-beta-gate) (done) · Gate: post-Beta · Est. note: 14–22 h

- [ ] Persist `missing_sentinels`, `filter_pattern`, `ByRows` (`values_per_row` + `wrap_after_rows` for 96/384-well plate reshapes), and `ByColumns` stacking in `ImportFilterSpec` / `ImportPlacementSpec` (`crates/doc/src/links.rs`, `crates/transform/src/import.rs`) so block/plate reshapes work on live-linked imports as well as static pastes.
- [ ] Add `skipRowsUntil`, `skipRowsAfter`, `skipEveryRowWhere` (row omission vs exclusion), `decimateCols`, `renameTableMode` (`imported_filename` / `fromSourceRow1Based`), `<Info>...</Info>` / `<Notes>...</Notes>` tag and explicit row-range extraction in `ImportWizard` (`crates/ui-egui/src/egui_shell/import_wizard.rs`), and optional OS file-watcher refresh (`autoUpdateOnChange`) for `LinkSource::ExternalDelimitedFile`.
- [ ] Complete `Export Figure` options (`crates/ui-egui/src/egui_shell/app_modals.rs`, `crates/render/`): `Grayscale` and `1-bit Monochrome` color spaces, `JPG` and `BMP` raster output options, `Save as default`, and `Open folder after export` *(alpha-channel `transparent_bg` export for SVG/PNG/TIFF landed locally)*.

---

## Current focus — Modern statistical methods (`R26`)

**Rules (`2026-12-01`):** Each item lands `L0`–`L5` first with `D1` citations, degenerate-input tests, and R `4.5.2` / SciPy / `mpmath` oracles. Copyleft R packages serve only as black-box numeric oracles: compare outputs, never read or translate their source ([`clean-room.md`](clean-room.md)). Persisted spec changes follow [`file-formats.md`](file-formats.md) and regenerate `docs/commands.md` and `docs/schemas/*.schema.json`. Then add thin GUI controls, extend an existing five-stage `WorkflowRun` test, and add a short Tier 1 methods paragraph. *(Completed [`R26.8`](history/roadmap/r26.md#r268-complete-the-standard-p-value-adjustment-set) is archived in [`history/roadmap/r26.md`](history/roadmap/r26.md).)*

### R26.1 Negative binomial regression for overdispersed counts
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 14–22 h

Count outcomes in biology (cells, colonies, events) are usually overdispersed. `GlmFamily` stops at `Linear`, `Logistic`, and `Poisson`, and quasi-Poisson scaling ([`R23.5`](history/roadmap/r23.md#r235-multivariable-glm-54--cox-ph-regression-completeness)) does not give a likelihood for model comparison.

- [ ] Add `GlmFamily::NegativeBinomial` (NB2, log link) to `GlmSpec`. Estimate θ by maximum likelihood alternated with IRLS (Lawless 1987; Venables & Ripley 2002 §7.4; Hilbe 2011). Report θ with its SE, incidence-rate ratios with Wald and profile-likelihood CIs, deviance, AIC/AICc, and a Poisson-vs-NB likelihood-ratio test using the boundary ½χ²₀ + ½χ²₁ mixture (Self & Liang 1987).
- [ ] Define degenerate cases: θ → ∞ (report the Poisson limit, not a failure), all-zero or constant outcomes, negative or non-integer counts (typed error), and separation or non-convergence (bounded iterations, typed error).
- [ ] `D1` oracle: `MASS::glm.nb` and `stats::anova` on R `4.5.2` for coefficients, θ, SEs, and LRT, plus at least one overdispersed and one near-Poisson dataset.
- [ ] GUI: family choice in the GLM dialog; extend the GLM human-path workflow.
- [ ] Decide on and record whether zero-inflated or hurdle variants (Lambert 1992) join this item or stay parked.

### R26.2 Equivalence testing with two one-sided tests
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 8–12 h

- [ ] Add TOST (Schuirmann 1987; Lakens 2017) to one-sample, paired, and unpaired (Student and Welch) two-group comparisons, with lower and upper equivalence bounds in raw units or as a standardized effect. Report both one-sided *t*, df, and *p*, the overall TOST *p*, the 1 − 2α CI, and a plain-language decision. Standardized bounds use the pooled SD, and the result says so.
- [ ] Define degenerate cases: bounds not strictly ordered or non-finite, zero variance, and *n* < 2 (typed errors).
- [ ] `D1` oracle: R `4.5.2` `stats::t.test` with shifted `mu` and one-sided alternatives (both tests independently), cross-checked against Lakens 2017 worked examples.
- [ ] GUI: an "Equivalence test" option with bound inputs on the two-group dialog; extend an existing two-group workflow.

### R26.3 Restricted mean survival time
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 10–16 h

- [ ] Add RMST up to a horizon τ to the Kaplan–Meier output (`crates/stats/src/survival.rs`): per-group RMST with SE and CI (Greenwood-type variance; Klein & Moeschberger 2003), and between-group difference and ratio with CIs and *p* (Royston & Parmar 2013; Uno et al. 2014). Default τ is the smallest of the groups' largest follow-up times, and the result states the τ used.
- [ ] Define degenerate cases: τ ≤ 0 or beyond a group's last follow-up (typed error), groups with no events, all-censored data, tied times, and a single group (no comparison).
- [ ] `D1` oracle: `survRM2::rmst2` and `survival::survfit` restricted means (`print(..., rmean = τ)`) on R `4.5.2`.
- [ ] GUI: RMST horizon option in the survival dialog and a results tab; extend the survival human-path workflow.

### R26.4 Brunner–Munzel rank test for unequal variances
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 6–10 h

- [ ] Add the Brunner–Munzel test (Brunner & Munzel 2000) as an unpaired nonparametric option next to Mann–Whitney. Report the relative effect p̂ = P(X < Y) + ½P(X = Y) with its CI, the statistic, Satterthwaite-type df, and *p*. Add a seeded, bounded permutation version for small samples (Neubert & Brunner 2007).
- [ ] Define degenerate cases: complete separation (zero estimated variance; follow Neubert & Brunner's documented handling and state it in the result), all values tied, and *n* < 2 per group.
- [ ] `D1` oracle: `scipy.stats.brunnermunzel` plus R `4.5.2` `brunnermunzel::brunnermunzel.test` (black-box numbers).
- [ ] GUI: test choice on the two-group dialog; extend the nonparametric two-group workflow.

### R26.5 Bootstrap confidence intervals (percentile and BCa)
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 12–18 h

- [ ] Add a shared seeded, bounded, deterministic resampling helper (reusing `crates/math/src/rng.rs`) with percentile and bias-corrected and accelerated (BCa) intervals: bias correction z₀ and jackknife acceleration *a* (Efron 1987; Efron & Tibshirani 1993; DiCiccio & Efron 1996). Store the seed and resample count with the result so reruns reproduce it exactly.
- [ ] Offer bootstrap CIs for mean and median differences, Hedges' *g*, and Cliff's δ in two-group comparisons, and for the median in descriptive statistics.
- [ ] Define degenerate cases: *n* < 2, constant data (z₀ undefined, so fall back to a typed error rather than infinite limits), non-finite resample statistics, and resample counts outside the bounded budget.
- [ ] `D1` verification: exact checks of z₀ and *a* on fixed resample sets against hand-computed and `mpmath` values; agreement with `boot::boot.ci` (R `4.5.2`) and `scipy.stats.bootstrap` within documented Monte Carlo tolerances; and a seeded coverage simulation on normal and skewed data.
- [ ] GUI: "Bootstrap CI" option with resample count and seed on the two-group and descriptive-statistics dialogs.

### R26.6 Bayes factors for t-tests
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 8–14 h

- [ ] Add the default JZS Bayes factor (Rouder et al. 2009; Jeffreys 1961; Ly, Verhagen & Wagenmakers 2016) to one-sample, paired, and pooled two-sample *t* tests, computed from *t*, effective *N*, and df by one-dimensional adaptive quadrature in log space (`crates/math/src/quad.rs`). Report BF₁₀, BF₀₁, and log₁₀ BF with the Cauchy prior scale *r* (default √2/2, presets 1 and √2) always shown, plus a BF-vs-*r* robustness curve. Welch tests show the option disabled with a reason (no standard JZS form).
- [ ] Define degenerate cases: *t* = 0, very large \|*t*\| (no overflow, via log space), df < 1, zero variance, and *r* ≤ 0 or non-finite (typed errors).
- [ ] `D1` oracle: Rouder et al. 2009 worked values, `BayesFactor::ttestBF` on R `4.5.2` (black-box numbers only), and independent `mpmath` quadrature of the same integral.
- [ ] GUI: "Bayes factor" option with prior-scale input on the *t*-test dialogs, and a short Tier 1 note on reading Bayes factors and why the prior scale matters.
- [ ] Optional follow-up (separate PR): one-sided Bayes factors (Morey & Wagenmakers 2014) and the correlation Bayes factor (Ly et al. 2016). ANOVA and regression Bayes factors (Rouder et al. 2012) stay out of scope.

### R26.7 Bootstrap estimation plots (optional)
Owner: open · Status: todo · Was: statistics gap review 2026-12-01 · Depends on: [`R26.5`](#r265-bootstrap-confidence-intervals-percentile-and-bca) · Gate: optional, post-Beta (non-blocking) · Est. note: 16–26 h

Extends the existing two-group Gardner–Altman builder (`crates/chart/src/multivariate_layout/diagnostics/estimation_plot.rs`) toward the estimation graphics of Ho et al. 2019, keeping CurveBook's own visual design.

- [ ] Show the bootstrap sampling distribution of each effect as a half-violin with its BCa CI from `R26.5`, with effect size choices of mean difference, median difference, Hedges' *g*, and Cliff's δ.
- [ ] Add Cumming-style multi-group plots: shared control, several independent two-group pairs, and paired or repeated-measures designs with slope lines, with raw data drawn as a swarm and effects on an aligned lower panel (Cumming 2012; Ho et al. 2019).
- [ ] Verify through chart-suite layout invariants (axis alignment of zero difference with the control mean, CI endpoints matching `R26.5` results) and a GUI workflow; delta-delta and mini-meta-analysis stay out of scope.

### R26.9 Newcombe score interval for the ROC AUC
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 6–10 h

The ROC AUC interval (`crates/stats/src/roc.rs`) is a Wald interval from the DeLong or Hanley–McNeil SE, with a Wilson fallback under complete separation. Wald intervals behave poorly near 0 and 1, where good diagnostic markers live.

- [ ] Add the score-type interval recommended by Newcombe (2006, *Statistics in Medicine* 25(4):559–573, Part 2: asymptotic methods) as an AUC CI option, keeping DeLong as the default.
- [ ] Define degenerate cases: AUC of exactly 0 or 1 (the interval stays inside [0, 1] without a fallback), heavy ties, one subject in a group, and empty groups (typed error).
- [ ] `D1` oracle: Newcombe's published worked examples plus an independent `mpmath` root-finding implementation of the same interval.
- [ ] GUI: CI method choice in the ROC dialog; extend the ROC workflow test.

### R26.10 AR(1) covariance for REML mixed models
Owner: open · Status: todo · Was: feature comparison review 2026-12-01 · Depends on: none · Gate: post-Beta (non-blocking) · Est. note: 10–16 h

Repeated-measures mixed models (`crates/stats/src/anova/reml.rs`) offer only compound symmetry and unstructured covariance (`ResidualCovariance`). Compound symmetry is often too strict for measurements over time, and unstructured needs many parameters for long series. Random slopes and other longitudinal structures are [parked](#parked).

- [ ] Add `ResidualCovariance::Ar1` (first-order autoregressive: correlation ρ^|i−j| between timepoints *i* and *j*) for equally spaced timepoints. Refuse unequal spacing with a typed error; continuous-time AR(1) is out of scope.
- [ ] Report AIC and BIC for every structure so users can compare them on the same fixed effects (Wolfinger 1993, *Communications in Statistics – Simulation and Computation* 22(4):1079–1106; Pinheiro & Bates 2000). Keep Satterthwaite and Kenward–Roger degrees of freedom working for AR(1).
- [ ] Define degenerate cases: ρ near ±1 (fit on a bounded transformed scale), two timepoints (AR(1) matches compound symmetry; say so in the result), subjects with missing timepoints, and non-convergence (bounded iterations, typed error).
- [ ] `D1` oracle: R `4.5.2` `nlme::gls` with `corAR1`, as black-box numbers only, on at least one balanced and one unbalanced dataset.
- [ ] The new `ResidualCovariance` variant is persisted, so follow the [format migration and schema rules](file-formats.md#3-adding-a-versionstep-migration--updating-schemas). Add the choice to the mixed-model dialog and extend the repeated-measures workflow test.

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
- [ ] **Windows 11:** run the smoke walkthrough on `x64` from the `.msi` at 100% and 200% scaling (and `arm64` where hardware is available), including interactive vector/bitmap clipboard paste into Word/PowerPoint/Illustrator (from archived [`R17.2`](history/roadmap/r17.md#r172-downstream-vector-and-document-export-interoperability)) and an idle Task Manager CPU/GPU sanity check (from archived [`R17.3`](history/roadmap/r17.md#r173-real-hardware-idle-power-and-large-project-responsiveness-pass)).
- [ ] **Linux `x86_64`:** run from the AppImage in Wayland and X11 sessions using the XDG file-chooser portal at 1x and 2x scaling, plus an idle `powertop` / system-monitor sanity check.
- [ ] Execute via computer-use or manual human on real/virtual desktops (hosted runners have no interactive session; semantic harnesses do not count per [pitfalls §6](pitfalls.md#6-treating-semantic-agent-harness-tests-as-proof-of-human-gui-parity)), record OS/build/results in [`STATUS.md`](STATUS.md), and file regressions against new `R10` items.

### R10.13 Human-operable 50-workflow acceptance & manual QA
Owner: maintainers · Status: in progress · Was: Human-GUI audit 2026-11-15 (right-sized for 1.0 on 2026-12-02) · Depends on: [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate), [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline) (done) · Gate: **1.0**

- [x] Automated `human_wf_*` suites (`65 / 65` five-stage complete), screenshot baselines (`cargo xtask screenshots --check`), manual menu-path check (`R10.50`), and [`gui-workflows.md`](gui-workflows.md) §6.2 evidence table are complete and enforced by `cargo xtask status`.
- [ ] **Desktop (1.0):** Run and record **10–15 representative end-to-end journeys** on the signed macOS RC build ([`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)) using computer-use mouse/screen or a manual human (never `--control`, MCP, `--event-script`, or `dispatch_gui_action`), covering each core table archetype, dose-response fit + live cell edit, microplate/AUC import, page layout, real native open/save/export dialogs, clipboard paste into Word/PowerPoint/Illustrator, print preview, and crash recovery. File regressions against new `R10` items.
- [ ] **README first-time reader (1.0, from [`R0.27`](history/roadmap/r0.md#r027-user-first-readme-overhaul-beta-gate)):** Record a walkthrough of [`README.md`](../README.md) by a first-time reader who is not a developer.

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

---

## Parked

Items explicitly deferred, parked, or unlikely:

- <a id="r11-usable-browser-app"></a>**Browser delivery and parity (`R11`):** unscheduled; the `apps/curvebook-web` placeholder and `wasm32` shims were retired while browser delivery remains parked ([parked proposal](history/roadmap/r11.md)).
- **Virtual workspace folder & unpacked `.curvebook.d/` QoL (`R9.10`–`R9.11`):** existing `VirtualWorkspaceFolder`, `.curvebook.d/` I/O, and named checkpoints remain supported; further QoL work is deferred ([`qol-enhancements.md`](history/qol-enhancements.md)).
- **Layout placeholder frame on graph delete (`R10.32` Slice 2b):** replacing hard `Conflict` rejection when deleting a `GraphSheet` embedded on a `LayoutSheet` with an unassigned placeholder frame is deferred.
- **Probe Set E external `.prism` writer verification (`R25.5`):** parked 2026-12-02; revisit only if validating data-only `.prism` export against an external reader (Set D wire fixes remain in place).
- **Niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users; all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute ([`history/roadmap/r23.md`](history/roadmap/r23.md)).
- **Unscheduled desktop usability tweaks:** changing statistical defaults (`D1`-reviewed), remembering the last Welcome table setup (`preferences.json` migration), sweeping `remediation` onto every engine error (handled incrementally by the U7 review rule in [`interface-design.md` §4](interface-design.md#4-usability-guidelines-u1u12)), and footers of non-analysis dialogs.
- **Arabic (`ar`) & Hebrew (`he`) desktop RTL GUI mirroring:** **unlikely / unscheduled** (`fa`/`ur` likewise unscheduled); existing `ar`/`he` catalog columns stay hidden behind `"en"` fallback ([`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)).
- **Random slopes and other longitudinal covariance structures in mixed models:** deferred 2026-12-01; only AR(1) is planned ([`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models)).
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
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.32`](history/roadmap/r10.md#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics), [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate)–[`R10.43`](history/roadmap/r10.md#r1043-inspection-based-usability-guidelines), [`R10.46`](history/roadmap/r10.md#r1046-consistent-labels-for-analyses-and-commands-usability-u3-u10)–[`R10.50`](history/roadmap/r10.md#r1050-check-manual-menu-paths-against-the-app-usability-u12-u9) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide)–[`R12.14`](history/roadmap/r12.md#r1214-manual-rendering--layout-bug-fixes), [`R12.16`](history/roadmap/r12.md#r1216-symptom-first-troubleshooting-and-a-fuller-release-notes-template) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)–[`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta), [`R14.6`](history/roadmap/r14.md#r146-alpha-to-beta-project-upgrade-test)–[`R14.8`](history/roadmap/r14.md#r148-capture-a-beta-compatibility-baseline) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.24`](history/roadmap/r16.md#r1624-unify-live-and-headless-control-dispatch-and-decompose-desktop-host) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping) (`R17.2`/`R17.3` external checks folded into `R10.24`/`R17.9`; `R17.4` external trial folded into `R14.5`) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.6`](history/roadmap/r23.md#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) *(niche desktop GUI forms in `R23.3`–`R23.6` deferred)* |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.4`](history/roadmap/r25.md#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta), [`R25.6`](history/roadmap/r25.md#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) |
| [R26 Modern statistical methods](history/roadmap/r26.md#r26-modern-statistical-methods) | [`R26.8`](history/roadmap/r26.md#r268-complete-the-standard-p-value-adjustment-set) |
