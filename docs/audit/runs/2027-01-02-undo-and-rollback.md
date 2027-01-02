# 2027-01-02 · undo-and-rollback

**Now:** step 4 of 6, running guard on today's code and fixing findings · updated 11:36 · deadline 17:12
**So far:** guard proven (**12 of 12** known bugs caught: `a24226ba8` 5/5, `2b4a344b1` 7/7) · draft PR opening now
**Decisions for you:** none

## Log
- 11:13 Started. `origin/main` is `8b0e3a99f57c606e6d8fcb4694c15448826404b3` (CI green: https://github.com/HauserGroup/curvebook/actions/runs/53282186792). Step 1 override authorized by maintainer despite 3 open `bugfix/run-` PRs (#873, #877, #880).
- 11:14 Step 1 complete: created worktree `.cb-worktrees/run-2027-01-02-undo-and-rollback` on branch `bugfix/run-2027-01-02-undo-and-rollback` and committed run file. Starting Step 2 (designing and building the full-codebase `undo-and-rollback` guard).
- 11:29 Step 2 complete: built 20-test full-codebase `undo-and-rollback` guard across `crates/engine/tests/core_suite/undo_rollback_guard.rs` (5 tests), `crates/ui-egui/tests/ui_shell_suite/undo_rollback_ui_guard.rs` (9 tests), `crates/mcp/tests/mcp_suite/undo_rollback_mcp_guard.rs` (1 test), and `apps/curvebook/tests/desktop_suite/undo_rollback_desktop_guard.rs` (1 test). Starting Step 3 (proving guard on `a24226ba8` and `2b4a344b1`).
- 11:36 Step 3 complete: guard proven **12 of 12** known historical bugs caught (0 missed) on `.cb-worktrees/proof-2027-01-02-undo-and-rollback`:
  - On `a24226ba8`: `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` (8 tests ran; 8 failed, 0 passed): caught `CB-1460` (`left: 2, right: 1` resurrected layout panel), `CB-1461` (`shifted surviving annotation to (41, 40)`), `CB-1464` (`left: "Layout U", right: "Renamed Before Nudge"`), `CB-1467` (`left: 8, right: 7` split undo step), `CB-1475` (`edit.pasteGraphStyle mutates the document`), plus bonus `CB-1512`, `CB-1826`, `CB-1846`.
  - On `2b4a344b1`:
    - `cargo test --locked -p curvebook-engine --test core_suite undo_rollback_single_cell_delta_downstream_point_formatting` (1 ran; 1 failed): caught `CB-1645` (`left: [], right: [PointStyleOverride { ... }]`).
    - `cargo test --locked -p curvebook-ui-egui --test ui_shell_suite undo_rollback_ui_guard` (9 ran; 5 passed for the fixed `a24226ba8` bugs, 4 failed): caught `CB-1512` (`left: 1, right: 0`), `CB-1826` (stale selection clamped to last row), `CB-1839` (`x_cells[0][0]` cleared to `Empty`), `CB-1846` (`surviving=["panel-1"]`, deleted panel B).
    - `cargo test --locked -p curvebook-mcp --test mcp_suite undo_rollback_mcp_guard` (1 ran; 1 failed): caught `CB-1663` (`rolled_back: true, session_rolled_back: true` on dropped connection).
    - `cargo test --locked -p curvebook --test desktop_suite undo_rollback_desktop_guard` (1 ran; 1 failed): caught `CB-1882` (failed clipboard write cleared cells `0..=1`).

## Findings

## Final report
