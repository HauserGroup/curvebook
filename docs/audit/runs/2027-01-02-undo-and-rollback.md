# 2027-01-02 · undo-and-rollback

**Now:** step 6 of 6, complete · updated 12:08 · deadline 17:12
**So far:** guard proven (**12 of 12** known bugs caught) · 14 found today (`F1`–`F14`), 14 fixed, 0 left · draft PR #882 updated
**Decisions for you:** none

## Log
- 11:13 Started. `origin/main` is `8b0e3a99f57c606e6d8fcb4694c15448826404b3` (CI green: https://github.com/HauserGroup/curvebook/actions/runs/53282186792). Step 1 override authorized by maintainer despite 3 open `bugfix/run-` PRs (#873, #877, #880).
- 11:14 Step 1 complete: created worktree `.cb-worktrees/run-2027-01-02-undo-and-rollback` on branch `bugfix/run-2027-01-02-undo-and-rollback` and committed run file. Starting Step 2 (designing and building the full-codebase `undo-and-rollback` guard).
- 11:29 Step 2 complete: built full-codebase `undo-and-rollback` guard across `crates/engine/tests/core_suite/undo_rollback_guard.rs`, `crates/ui-egui/tests/ui_shell_suite/undo_rollback_ui_guard.rs`, `crates/mcp/tests/mcp_suite/undo_rollback_mcp_guard.rs`, and `apps/curvebook/tests/desktop_suite/undo_rollback_desktop_guard.rs`. Starting Step 3 (proving guard on `a24226ba8` and `2b4a344b1`).
- 11:36 Step 3 complete: guard proven **12 of 12** known historical bugs caught (0 missed) on `.cb-worktrees/proof-2027-01-02-undo-and-rollback`:
  - On `a24226ba8`: `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` (8 ran; 8 failed, 0 passed): caught `CB-1460`, `CB-1461`, `CB-1464`, `CB-1467`, `CB-1475` (5/5), plus bonus `CB-1512`, `CB-1826`, `CB-1846`.
  - On `2b4a344b1`:
    - `cargo test --locked -p curvebook-engine --test core_suite undo_rollback_single_cell_delta_downstream_point_formatting` (1 ran; 1 failed): caught `CB-1645`.
    - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` (9 ran; 5 passed for fixed `a24226ba8` bugs, 4 failed): caught `CB-1512`, `CB-1826`, `CB-1839`, `CB-1846`.
    - `cargo test --locked -p curvebook-mcp --test mcp_suite undo_rollback_mcp_guard` (1 ran; 1 failed): caught `CB-1663`.
    - `cargo test --locked -p curvebook --test desktop_suite undo_rollback_desktop_guard` (1 ran; 1 failed): caught `CB-1882`.
  - Opened draft PR: https://github.com/HauserGroup/curvebook/pull/882.
- 11:49 Step 4 complete: found and fixed 4 verified bugs (`F1`–`F4`), regenerated `docs/commands.md`, verified all guards + full engine `core_suite` (868 passed, 0 failed), and handed off for Step 5 fresh reviewer + blind searcher.
- 11:56 Step 5 fresh reviewer (#18) and blind searcher (#15) reported 10 additional verified findings (`F5`–`F14`).
- 12:08 Step 5 fixes + verification complete: fixed all 10 findings (`F5`–`F14`), expanded guards to 19 tests total (0 strict expected failures), updated `docs/audit/classes.md`, and verified:
  - `cargo test --locked -p curvebook-engine --test core_suite undo_rollback_` -> **7 passed, 0 failed** (0.19s)
  - `cargo test --locked -p curvebook-engine --test core_suite` -> **869 passed, 0 failed** (32.60s)
  - `cargo test --locked -p curvebook-engine --lib` -> **232 passed, 0 failed** (0.77s)
  - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` -> **10 passed, 0 failed** (0.07s)
  - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite buffered_studio_edits` -> **7 passed, 0 failed** (0.36s)
  - `cargo test --locked -p curvebook-mcp --test mcp_suite` -> **150 passed, 0 failed** (0.76s)
  - `cargo test --locked -p curvebook --test desktop_suite` -> **151 passed, 0 failed** (2.97s)
  - `cargo clippy --locked -p curvebook-engine -p curvebook-ui-egui -p curvebook-mcp -p curvebook --all-targets -- -D warnings` -> **0 warnings, 0 errors** (27.95s)
  - `cargo xtask ci policy`: all code/policy gates passed (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands` 155 commands, `schemas` 6 files, `layers` 45 packages, `secrets` 0 findings, `licenses`, `telemetry` 0 violations; local PATH lacks `actionlint`/`shellcheck`, offline YAML check passed).
