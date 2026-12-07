# Plan: implement the open R10 and R27 items

**Current status.** [R10.33](../history/roadmap/r10.md#r1033-live-link-import-reshape-persistence--export-figure-polish) landed in `806c47fd`. The [roadmap](../ROADMAP.md#current-focus--desktop-usability-docs--undo-polish) still tracks `R10.56`–`R10.58`, `R10.13`, and `R10.24`.

The checklist below records the 2026-12-04 planning snapshot at `b587486`. Roadmap-order edits landed in `6f4f678`, `60a2492`, `fa63e7f`, and `b47b37e`. `R10.60`–`R10.62` and `R27.1`–`R27.8` landed in `4cf1a74` and were archived in `b587486`. The original 2026-12-03 draft used baseline `a891e3b` and assumed the open audit findings would land first. [Audit index](README.md)

`docs/ROADMAP.md` stays the source of truth for each item's checklist. This file only sets the **order**, says **who owns shared code**, and lists the **decisions to make before starting**. Once those are agreed, move them into the roadmap's order table and the item entries. This file can then be deleted.

## 1. Items

| Item | What | Est. (roadmap) | Status (`b587486`) |
|---|---|---|---|
| R10.56 | Results table: keyboard navigation, AccessKit cells, one visible-row map | 14–20 h | `[OPEN]` |
| R10.57 | Navigator tree: Left/Right, focus cursor, one expanded state | 8–12 h | `[OPEN]` |
| R10.58 | Per-window notices, severity, live announcements | 8–12 h | `[OPEN]` |
| R10.60 | Close design-spec deviations D1–D7 | 12–20 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R10.33 | Import live-link persistence, wizard options, Export Figure options | 14–22 h | `[OPEN]` |
| R27.1 | Control inventory + U10 duplicate-control gate | 8–12 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.2 | Result sheets: one **Parameters**, one place for assumption warnings | 14–20 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.3 | Graph/layout toolbar dedupe, DPI wiring, grouped Layout Composer | 12–16 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.4 | Navigator creation, typed table chooser everywhere, Analyze reachability | 12–18 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.5 | Results cells never truncate numbers | 8–12 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.6 | Freeze/Unfreeze, `Paste Special ▸`, `Exclusions ▸`, `table.paste` wiring | 8–12 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R27.7 | Reshoot site screenshots from defaults | 3–5 h | `[DONE]` (`4cf1a74`, archived `b587486`) |
| R10.13, R10.24 | 1.0 manual QA (macOS journeys; Windows/Linux smoke) | maintainer | `[OPEN]` (1.0 gate) |

Agent work totals about **120–180 h**.

## 2. Decisions (recommended defaults)

The plan assumes these defaults. Items 1, 2 and 5 change roadmap text.

1. **Split R27.1 into an inventory, which lands first, and a gate, which lands last.**
   - **R27.1a:** record the inventory and the U10 definition in `docs/evidence/user-interface.md` (docs only).
   - **R27.1b:** add the `verify_egui_frame_parity` gate after R27.2–R27.4 have removed the duplicates.
   - Why: the gate then starts clean, and its only exemptions are the controls kept on purpose. That avoids adding a named exception for each duplicate and having three later PRs remove them one by one.
   - The R27.2–R27.4 dependency becomes "after R27.1a".
2. **Recount the U9 steps once, at the end, not in every PR.**
   - **R10.60** records the baseline first.
   - Each R27 PR states the expected change in its **Usability** section.
   - One recount of all §11.3 tasks is done with **R27.7**, when the interface has settled.
3. **`table.paste` has a single owner: R27.6.** R27.6 does the `command.rs:881` shortcut, splits `table.paste` out of `UiIntent::CanvasPaste`, routes `ui.invoke_menu` to the wizard, and binds `Cmd/Ctrl+Shift+V`. R10.60's shortcut PR binds everything else and cites R27.6 for **Paste Special**.
4. **Land the I6.3 ellipsis rule early, as an R10.60 PR, before R27.2–R27.4.** Those items then follow the rule instead of each adding "…" to the same labels.
5. **R10.13 README check: replace the "first-time non-developer reader" with an inspection checklist.** It would cover:
   - U guidelines;
   - steps to a first result;
   - terms used before they are explained.

   This keeps to the rule of no user tests.
6. **R27.4:** route every GUI table-creation entry point through the typed `WelcomeEmptyTable` chooser, with no separate quick-create action. Headless `sheet.createData` is unchanged.
7. **R27.2:** the three contextual Parameters triggers (`result.diagnostic_banner.constraints`, `result.ambiguity_callout.constraints`, `result.failed.edit_params`) stay as deliberate U10 exemptions. They are recovery actions that open the Constraints tab, not duplicates.
8. **R27.3:** keep one journal-width preset table, shared by `Graph › Canvas Preset` and the Layout Composer.
   - Label each preset by its mm width.
   - Only one preset is called "1.5-column".
   - Which set is canonical (88/130/180 or 85/114/174 mm) is the **maintainer's call**.
9. **R10.33:**
   - Watch linked files by polling mtime and size through `curvebook-platform`, with no watcher crate.
   - Enable `image`'s `bmp` feature (`jpeg` is already on).
   - Persisting the new import fields bumps the **schema from v10 to v11**. That needs a forward migration, a v10 fixture, and refusal to overwrite files from newer releases.
10. **R10.56:** copying a range copies what is shown. Rows hidden in a collapsed section are not copied.

## 3. How R10.60 and R10.33 are split into PRs

Each PR ends its title in the item ID.

| PR | Content | Status (`b587486`) |
|---|---|---|
| 60-1 | U9 baseline for every §11.3 key task, counted by inspection (D7) | `[DONE]` (`4cf1a74`) |
| 60-2 | I6.3 ellipsis + `check_button_no_trailing_ellipsis`, "By Well ID" label, Greenhouse–Geisser, `Toggle …` renames, verbatim palette labels (D5, D6) | `[DONE]` (`4cf1a74`) |
| 60-3 | Shortcuts except **Paste Special**: `Cmd+Shift+P`/`Cmd+Shift+G`/`Cmd+I`, `Cmd+B` suppressed in text fields, row/column selection (D1, D2) | `[DONE]` (`4cf1a74`) |
| 60-4 | Footer order, dialog-neutral keys, Cancel-after-Apply undo test (D3, D4); provenance border token and reduced motion (V2.6, V9.2) | `[DONE]` (`4cf1a74`) |
| 33-1 | Persist `missing_sentinels`, `filter_pattern`, `ByRows`, `ByColumns` in the link specs (schema v11; note v11 is now taken by `6f4f857`, so this will bump to v12) | `[OPEN]` |
| 33-2 | Wizard row-skipping, decimation, rename modes, tag/range extraction, mtime poller | `[OPEN]` |
| 33-3 | Export Figure: Grayscale, 1-bit, JPG, BMP, **Save as default**, **Open folder after export** | `[OPEN]` |

## 4. Shared code and the order it forces

| Shared file | Order |
|---|---|
| `results_view.rs` | R10.56 → R27.5 → R27.2 |
| `top_chrome.rs` | 60-2 → R27.2 → R27.3 → R27.4 |
| `leading_dock.rs` | R10.57 → R27.4 |
| `inspect_bridge.rs`, `command_palette.rs`, `shortcuts.rs`, `command.rs` | 60-2 → R27.6 → 60-3 → R27.4 |
| `docs/evidence/user-interface.md` | 60-1 → R27.1a → final recount |
| Screenshot baselines | Every visual PR regenerates them; R27.7 reshoots deliberately, last |
| `catalog.tsv` | Append-only keys; fill `da`/`es` and bump pinned key counts in the same PR |
| `human_wf_suite/human_wf_*.rs` | Each item names the workflow file it extends when it is claimed; no two open PRs extend the same file |

Also, R16.37 should not split any of these files while this work is in flight.

## 5. Order

### One agent

Work through the list from top to bottom. Each step is one PR.

1. `[DONE]` **60-1:** U9 baseline (docs)
2. `[DONE]` **R27.1a:** inventory (docs)
3. `[DONE]` **60-2:** labels and ellipsis
4. `[DONE]` **60-4:** footers and visual tokens
5. `[OPEN]` **R10.56:** results keyboard and AccessKit
6. `[DONE]` **R27.5:** full numeric cells (builds on R10.56's cell names)
7. `[DONE]` **R27.6:** menus and `table.paste`
8. `[DONE]` **60-3:** shortcuts
9. `[DONE]` **R27.2:** result sheet
10. `[OPEN]` **R10.58:** notices (owns `status_banner` only; R27.2 owns the result diagnostic banner)
11. `[DONE]` **R27.3:** graph and layout
12. `[OPEN]` **R10.57:** navigator tree
13. `[DONE]` **R27.4:** navigator creation and Analyze
14. `[DONE]` **R27.1b:** duplicate-control gate
15. `[DONE]` **R27.7:** screenshots + the single U9 recount
16. `[OPEN]` **33-1 → 33-2 → 33-3:** import and export (independent of the UI chain; can move earlier if wanted)

That is about 15–20 working days.

### Two agents (only if both actually run at once)

Two lanes in two build slots. Don't add a third: every UI item is in the same crate, so a third lane mostly adds merge-train and catalog churn.

```
Lane 1  chrome + results:  60-1 ─► R27.1a ─► 60-2 ─► 60-4 ─► R27.5* ─► R27.2 ─► R27.3 ─► R27.4† ─► R27.1b ─► R27.7
Lane 2  table + menus/nav: R10.56 ─► R27.6 ─► 60-3 ─► R10.57 ─► R10.58 ─► 33-1 ─► 33-2 ─► 33-3

*  after R10.56 lands (lane 2, about 17 h in; lane 1 reaches it at about 15 h)
†  after R27.6 and R10.57 land (lane 2, about 40 h in; lane 1 reaches it at about 60 h)
```

Lane 1 takes about 80 h and lane 2 about 70 h.

### 1.0 gate (after all UI items have landed and an RC is cut)

- **R10.13:** 10–15 representative journeys on the signed macOS RC by computer-use, never by `--control`, MCP or the semantic harness. Plus the README inspection checklist (decision 5).
- **R10.24:** done by maintainers on Windows 11 x64/arm64 and on Linux under Wayland and X11. Run it after R8.11 signing so the publisher check fits in the same pass.
- File any regressions as new `R10.6x` items.

## 6. Notes the roadmap does not already say

- **R27.1a**
  - Define control identity for U10 as `(action, effective target per pane, options that change the outcome)`.
  - Add an `inspect_action` field in `frame_meta.rs` for actions that have no command ID.
  - Defining the target per pane keeps legitimate split-view pairs from being flagged.
- **R10.56**
  - The new `VisibleRows` map replaces `visible_row_index_for_raw_row` and `expand_section_containing_row` (`results_view.rs:901,918`). Delete both in the same PR.
  - AccessKit cell name: `"{column}, {row}, {value}"`.
- **R27.5**
  - Add the full, unelided value to R10.56's cell name.
  - Measure widths only over the visible window, and keep a running maximum per column.
  - Invalidate the widths when the locale, `p_value_format` or significant figures change.
- **R27.2**
  - Move the `!rs.is_imported()` guard (`results_view.rs:571`) onto `toolbar.edit_params` (`top_chrome.rs:1875`) **before** deleting `result.edit_params`.
  - Point the test that looks up `"result.edit_params"` (`results_view.rs:3973`) at the toolbar control, keeping its assertions.
- **R27.3**
  - The toolbar's Export Figure on graph and layout sheets sends `{}` (`top_chrome.rs:1927`), while the Composer sends `dpi` (`page_layout.rs:516`).
  - Make the toolbar read `TrailingStudioEguiState.layout_dpi` first, then delete `inspector.layout.export_fig` and `inspector.graph.export_fig`.
- **R10.57**
  - Move `nested_collapsed_parents` (`leading_dock.rs:126`) into `app.nav`, next to `folders[].collapsed`, as one expanded set.
  - Moving the focus cursor never touches `Project`. Only landing on a sheet sends `sheet.select`.
- **R10.58**
  - Model the notice as `Notice { event_id, severity, message, recovery, clears_on }` on `UiApp`.
  - Delete the app-wide fields (96 `status_banner` references in `gui_window.rs`) and `adopt_figure_export_warning`.
- **R27.6**
  - Keep the old `ui.invoke_menu` paths as aliases.
  - Native `muda`/`NSMenu` menus need a **recorded computer-use walkthrough** attached to the PR (Pitfall #6).
- **33-1/33-2**
  - The persisted `ByRows`/`ByColumns` reshapes and the mtime refresh must go through the populated-cell ownership guard added by the CB linked-data fixes.
  - Add a test that a reshape whose output grows on refresh refuses to overwrite manually entered cells.

## 7. Verification and landing

- **Every PR:** `cargo xtask ci quick` before opening it.
  - Add `--transitive` for R27.6 (engine command registry) and 33-1 (schema).
  - Generated-file gates: `commands --check` and `ui-commands --check` (R27.4, R27.6), `schemas --check` (33-1), `screenshots --check` (visual PRs).
- **GUI claims:** only an extended five-stage `WorkflowRun` test or a recorded computer-use walkthrough counts as proof. Semantic harness calls prove only the alias contract.
- **Landing:** squash merge train. Put R27.6 and 33-1 last in their train. Archive each finished item to `docs/history/roadmap/r10.md` or `r27.md`.
- **Cleanup:** remove the stale `.cb-worktrees/r27-interface-declutter` worktree.

## 8. Roadmap edits before claiming `[DONE]` (`6f4f678`, `60a2492`, `fa63e7f`, `b47b37e`)

- **R27.1:** split into 1a (inventory) and 1b (gate, after R27.4). R27.2–R27.4 depend on 1a.
- **R27.2–R27.5:** replace the per-item U9 recount with "state the expected change"; the recount moves to R27.7.
- **R10.60:** record the four PRs and that R27.6 owns **Paste Special**.
- **R10.13:** replace the README reader with the inspection checklist.
- **Order table:** add the order from §5.
