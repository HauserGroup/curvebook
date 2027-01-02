# 2027-01-02 · undo-and-rollback

**Now:** step 5 of 6, waiting for fresh reviewer and blind searcher · updated 11:49 · deadline 17:12
**So far:** guard proven (**12 of 12** known bugs caught) · 4 found today, 4 fixed, 0 left · draft PR #882 updated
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
- 11:49 Step 4 complete: found and fixed **4** verified `undo-and-rollback` bugs (`F1`–`F4`), regenerated `docs/commands.md`, and verified all guards + full engine `core_suite`:
  - `cargo test --locked -p curvebook-engine --test core_suite` -> **868 passed, 0 failed** (34.81s), including all 6 `undo_rollback_guard` tests (0.20s).
  - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` -> **10 passed, 0 failed** (0.07s); `buffered_studio_edits` -> **7 passed, 0 failed** (0.36s).
  - `cargo test --locked -p curvebook-mcp --test mcp_suite undo_rollback_mcp_guard` -> **1 passed, 0 failed** (0.00s).
  - `cargo test --locked -p curvebook --test desktop_suite undo_rollback_desktop_guard` -> **1 passed, 0 failed** (0.00s).
  - `cargo xtask ci policy`: all policy checks passed (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `commands`, `schemas`, `layers`, `secrets`, `licenses`, `telemetry`; local PATH lacks `actionlint`/`shellcheck`, offline YAML check passed).
  - Ready for Step 5 fresh reviewer + blind searcher.

## Findings

### F1: Undoing or redoing back to the saved state leaves the project permanently marked dirty
- **Severity:** `P2`
- **Location:** `crates/engine/src/lib.rs` (`Session`, `Session::undo`, `Session::redo`, `push_undo_entry_inner`, `collapse_atomic_group`), `crates/engine/src/recovery.rs`
- **User impact / smallest case:** Save a project (`is_dirty() == false`), edit a cell or create a sheet (`is_dirty() == true`), then press Undo (`edit.undo`): the document is byte-for-byte identical to the saved file, yet `Session::is_dirty()` remained `true`, causing spurious unsaved-changes indicators and close prompts.
- **State:** **Fixed.** Added `clean_undo_depth: Option<usize>` tracking on `Session` across clean save/open/recovery boundaries, redo-branch truncation, `MAX_UNDO_ENTRIES`/budget eviction, `collapse_atomic_group`, and `undo()`/`redo()`. Guarded by `undo_rollback_registry_wide_do_undo_redo_and_effects`, `undo_rollback_single_cell_delta_downstream_point_formatting`, `undo_rollback_atomic_batch_and_failure_invariance`, and `proptest_undo_redo_dirty_assets_and_atomic_rollback`.

### F2: Undoing external-donor `sheet.clonePipeline` / `sheet.applyPipeline` leaks embedded image assets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/command_groups_core.rs` (`SheetClonePipeline`, `SheetApplyPipeline`)
- **User impact / smallest case:** Run `sheet.clonePipeline` or `sheet.applyPipeline` with `donor_path` pointing to a `.curvebook` file whose graph/layout embeds an image, then press Undo (`edit.undo`). Neither command declared `Effects::MODIFIES_IMAGE_ASSETS`, so `UndoSnapshot` set `omit_image_assets = true` and Undo left the imported image bytes permanently leaked in `doc.image_assets`.
- **State:** **Fixed.** Added `Effects::MODIFIES_IMAGE_ASSETS` to both `sheet.clonePipeline` and `sheet.applyPipeline` and regenerated `docs/commands.md` (`cargo xtask commands`). Guarded by `undo_rollback_external_pipeline_image_assets`.

### F3: `sheet.clearOrigin` bypasses frozen-sheet refusal on frozen data and result sheets
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs` (`exec_sheet_clear_origin`, `clear_all_origins_matching_source`)
- **User impact / smallest case:** Freeze a `DataSheet` or `ResultSheet`, then execute `sheet.clearOrigin` targeting that sheet (or matching its `source_label`). `exec_sheet_clear_origin` never checked `doc.is_sheet_frozen(&sid)` and silently cleared provenance origin badges on frozen sheets.
- **State:** **Fixed.** Added `ErrorCode::FrozenSheet` refusal when `sheet.clearOrigin` targets a frozen `sheet_id`, and skipped frozen data/result sheets in `clear_all_origins_matching_source`. Guarded by `undo_rollback_frozen_data_and_result_sheet_refusal`.

### F4: Pending canvas nudges and buffered studio edits survive `project.restoreCheckpoint` / history jumps and overwrite restored state
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/app_commands.rs` (`reset_ephemeral_project_state`)
- **User impact / smallest case:** Nudge a layout panel or graph annotation (starting the 350 ms debounce window), then immediately invoke `project.restoreCheckpoint` (or a history jump through `reset_ephemeral_project_state()`). `clear_canvas` omitted `cv.active_nudge = None`, and `reset_ephemeral_project_state()` omitted clearing `trailing_studio.buffered` / `layout.panel_size_draft`, so 350 ms later the stale nudge flushed and silently overwrote the restored checkpoint's panel bounds.
- **State:** **Fixed.** Cleared `cv.active_nudge = None`, `trailing_studio.buffered = Default::default()`, and `trailing_studio.layout.panel_size_draft = None` in `reset_ephemeral_project_state()`. Guarded by `ui_nudge_cancelled_on_checkpoint_restore_and_history_jump`.

## Final report