- 12:08 Step 6 complete: removed proof worktree `.cb-worktrees/proof-2027-01-02-undo-and-rollback` and `/tmp/cb-run-2027-01-02-undo-and-rollback*`, updated draft PR #882, and wrote Final Report.

## Findings

### F1: Undoing or redoing back to the saved state leaves the project permanently marked dirty
- **Severity:** `P2`
- **Location:** `crates/engine/src/lib.rs` (`Session`, `Session::undo`, `Session::redo`, `push_undo_entry_inner`, `collapse_atomic_group`), `crates/engine/src/recovery.rs`
- **User impact / smallest case:** Save a project (`is_dirty() == false`), edit a cell or create a sheet (`is_dirty() == true`), then press Undo (`edit.undo`): the document is byte-for-byte identical to the saved file, yet `Session::is_dirty()` remained `true`, causing spurious unsaved-changes indicators and close prompts.
- **State:** **Fixed.** Added `clean_undo_depth: Option<usize>` tracking on `Session` across clean save/open/recovery boundaries, redo-branch truncation, `MAX_UNDO_ENTRIES`/budget eviction, `collapse_atomic_group`, and `undo()`/`redo()`.

### F2: Undoing external-donor `sheet.clonePipeline` / `sheet.applyPipeline` leaks embedded image assets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/command_groups_core.rs` (`SheetClonePipeline`, `SheetApplyPipeline`)
- **User impact / smallest case:** Run `sheet.clonePipeline` or `sheet.applyPipeline` with `donor_path` pointing to a `.curvebook` file whose graph/layout embeds an image, then press Undo (`edit.undo`). Neither command declared `Effects::MODIFIES_IMAGE_ASSETS`, so `UndoSnapshot` set `omit_image_assets = true` and Undo left the imported image bytes permanently leaked in `doc.image_assets`.
- **State:** **Fixed.** Added `Effects::MODIFIES_IMAGE_ASSETS` to both `sheet.clonePipeline` and `sheet.applyPipeline` and regenerated `docs/commands.md` (`cargo xtask commands`).

### F3: `sheet.clearOrigin` bypasses frozen-sheet refusal on frozen data and result sheets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs` (`exec_sheet_clear_origin`, `clear_all_origins_matching_source`)
- **User impact / smallest case:** Freeze a `DataSheet` or `ResultSheet`, then execute `sheet.clearOrigin` targeting that sheet (or matching its `source_label`). `exec_sheet_clear_origin` never checked `doc.is_sheet_frozen(&sid)` and silently cleared provenance origin badges on frozen sheets.
- **State:** **Fixed.** Added `ErrorCode::FrozenSheet` refusal when `sheet.clearOrigin` targets a frozen `sheet_id`, and skipped frozen data/result sheets in `clear_all_origins_matching_source`.

