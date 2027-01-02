# 2027-01-02 · fresh-recalc

**Now:** step 6 of 6 complete (all fixes, guards, and checks verified; draft PR #881 updated) · updated 12:12 · deadline 17:12
**So far:** guard proven (16 of 17 known bugs) · 14 found (12 P1, 2 P2), 13 fixed, 1 left (`F14`, maintainer decision) · all 22 `fresh_recalc` guard tests passing in 0.34s
**Decisions for you:** 1. Should refreshing an unchanged external link (`project.recalculate { include_external_links: true }` when `source_digest` matches) short-circuit as a no-op (`refreshed_links: 0`, `mutated: false`, no undo step), which requires updating `dag_and_links::sparse_large_link_refresh_remains_linear_and_catches_unowned_collision` (currently asserting `refreshed_links == 1`), or keep the current always-refresh semantics? (`F14`)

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
- 11:45 Step 5 reviewer (`recalc-reviewer`) completed review of `37f3a663f`: found 3 P1 defects + 1 P2 edge case (R1: frozen `FileConstant` result sheet never marked `FrozenStale` + `project.instantiateTemplate` prematurely recalculating `FileConstant` result sheet; R2: `sheet.duplicate` on frozen `Failed` result after upstream repair; R3: auto-discover Monte Carlo deleting `downstream_result_sheet_id`).
- 11:49 Step 5 blind searcher (`recalc-blind`) completed read-only production audit: found 6 violations + 1 minor overlap with R1 (unchanged external link refresh not a no-op; `project.recalculate { sheet_id }` stale downstream fingerprints + double-recompute; `analysis.updateParams`/`retargetData`/`run` dropping downstream `failed_result_sheets`; formula transforms `Math`/`SelectAndTransform` not invalidated across frozen upstream on `InfoSheet` edit; internal `LinkedDataRegion` `exclude_row_predicate` skipped on `InfoSheet` edit; `reconcile_terminal_result_links_after_recalc` dropping `extra_report.failed_result_sheets`).
- 12:02 Reproduced, guarded, and fixed F6–F13 (8 verified Step 5 findings); recorded F14 (unchanged external link refresh no-op) as a strict expected failure (`#[should_panic(expected = "F14")]`) pending maintainer decision because `dag_and_links::sparse_large_link_refresh_remains_linear_and_catches_unowned_collision` explicitly asserts `refreshed_links == 1` on an unchanged CSV refresh. Moved `f22_merge_axis_links_tests` from `crates/engine/src/cmd/project/io.rs` into `crates/engine/src/cmd/project/tests.rs` to stay under the 1,200 LOC `xtask layers` ceiling, and extracted `Session::recalculate_file_constant_hooks_if_needed` in `crates/engine/src/lib.rs` to clear `clippy::cognitive-complexity`.
- 12:11 Verified all checks:
  - `cargo test --locked -p curvebook-engine --test core_suite fresh_recalc`: 22 passed, 0 failed (0.34s)
  - `cargo test --locked -p curvebook-doc -p curvebook-format-core -p curvebook-engine`: 143 + 121 + 1 (`curvebook-doc`), 232 + 884 (`curvebook-engine`), 84 (`curvebook-format-core`) — 1,465 passed, 0 failed
  - `cargo clippy --locked -p curvebook-doc -p curvebook-format-core -p curvebook-engine --all-targets -- -D warnings`: 0 warnings, 0 errors (14.08s)
  - `cargo xtask ci policy`: `fmt`, `assets` (301), `brands` (0), `cleanroom` (0), `design-tokens`, `i18n` (17 locales, en 4143/4143), `commands` (155), `schemas` (6), `layers` (45 packages), `secrets` (0), `licenses`, `telemetry` (0), offline YAML check all passed (`actionlint`/`shellcheck` not installed in local PATH).
- 12:12 Completed Step 6: updated `docs/audit/classes.md`, cleaned up proof worktree and `/tmp/cb-run-2027-01-02-fresh-recalc*`, wrote Final Report, committed, pushed, and updated draft PR #881.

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

### F6: Frozen `FileConstant` result sheet stays `UpToDate` on sheet count changes, and `project.instantiateTemplate` prematurely recalculates `FileConstant` results
- **Severity:** P1 (frozen stale indicator) + P2 (template instantiation edge case)
- **Location:** `crates/engine/src/lib.rs` (`Session::recalculate_file_constant_hooks_if_needed`)
- **What the user sees:** Freezing a result hooked to `HookSource::FileConstant(DataSheetCount | GraphSheetCount)` and adding/deleting a sheet leaves it `UpToDate` instead of `FrozenStale`; instantiating a template whose sheet count differs from the prior session prematurely recalculates and fails a `Dirty` `FileConstant` result on the empty template table.
- **Smallest case:** Freeze a `Normalize` result hooked to `FileConstant(DataSheetCount)` and call `sheet.createData`; or save and instantiate a `.cbtemplate` containing that result.
- **State:** Fixed. `recalculate_file_constant_hooks_if_needed` skips document-replacement commands (`clears_file_path_on_mutate || opens_project_path`) and marks frozen `UpToDate` `FileConstant` results `FrozenStale` (evicting their fingerprint). Guarded by `fresh_recalc::links_and_hooks::fresh_recalc_file_and_info_hooks_resolve_and_update`.

### F7: `sheet.duplicate` on a frozen `Failed` result after upstream repair leaves the duplicate stuck in `Failed`
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs` (`exec_sheet_duplicate`, `SheetSection::Analyses`)
- **What the user sees:** If a `ResultSheet` fails, is frozen (`sheet.freeze`), the upstream table is repaired (`table.setCell`), and the user duplicates the result sheet, the unfrozen duplicate stays `Failed` instead of recomputing to `UpToDate`.
- **Smallest case:** Create a failing `unpaired_t`, `sheet.freeze`, repair the data table, then `sheet.duplicate` the result sheet.
- **State:** Fixed. `exec_sheet_duplicate` marks unfrozen duplicates dirty and recalculates when the source was `FrozenStale` or was frozen in `Failed` state. Guarded by `fresh_recalc::frozen_and_clone::fresh_recalc_freezing_failed_result_preserves_failure`.

### F8: Deleting `MonteCarloSimulation.downstream_result_sheet_id` when `tracked_scalars` is empty silently falls back to builtin summary scalars
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs` (`prune_deleted_sheets_with_warnings`)
- **What the user sees:** For an auto-discover Monte Carlo simulation (`tracked_scalars: []`, `downstream_result_sheet_id: Some("res-d")`), deleting `res-d` clears `downstream_result_sheet_id` and leaves `tracked_scalars` empty, causing recalculation to succeed (`UpToDate`) with builtin `Simulated Mean / SD / Median` instead of failing cleanly.
- **Smallest case:** Create `res-d` (`unpaired_t`) + `res-mc-auto` (`downstream_result_sheet_id: "res-d"`, `tracked_scalars: []`), then `sheet.delete("res-d")`.
- **State:** Fixed. `prune_deleted_sheets_with_warnings` preserves dropped explicit scalar specs (retaining `parameter_key` and `data_set_index`) and inserts a poisoned sentinel scalar + warning when an auto-discover simulation's `downstream_result_sheet_id` is deleted. Guarded by `fresh_recalc::dag_oracle::fresh_recalc_monte_carlo_target_deletion_does_not_retarget`.

### F9: `project.recalculate { sheet_id }` leaves downstream `RecalcFingerprintCache` entries stale, double-recomputes `sheet_id`, and omits `failed_result_sheets`
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/project/io.rs` (`exec_project_recalculate`)
- **What the user sees:** On a chain `d1 -> r1 -> r2`, calling `project.recalculate { sheet_id: "r1" }` after editing `d1` from A to B updates `r2` without updating `recalc_fingerprints`, so reverting `d1` from B back to A hits a stale cache entry on `r2` and leaves `r2` stuck at B's output; it also double-recomputes `r1` and omits `failed_result_sheets` and downstream warnings.
- **Smallest case:** `d1 -> r1 (math) -> r2 (descriptive)`, warm cache at A, edit to B, run `project.recalculate { sheet_id: "r1" }`, revert to A.
- **State:** Fixed. `exec_project_recalculate` now removes `target_id` from `recalc_fingerprints` and runs a single cached `recalculate_dirty_with_links_report_cached` pass, reporting `failed_count`, `failed_result_sheets`, `refreshed_links`, and warnings. Guarded by `fresh_recalc::dag_oracle::fresh_recalc_single_sheet_recalculate_keeps_downstream_fingerprints_synced`.

### F10: `analysis.updateParams` / `analysis.retargetData` / `analysis.run` silently drop downstream `failed_result_sheets`
- **Severity:** P1
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (`recalculate_and_summarize_result`)
- **What the user sees:** Updating an upstream transform `r1` (which stays `UpToDate`) so that downstream `r2` fails omits `r2` from the command reply's `failed_result_sheets` and warnings.
- **Smallest case:** `ds-1 -> r-prune (prune_rows) -> r-down (unpaired_t)`, then `analysis.updateParams { sheet_id: "r-prune", every_k_rows: 10 }`.
- **State:** Fixed. `recalculate_and_summarize_result` now collects downstream `report.failed_result_sheets` (excluding `sheet_id`) and attaches `failed_count`, `failed_result_sheets`, and a summary warning. Guarded by `fresh_recalc::mutations_and_reports::fresh_recalc_dependent_failures_reported_by_every_mutating_command`.

### F11: Formula-based transforms (`Math` / `SelectAndTransform`) reading `InfoSheet` constants are not invalidated across frozen upstream sheets
- **Severity:** P1
- **Location:** `crates/doc/src/project.rs` (`upstream_dependencies`), `crates/engine/src/dag/topo.rs` (`build_dependency_graph`)
- **What the user sees:** When a `DataSheet` paired with an `InfoSheet` is frozen and a live `SelectAndTransform` (or `Math`) transform reads `[Scale]` from that `InfoSheet`, editing `Scale` via `info.setConstant` stops at the frozen `DataSheet` and leaves the live transform stale.
- **Smallest case:** `info-f11 (Scale=2)` paired with `ds-f11`, `res-f11` (`select_and_transform` with `derived_columns: [{ formula: "=X * [Scale]" }]`), `sheet.freeze("ds-f11")`, `info.setConstant(Scale=10)`.
- **State:** Fixed. Both `ProjectDocument::upstream_dependencies` and `build_dependency_graph` now add the origin `InfoSheet` dependency edge for `TransformAnalysisSpec::Math` and formula-bearing `SelectAndTransform` sheets. Guarded by `fresh_recalc::dag_oracle::fresh_recalc_formula_transform_invalidates_across_frozen_upstream_on_info_edit`.

### F12: Internal `LinkedDataRegion` with `exclude_row_predicate` referencing a paired `InfoSheet` constant is skipped on `InfoSheet` edit
- **Severity:** P1
- **Location:** `crates/engine/src/dag/links.rs` (`refresh_data_sheet_links`)
- **What the user sees:** When `ds-dst` is paired with `info-pred` and has an internal link from clean `ds-src` with `exclude_row_predicate: "col(0) > [Cutoff]"`, calling `info.setConstant` on `Cutoff` skips refreshing the internal link because `ds-src` is not in `dirty_closure`, leaving the old row exclusions stale.
- **Smallest case:** `ds-src -> ds-dst` (paired with `info-pred`, `Cutoff=15`, `exclude_row_predicate: "col(0) > [Cutoff]"`), then `info.setConstant(Cutoff=25)`.
- **State:** Fixed. `refresh_data_sheet_links` no longer skips an internal link when `region.spec.filter.exclude_row_predicate.is_some()` and the target's paired `info_sheet_id` is in `dirty_closure`. Guarded by `fresh_recalc::links_and_hooks::fresh_recalc_internal_link_exclude_predicate_updates_on_info_constant_edit`.

### F13: `reconcile_terminal_result_links_after_recalc` drops `extra_report.failed_result_sheets`
- **Severity:** P2
- **Location:** `crates/engine/src/cmd/table/structure.rs` (`reconcile_terminal_result_links_after_recalc`)
- **What the user sees:** When a table column insert shifts a terminal `ResultSheet`'s headers and triggers `reconcile_terminal_result_links_after_recalc`'s second recalculation pass, any downstream result sheet that fails in that second pass is omitted from `failed_result_sheets` in the command reply.
- **Smallest case:** `ds-1 (cols A=[10,20,30], B=[5,5,5]) -> r1 (descriptive) -> ds-2 (linked to r1 col B) -> r2 (normalize)`, then `table.insertColumn` at col 0 in `ds-1`.
- **State:** Fixed. `reconcile_terminal_result_links_after_recalc` now merges `extra_report.failed_result_sheets` into `report.failed_result_sheets`. Guarded by `fresh_recalc::mutations_and_reports::fresh_recalc_dependent_failures_reported_by_every_mutating_command`.

### F14: Refreshing an unchanged external link via `project.recalculate { include_external_links: true }` is not a no-op
- **Severity:** P2
- **Location:** `crates/engine/src/dag/links.rs` (`refresh_single_region`), `crates/engine/src/cmd/project/io.rs` (`exec_project_recalculate`)
- **What the user sees:** Calling `project.recalculate { include_external_links: true }` when a linked `.csv` or `.xlsx` file is unchanged on disk re-imports the region, reports `refreshed_links: 1` and `link_deltas`, and returns `CommandOutcome::mutated` (pushing an undo entry and marking the session dirty).
- **Smallest case:** Import/link `data.csv` into `ds-csv`, then call `project.recalculate { include_external_links: true }` without editing `data.csv`.
- **State:** Left (needs maintainer decision). `crates/engine/tests/core_suite/dag_and_links.rs:2505` (`sparse_large_link_refresh_remains_linear_and_catches_unowned_collision`) explicitly asserts `refreshed_links == 1` on an unchanged CSV link refresh. Recorded as strict expected failure `fresh_recalc::links_and_hooks::fresh_recalc_f14_unchanged_external_link_refresh_is_noop` (`#[should_panic(expected = "F14")]`).

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class fresh-recalc
Started / deadline / ended: 2027-01-02 11:13 CET / 2027-01-02 17:12 CET / 2027-01-02 12:12 CET
Result: Built a 22-test fresh-recalc guard catching 16 of 17 historical bugs, fixed 13 verified recalculation/caching/hook/link bugs (F1–F13), left 1 finding (F14) as a strict expected failure pending maintainer decision, and updated docs/audit/classes.md to partial.
Guard: fresh_recalc (crates/engine/tests/core_suite/fresh_recalc/) · 22 tests (multi-hop DAG + 8-archetype A->B->A sweeps, frozen/clone/template, external/internal links & hooks, failure reporting) · 0.34s
Proof on old code: 16 of 17 known bugs caught · missed: CB-1673 (SelectAndTransform row filter + derived column passed on 2b4a344b1)
Found today: 14 (12 P1, 2 P2) · fixed 13 · left 1 (F14, maintainer decision)
Blind search: found 6 distinct violations + 1 overlap with reviewer R1 (5 fixed as F9–F13; 1 recorded as strict expected failure F14 pending maintainer decision; reviewer also found 3 P1 + 1 P2 fixed as F6–F8)
Checks:
  - `cargo test --locked -p curvebook-engine --test core_suite fresh_recalc`: 22 passed, 0 failed (0.34s)
  - `cargo test --locked -p curvebook-doc`: 143 lib + 121 doc_suite + 1 doctest = 265 passed, 0 failed (4.37s)
  - `cargo test --locked -p curvebook-engine`: 232 lib + 884 core_suite = 1,116 passed, 0 failed (33.27s)
  - `cargo test --locked -p curvebook-format-core`: 84 passed, 0 failed (8.64s)
  - `cargo clippy --locked -p curvebook-doc -p curvebook-format-core -p curvebook-engine --all-targets -- -D warnings`: 0 warnings, 0 errors (14.08s)
  - `cargo xtask ci policy`: fmt, assets (301), brands (0), cleanroom (0), design-tokens, i18n (17 locales, en 4143/4143), commands (155), schemas (6), layers (45 packages), secrets (0), licenses, telemetry (0), offline YAML check all passed; not run locally: `actionlint`/`shellcheck` (not installed in PATH) and transitive reverse-dependent workspace tests (deferred to hosted CI).
Pull request: https://github.com/HauserGroup/curvebook/pull/881 (draft)
Decisions for you: 1. Should `project.recalculate { include_external_links: true }` short-circuit unchanged external links (matching `source_digest`) as a no-op (`refreshed_links: 0`, `mutated: false`, updating `dag_and_links::sparse_large_link_refresh_remains_linear_and_catches_unowned_collision`), or keep current always-refresh semantics? (F14)
Not done: nothing
Next class: export-fidelity
```
