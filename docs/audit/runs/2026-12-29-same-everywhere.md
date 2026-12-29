# 2026-12-29 · same-everywhere

**Now:** step 6 of 6, complete · updated 13:46 · deadline 19:52
**So far:** guard proven (3 of 3 known bugs) · 12 findings verified (11 fixed, 1 left on maintainer decision) · gates green (except pre-existing `main` `commands` drift) · draft PR #742 updated
**Decisions for you:** 1. Tighten `analyze.run` (`F2`) to reject unknown params (`EmptyParams`) and update 3 pinned tests in `registry_and_errors.rs`/`command_sweep_props.rs`, or keep permissive? 2. Align `stats.pca`/`pcr` `parallel_analysis_seed` (`7` in UI tests vs `42` in engine) — which seed wins? 3. Align `stats.clustering` `k_means_k` (`Some(3)` in UI tests vs `None` in engine and `docs/reference/analyses/multivariate.md:93`) — which default wins? 4. Keep MCP/live-control export defaults at `144` DPI + `lzw` (as documented in `docs/reference/graphs.md:183` & `catalog.rs`; note runtime `DEFAULT_PREVIEW_DPI` is `150`) or unify all surfaces on `300` DPI + `deflate`? (Also note `docs/reference/graphs.md:182` says MCP `svg_precision` defaults to `2`, while runtime inherits `3`.) 5. Align `transform.select` `target_archetype` across Analyze dialog (`Column`), Engine (`Xy`), and standalone Transform modal (`MultipleVariables`/`Xy`)? 6. Promote batch-only `info.*` single-sheet `sheet_id` auto-fill into `crates/engine/src/cmd/info.rs` so CLI direct & MCP match batch?