### F4: Pending canvas nudges and buffered studio edits survive `project.restoreCheckpoint` / history jumps and overwrite restored state
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/app_commands.rs` (`reset_ephemeral_project_state`)
- **User impact / smallest case:** Nudge a layout panel or graph annotation (starting the 350 ms debounce window), then immediately invoke `project.restoreCheckpoint` (or a history jump through `reset_ephemeral_project_state()`). `clear_canvas` omitted `cv.active_nudge = None`, and `reset_ephemeral_project_state()` omitted clearing `trailing_studio.buffered` / `layout.panel_size_draft`, so 350 ms later the stale nudge flushed and silently overwrote the restored checkpoint's panel bounds.
- **State:** **Fixed.** Cleared `cv.active_nudge = None`, `trailing_studio.buffered = Default::default()`, and `trailing_studio.layout.panel_size_draft = None` in `reset_ephemeral_project_state()`.

### F5: `clean_undo_depth` not rolled back on failed post-handler `project.open`
- **Severity:** `P2`
- **Location:** `crates/engine/src/lib.rs` (`execute_mutating_typed_with_hook` `restore_before`)
- **User impact / smallest case:** If `project.open` failed post-handler (cancellation, document validation, or `after_commit` journal error), `restore_before` restored `doc`/`file_path`/`dirty` but left `clean_undo_depth` mutated from `exec_project_open`, causing subsequent undo/redo to misreport `dirty`.
- **State:** **Fixed.** Captured and restored `before_clean_undo_depth` in `restore_before`.

### F6: `collapse_atomic_group` falsely marked `[project.save, table.setCell]` post-group state as clean
- **Severity:** `P2`
- **Location:** `crates/engine/src/lib.rs` (`collapse_atomic_group`)
- **User impact / smallest case:** Running an atomic group containing `[project.save, table.setCell]` ended dirty, but `collapse_atomic_group` unconditionally set `clean_undo_depth = Some(undo_stack.len())` because `saved_or_opened_clean` was true; undoing a later edit back to that unsaved state falsely cleared `dirty`.
- **State:** **Fixed.** Set `clean_undo_depth = (!self.dirty).then_some(self.undo_stack.len())` when `saved_or_opened_clean`.

### F7: `execute_batch_atomic` divergent-save rollback left stale `clean_undo_depth`
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/batch.rs` (`AtomicBatchRollbackState::rollback_and_fail`)
- **User impact / smallest case:** After a failed atomic batch `[mutate, project.save (same path), failing_step]`, rollback set `session.dirty = true` without clearing `clean_undo_depth`, so one subsequent edit + undo falsely cleared `dirty` even though disk held the divergent save.
- **State:** **Fixed.** Replaced bare `session.dirty = true` with `session.mark_unsaved()`.

### F8: Frozen `ResultSheet` accepted `sheet.addFloatingNote` / `updateFloatingNote` / `deleteFloatingNote`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/floating_notes.rs` (`sheet_floating_notes_mut`)
- **User impact / smallest case:** Freezing a `ResultSheet` did not block floating-note mutations because `SheetSection::Analyses` omitted the `rs.frozen` check that `SheetSection::Data` enforced.
- **State:** **Fixed.** Added `ErrorCode::FrozenSheet` refusal for frozen `ResultSheet`s in `sheet_floating_notes_mut`.

### F9: `project.openExample` omitted `reset_ephemeral_project_state()`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/app_commands.rs` (`finish_ui_command_execution`)
- **User impact / smallest case:** Loading an example project while a canvas nudge or buffered studio edit was pending left the pending edit active across the project replacement.
- **State:** **Fixed.** Added `"project.openExample"` to the `reset_ephemeral_project_state()` and reopen-rollup reset branches.

### F10: Frozen `DataSheet` & `ResultSheet` accepted `sheet.setColorTag`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs` (`exec_sheet_set_color_tag`)
- **User impact / smallest case:** Calling `sheet.setColorTag` on a frozen `DataSheet` or `ResultSheet` mutated `color_tag` instead of returning `ErrorCode::FrozenSheet`.
- **State:** **Fixed.** Added `ErrorCode::FrozenSheet` check in `exec_sheet_set_color_tag`.

### F11: `table.recodeLevels` mutated frozen downstream `DataSheet`s and frozen downstream `ResultSheet`s
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/multivariate.rs` (`exec_recode_levels`, `recode_analysis_reference_levels`)
- **User impact / smallest case:** Running `table.recodeLevels` on an MV table rewrote `linked_regions` on frozen downstream `DataSheet`s and `analysis` formulas/reference levels on frozen downstream `ResultSheet`s.
- **State:** **Fixed.** Skipped frozen downstream `DataSheet`s and `ResultSheet`s during recode propagation.

### F12: Upstream MV column rename, column insert, and sheet rename mutated frozen downstream `ResultSheet`s
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/titles.rs` (`propagate_mv_variable_renames`), `crates/engine/src/cmd/table/structure.rs` (`plan_mv_insert_formula_rewrites`, `apply_mv_insert_formula_rewrites`), `crates/engine/src/cmd/sheet/create_delete.rs` (`propagate_auto_titles_on_rename`)
- **User impact / smallest case:** Renaming/inserting columns or renaming an upstream sheet mutated `SelectAndTransform` formulas/roles or `auto_title` on frozen downstream `ResultSheet`s.
- **State:** **Fixed.** Added `rs.frozen` skip guards in all three propagation helpers.

