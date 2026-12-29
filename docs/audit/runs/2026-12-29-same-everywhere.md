# 2026-12-29 · same-everywhere

**Now:** step 4 of 6, fixing entry-point parity findings (exports, MCP open/save, UI catalog) · updated 13:16 · deadline 19:52
**So far:** guard proven (3 of 3 known bugs) · 3 engine findings triaged (F1 fixed, F2 decision, F3 hardened); export/MCP/UI fixes in progress
**Decisions for you:** 1. Tighten `analyze.run` (`F2`) to reject unknown params (`EmptyParams`) and update 3 tests in `registry_and_errors.rs`/`command_sweep_props.rs` that pin open-map acceptance, or keep it permissive? 2. Align `stats.pca`/`pcr` `parallel_analysis_seed` (`7` in UI tests vs `42` in engine) — which seed wins? 3. Align `stats.clustering` `k_means_k` (`Some(3)` in UI tests vs `None` in engine and `docs/reference/analyses/multivariate.md:93`) — which default wins? 4. Promote batch-only `info.*` single-sheet `sheet_id` auto-fill into `crates/engine/src/cmd/info.rs` so CLI direct & MCP match batch?

## Log
- 12:52 Started. Deadline 19:52 CET (7 hours). `origin/main` is `402f78d74` (CI run `52514092556` in progress; latest completed CI run `52510781195` on `9fba667eb` failed). Open run PRs: 1 (`#738`; user specified no limit on PRs). Created worktree `.cb-worktrees/run-2026-12-29-same-everywhere` on branch `bugfix/run-2026-12-29-same-everywhere`.
- 13:02 Step 2 complete (first pass). Guard built in `crates/engine/tests/core_suite/same_everywhere_guard.rs` (6 tests, 0.07s). On today's code: 4 passed, 2 failed (`xy` explicit default graph kind diverges from omitted kind; `analyze.run` silently accepts unknown keys). Step 3 underway: proving guard against `350d33f6c` (CB-2083), `cda244eab` (CB-2057), and `c77d6cf1f` (CB-2111).
- 13:07 Step 3 complete: guard proven 3 of 3 on old commits with zero adaptations (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-same-everywhere-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite same_everywhere_guard -- --nocapture`):
  - `cda244eab` (CB-2057): `2 passed; 4 failed` (0.07s) — caught `col-1`, `col-paired`, `grp-1`, `nest-1` diverging in `[series]` when naming default `kind` (all 4 flip to ok on `350d33f6c`).
  - `350d33f6c` (CB-2083): `2 passed; 4 failed` (0.07s) — caught `math` transform with only `x_transform: "log10"` altering Y from `20` to `1.3010299956639813` (flips to ok on `c77d6cf1f`).
  - `c77d6cf1f` (CB-2111): `3 passed; 3 failed` (0.07s) — caught `bland_altman` ignoring `selected_data_sets: [2, 3]` and analyzing `"A vs. B"` instead of `"C vs. D"` (flips to ok on today's code).
  Pushed branch and opened draft PR #742; moving to Step 4.
- 13:16 Step 4 (engine): Fixed F1 (`crates/engine/src/cmd/graph/runners/mod.rs` + `graph_presets.rs`, plus 1-line setup fix in `graph_and_layout.rs:485`), added defense-in-depth for F3 (`csv.rs:134-141`), left F2 unfixed (3 pinned tests → Decision #1, recorded as strict expected failure in guard). Expanded `same_everywhere_guard` to 1,039 LOC covering all 7 open-map commands, non-XY `convert_x_time_unit`, and 14 shorthand/full-object pairs. Verified: `same_everywhere_guard` 6/6 ok (0.08s), `graph_defaults` 13/13 ok, `graph_and_layout` 24/24 ok, `curvebook-engine --lib` 164/164 ok, `core_suite` 654/655 ok (only failure `commands_doc_parity::docs_commands_md_matches_engine_registry` on `table.fillSeries`, pre-existing on `origin/main` `402f78d74`).

## Findings

### F1: Naming default graph kind `"xy"` produces different series than omitting `kind`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`exec_graph_create`, `exec_graph_initialize`), `crates/engine/src/cmd/graph_presets.rs` (`default_preset_for_kind`)
- **Smallest case:** Create an `Xy` table `xy-1`, then run `graph.create` with `{ "source_sheet_id": "xy-1" }` vs `{ "source_sheet_id": "xy-1", "kind": "xy" }` (or `graph.initialize` with `"kind": "xy"`). The resulting graph `[series]` spec diverged (`XY_SCATTER_LINE` vs `XY_SCATTER`).
- **State:** fixed (removed `is_group_graph` filter so all table archetypes skip `apply_graph_preset` when naming default `kind`; aligned `default_preset_for_kind(GraphKind::Xy)` to `XY_SCATTER`).

### F2: `analyze.run` silently ignores all parameters including unknown keys
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (`AnalyzeRunParams`, `exec_analyze_run`)
- **Smallest case:** Call `Session::execute("analyze.run", json!({ "__same_everywhere_unknown_option__": true }))` — succeeds instead of returning `ErrorCode::BadInput`.
- **State:** left (needs maintainer decision #1: 3 existing tests in `registry_and_errors.rs:579,725` and `command_sweep_props.rs:239` explicitly pin open-map acceptance on `analyze.run`). Recorded as a strict expected failure in `same_everywhere_guard`.

### F3: `apply_xy_temporal_x_handling` in `table.importCsv` silently returned `Ok(())` on non-XY tables
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/csv.rs:134-141` (`apply_xy_temporal_x_handling`)
- **Smallest case:** Outer `exec_import_csv` already rejected `convert_x_time_unit` on non-XY tables, but the inner helper silently returned `Ok(())` if reached on a non-XY table.
- **State:** fixed (fail-closed `ErrorCode::BadInput` defense-in-depth in `apply_xy_temporal_x_handling`; guarded across 4 non-XY archetypes in `same_everywhere_guard`).

## Final report