## Log
- 12:52 Started. Deadline 19:52 CET (7 hours). `origin/main` is `402f78d74` (CI run `52514092556` in progress; latest completed CI run `52510781195` on `9fba667eb` failed). Open run PRs: 1 (`#738`; user specified no limit on PRs). Created worktree `.cb-worktrees/run-2026-12-29-same-everywhere` on branch `bugfix/run-2026-12-29-same-everywhere`.
- 13:02 Step 2 complete (first pass). Guard built in `crates/engine/tests/core_suite/same_everywhere_guard.rs` (6 tests, 0.07s). On today's code: 4 passed, 2 failed (`xy` explicit default graph kind diverges from omitted kind; `analyze.run` silently accepts unknown keys). Step 3 underway: proving guard against `350d33f6c` (CB-2083), `cda244eab` (CB-2057), and `c77d6cf1f` (CB-2111).
- 13:07 Step 3 complete: guard proven 3 of 3 on old commits with zero adaptations (`CARGO_TARGET_DIR=/tmp/cb-run-2026-12-29-same-everywhere-proof CARGO_INCREMENTAL=0 cargo test --locked -p curvebook-engine --test core_suite same_everywhere_guard -- --nocapture`):
  - `cda244eab` (CB-2057): `2 passed; 4 failed` (0.07s) — caught `col-1`, `col-paired`, `grp-1`, `nest-1` diverging in `[series]` when naming default `kind` (all 4 flip to ok on `350d33f6c`).
  - `350d33f6c` (CB-2083): `2 passed; 4 failed` (0.07s) — caught `math` transform with only `x_transform: "log10"` altering Y from `20` to `1.3010299956639813` (flips to ok on `c77d6cf1f`).
  - `c77d6cf1f` (CB-2111): `3 passed; 3 failed` (0.07s) — caught `bland_altman` ignoring `selected_data_sets: [2, 3]` and analyzing `"A vs. B"` instead of `"C vs. D"` (flips to ok on today's code).
  Pushed branch and opened draft PR #742; moving to Step 4.
- 13:16 Step 4 (engine): Fixed F1 (`crates/engine/src/cmd/graph/runners/mod.rs` + `graph_presets.rs`, plus 1-line setup fix in `graph_and_layout.rs:485`), added defense-in-depth for F3 (`csv.rs:134-141`), left F2 unfixed (3 pinned tests → Decision #1, recorded as strict expected failure in guard). Expanded `same_everywhere_guard` to 1,052 LOC covering all 7 open-map commands, non-XY `convert_x_time_unit`, and 14 shorthand/full-object pairs. Verified: `same_everywhere_guard` 6/6 ok (0.09s), `typed_command_parity` 6/6 ok (0.03s), `graph_defaults` 13/13 ok, `graph_and_layout` 24/24 ok, `curvebook-engine --lib` 164/164 ok, `core_suite` 654/655 ok (only failure `commands_doc_parity::docs_commands_md_matches_engine_registry` on `table.fillSeries`, pre-existing on `origin/main` `402f78d74`).
- 13:20 Step 4 (exports, MCP open/save, desktop catalog): Fixed F4 (MCP `open_file` format-inapplicable options), F5 (MCP `save_file` `experimental` and foreign `overwrite`), F6 (desktop `analysis_catalog.rs` `transform.simulate` and `fit.nonlinear` sheet defaults), and F7 (shared `ExportOptionApplicability` across MCP `export_file`, live-control `doc.export`, CLI `convert`/`export`, and batch `exports[]`). Verified: `curvebook-engine --lib services::export::tests` 7/7 ok (0.01s), `curvebook-mcp --lib` 101/101 ok, `curvebook-mcp --test mcp_suite` 141/141 ok (0.79s), `curvebook-cli cmd_convert::tests` 18/18 ok (0.02s), `curvebook-cli --test cli_suite convert_and_info` 19/19 ok (0.07s), `curvebook-ui-egui --lib control_io::` 43/43 ok (1.90s), `curvebook-ui-state` 93/93 ok (12.43s). Moving to Step 5 (fresh Reviewer + fresh Blind Searcher).
- 13:27 Step 5 (Independent Review + Blind Search): Blind Searcher found 3 already-logged Decisions (#2, #4, #5) plus 2 new guard gaps (F8: method-specific options on `TwoGroupComparison`/`OneWayAnova`; F9: mode-specific options on `LinearRegression`/`KaplanMeier` and `--experimental` on non-`.prism` exports). Independent Reviewer confirmed zero `AGENTS.md`/panic/size violations and found 3 missed sibling gaps (F10: MCP `export_file` `sheet_id` on `.pzfx`/`.prism`; F11: live-control `doc.export` unknown keys; F12: MCP `open_file` `list_sheets: true` import-only options).
- 13:35 Step 5 (closing all 5 gaps): Fixed F8–F12 and expanded `same_everywhere_guard.rs` (1,114 LOC) with F8 + F9a checks. Verified: `same_everywhere_guard` 6/6 ok (0.10s), `curvebook-engine --lib` 166/166 ok, `core_suite` (excluding pre-existing `commands_doc_parity`) 654/654 ok (27.70s), `curvebook-mcp --test mcp_suite` 142/142 ok (0.78s), `curvebook-cli cmd_convert::tests` 18/18 ok, `cli_suite convert_and_info` 19/19 ok, `cli_suite pzfx_and_archive_export` 3/3 ok, `curvebook-ui-egui --lib control_io::` 43/43 ok. Running `cargo xtask ci quick` next.
- 13:45 Step 5 gates complete: fixed 8 bare brand mentions caught by `xtask brands` and removed `#[allow(clippy::too_many_arguments)]` in `cmd_convert.rs` caught by `xtask layers` (bundled into `CliExportApplicabilityInput`). All local gates pass (`fmt`, `assets`, `brands`, `cleanroom`, `design-tokens`, `i18n`, `ui-commands`, `layers`, `clippy --all-targets -D warnings` on all 5 touched crates); `xtask commands` failed only on pre-existing `origin/main` `402f78d74` drift (`docs/commands.md:400` `table.fillSeries`, matching `main` CI run `52510781195`).
- 13:46 Step 6 complete: updated `docs/audit/classes.md` (`same-everywhere` → `partial`), removed the 3 proof worktrees and `/tmp/cb-run-2026-12-29-same-everywhere*` build folders, updated draft PR #742, and wrote the final report.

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

### F4: MCP `open_file` silently ignores format-inapplicable options
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/open.rs` (`validate_open_file_format_options`)
- **Smallest case:** Call MCP `open_file` on a `.csv` file with `{ "has_header": false }` or `{ "sheets": ["S1"] }`, or on a `.curvebook`/`.pzfx`/`.prism` file with `{ "delimiter": ";", "sheet_id": "d1" }` — previously succeeded while ignoring those options.
- **State:** fixed (refuses non-null format-inapplicable options with `ToolCallError::InvalidParams`; guarded by `open_file_refuses_format_inapplicable_options` in `mcp_suite`).

### F5: MCP `save_file` silently ignores `experimental` and foreign-format `overwrite`
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/save.rs`
- **Smallest case:** Call MCP `save_file` with `{ "path": "out.curvebook", "experimental": true }` or `{ "path": "out.pzfx", "overwrite": false }` — previously silently ignored both options.
- **State:** fixed (`experimental` removed from `save_file` allowlist; explicit `overwrite` refused on `.pzfx`/`.prism`/`.cbtemplate`; guarded by `mcp_save_file_refuses_experimental_and_inapplicable_overwrite` in `mcp_suite`).

### F6: Desktop `analysis_catalog` defaults diverge from Engine on `transform.simulate` and `fit.nonlinear`
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/analysis_catalog.rs` (`default_analysis_kind_for_id`, `default_analysis_kind_for_sheet`)
- **Smallest case:** Default `transform.simulate` from Analyze dialog created 24 rows + 4PL params + Gaussian noise (`sd: 4.0`), whereas Engine and standalone Transform modal default to 13 rows + empty params + no noise; `fit.nonlinear` hardcoded `"log_agonist_vs_response_4pl"` instead of inspecting sheet X values like Engine.
- **State:** fixed (aligned both to Engine defaults; guarded by `transform_simulate_and_fit_nonlinear_sheet_defaults_match_engine` in `curvebook-ui-state`).

### F7: Export entry points silently ignore format-inapplicable options across MCP, CLI, batch, and live-control
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/options.rs` (`ExportOptionApplicability`), `crates/mcp/src/formats/export.rs`, `crates/ui-egui/src/control_io/export_clipboard.rs`, `apps/curvebook-cli/src/cmd_convert.rs`, `apps/curvebook-cli/src/cmd_run_batch/manifest.rs`
- **Smallest case:** Pass `jpeg_quality: 80` to PNG export, `svg_precision: 2` to PDF export, or `dpi: 300` to CSV/PZFX export via MCP `export_file`, live-control `doc.export`, CLI `export`/`convert`, or batch `exports[]` — previously silently ignored.
- **State:** fixed (shared `ExportOptionApplicability::validate` enforcing all 19 options across all 4 entry points; guarded by 4 regression tests across `curvebook-engine`, `curvebook-mcp`, `curvebook-cli`, and `curvebook-ui-egui`).

### F8: Method-specific options silently ignored on `TwoGroupComparison` and `OneWayAnova`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/compare_groups.rs` (`is_key_allowed_for_compare_groups`)
- **Smallest case:** Run `stats.run` with `{ "source_sheet_id": "d1", "kind": "unpaired_t", "trim_proportion": 0.1, "permutation_p": true }` or `{ "kind": "kruskal_wallis", "mixed_effects_reml": true, "df_method": "satterthwaite" }` — previously succeeded and silently ignored all method-inapplicable options.
- **State:** fixed (gated method-specific keys on their applicable `TwoGroupMethod` / `OneWayAnovaMethod` variants; guarded in `same_everywhere_guard.rs` and `cmd/analysis/tests.rs`).

### F9: Mode-specific options silently ignored on `LinearRegression`, `KaplanMeier`, and non-`.prism` exports
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit/overrides.rs`, `crates/engine/src/cmd/analysis/survival_multivariate.rs`, `crates/mcp/src/formats/export.rs`, `apps/curvebook-cli/src/cmd_convert.rs`, `apps/curvebook-cli/src/cmd_run_batch/manifest.rs`
- **Smallest case:** Run `fit.run` with `{ "kind": "linear", "deming_error_from_duplicates": true }`, `stats.run` with `{ "kind": "kaplan_meier", "rmst_horizon": 5.0 }` (without `compute_rmst: true`), or CLI/MCP/batch export with `experimental: true` on non-`.prism` formats — previously silently ignored.
- **State:** fixed (gated `deming_error*` on `deming_model_ii`, `rmst_horizon` on `compute_rmst`, and `experimental` on `.prism` only; guarded in `same_everywhere_guard.rs`, `cmd/analysis/tests.rs`, `mcp_suite`, and `cmd_convert_tests.rs`).

### F10: MCP `export_file` silently ignores `sheet_id` on whole-project foreign formats (`.pzfx`, `.prism`)
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/export.rs` (`handle_export`)
- **Smallest case:** Call MCP `export_file` with `{ "format": "pzfx", "sheet_id": "g1" }` — previously succeeded and ignored `sheet_id`, whereas CLI and batch refuse it.
- **State:** fixed (refuses non-null `sheet_id` on `.pzfx`/`.prism` with `InvalidParams`; guarded in `mcp_suite`).

### F11: Live-control `doc.export` does not reject unknown top-level parameter keys
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/export_clipboard.rs` (`handle_doc_export`)
- **Smallest case:** Call `doc.export` with `{ "format": "png", "sheet_id": "g1", "bogus_flag": true }` — previously succeeded instead of returning `ErrorCode::BadInput`, whereas MCP, CLI, and batch reject unknown keys.
- **State:** fixed (added `DOC_EXPORT_ALLOWED_KEYS` allowlist returning `ErrorCode::BadInput` with `details.pointer`; guarded in `export_clipboard.rs` tests).

### F12: MCP `open_file` with `list_sheets: true` on `.xlsx` silently ignores import-only options
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/open.rs` (`validate_open_file_format_options`)
- **Smallest case:** Call MCP `open_file` with `{ "path": "book.xlsx", "list_sheets": true, "append": true, "sheets": ["S1"], "has_header": false }` — previously returned sheet list while ignoring all 8 import-only options.
- **State:** fixed (refuses `append: true` and non-null import-only options when `list_sheets: true`; guarded by `open_file_list_sheets_refuses_import_only_options` in `mcp_suite`).

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class same-everywhere
Started / deadline / ended: 12:52 CET / 19:52 CET / 13:46 CET
Result: Built and proved a 3/3 same-everywhere guard in `core_suite`, fixed 11 live parity and silent-ignore bugs across engine, CLI, batch, MCP, live-control, and desktop catalog, closed all 5 review/blind-search gaps, and left 1 pinned finding (`F2`) plus 5 default-alignment questions for the maintainer.
Guard: `crates/engine/tests/core_suite/same_everywhere_guard.rs` (6 tests, 1,114 LOC) · ~120+ generated/swept cases per run across all 9 table archetypes, 7 open-map commands, 14 shorthand/full-object pairs, 8 role-column analyses, and 5 callers · 0.10s
Proof on old code: 3 of 3 known bugs caught with zero adaptations · missed: none (`cda244eab` CB-2057: 2 passed / 4 failed; `350d33f6c` CB-2083: 2 passed / 4 failed; `c77d6cf1f` CB-2111: 3 passed / 3 failed)
Found today: 12 (11 P2, 1 P3) · fixed 11 (F1, F3–F12) · left 1 (F2 `analyze.run`, strict expected failure in guard awaiting Decision #1)
Blind search: Found 3 already-logged default-alignment decisions (#2 PCA seed, #4 export DPI/TIFF, #5 `transform.select`) plus 2 real guard gaps (F8 method-specific `TwoGroupComparison`/`OneWayAnova` options; F9 mode-specific `LinearRegression`/`KaplanMeier` options and non-`.prism` `--experimental`), both fixed and added to the guard.
Checks: `same_everywhere_guard` 6/6 ok (0.10s); `typed_command_parity` 6/6 ok (0.03s); `curvebook-engine --lib` 166/166 ok; `core_suite -- --skip commands_doc_parity` 654/654 ok (27.70s); `curvebook-mcp --lib` 101/101 ok; `mcp_suite` 142/142 ok (0.78s); `curvebook-cli cmd_convert::tests` 18/18 ok; `cli_suite` (`convert_and_info` 19/19, `pzfx_and_archive_export` 3/3) ok; `curvebook-ui-egui --lib control_io::` 43/43 ok (1.87s); `curvebook-ui-state` 93/93 ok (12.43s); `cargo fmt --all -- --check` ok; `cargo xtask layers` ok (45 packages); `cargo xtask assets`/`brands`/`cleanroom`/`design-tokens`/`i18n`/`ui-commands` ok; `cargo clippy --locked -p curvebook-engine -p curvebook-mcp -p curvebook-cli -p curvebook-ui-state -p curvebook-ui-egui --all-targets -- -D warnings` ok (0 warnings). Not verified / failed on pre-existing `main`: `cargo xtask commands` / `commands_doc_parity` fails on `origin/main` `402f78d74` (`docs/commands.md:400` `table.fillSeries` defaults; `main` CI run `52510781195` failed); full workspace `ci quick` test pass beyond the 5 touched crates was not run locally (hosted CI covers the full matrix).
Pull request: https://github.com/HauserGroup/curvebook/pull/742 (draft)
Decisions for you: 1. Tighten `analyze.run` (`F2`) to reject unknown params (`EmptyParams`) and update 3 pinned tests in `registry_and_errors.rs`/`command_sweep_props.rs`, or keep permissive? 2. Align `stats.pca`/`pcr` `parallel_analysis_seed` (`7` in UI tests vs `42` in engine) — which seed wins? 3. Align `stats.clustering` `k_means_k` (`Some(3)` in UI tests vs `None` in engine and `docs/reference/analyses/multivariate.md:93`) — which default wins? 4. Keep MCP/live-control export defaults at `144`/`150` DPI + `lzw` (as documented in `docs/reference/graphs.md:183` & `catalog.rs`) or unify all surfaces on `300` DPI + `deflate`? (Also fix doc drift: `graphs.md:182` says MCP `svg_precision` defaults to `2`, runtime is `3`.) 5. Align `transform.select` `target_archetype` across Analyze dialog (`Column`), Engine (`Xy`), and standalone Transform modal (`MultipleVariables`/`Xy`)? 6. Promote batch-only `info.*` single-sheet `sheet_id` auto-fill into `crates/engine/src/cmd/info.rs` so CLI direct & MCP match batch?
Not done: F2 (`analyze.run`) and the 5 pinned/documented default-alignment items above await maintainer decisions.
Next class: honest-methods
```
