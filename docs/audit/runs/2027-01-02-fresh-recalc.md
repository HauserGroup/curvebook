# 2027-01-02 · fresh-recalc

**Now:** step 4 of 6 complete (5 P1 findings verified and fixed), handing off for step 5 (fresh reviewer + blind searcher) · updated 11:41 · deadline 17:12
**So far:** guard proven (16 of 17 known bugs) · 5 found (5 P1), 5 fixed, 0 left · all 18 `fresh_recalc` guard tests passing in 0.33s
**Decisions for you:** none

## Log
- 11:13 Started. Base `origin/main` (`8b0e3a99f57c606e6d8fcb4694c15448826404b3`) is green (CI run https://github.com/HauserGroup/curvebook/actions/runs/53282186792). Maintainer explicitly authorized proceeding despite 3 open `bugfix/run-` PRs (#873, #877, #880).
- 11:14 Created worktree `.cb-worktrees/run-2027-01-02-fresh-recalc` on branch `bugfix/run-2027-01-02-fresh-recalc`. Initial run file committed; moving to Step 2.
- 11:22 Completed Step 2: built `fresh_recalc` guard under `crates/engine/tests/core_suite/fresh_recalc/` (`mod.rs`, `dag_oracle.rs`, `frozen_and_clone.rs`, `links_and_hooks.rs`, `mutations_and_reports.rs`), comparing incremental recalculation (including `A -> B -> A` fingerprint-cache edits across all 8 archetypes and analysis families) against fresh from-scratch recomputation.
- 11:31 Completed Step 3 proof across all 3 historical `before-commit`s in `.cb-worktrees/proof-2027-01-02-fresh-recalc` (`16 of 17` known bugs caught; `1` missed):
  - **`75b88be19` (5 of 5 caught):** `CB-1388`, `CB-1390`, `CB-1391`, `CB-1392`, `CB-1396` (`cargo test --locked -p curvebook-engine --test core_suite fresh_recalc::frozen_and_clone`: 5 ran, 5 failed, 0.00s).
  - **`a24226ba8` (5 of 5 caught):** `CB-1429`, `CB-1430`, `CB-1431`, `CB-1436`, `CB-1440` (`cargo test --locked -p curvebook-engine --test core_suite fresh_recalc::links_and_hooks`: 5 ran, 5 failed, 0.04s).
  - **`2b4a344b1` (6 of 7 caught; 1 missed):** `CB-1533`, `CB-1535`, `CB-1556`, `CB-1685`, `CB-1739`, `CB-1850` caught; `CB-1673` missed (`SelectAndTransform` row filter + derived column passed on `2b4a344b1`).
  - Pushed branch and opened draft PR: https://github.com/HauserGroup/curvebook/pull/881.
- 11:32 Step 4 run on today's code immediately caught F1 (`sheet.duplicate` ResultSheet inherits `frozen`), F2 (`HookSource::FileConstant` not recalculated on sheet count changes), and F3 (deleting the sole explicit `MonteCarloSimulation.tracked_scalars` target silently retargets to `downstream_result_sheet_id`). Targeted scope audit also caught F4 (`analyzed_column_indices` omits PCR `pcr_outcome_column` and `MultipleImputation` columns on Column/Grouped tables, causing silent stale `RecalcFingerprintCache` early-cutoff) and F5 (`strip_project_data_for_template` leaks `DataSheet.frozen = true` into empty instantiated template tables).
- 11:40 Fixed F1–F5 at their shared root causes and verified:
  - `fresh_recalc` guard: 18 passed, 0 failed (0.33s)
  - `dag_reactivity`: 15 passed, 0 failed (0.00s)
  - `xlsx_link_refresh`: 19 passed, 0 failed (0.01s)
  - `curvebook-engine --lib dag::tests`: 11 passed, 0 failed (0.45s)
  - `curvebook-engine --lib cmd::sheet::tests`: 13 passed, 0 failed (0.01s)
  - `curvebook-format-core --lib archive`: 44 passed, 0 failed (8.63s)
- 11:41 Handing off to Step 5 (fresh reviewer + blind searcher).

## Findings

### F1: Duplicating a frozen or `FrozenStale` result sheet inherits `frozen = true` and stays stale
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs` (`exec_sheet_duplicate`, `SheetSection::Analyses`)
- **What the user sees:** Running `sheet.duplicate` on a frozen `ResultSheet` creates a duplicate that is still frozen (and if the source was `FrozenStale`, the duplicate remains stuck in `FrozenStale` instead of recomputing live).
- **Smallest case:** Create a Column sheet + DescriptiveStats result, `sheet.freeze` the result, edit data (turning it `FrozenStale`), then `sheet.duplicate` the result.
- **State:** Fixed. `SheetSection::Analyses` now clears `copy.frozen = false` and recalculates `FrozenStale` duplicates live. Guarded by `fresh_recalc::frozen_and_clone::fresh_recalc_clones_and_templates_never_inherit_frozen`.

### F2: Analyses using `HookSource::FileConstant` (`DataSheetCount` / `GraphSheetCount`) stay stale when sheets are added or deleted
- **Severity:** P1
- **Location:** `crates/engine/src/lib.rs` (`Session::execute_mutating_typed_with_hook`)
- **What the user sees:** A transform or analysis hooked to `{{file:data_sheets}}` (or `{{file:graphs}}`) keeps its old value after `sheet.createData`, `sheet.delete`, `graph.create`, `sheet.duplicate`, or imports, diverging from a fresh recalculation.
- **Smallest case:** Run `transform.run` Normalize with `hundred_anchor: { "Hooked": { "FileConstant": "data_sheet_count" } }`, then call `sheet.createData` -> `HundredAnchor` stays `2` instead of updating to `3`.
- **State:** Fixed at the single shared command-execution boundary (`Session::execute_mutating_typed_with_hook`): whenever a mutating command changes `data_sheets.len()` or `graph_sheets.len()`, live `ResultSheet`s hooking `FileConstant(DataSheetCount | GraphSheetCount)` are recalculated and any failures are surfaced on the outcome. Guarded by `fresh_recalc::links_and_hooks::fresh_recalc_file_and_info_hooks_resolve_and_update`.

### F3: Deleting the sole explicit `MonteCarloSimulation.tracked_scalars` target silently retargets the simulation to another analysis
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs` (`prune_deleted_sheets_with_warnings`)
- **What the user sees:** When a Monte Carlo simulation has `downstream_result_sheet_id: "res-b"` and an explicit `tracked_scalars` entry targeting `"res-c"`, deleting `"res-c"` empties `tracked_scalars` while keeping `downstream_result_sheet_id: Some("res-b")`. On recalculation, `resolve_tracked_scalars` treats empty `tracked_scalars` as "auto-discover all scalars of `res-b`", leaving the simulation `UpToDate` with completely different scalars instead of failing.
- **Smallest case:** Create `res-b` (descriptive), `res-c` (unpaired_t), and `res-mc-cross` (`downstream_result_sheet_id: "res-b"`, `tracked_scalars: [{ result_sheet_id: "res-c", parameter_key: "t" }]`), then `sheet.delete("res-c")`.
- **State:** Fixed. When deleting sheets removes all explicit `tracked_scalars` entries, `prune_deleted_sheets_with_warnings` clears `mc.downstream_result_sheet_id = None` and preserves the orphaned scalar labels with `result_sheet_id: None` so recalculation fails cleanly naming the missing target. Guarded by `fresh_recalc::dag_oracle::fresh_recalc_monte_carlo_target_deletion_does_not_retarget`.

### F4: `RecalcFingerprintCache` early-cuts off and returns stale results when editing PCR `pcr_outcome_column` or `MultipleImputation` columns outside `selected_data_sets`
- **Severity:** P1
- **Location:** `crates/doc/src/result/scope.rs` (`explicit_spec_column_indices`)
- **What the user sees:** On a `Column` or `Grouped` table with `selected_data_sets: [0, 1]` and PCR `pcr_outcome_column: Some(2)` (or `MultipleImputation` `response_column` / `predictor_columns`), editing column 2 hits the `RecalcFingerprintCache` early-cutoff and keeps stale scientific results (e.g. `PCR R squared = 0.9992` instead of `0.3989`).
- **Smallest case:** 3-column `Column` table, run `Multivariate::Pca { pcr_outcome_column: Some(2) }` with `selected_data_sets: [0, 1]`, warm fingerprint cache, edit `(0, 2)` to `500.0`.
- **State:** Fixed. `explicit_spec_column_indices` now includes `MultivariateSpec::Pca { pcr_outcome_column }` and `MultivariateSpec::MultipleImputation { response_column, predictor_columns }` for non-XY tables. Guarded by `fresh_recalc::dag_oracle::fresh_recalc_fingerprint_covers_explicit_spec_columns_outside_selected_data_sets`.

### F5: Saving and instantiating a `.cbtemplate` from a project with frozen data sheets produces locked empty tables
- **Severity:** P1
- **Location:** `crates/format-core/src/archive/mod.rs` (`strip_project_data_for_template`)
- **What the user sees:** After `project.saveTemplate` + `project.instantiateTemplate` on a project with a frozen `DataSheet`, the stripped empty data sheet in the new project still has `frozen = true`, blocking the user from entering new data.
- **Smallest case:** Freeze `ds-1`, call `project.saveTemplate`, then `project.instantiateTemplate` -> `ds-1.frozen == true`.
- **State:** Fixed. `strip_project_data_for_template` now sets `clean.frozen = false` on stripped data sheets (matching `res.frozen = false` on result sheets). Guarded by `fresh_recalc::frozen_and_clone::fresh_recalc_clones_and_templates_never_inherit_frozen`.

## Final report
