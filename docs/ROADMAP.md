# CurveBook Roadmap

Claimable engineering roadmap for **CurveBook**, organized by current horizon rather than historical milestone number. Verified capabilities, live counts, and known limits live in [`STATUS.md`](STATUS.md); completed items live in the [archive index](#completed-roadmap-items) and [Roadmap History](history/roadmap.md).

**Baseline (`2026-12-03`):** `v0.1.0-alpha.1` (2026-11-17) and `v0.1.0-beta.1` (2026-11-30, `9b69691`, Zenodo DOI [`10.5281/zenodo.24687273`](https://doi.org/10.5281/zenodo.24687273), Homebrew tap [`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta)) are shipped; all **Beta** gates are complete. The `egui 0.37` desktop GUI (`65 / 65` five-stage workflows, `17` locales with native-reviewed `es` and `da`), `.pzfx`/`.prism` interop (`15` live-recompute designs, schema `v9` project merging), `R23` analytical breadth, `R26.8` *p*-value adjustments, `R10.43`–`R10.54` usability fixes, `R12.15` tutorial, `R17.10` undo grouping, `R16.22`–`R16.30` / `R16.33`–`R16.36` streamlining, WASM retirement (`bceb57b`), the 2026-12-02 PR/hotspot audit remediation (`b4ec4f4`), `R14.5` `.mcpb` packaging, and the live Pages site (`curvebook.org`) are on `main`.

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
| **Desktop usability & docs finish** | [`R10.55`](#r1055-translate-studio-inspector-labels-and-catch-silent-english-fallbacks)–[`R10.58`](#r1058-desktop-notices-that-stay-with-their-project-and-work-with-screen-readers), [`R17.11`](#r1711-keep-desktop-edits-recoverable-when-the-journal-write-fails) (recovery journal) | [`R10.44`](history/roadmap/r10.md#r1044-settings-first-analyze-flow-usability-u3)–[`R10.54`](history/roadmap/r10.md#r1054-excluded-source-cell-indicator-on-downstream-result-sheets), [`R12.15`](history/roadmap/r12.md#r1215-tutorial-first-desktop-getting-started-page-and-tutorial-writing-rule), [`R17.10`](history/roadmap/r17.md#r1710-group-repeated-small-edits-into-one-undo-step) (done) | Current focus |
| **Interface declutter** | [`R27.1`](#r271-one-home-per-action-inventory-step-counts-and-a-duplicate-control-guard) (inventory + guard) → [`R27.2`](#r272-result-sheets-one-parameters-button-and-one-place-for-assumption-warnings)–[`R27.6`](#r276-merge-near-duplicate-menu-items) → [`R27.7`](#r277-reshoot-site-screenshots-from-realistic-defaults) (screenshots) | `R27.2` and `R27.3` both edit the `top_chrome.rs` toolbar table, so land them in sequence; `R27.7` after `R27.2`–`R27.5`; coordinate `R27.3` with [`R10.55`](#r1055-translate-studio-inspector-labels-and-catch-silent-english-fallbacks) and `R27.2` with [`R10.58`](#r1058-desktop-notices-that-stay-with-their-project-and-work-with-screen-readers) | Current focus |
| **Desktop & engine maintainability** | [`R16.31`](#r1631-re-home-legacy-tests-and-modules) (`apps/curvebook`, `ui-egui`, source allowlists), [`R16.32`](#r1632-retire-deprecated-wire-parameter-aliases) (release note), [`R16.37`](#r1637-split-oversized-modules-by-responsibility) (`37b`/`37c` remaining splits), [`R16.38`](#r1638-measure-then-decide-on-splitting-ui-egui), [`R16.39`](#r1639-compact-and-prune-integration-tests) | [`R16.22`](history/roadmap/r16.md#r1622-typed-engine-command-enum-and-in-process-execution-path)–[`R16.30`](history/roadmap/r16.md#r1630-forms-rollout), [`R16.33`](history/roadmap/r16.md#r1633-one-import-state-model)–[`R16.36`](history/roadmap/r16.md#r1636-slim-xtask), [`R16.40`](history/roadmap/r16.md#r1640-reconcile-and-archive-landed-streamlining-items) (done); `R16.39` amends `R16.31`; `R16.38` after `R16.37` `ui-egui` splits | Current focus |
| **Lab & office interoperability** | [`R17.8`](#r178-import-openreadout-plate-reads-with-well-provenance) (OpenReadout), [`R17.9`](#r179-word-and-powerpoint-export) (`.docx`/`.pptx`), [`R10.33`](#r1033-advanced-importpaste-special-live-link-persistence--export-figure-options), [`R17.12`](#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) (long-format reshape) | Independent | Current focus |
| **Modern statistical methods** | [`R26.1`](#r261-negative-binomial-regression-for-overdispersed-counts)–[`R26.6`](#r266-bayes-factors-for-t-tests), [`R26.9`](#r269-newcombe-score-interval-for-the-roc-auc)–[`R26.10`](#r2610-ar1-covariance-for-reml-mixed-models); optional [`R26.7`](#r267-bootstrap-estimation-plots-optional) | `R26.7` needs `R26.5` | Current focus |
| **1.0 signing, QA & MCP publish** | [`R8.11`](#r811-windows-authenticode-signing-after-beta), [`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate), [`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa), [`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta) | Next public release for `R14.5`; Windows/Linux desktops for `R10.24` | **1.0 gate** |
| **Microsoft Store (MSIX)** | [`R8.9`](#r89-windows-msix-packaging--microsoft-store-distribution) | Packaging independent; submission needs `R10.13`, `R10.24` | Separate channel |
| **Community translation sign-off** | [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate) (`es`, `da` reviewed; `12` `[Draft]` LTR/CJK locales remaining; `ar`/`he` RTL unlikely) | Native-speaker volunteers | Ongoing (non-blocking) |
| **Advanced graphing & visual backlog** | [`R24.1`](#r241-advanced-graph-formatting-axes-scale-bars-heatmaps--multivariate-visuals-post-beta)–[`R24.3`](#r243-workflow-specification-backlog--full-visual-parity-audit-post-beta) | None | Deferred backlog |

**Release gates:** **Alpha** (`v0.1.0-alpha.1`) and **Beta** (`v0.1.0-beta.1`) are complete. **1.0** requires Windows Authenticode signing ([`R8.11`](#r811-windows-authenticode-signing-after-beta)), cross-OS desktop smoke QA ([`R10.24`](#r1024-windows--linux-desktop-gui-smoke-qa-10-gate)), a representative macOS manual walkthrough & first-time README check ([`R10.13`](#r1013-human-operable-50-workflow-acceptance--manual-qa)), and MCP Registry publication ([`R14.5`](#r145-mcp-bundle-mcpb-and-mcp-registry-listing-post-beta)). Legacy `G1`–`G14`, `Slice 0`, `S1`–`S2`, `M0`–`M8+`, and `#known-defects` records live in [`history/legacy-ids-and-defects.md`](history/legacy-ids-and-defects.md).

---

## Current focus — Desktop usability, docs & undo polish

### R10.55 Translate Studio inspector labels and catch silent English fallbacks
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: none · Gate: none · Est. note: 6–10 h

The i18n coverage test passes while parts of the graph inspector stay in English in every locale. `ui_kit::choice_row_with_tooltip` draws `ChoiceRowSpec::label` without translating it, and `widgets::subheader` passes its text to `i18n::tr_or`, which returns the text unchanged when it is not a catalog key. On 2026-12-03, **Number at Risk**, **Palette**, **Grouped Arrangement**, **Symbol**, **Orientation**, **Data points**, **Fitted curve overlay**, and **Show symbols** had no entry in `crates/ui-egui/locales/catalog.tsv`, and `trailing_studio/` held about 62 literal `label: "…"` call sites. The coverage test in `crates/ui-egui/src/i18n/tests.rs` also pins catalog, command, and locale totals, so every new key forces unrelated test edits.

**Files:** `crates/ui-egui/src/egui_shell/trailing_studio/{graph_inspector/*,page_layout.rs}`, `crates/ui-egui/src/egui_shell/{ui_kit.rs,widgets.rs}`, `crates/ui-egui/src/i18n.rs`, `crates/ui-egui/src/i18n/tests.rs`, `crates/ui-egui/locales/catalog.tsv`.

- [ ] Move the literal labels in `graph_inspector/data_tab.rs` (starting with the survival **Number at Risk** toggle) into catalog keys, then the other `graph_inspector/*` files and `page_layout.rs`. Every new key needs all locale columns: reviewed `es` and `da` text, and `[Draft]` text for the rest (see [`R8.12`](#r812-desktop-rtl-gui-mirroring--native-speaker-translation-review-10-gate)).
- [ ] Replace the pinned totals in `i18n/tests.rs` with values derived from `LOCALES`, `all_keys()`, `cmd::registry()`, and `UI_COMMANDS`. Keep the duplicate-key, missing-translation, and command-label coverage checks.
- [ ] Add a guard so this cannot recur unnoticed. Recommended: in test-support builds, record every `tr_or` / label lookup that misses the catalog, render the Studio inspector panels under `de` in `ui_shell_suite`, and assert no misses. Typing Studio labels as catalog keys is the stricter follow-up; record which was chosen.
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

### R17.11 Keep desktop edits recoverable when the journal write fails
Owner: open · Status: todo · Was: opportunity review 2026-12-03 · Depends on: [`R17.10`](history/roadmap/r17.md#r1710-group-repeated-small-edits-into-one-undo-step) (done) · Gate: none · Est. note: 12–18 h

The desktop host applies an edit first and writes the crash-recovery journal second, so a failed journal write leaves the edit visible in memory but not recoverable after a crash. This happens on all three desktop paths: menu commands (`execute_and_journal` / `execute_typed_and_journal` in `apps/curvebook/src/desktop_host/mod.rs`), GUI intent batches (`commit_all_if_settled` followed by `record_ui_mutation_checkpoint` in `apps/curvebook/src/gui_window.rs`), and live control requests (`apply_control_journal_steps`). The engine already rolls back on journal failure (`Session::execute_and_record`, `execute_typed_and_record`, and `execute_atomic_group` in `crates/engine/src/lib.rs`), but the desktop host does not use it.

**Files:** `apps/curvebook/src/{desktop_host/mod.rs,desktop_host/file_ops.rs,gui_window.rs,live_control.rs}`, `crates/ui-egui/src/lib.rs` (`UiApp::execute_command` / `execute_typed`), `crates/ui-egui/src/egui_shell/trailing_studio/mod.rs` (buffered small edits).

- [ ] Route menu commands through the engine's journal-aware execution, adding a `UiApp` entry point that takes the journal so `mutation_seq`, the batch undo log, and recent files only advance when the journal write succeeds.
- [ ] Commit each GUI intent batch and its journal checkpoint as one rollback scope that also restores `UiApp`-level state. Apply the same rule to live control requests.
- [ ] Keep a buffered small edit (`R17.10` spinners and steppers) pending when its flush fails to journal, so the next pause, `Enter`, or focus change retries it instead of dropping it.
- [ ] Test through a human-path test with an injected failing `JournalBackend`: nudge a spinner, then check the document is unchanged, an error banner shows, and the value commits once the backend recovers. Add host-level tests for the menu and control paths.

---

## Current focus — Interface declutter (`R27`)

A 2026-12-03 review of the menus, the contextual toolbar, and the 2026-12-02 site screenshots found that feature breadth is not the problem: the menu bar is a normal size for a scientific graphing app, and the Analyze and New Data Table dialogs already use progressive disclosure well. The friction comes from **the same action shown in several places on one screen**, panels that show every control at once, and numbers cut off when panes are narrow. These break [`interface-design.md` §4](interface-design.md#4-usability-guidelines-u1u12) **U10** ("No two controls do the same thing in the same place") and weaken **U8** and **U9**.

The review also found that `crates/ui-egui/examples/doc_screenshots.rs` deliberately turns on split view, the Family pane, the fit equation and parameter table, brackets plus compact letters, and a hand-written status banner for the site images. Those images show the busiest setup rather than the defaults (`app.family_open` defaults to `false`), so they are not evidence that defaults are cluttered. `R27.7` fixes the images; the other items act only on what the source confirms.

**Rules for every `R27` item.** Keep each action reachable through its documented replacement and preserve existing command IDs and shortcuts. Redirect tests that used a removed control to the surviving path, preserving their behavioral assertions. Identify the affected usability guidelines in the PR and regenerate derived files when their source registry changes. See [`AGENTS.md` §3](../AGENTS.md) and [`interface-design.md` §7](interface-design.md#7-review-rule).

### R27.1 One home per action: inventory, step counts, and a duplicate-control guard
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: none · Gate: none · Est. note: 8–12 h

There is no record of which commands appear in which on-screen controls, and no check that stops a new pane, banner, or toolbar entry from repeating one that is already visible. The U9 step counts for the five key tasks in [`interface-design.md` §4](interface-design.md#key-tasks-for-step-counts-u9) have not been taken, so the other `R27` items have no baseline to improve on.

**Files:** `crates/ui-egui/src/egui_shell/frame_meta.rs` and the inventoried widget emitters, `crates/ui-egui/tests/ui_shell_suite/`, `docs/interface-design.md` §4, `docs/evidence/user-interface.md`.

- [ ] Starting from an empty project at 1440×900 with default panes, inventory visible controls by region in each sheet context (empty workspace, data, Multiple Variables, result, graph, layout, info). Include split view and the Inspector open on Interpret and Layout Composer. Record each duplicate's controls, effective target, and surviving location or reason for retention in `docs/evidence/user-interface.md`.
- [ ] Count clicks, key presses, and decisions for the five U9 key tasks and record them next to the inventory as the `R27` baseline.
- [ ] Define a duplicate under U10 as two visible, enabled controls with the same user action, effective target, and options that affect the outcome. Exclude the menu bar, command palette, and shortcuts from the workspace guard. Add inspection metadata to actions in the inventory as needed, including those without a command ID.
- [ ] In `ui_shell_suite`, check settled `FrameInspectMeta` for the inventoried states. Prove the guard rejects two **Parameters** controls for the same result and accepts different result targets, the 85 mm and 114 mm presets, and **Data Analyzed** versus **Analyze**. Track existing duplicates as named exceptions with reasons and remove each exception when its duplicate is resolved.

### R27.2 Result sheets: one Parameters button and one place for assumption warnings
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: [`R27.1`](#r271-one-home-per-action-inventory-step-counts-and-a-duplicate-control-guard) · Gate: none · Est. note: 14–20 h

**Parameters** appears in the toolbar, the results pane header, and Interpret. Some assumption warnings appear in both Interpret and the bottom banner. **Why?** opens a copyable explanation, while **Inspect Details** opens a diagnostic result tab. **Copy Methods Report** and **Inspect Diagnostics** also appear in the Analyze menu.

**Files:** `crates/ui-egui/src/egui_shell/{top_chrome.rs,results_view.rs,center_stage.rs}`, `crates/ui-egui/src/egui_shell/trailing_studio/results_interpret.rs`.

- [ ] Use **Parameters** in the toolbar as the primary action and retain its shortcut hint. Remove pane-header and Interpret copies where the toolbar can edit the same result. Verify both panes in split view and provide a pane-local entry when the toolbar cannot target an editable result shown there.
- [ ] Suppress the bottom banner only when the matching warning is visible in the expanded Assumptions panel for the same result. Keep the banner available when Interpret is collapsed, on Methods, pinned to another sheet, or filtering out that warning. For warnings shown in Interpret, use one banner action that reveals the matching warning. Preserve the copyable explanation and link to the diagnostic result tab there. Keep a direct banner path for diagnostics without a matching Interpret entry, including fit-specific actions.
- [ ] Keep **Data Analyzed** and the **Analyze** overflow. Remove **Copy Methods Report** and **Inspect Diagnostics** from the toolbar and verify both still work from the Analyze menu and command palette. Verify the existing result-table copy and clustering actions remain reachable.
- [ ] Verify a same-result warning moves between the banner and Interpret without disappearing or showing twice. Exercise Methods, a pinned different sheet, and a filter that hides an inconclusive warning. Verify the diagnostic-tab link, explanation copy, and a nonlinear-fit warning. Recount U9 key task 2 (one-way ANOVA with Tukey and brackets) and remove the `R27.1` exceptions this item resolves. Coordinate shared presentation with [`R10.58`](#r1058-desktop-notices-that-stay-with-their-project-and-work-with-screen-readers), which covers desktop notices.

### R27.3 Graph and layout sheets: drop repeated toolbar actions and group the Layout Composer
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: [`R27.1`](#r271-one-home-per-action-inventory-step-counts-and-a-duplicate-control-guard); land after [`R27.2`](#r272-result-sheets-one-parameters-button-and-one-place-for-assumption-warnings) (shared `top_chrome.rs` table) · Gate: none · Est. note: 12–16 h

On a graph sheet, toolbar **Format** often repeats the expanded Graph Inspector. It also opens a collapsed rail or brings formatting back after point brushing. On a layout sheet, **Layout Composer** and **Export Figure** appear in both the toolbar and the Composer, and **Rulers** appears in the toolbar and footer. The toolbar **Page Preset** applies the 130 mm preset. The Composer also exposes page, arrangement, z-order, and insert controls at once, and its z-order labels truncate.

**Files:** `crates/ui-egui/src/egui_shell/{top_chrome.rs,status_footer.rs}`, `crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs`, `crates/ui-egui/locales/catalog.tsv`.

- [ ] Hide toolbar **Format** only while the expanded Graph Inspector shows formatting for the active graph. Test that **Format** stays available with a hidden or collapsed Inspector, an Inspector pinned to a different sheet, and point brushing active. Verify activating it reveals formatting for the intended sheet in each case.
- [ ] Keep **Layout Composer** as the primary layout toolbar action and **Export Figure** alongside it. Remove the panel copies. Remove toolbar **Rulers** and **Page Preset** after verifying rulers still toggle from the footer and View menu and the 130 mm preset still applies its exact dimensions from the Canvas Preset menu.
- [ ] Group the panel into collapsible sections: **Page** (size, orientation, margins, DPI, snap), **Arrange** (grid, align, badges, z-order, equal scaling), and **Insert** (graph panels, images, embedded table). Remember the open/closed state per window. Use z-order labels that fit (for example icon buttons with tooltips) and catalog keys for every label (shared with [`R10.55`](#r1055-translate-studio-inspector-labels-and-catch-silent-english-fallbacks)).
- [ ] Recount U9 key tasks 1 and 5 and remove the `R27.1` guard exceptions this item clears.

### R27.4 Project Navigator: one way to create a sheet, and decide the Family pane's role
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: [`R27.1`](#r271-one-home-per-action-inventory-step-counts-and-a-duplicate-control-guard) · Gate: none · Est. note: 10–16 h

Navigator creation rows overlap with toolbar and Insert actions. Some rows have distinct behavior. **New Info** duplicates the first Info sheet, and Navigator **New Graph** picks a data source directly while Insert offers a source picker. Navigator **New Data Table** sends `sheet.createData` with no parameters (a 12×2 XY table), while toolbar **New** creates a 3×8 Column table, so the same label makes different tables (U3). The Family pane shows lineage separately from the Navigator. Coordinate header controls and focus with [`R10.57`](#r1057-project-navigator-tree-leftright-keys-and-expanded-state).

**Files:** `crates/ui-egui/src/egui_shell/{leading_dock,top_chrome}.rs`, `crates/ui-egui/src/lib.rs` (`family_open`), `crates/ui-egui/src/menus/menu_bar.rs` (`View` menu).

- [ ] Make every quick **New Data Table** entry (toolbar **New**, Navigator, Insert, and command palette) create the same table. Recommended: open the Welcome table-type chooser, so no entry silently picks XY or Column (remembering the last choice stays [parked](#parked)); otherwise document one shared default. Then use toolbar **New** for quick data-table creation and toolbar **Analyze** for a new analysis, and remove the corresponding Navigator rows. For the other quick actions, use one compact, keyboard-reachable button on each applicable Navigator header. Use **Duplicate First Info Sheet** for Info, **New Graph** for Graphs, and **New Layout** for Layouts as the accessible names. Use the Navigator as the quick graph entry when its header is reachable and the contextual toolbar when the Navigator is hidden or collapsed. Keep Insert's graph source picker as the explicit source-selection path.
- [ ] Verify each surviving action through the rendered UI. **New** and Insert **New Data Table** produce the same table type and size, **Analyze** opens the analysis flow, Info duplicates the first existing Info sheet, and **New Layout** creates a layout. Quick **New Graph** uses the active data sheet or falls back to the first with the Navigator open or collapsed. The picker lets the user choose a different source. Check that each header action and its expand/collapse action have separate hit targets and keyboard focus. Redirect existing human-path tests to these controls and verify the `R27.1` guard passes.
- [ ] Keep Family as an optional lineage view, closed by default. Show its list when the selected sheet has related sheets, and verify that the existing toggle and shortcut still expose upstream and downstream navigation.

### R27.5 Results tables never hide p-values or test statistics
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: none · Gate: none · Est. note: 6–10 h

When the results pane is narrow (for example beside a graph in split view), numeric cells truncate with an ellipsis ("0.001…", "< 0.00…"), hiding the value the user came for. Numbers must never be cut off silently.

**Files:** `crates/ui-egui/src/egui_shell/results_view.rs` (column widths, `format_result_cell_semantic_localized`).

- [ ] Once a numeric cell is brought fully into view, paint its entire value using the active locale, `p_value_format`, and significant figures. Use horizontal scrolling for overflow. Pin the row label where room permits and give the numeric viewport priority when the pinned label would make a numeric cell unreachable.
- [ ] Handle values outside the initial width sample and refresh widths when formatting changes. Keep measurement bounded during scrolling and preserve virtualization. Reserve ellipsis for text, with the full text available in a tooltip and the AccessKit name. Coordinate the visible row and cell geometry with [`R10.56`](#r1056-keyboard-navigation-and-accessible-cells-in-results-tables).
- [ ] In a rendered narrow-split workflow, scroll to a longer value outside the initial width sample. Include a p-value with a comparison sign, a test statistic, and an exact integer in the fixture. Compare the painted values with the reference result formatted using the active settings, then repeat after changing locale or precision. At the smallest supported Results pane width, verify that horizontal scrolling can bring a numeric cell fully into view and its value is complete.

### R27.6 Merge near-duplicate menu items
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: none · Gate: none · Est. note: 8–12 h

The menu bar is a reasonable size, but some entries split one idea into several items: `Data › Freeze` and `Unfreeze`; `Graph › Format` and `Format Points`; five paste commands in `Edit`; and three exclusion commands in `Edit`.

**Files:** `crates/ui-egui/src/menus/{menu_bar,ui_commands,tooltips}.rs`, the `ui.invoke_menu` path resolver and tests, `crates/ui-egui/locales/catalog.tsv`, `crates/mcp/src/ui_catalog.rs` (regenerated), affected manual pages.

- [ ] Show one **Freeze Sheet** / **Unfreeze Sheet** item whose label follows the sheet's state.
- [ ] Move **Paste Transposed**, **Paste Link**, **Paste Result Table**, and **Paste Image** into an `Edit › Paste Special ▸` submenu, keeping **Cut**, **Copy**, and **Paste** at the top level.
- [ ] Group the exclusion commands under `Edit › Exclusions ▸`. Keep **Format Points** in the Graph menu as the action for formatting selected points.
- [ ] Preserve command IDs, shortcuts, and existing supported `ui.invoke_menu` paths for moved or relabeled actions. Retain the old paths as aliases to the same command and enforce its current enablement for both aliases and new paths. Advertise the new visible paths in the command catalog and manual.
- [ ] Verify the new hierarchy in both native and in-window menus. Test old and new paths in both string and segment-array form, including freeze and unfreeze after the sheet state changes. Verify ID-based dispatch and shortcuts still work, regenerate the UI catalog, and run `cargo xtask ui-commands --check`.

### R27.7 Reshoot site screenshots from realistic defaults
Owner: open · Status: todo · Was: interface clutter review 2026-12-03 · Depends on: [`R27.2`](#r272-result-sheets-one-parameters-button-and-one-place-for-assumption-warnings)–[`R27.5`](#r275-results-tables-never-hide-p-values-or-test-statistics) · Gate: none · Est. note: 3–5 h

`doc_screenshots.rs` builds the site images with split view, the Family pane, fit equation and parameter table, brackets plus compact letters, and a hand-written status banner reading "One-Way ANOVA | Tukey Post-Hoc | CLD & Brackets | QOL-7 Diagnostics". The banner shows an internal ID (breaking U2) and the images present CurveBook as busier than its defaults.

**Files:** `crates/ui-egui/examples/doc_screenshots.rs`, `docs/images/workspace-*.png`, `docs/images/tutorial-step*.png`, affected README, site, and manual captions and alt text.

- [ ] Record the purpose and expected pane and overlay state of each image. Use default pane visibility and overlays for general workspace views. Use split view or an extra overlay when the image demonstrates that feature. Remove the hand-written status banner.
- [ ] Regenerate with `cargo xtask screenshots`. Inspect each changed image at its published size and verify that it shows its intended panes and overlays, has legible values and controls, and matches every README, site, and manual caption and alt text that references it. Update descriptions when pictured content changes, especially references to the Family tree and diagnostic banner.
- [ ] Run `cargo xtask screenshots --check` and `cargo run -p xtask --features docs-site -- docs-site --check` after visual review.

---

## Current focus — Codebase streamlining

**Progress (`2026-12-03`, snapshot `ce5564d`):** `940` Rust files, `649,610` SLOC (`418,248` prod / `230,559` test, `3,907` tests + `18` proptests via `cargo xtask stats --exact`; `73` files ≥ 2,000 lines, down from `654k` SLOC on `8d5ac3c`). [`R16.25`](history/roadmap/r16.md#r1625-finish-the-typed-command-cutover)–[`R16.30`](history/roadmap/r16.md#r1630-forms-rollout), [`R16.33`](history/roadmap/r16.md#r1633-one-import-state-model)–[`R16.36`](history/roadmap/r16.md#r1636-slim-xtask), and [`R16.40`](history/roadmap/r16.md#r1640-reconcile-and-archive-landed-streamlining-items) are complete and archived; [`R16.31`](#r1631-re-home-legacy-tests-and-modules), [`R16.32`](#r1632-retire-deprecated-wire-parameter-aliases), and [`R16.37`](#r1637-split-oversized-modules-by-responsibility) have remaining sub-tasks below, followed by [`R16.38`](#r1638-measure-then-decide-on-splitting-ui-egui) and [`R16.39`](#r1639-compact-and-prune-integration-tests).

### R16.31 Re-home legacy tests and modules
Owner: open · Status: in progress (`engine` through `xtask` re-homed in `98922bc`, `5422493`, `e7da173`, `266e0c7`, `c4fdd53`; `73` `apps/curvebook` and `ui-egui` test allowlist entries plus `13` source allowlist entries remain) · Was: Codebase streamlining plan 2026-12-02 (supersedes draft `R21.5`) · Depends on: [`R16.29`](history/roadmap/r16.md#r1629-test-pilot-engine-methods-report-tests) (done) · Gate: none

Grandfathered allowlists in `xtask/src/layers.rs` have dropped from `238` to `73` `GRANDFATHERED_LEGACY_TEST_FILES` entries (`apps/curvebook` and `crates/ui-egui` only), alongside `4` `GRANDFATHERED_LEGACY_SRC_FILES` and `9` `GRANDFATHERED_LEGACY_SRC_MODS` entries.

**Files:** `apps/curvebook/tests/`, `crates/ui-egui/tests/`, `crates/ui-egui/src/` & `crates/testkit/src/` legacy modules, `xtask/src/layers.rs`, `docs/evidence/`, `docs/gui-workflows.md`.

- [x] Finish `crates/testkit/` helper deduplication surfaced by [`R16.29`](history/roadmap/r16.md#r1629-test-pilot-engine-methods-report-tests) (`3517422`, `5422493`).
- [ ] Re-home the remaining `73` `GRANDFATHERED_LEGACY_TEST_FILES` entries in `apps/curvebook` and `crates/ui-egui` into domain-named modules (`engine`, `stats`, `fit`, `chart`, `format`/`transform`, `cli`/`mcp`, small crates, and `xtask` are complete in `98922bc`–`c4fdd53`), retiring only proven same-input/same-assertion duplicates naming the surviving test and leaving reserved binaries untouched. For table-driven rewrites, shared fixtures, and coverage-checked retirement beyond verbatim moves, see [`R16.39`](#r1639-compact-and-prune-integration-tests).
- [ ] Rename wave-named source modules in `GRANDFATHERED_LEGACY_SRC_FILES` (`4` entries) and `GRANDFATHERED_LEGACY_SRC_MODS` (`9` entries) after what they contain, delete all three allowlists once empty so `cargo xtask layers` rejects new wave-named files outright, and update moved test citations in `docs/evidence/` and `docs/gui-workflows.md`.

### R16.32 Retire deprecated wire parameter aliases
Owner: open · Status: in progress (code, tests, and schemas landed in `d2b970b`; release-notes bullet remains) · Was: Codebase streamlining plan 2026-12-02 (follow-up to [`R16.5`](history/roadmap/r16.md#r165-retire-duplicate-parameter-spellings-after-the-egui-cutover)) · Depends on: [`R16.25`](history/roadmap/r16.md#r1625-finish-the-typed-command-cutover) (done) · Gate: none

**Files:** `crates/engine/src/cmd/params.rs`, `crates/doc/src/param_spellings.rs`, `crates/format/src/versioned.rs`, `docs/release/`.

- [ ] Document the live wire-alias removal in the next public release notes (noting `v0.1.0-beta.1` carried the `R16.5` deprecation warnings).
- [x] Removed `x-deprecated-aliases` and wire `DeprecationScope` handling in `crates/engine/src/cmd/params.rs` while keeping journal-v1 / `curvebook.batch.v1` normalization and persisted `#[serde(alias = ...)]` attributes intact (`d2b970b`).
- [x] Added dual-path compatibility coverage (`apps/curvebook-cli/tests/cli_suite/wire_alias_retirement.rs`) verifying CLI/MCP/`--control` rejection of retired spellings vs. journal-v1 and batch-v1 replay (`d2b970b`).

### R16.37 Split oversized modules by responsibility
Owner: open · Status: in progress (`37a`, `control_io/`, `archive/`, `methods_report/`, and desktop inline tests landed; `import_wizard.rs`, `grid_view.rs`, `inspect_bridge.rs`, `ui_kit.rs`, and the ≥ 2,000-line review queue remain) · Was: Codebase streamlining plan 2026-12-02 · Depends on: **37a** done; **37b** unblocked (`R16.27`/`R16.33`/`R16.34` done); **37c** unblocked (`R16.30` done) · Gate: none

**Files:** `crates/ui-egui/src/egui_shell/{import_wizard.rs,inspect_bridge.rs,ui_kit.rs}`, `crates/ui-egui/src/grid_view.rs`, remaining ≥ 2,000-line `.rs` files (`73` on 2026-12-03).

- [x] **37a (Pre-`R16.30` modal splits):** Split `transform_modals/` (`42c5252`), `stats_modals/nested_misc.rs` (`c5f7c56`), `fit_modal/` (`e38a6ce`), and `app_modals/` (`6c72b8d`) by responsibility.
- [ ] **37b (Post-cleanup shell/control splits):** Split `import_wizard.rs` (`2,828` lines), `grid_view.rs` (`3,528` lines), and `inspect_bridge.rs` (`4,315` lines) (`control_io/` split in `47befe6` / `bcef4a4`).
- [ ] **37c (Independent splits & review queue):** Split `ui_kit.rs` (`2,919` lines) and triage the remaining ≥ 2,000-line file review queue (`crates/format/src/archive/` split in `cecf12b`, `crates/engine/src/methods_report/` in `05864f8`, and large desktop inline unit tests in `77c42cd`).

### R16.38 Measure, then decide on splitting `ui-egui`
Owner: open · Status: todo · Was: Codebase streamlining plan 2026-12-02 · Depends on: [`R16.30`](history/roadmap/r16.md#r1630-forms-rollout) (done), [`R16.33`](history/roadmap/r16.md#r1633-one-import-state-model) (done), [`R16.34`](history/roadmap/r16.md#r1634-shared-control-framing-and-sheet-resolution) (done), [`R16.37`](#r1637-split-oversized-modules-by-responsibility) · Gate: none · Est. note: 4–6 h (measurement) + conditional split

`curvebook-ui-egui` is the largest crate in the workspace, but splitting crates adds cross-crate API friction and should only happen if incremental compile/link times remain painful after streamlining.

**Files:** `crates/ui-egui/`, `docs/architecture.md`, `xtask/src/layers.rs`.

- [ ] Measure clean and incremental rebuild plus test-link times after touching one modal file (before and after `R16.30`–`R16.37`) and record the timings and threshold decision.
- [ ] If incremental compile/link times remain above threshold, extract `curvebook-ui-kit` first, then control/OS integration, then grid/import, updating [`docs/architecture.md`](architecture.md) and `xtask/src/layers.rs`; otherwise close with the recorded numbers.

### R16.39 Compact and prune integration tests
Owner: open · Status: todo · Was: Test compaction plan 2026-12-02 (amends [`R16.31`](#r1631-re-home-legacy-tests-and-modules)) · Depends on: [`R16.29`](history/roadmap/r16.md#r1629-test-pilot-engine-methods-report-tests) (done), [`R16.31`](#r1631-re-home-legacy-tests-and-modules) · Gate: none · Est. note: 24–40 h

Verbatim moves under [`R16.31`](#r1631-re-home-legacy-tests-and-modules) leave repetitive integration tests intact (on 2026-12-02: 73 `GRANDFATHERED_LEGACY_TEST_FILES` entries — 59 in `ui-egui`, 14 in `apps/curvebook` — and about 194k `tokei` test lines). `R16.39` amends that policy so repetitive tests are compacted into table-driven domain suites and provably redundant tests are retired, targeting about 15–30k fewer test lines (recalibrated after Phase 1B) with zero lost production line coverage.

**Policy & guardrails (also recorded in [`development.md`](development.md#tests--numerical-verification)):**
- **Rewrites:** Test bodies may be rewritten into declarative case tables and shared fixtures.
- **Dual-proof retirement rule:** Retiring a test requires **both** (1) a PR behavioural ledger naming a surviving test that asserts the same observable behaviour (same control/widget and same state change or value; a user journey merely passing through the feature does not count) and (2) a line-by-line `cargo xtask coverage -p <crate>` proof before/after comparing the **sets** of covered `src/` `DA` lines (>0 hits), not summary totals, via a small PR-attached script, listing and justifying every lost line (timing- or thread-dependent paths may be excluded only if listed with a reason; adding a compare mode to `xtask coverage` requires maintainer approval per [`AGENTS.md`](../AGENTS.md) §3).
- **Never retire:** `D1` or NIST StRD oracles; degenerate-input cases (`NaN`, `±Inf`, empty, zero variance, singular matrices); security, hostile-input, or size- and CRC-cap tests (e.g. `audit_p8_web_vws.rs`); `proptest!` and fuzz tests; `issue_<N>_*` regressions; single-undo and atomicity regressions (e.g. `audit_p6_atomic_undo.rs`); five-stage `WorkflowRun` checks. Explicitly keep, compact, and re-home rather than delete: `audit_p6_atomic_undo.rs`, `r17_7_plate_auc_gui.rs`, `audit_p8_web_vws.rs`, and the catalog-restriction test in `r19_2_levene_ui.rs`.
- **Engine minimum, citations & `D1` preservation:** Engine tests keep at least one end-to-end numeric assertion per `AnalysisKind` proving parameters pass from `Session` through to the result sheet. Cited tests in `docs/evidence/*` may move or retire only if repointed to an equivalent assertion (`cargo xtask status`). For `D1` table rewrites, every case's expected values and citation strings must survive (a shared tolerance constant may replace repeated literals) and no case tolerance may get looser, verified by a before/after extraction script attached to the PR.

**Files:** `crates/ui-egui/tests/{common,r15_shell_suite,r10_perf_suite}/`, `apps/curvebook/tests/desktop_suite/`, `crates/{stats,fit,transform,format,engine,mcp,chart}/tests/`, `apps/curvebook-cli/tests/`, `xtask/src/{layers,ci}.rs`, `.config/nextest.toml`, `docs/{ci.md,evidence/}`.

- [ ] **Phase 0 (Baseline):** Record per-crate `cargo xtask stats --exact` (production/test split), test counts, and `lcov` files for `ui-egui`, `engine`, `stats`, `fit`, `format`, and `apps/curvebook` on current `main`; store them in the Phase 0 PR body or a dated `docs/evidence/` note, not in `ROADMAP.md` ([`pitfalls.md` §2](pitfalls.md#2-hardcoded-headline-counts-going-stale)).
- [ ] **Phase 1A (Shell fixtures):** Add `ShellFixture` (rich project, all eight table archetypes, driver plus dialog helpers) in `crates/ui-egui/tests/common/` and move duplicated setup across 8+ files onto it with zero behaviour or coverage change.
- [ ] **Phase 1B (Pilot):** Compact `r15_3_stage_canvas.rs` (~3.3k lines) into `stage_and_split.rs`, triage retirement candidates under the dual-proof rule, and record the line delta, line-by-line coverage diff, and ledger. **Stopping rule:** if the pilot file shrinks by less than ~15%, continue only with fixtures, `D1` tables, and builders (Phases 1A, 3, 4), drop Phase 1C retirement triage, and record the decision here; otherwise recalibrate per-phase targets.
- [ ] **Phase 1C (`ui-egui` rollout & rename):** Compact and triage the remaining 59 `ui-egui` legacy files into ~8 domain modules (`shell_chrome`, `welcome_and_nav`, `stage_and_split`, `grid_interactions`, `studio_and_footer`, `stats_and_fit_modals`, `graph_and_app_modals`, `i18n_hidpi_a11y`), move functional gap-sweep modules out of `r10_perf_suite` (keeping budget tests), and in the last PR rename `r15_shell_suite` to `ui_shell_suite` (updating `xtask/src/layers.rs`, `xtask/src/ci.rs`, `.config/nextest.toml`, `docs/ci.md`, and `docs/evidence/*`).
- [ ] **Phase 2 (Desktop):** Apply the same policy to the 14 `apps/curvebook` legacy files (parallel with Phase 1C), then delete `GRANDFATHERED_LEGACY_TEST_FILES` in `xtask/src/layers.rs`.
- [ ] **Phase 3 (`D1` oracle tables):** Rewrite per-case tests in `stats`, `fit`, and `transform` domain modules (e.g. `multiplicity.rs`, `anova_reml.rs`, `d1_*`) into `OracleCase` tables carrying each row's citation and tolerance (parallel with Phase 1), verified by the `D1` preservation script, `nist_strd`, and line-by-line coverage diff.
- [ ] **Phase 4 (Builders & runners):** Add `PrismZipBuilder`/`PzfxXmlBuilder` for `format` (`external_archive_interop.rs` and others), typed `EngineCommand` table runners for `engine` (keeping the per-`AnalysisKind` numeric minimum), JSON-RPC case tables for `mcp`, subcommand tables for `cli`, and scene matrices for `chart` (parallel).

**Per-PR gates:** `cargo xtask ci quick`, `cargo xtask layers`, `cargo xtask status`, `cargo xtask workflows` (when touching `ui-egui`), `cargo test -p curvebook-stats -p curvebook-fit -p curvebook-math --test nist_strd` (Phase 3), line-by-line coverage diff, and `D1` preservation check (oracle rewrites); report `stats --exact` test-line/test-count deltas, coverage diff, and retirement ledger (`retired test -> surviving test`) in the PR body.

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

### R17.12 Extract & Rearrange long-format tables with explicit variable roles
Owner: open · Status: todo · Was: flow-cytometry export review 2026-12-03 · Depends on: none · Gate: none (post-Beta) · Est. note: 18–28 h

Flow-cytometry analysis tools, plate pipelines, and R/Python scripts export long-format tables: one row per sample, with metadata columns (concentration, treatment, timepoint, donor, repeat) next to several statistic columns. These open today as Multiple Variables tables, but the linked Extract & Rearrange transform cannot turn them into the tables the common analyses need. For an XY target it only copies columns across, so it cannot make one data set per treatment with repeats as replicate subcolumns for a dose-response fit. A Grouped target with two factors only works when a subject column is set, and the desktop dialog never sets one (`subject_column: None` in `transform_modals/mod.rs`). The dialog's comma-separated text fields offer only X, Y, and a single Group field, and column roles are guessed from cell types, so a numeric repeat or donor column is treated as another measurement. The pivots already exist, but only in the in-place, heuristic `table.convertArchetype` (`pivot_mv_grouped_xy`, `pivot_mv_two_way_to_grouped` in `crates/transform/src/archetype_convert.rs`).

**Files:** `crates/doc/src/analysis.rs` (`TransformAnalysisSpec::SelectAndTransform`), `crates/transform/src/{ops/reshape_select.rs,archetype_convert.rs}`, `crates/engine/src/cmd/analysis.rs`, `crates/engine/src/methods_report/describe.rs`, `crates/format/src/archive/migration.rs`, `crates/ui-egui/src/egui_shell/transform_modals/{extract.rs,mod.rs,helpers.rs}`, `docs/schemas/`, `docs/implementation/gui-layout-spec.md` §8.6, `docs/gui-workflows.md`.

- [ ] **Persist explicit roles.** Add optional role bindings to `SelectAndTransform`: X, response, group (data sets / columns), row factor, column factor, replicate, and subject. Bind columns by stable variable identity rather than position where the model allows, so inserting a column does not silently rebind. Columns left unbound are ignored instead of guessed. Keep today's inference only when no roles are set so existing projects recompute unchanged. Add a forward migration, regenerate schemas, and accept the new parameters on `analysis.add` / `analysis.updateParams`.
- [ ] **One pivot implementation.** Move the grouped-XY and two-factor Grouped pivots into a shared module used by both Extract & Rearrange and `table.convertArchetype`, instead of keeping parallel copies. Support: XY (X + response, optional group → data sets, optional replicate → subcolumns); Column (group + response, optional subject → aligned rows); Grouped (row factor + column factor + response, replicates as subcolumns with or without a subject). Report unbalanced replicates, duplicate cells, missing levels, and non-numeric responses as typed errors or warnings rather than dropping data silently. Keep level order from `table.setCategoricalOrder`.
- [ ] **Dialog per §8.6.** Replace the text fields with variable pickers that change with the target format (as the layout spec already describes), including Subject / Replicate, a preview of the output shape, and the existing validation line. Editing an existing Extract & Rearrange result must reopen with its roles.
- [ ] **Verify.** Transform-suite tests for each target, including empty tables, a single level, unbalanced and missing replicates, duplicate subject × group cells, `NaN`/`±Inf`, and text in a numeric column. Five-stage `WorkflowRun` tests from synthetic long-format tables for three shapes: a dose-response curve (treatment × concentration × repeat → XY → agonist-response fit), a two-factor Grouped table → two-way ANOVA, and matched samples → Friedman with Dunn's test; each `LiveEdit` edits a source value and checks the downstream result updates. Check `.curvebook` save/reopen and undo/redo.
- [ ] **Docs and backlog.** Update the Extract & Rearrange manual page, `docs/gui-workflows.md`, and remove Extract & Rearrange from the parked `R23.3`–`R23.6` GUI-forms note. Importing an Extract & Rearrange step from external `.prism` files stays out of scope until a user reports one.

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
- **Niche `R23.3`–`R23.6` desktop GUI forms:** deferred 2026-12-01 until requested by Beta users; all underlying headless `L0`–`L5` capabilities remain complete via CLI, MCP, and `.prism`/`.pzfx` recompute ([`history/roadmap/r23.md`](history/roadmap/r23.md)). Extract & Rearrange options moved to [`R17.12`](#r1712-extract--rearrange-long-format-tables-with-explicit-variable-roles) on 2026-12-03.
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
| [R10 Human-operable GUI & 50-workflow human completion](history/roadmap/r10.md#r10-human-operable-gui--50-workflow-human-completion) | [`R10.1`](history/roadmap/r10.md#r101-interactive-chrome-architecture-decision--spike)–[`R10.12`](history/roadmap/r10.md#r1012-import--paste-special-and-linked-region-provenance), [`R10.14`](history/roadmap/r10.md#r1014-external-branding-exclusion-sweep--gate)–[`R10.23`](history/roadmap/r10.md#r1023-close-the-remaining-desktop-gui-gaps-beta-gate), [`R10.25`](history/roadmap/r10.md#r1025-automated-gui-completion-of-all-65-workflows-beta-gate)–[`R10.32`](history/roadmap/r10.md#r1032-desktop-workbench-authoring-welcome-hub-paste-transpose--sheet-lifecycle-ergonomics), [`R10.34`](history/roadmap/r10.md#r1034-main-gui-file-extension-naming-for-imported-project-files-beta-gate)–[`R10.54`](history/roadmap/r10.md#r1054-excluded-source-cell-indicator-on-downstream-result-sheets) |
| [R12 User documentation](history/roadmap/r12.md#r12-user-documentation) | [`R12.1`](history/roadmap/r12.md#r121-documentation-site-on-github-pages)–[`R12.5`](history/roadmap/r12.md#r125-getting-started-files-settings-and-support), [`R12.6`](history/roadmap/r12.md#r126-contributor-documentation-on-pages) *(dropped)*, [`R12.7`](history/roadmap/r12.md#r127-desktop-application-user-guide)–[`R12.16`](history/roadmap/r12.md#r1216-symptom-first-troubleshooting-and-a-fuller-release-notes-template) |
| [R13 Advanced regression, composite graphing & layout objects](history/roadmap/r13.md#r13-advanced-regression-diagnostics-composite-graphing-layout-objects--65-workflow-human-completion) | [`R13.1`](history/roadmap/r13.md#r131-domain-restricted-regression-fit-identifiability-replicate-unknown-interpolation--outlier-overlays)–[`R13.10`](history/roadmap/r13.md#r1310-missing-format-graph-controls-and-65-workflow-control-gap-sweep) |
| [R14 Releases & distribution](history/roadmap/r14.md#r14-releases--distribution) | [`R14.1`](history/roadmap/r14.md#r141-beta-release-pipeline)–[`R14.4`](history/roadmap/r14.md#r144-homebrew-tap-for-macos-post-beta), [`R14.6`](history/roadmap/r14.md#r146-alpha-to-beta-project-upgrade-test)–[`R14.8`](history/roadmap/r14.md#r148-capture-a-beta-compatibility-baseline) |
| [R15 Modern egui desktop GUI overhaul (Beta gate)](history/roadmap/r15.md#r15-modern-egui-desktop-gui-overhaul-beta-gate) | [`R15.1`](history/roadmap/r15.md#r151-duplicate-menu-bar-suppression-backend-switch-accesskit-inspection-cpu-screenshot-fallback-driver-and-fontlocale-gates)–[`R15.10`](history/roadmap/r15.md#r1510-scientific-visual-design-language-derived-oklaboklch-tokens--structural-hierarchy-gates) |
| [R16 Core- and GUI-crate maintainability](history/roadmap/r16.md#r16-core--and-gui-crate-maintainability-no-gate) | [`R16.1`](history/roadmap/r16.md#r161-split-the-stats-anova-module-by-method-family)–[`R16.30`](history/roadmap/r16.md#r1630-forms-rollout), [`R16.33`](history/roadmap/r16.md#r1633-one-import-state-model)–[`R16.36`](history/roadmap/r16.md#r1636-slim-xtask), [`R16.40`](history/roadmap/r16.md#r1640-reconcile-and-archive-landed-streamlining-items) |
| [R17 Post-Beta adoption, interoperability & real-world polish](history/roadmap/r17.md#r17-post-beta-adoption-interoperability--real-world-polish) | [`R17.1`](history/roadmap/r17.md#r171-direct-xlsx-import-os-drag-and-drop-and-messy-spreadsheet-clipboard-paste)–[`R17.7`](history/roadmap/r17.md#r177-multi-block-tabular-import-standalone-auc-analysis-and-composable-microplate-mapping), [`R17.10`](history/roadmap/r17.md#r1710-group-repeated-small-edits-into-one-undo-step) (`R17.2`/`R17.3` external checks folded into `R10.24`/`R17.9`; `R17.4` external trial folded into `R14.5`) |
| [R19 Statistical, fitting & `D1` oracle breadth](history/roadmap/r19.md#r19-statistical-fitting--d1-oracle-breadth) | [`R19.1`](history/roadmap/r19.md#r191-descriptive-statistics-resultui-parity--nonlinear-identifiability-formatting)–[`R19.7`](history/roadmap/r19.md#r197-nonlinear-fit-report-clarity-per-dataset-goodness-of-fit--null-model-diagnostics) |
| [R20 Desktop GUI visual system & layout overhaul](history/roadmap/r20.md#r20-desktop-gui-visual-system--layout-overhaul) | [`R20.1`](history/roadmap/r20.md#r201-visual-design-system--layout-specification-overhaul)–[`R20.22`](history/roadmap/r20.md#r2022-apple-hig-alertmodal-button-order-macos-window-menu--menu-bar-parity) |
| [R21 Structural LOC, test-layer & documentation reduction](history/roadmap/r21.md#r21-structural-loc-test-layer--documentation-reduction-no-gate) | [`R21.1`](history/roadmap/r21.md#r211-retire---gui-only-and-synthetic-ui-automation-plumbing)–[`R21.4`](history/roadmap/r21.md#r214-reduce-documentation-footprint-audit-bloat-and-generated-files) |
| [R22 External scientific file compatibility & project merging](history/roadmap/r22.md#r22-external-scientific-file-compatibility--project-merging-beta-gate) | [`R22.1`](history/roadmap/r22.md#r221-external-interop-corpus-harness-and-real-file-import-defect-fixes-beta-gate)–[`R22.6`](history/roadmap/r22.md#r226-generic-curvebook-project-merging-consolidated-sheetid-renumbering--navigator-origin-badges-beta-gate) |
| [R23 Analytical, statistical, regression & formula breadth](history/roadmap/r23.md#r23-analytical-statistical-regression--formula-breadth) | [`R23.1`](history/roadmap/r23.md#r231-calculated-variables-formula-engine-parity-bug-fixes--window-semantics)–[`R23.6`](history/roadmap/r23.md#r236-nonlinear-regression-constraints-derived-ci-transforms-equation-catalog-dsl-depth--theoretical-plotting-62) *(niche desktop GUI forms in `R23.3`–`R23.6` deferred)* |
| [R25 Imported analysis live recompute & interop accuracy](history/roadmap/r25.md#r25-imported-analysis-live-recompute--interop-accuracy) | [`R25.1`](history/roadmap/r25.md#r251-promote-corpus-verified-imported-analyses-to-live-recompute-beta-gate)–[`R25.4`](history/roadmap/r25.md#r254-interop-follow-ups-saving-rebuilt-graphs--post-test-cost-post-beta), [`R25.6`](history/roadmap/r25.md#r256-re-verify-the-fixed-imported-analysis-designs-against-the-corpus-post-beta) |
| [R26 Modern statistical methods](history/roadmap/r26.md#r26-modern-statistical-methods) | [`R26.8`](history/roadmap/r26.md#r268-complete-the-standard-p-value-adjustment-set) |
