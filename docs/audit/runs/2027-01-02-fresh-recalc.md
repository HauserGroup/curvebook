# 2027-01-02 · fresh-recalc

**Now:** step 3 of 6 complete (guard proven: 16 of 17 known bugs caught), opening draft PR and starting step 4 (run on today's code & fix) · updated 11:31 · deadline 17:12
**So far:** guard proven (16 of 17 known bugs across `75b88be19`, `a24226ba8`, `2b4a344b1`) · 2 findings already spotted on today's code (F1, F2 to be formally logged and expanded in Step 4)
**Decisions for you:** none

## Log
- 11:13 Started. Base `origin/main` (`8b0e3a99f57c606e6d8fcb4694c15448826404b3`) is green (CI run https://github.com/HauserGroup/curvebook/actions/runs/53282186792). Maintainer explicitly authorized proceeding despite 3 open `bugfix/run-` PRs (#873, #877, #880).
- 11:14 Created worktree `.cb-worktrees/run-2027-01-02-fresh-recalc` on branch `bugfix/run-2027-01-02-fresh-recalc`. Initial run file committed; moving to Step 2.
- 11:22 Completed Step 2: built 17-test `fresh_recalc` guard under `crates/engine/tests/core_suite/fresh_recalc/` (`mod.rs`, `dag_oracle.rs`, `frozen_and_clone.rs`, `links_and_hooks.rs`, `mutations_and_reports.rs`), comparing incremental recalculation (including `A -> B -> A` fingerprint-cache edits across all 8 archetypes and analysis families) against fresh from-scratch recomputation.
- 11:31 Completed Step 3 proof across all 3 historical `before-commit`s in `.cb-worktrees/proof-2027-01-02-fresh-recalc` (`16 of 17` known bugs caught; `1` missed):
  - **`75b88be19` (5 of 5 caught):**
    - `CB-1388` caught (`fresh_recalc_monte_carlo_never_reuses_frozen_snapshot`: `Monte Carlo reused frozen snapshot (SD == 0.0)!`)
    - `CB-1390` caught (`fresh_recalc_clones_and_templates_never_inherit_frozen`: `sheet.duplicate ResultSheet inherited frozen=true`)
    - `CB-1391` caught (`fresh_recalc_archetype_conversion_preserves_frozen_snapshot`: `archetype conversion wiped frozen incompatible result tabs`)
    - `CB-1392` caught (`fresh_recalc_frozen_snapshot_survives_edits_conversion_and_renders_hooks`: `FrozenStale result hook must remain readable in graph, not blanked; texts=[..., "Mean={{result:res-desc:Mean}}", ...]`)
    - `CB-1396` caught (`fresh_recalc_freezing_failed_result_preserves_failure`: `frozen failed result must remain Failed after upstream edit, got FrozenStale`)
    - Command: `CARGO_TARGET_DIR=/tmp/cb-run-2027-01-02-fresh-recalc-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite fresh_recalc::frozen_and_clone -- --nocapture` (5 tests ran, 5 failed on `75b88be19`, 0.00s).
  - **`a24226ba8` (5 of 5 caught):**
    - `CB-1429` caught (`fresh_recalc_xlsx_unchanged_refresh_is_noop_across_archetypes`: `unchanged Xy link mutated on refresh` — X column shifted into Y `data_sets[0]`)
    - `CB-1430` caught (`fresh_recalc_xlsx_headerless_table_and_header_rows_zero_noop`: `headerRowCount=0 link drifted on refresh` — row 1 promoted to header)
    - `CB-1431` caught (`fresh_recalc_xlsx_row_match_with_row_titles_noop`: `row_match link drifted on refresh` — table cells became `Empty`)
    - `CB-1436` caught (`fresh_recalc_file_and_info_hooks_resolve_and_update`: `unresolved {{file:...}} hook in graph scene: ... S={{file:sheet_name}}`)
    - `CB-1440` caught (`fresh_recalc_xlsx_and_csv_link_mutation_propagates_and_isolates_unreadable`: `project.recalculate` aborted on unreadable file)
    - Command: `CARGO_TARGET_DIR=/tmp/cb-run-2027-01-02-fresh-recalc-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite fresh_recalc::links_and_hooks -- --nocapture` (5 tests ran, 5 failed on `a24226ba8`, 0.04s).
  - **`2b4a344b1` (6 of 7 caught; 1 missed):**
    - `CB-1533` caught (`fresh_recalc_xlsx_headerless_table_and_header_rows_zero_noop`: `header_rows=0 link drifted on refresh`)
    - `CB-1535` caught (`fresh_recalc_xlsx_and_csv_link_mutation_propagates_and_isolates_unreadable`: `failed reading linked file .../bad.csv: Permission denied`)
    - `CB-1556` caught (`fresh_recalc_monte_carlo_target_deletion_does_not_retarget`: `deleting res-c must not clear tracked_scalar.result_sheet_id to None`)
    - `CB-1685` caught (`fresh_recalc_selected_data_sets_switch_recomputes_fresh`: `GLM selected_data_sets [0,1] -> [0,2] kept old variable results`)
    - `CB-1739` caught (`fresh_recalc_stale_pvalue_brackets_always_warn`: `[FrozenStale] graph with P-value bracket referencing FrozenStale result must emit a warning, got none`)
    - `CB-1850` caught (`fresh_recalc_dependent_failures_reported_by_every_mutating_command`: `info.setConstant omitted failed dependent 'res-norm' from reply`)
    - `CB-1673` missed (`fresh_recalc_row_filter_preserves_derived_formula_column` passed on `2b4a344b1`; `SelectAndTransform` row filter + derived column did not trigger the specific `CB-1673` mutation path).
    - Command: `CARGO_TARGET_DIR=/tmp/cb-run-2027-01-02-fresh-recalc-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite fresh_recalc -- --nocapture` (14 tests ran before split, 10 failed on `2b4a344b1`, 0.22s).

## Findings

## Final report