### F13: `SingleCellDelta` (`table.setCell` fast path) did not restore `active_sheet_id` / `family_anchor_sheet_id` on undo/redo
- **Severity:** `P2`
- **Location:** `crates/engine/src/undo.rs` (`SingleCellDelta`, `UndoEntry::swap_into_document`), `crates/engine/src/lib.rs` (`execute_fast_set_cell_with_hook`)
- **User impact / smallest case:** With `d2` selected, editing `d1` via `table.setCell`, switching selection to `d1`, and undoing left `active_sheet_id` on `d1` instead of restoring `d2` (unlike `UndoSnapshot`).
- **State:** **Fixed.** Recorded and swapped `active_sheet_id` and `family_anchor_sheet_id` inside `SingleCellDelta`.

### F14: Read-only `after_commit` rollback in `execute_typed_checked_with_hook` omitted `clean_undo_depth` and `file_fingerprint`
- **Severity:** `P2`
- **Location:** `crates/engine/src/lib.rs` (`execute_typed_checked_with_hook`)
- **User impact / smallest case:** If a read-only command's `after_commit` hook (e.g. journal write after `project.save`) failed, `file_fingerprint` and `clean_undo_depth` were not rolled back alongside `file_path` and `dirty`.
- **State:** **Fixed.** Captured and restored `before_file_fingerprint` and `before_clean_undo_depth` on `after_commit` failure.

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class undo-and-rollback
Started / deadline / ended: 2027-01-02 11:12 CET / 2027-01-02 17:12 CET / 2027-01-02 12:08 CET
Result: Built a 19-test full-codebase undo-and-rollback guard across engine, UI, MCP, and desktop (catching 12/12 historical bugs), fixed 14 verified bugs (F1–F14), and verified all affected suites and clippy clean.
Guard: undo_rollback_guard (7 tests, 0.19s) + undo_rollback_ui_guard (10 tests, 0.07s) + undo_rollback_mcp_guard (1 test, 0.00s) + undo_rollback_desktop_guard (1 test, 0.00s) · 19 tests (incl. 155-command registry sweep + 32-case proptest) · 0.26s total
Proof on old code: 12 of 12 known bugs caught · missed: none (`a24226ba8` 5/5: CB-1460, CB-1461, CB-1464, CB-1467, CB-1475; `2b4a344b1` 7/7: CB-1512, CB-1645, CB-1663, CB-1826, CB-1839, CB-1846, CB-1882)
Found today: 14 (14 P2) · fixed 14 · left 0
Blind search: found 7 verified violations (all reproduced, guarded, and fixed as F7, F8, F10–F14; reviewer found 3 additional defects fixed as F5, F6, F9)
Checks:
  - `cargo test --locked -p curvebook-engine --test core_suite undo_rollback_`: 7 passed, 0 failed (0.19s)
  - `cargo test --locked -p curvebook-engine --test core_suite`: 869 passed, 0 failed (32.60s)
  - `cargo test --locked -p curvebook-engine --lib`: 232 passed, 0 failed (0.77s)
  - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard`: 10 passed, 0 failed (0.07s)
  - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite buffered_studio_edits`: 7 passed, 0 failed (0.36s)
  - `cargo test --locked -p curvebook-mcp --test mcp_suite`: 150 passed, 0 failed (0.76s)
  - `cargo test --locked -p curvebook --test desktop_suite`: 151 passed, 0 failed (2.97s)
  - `cargo clippy --locked -p curvebook-engine -p curvebook-ui-egui -p curvebook-mcp -p curvebook --all-targets -- -D warnings`: 0 warnings, 0 errors (27.95s)
  - `cargo xtask ci policy`: fmt, assets, brands, cleanroom, design-tokens, i18n, commands (155), schemas (6), layers (45 packages), secrets (0), licenses, telemetry (0) all passed; not run locally: `actionlint`/`shellcheck` (not installed in local PATH; offline YAML check passed) and full workspace `ui_shell_suite`/`human_wf_suite` (deferred to hosted CI).
Pull request: https://github.com/HauserGroup/curvebook/pull/882 (draft)
Decisions for you: none
Not done: nothing
Next class: export-fidelity
```
