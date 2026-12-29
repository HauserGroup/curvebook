# 2026-12-29 · same-everywhere

**Now:** Pass 2 + all 8 maintainer decisions complete (`same-everywhere` upgraded to `guarded`) · updated 17:45 · deadline 19:52
**So far:** Pass 1 merged (#742) + Pass 2 & all 8 approved decisions landed on draft PR #744: 4 automated parity guards (all 153/153 engine commands with 0 exceptions, 4-frontend Engine/CLI/Batch/MCP including default 300 DPI/Deflate exports, MCP schema-vs-runtime, 43-entry UI-catalog/dialog/modal/control_io/live-control) · 28 of 28 findings fixed · all policy gates, `docs-site --check`, 12-crate clippy, and test suites green
**Decisions for you:** none (all 8 decisions resolved via `/grill-me` and implemented on PR #744)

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
- 14:45 Pass 2 started (maintainer requested one more thorough pass; keeping original deadline 19:52 CET, 5 h 7 min left). Launched 3 parallel exhaustive auditors: `audit-analysis` (all ~35 `AnalysisKind` variants + non-analysis engine commands), `audit-ui-parity` (`analysis_catalog.rs`, dialogs, and all `control_io` handlers), and `audit-frontends` (all MCP tools, CLI direct, batch runner, and schema-vs-runtime parity).
- 15:03 Pass 2 audits complete: verified 98 live engine violations (89 fixable, 3 split, 6 pinned across all 33 `AnalysisKind` variants, 42 `table.*` commands, and graph/layout/sheet/project/edit/export), 24 CLI/Batch/MCP violations (incl. CLI direct failing on all 11 open-map commands, batch `exports[].strict` dead code, batch `.tsv` delimiter drop, PDF `all_graphs`+`sheet_id`, CSV/TSV `tidy` on `DataSheet`, `svg_precision` `1..=8` clamped to `6`, contradictory `has_header`+`header_rows` opposite precedence), and 20+ UI/`control_io` violations (standalone transform modal defaults, `Extract & Rearrange` dropping `row_title_column`, `fit.nonlinear` on MV, all ~65 `control_io` + 7 `inspect_bridge` handlers missing unknown-key validation + 7 dead advertised `UI_COMMANDS` params). Launched 5 parallel disjoint fixers & guard builders (`fixer-engine`, `fixer-engine-2`, `fixer-exports`, `fixer-mcp-ui`, `fixer-ui-control`).
- 15:55 Pass 2 implementation & guard wave complete (all 6 workers green, 0 clippy warnings, `xtask layers` 45/45 ok, `xtask brands` 0 findings, `xtask schemas --check` ok). Three brand-new guards caught 3 real live bugs on their first runs: **F13 (P1)** `fit.run { kind: "linear", deming_model_ii: true, deming_error: VarianceRatio(2.0) }` silently dropped `deming_error` on Engine/CLI Direct/MCP (wrong slope `1.953371331` vs Batch `1.953762608`); **F14 (P2)** `crates/doc/src/param_spellings.rs` rewrote `"operation"` → `"y_transform"` on `curve_calculus` batch manifests; **F26 (P2)** `AnalyzeDialogState::build_analysis_kind` overwrote `desc.visible_metrics` when `normality_only == true` across all 8 archetypes. Verified: `same_everywhere_guard` 11/11 (0.32s), `typed_command_parity` 6/6 (0.03s), `curvebook-engine --lib` 169/169, `curvebook-stats` 323/323, `curvebook-svg` 59/59, `curvebook-format-xlsx` 57/57, `curvebook-ui-nav` 12/12, `curvebook-doc` 244/244, `curvebook-format` 270/270, `curvebook-cli` 163/163, `curvebook-mcp` 101 lib + 145 `mcp_suite`, `curvebook-ui-state` 95/95, `curvebook-ui-egui` 48 `control_io` + 459 `egui_shell` + 32 `import_state` + 812 `ui_shell_suite`. Rebasing Pass 2 commit cleanly onto `origin/bugfix/run-2026-12-29-same-everywhere` (`7dd799db7`) before fresh Pass 2 Step 5 Independent Review + Blind Search.
- 16:16 Pass 2 Step 5 (Rebased verification + fresh Independent Review + fresh Blind Search on `45ec6507e`): All local policy gates passed including `commands` (153 commands) and full `core_suite` (665/665). Fresh Blind Searcher found 4 already-logged Decisions plus 2 real new bugs (**F27**: headless vs live-attach MCP `export_file({ "format": "csv" })` without `sheet_id`/`tidy` diverged; **F28**: live desktop `--control` `handle_live_ui_screenshot` and `handle_live_ui_inspect` in `apps/curvebook/src/live_control/ui_dispatch.rs` bypassed `inspect_bridge/params.rs`). Fresh Independent Diff Reviewer caught critical Pass 2 regressions before shipping (Desktop Import/Paste Wizard `has_row_titles` + `AppendRows`/`AppendColumns`; `AnalyzeDialog` saved Descriptive defaults on `normality_only`; 6 `EditAnalysisParameters` modals + flat `analysis.updateParams` mode-toggle-off stale-field clears; `param_spellings.rs` kind-less `updateParams` + PascalCase; MCP vs `control_io` viewport bounds; `control_io` conflicting aliases; `graph.setSpec`/`setAxes` Y2 & `pasteLink` `link_spec` siblings; and 15 tautological cases in `same_everywhere_guard_pass2.rs`).
- 16:39 Pass 2 Step 5 gaps & regressions ALL closed, plus 1-line stale baseline ratchet removal in `xtask/file-size-baseline.tsv` (`apps/curvebook/src/live_control/ui_dispatch.rs` shrank from 1,209 → 1,149 LOC <= 1,200). Final full-gate verification passed 100%: `cargo fmt --all -- --check` ok; all 11 `xtask` policy gates ok (`assets`, `brands`, `cleanroom`, `design-tokens`, `ui-commands --check`, `commands --check` [153], `schemas --check` [6], `layers` [45 packages], `secrets`, `licenses`, `telemetry`); `same_everywhere_guard` 12/12 ok (0.27s, 0 tautologies); `cargo clippy --locked` across all 12 touched crates `--all-targets -- -D warnings` ok (0 warnings); 3,847+ tests passing across all 12 touched crates with 0 failures.
- 16:40 Step 6 complete (first handover): removed `/tmp/cb-run-2026-12-29-se-w*` build folders, updated `docs/audit/classes.md`, and noticed PR #742 (Pass 1) had already merged to `main` (`bff73ec3a`).
- 16:58 Created clean Pass 2 branch `bugfix/run-2026-12-29-same-everywhere-pass2` rebased onto latest `origin/main` (`1dccb941a`, incl. PRs #730, #732, and #742), re-verified all policy gates (`fmt`, `layers` 45/45, `commands` 153, `schemas` 6, `ui-commands`, `brands` 0/2855) and rebased test suites (`core_suite` 666/666, `control_io::` 49/49, `import_state::` 32/32, `ui_parity_ux` 14/14, `cross_frontend_parity` 3/3, `schema_runtime_parity` 4/4, `curvebook-ui-state` 97/97, `curvebook --lib live_control::` 14/14), cleaned `/tmp/cb-run-2026-12-29-se-final`, and opened draft PR #744.
- 17:14 Maintainer resolved all 8 decisions via `/grill-me` (D1 `analyze.run` → `EmptyParams`, D2 PCA/PCR seed `42`, D3 Clustering `k_means_k: None`, D4 unify `export_file` & `doc.export` on `300` DPI + `Deflate` + `StrictLimits` [keep `render_preview` 144 DPI], D5 `transform.select` → `Xy`, D6 promote `info.*` single-`InfoSheet` fallback into Engine & remove batch shim, D7 tighten MCP `gui_tools.rs` `ui_switch_tab`/`ui_invoke_menu`, D8a tighten Group I internal contradictions 1–5 while keeping Group II compat tolerances, D8b keep sheet-adaptive Desktop UX in `PINNED_DIVERGENCES`, D8c land on PR #744, upgrade `classes.md` to `guarded`, delete stale remote branch `bugfix/run-2026-12-29-same-everywhere`). Deleted stale remote branch and dispatched 5 parallel workers.
- 17:45 All 8 decisions implemented, verified, and pushed to PR #744; upgraded `same-everywhere` in `docs/audit/classes.md` to `guarded`. Verified: `fmt`, `layers` 45/45, `commands --check` 153, `schemas --check` 6, `ui-commands --check`, `brands` 0/2855, `docs-site --check` 65 pages ok; `curvebook-engine` 171 lib + 666 `core_suite` (incl. `same_everywhere_guard` 12/12 in 0.28s with 0 exceptions & `typed_command_parity` 7/7); `curvebook-cli` 163/163 (default PNG/TIFF 300 DPI + Deflate & omitted-`sheet_id` `info.setConstant` verified across all 4 frontends); `curvebook-mcp` 101 lib + 147 `mcp_suite`; `curvebook-ui-state` 98/98; `curvebook-ui-egui` 647 lib + 820 `ui_shell_suite` + 6 `human_wf_suite` (`wf05`/`wf22`/`wf23`/`wf38`/`wf44`/`wf46`); clippy 0 warnings across all touched crates. Cleaned `/tmp/cb-run-2026-12-29-dec-w*`.

## Findings

### F1: Naming default graph kind `"xy"` produces different series than omitting `kind`
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`exec_graph_create`, `exec_graph_initialize`), `crates/engine/src/cmd/graph_presets.rs` (`default_preset_for_kind`)
- **Smallest case:** Create an `Xy` table `xy-1`, then run `graph.create` with `{ "source_sheet_id": "xy-1" }` vs `{ "source_sheet_id": "xy-1", "kind": "xy" }` (or `graph.initialize` with `"kind": "xy"`). The resulting graph `[series]` spec diverged (`XY_SCATTER_LINE` vs `XY_SCATTER`).
- **State:** fixed (removed `is_group_graph` filter so all table archetypes skip `apply_graph_preset` when naming default `kind`; aligned `default_preset_for_kind(GraphKind::Xy)` to `XY_SCATTER`).

### F2: `analyze.run` silently ignores all parameters including unknown keys
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (`AnalyzeRunParams`, `exec_analyze_run`)
- **Smallest case:** Call `Session::execute("analyze.run", json!({ "__same_everywhere_unknown_option__": true }))` — previously succeeded instead of returning `ErrorCode::BadInput`.
- **State:** fixed (per Decision #1: tightened `AnalyzeRunParams` to `#[serde(deny_unknown_fields)] pub struct AnalyzeRunParams {}`, updated 3 pinning tests in `registry_and_errors.rs`/`command_sweep_props.rs` + `mcp_surface.rs`, and removed F2 expected-failure carve-out from `same_everywhere_guard.rs` so all 153/153 commands refuse unknown keys).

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

### F13: `fit.run` with `deming_model_ii: true` + `deming_error` silently drops `deming_error` and computes wrong slope on Engine/CLI Direct/MCP vs CLI Batch
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit/overrides.rs` (`resolve_fit_shorthand`), `crates/engine/src/cmd/analysis/spec_build.rs` (`is_omitted_optional_field`), `crates/engine/src/cmd/analysis/key_gates.rs`
- **Smallest case:** Execute `fit.run { "kind": "linear", "deming_model_ii": true, "deming_error": { "VarianceRatio": { "lambda": 2.0 } } }` — Engine, CLI Direct, and MCP silently dropped `deming_error` and computed wrong `lambda = 1.0` slope (`1.953371331`), while CLI Batch rewrote `deming_model_ii` → `deming` and computed true `lambda = 2.0` slope (`1.953762608`). Caught automatically by our new 4-frontend parity guard!
- **State:** fixed (`resolve_fit_shorthand` checks both `deming` and `deming_model_ii`; moved mutable-field gates to Layer 2 in `key_gates.rs`; audited all 57 custom-handled patch keys & `skip_serializing_if` fields; guarded in `cross_frontend_parity.rs`, `same_everywhere_guard_pass2.rs`, and `cmd/analysis/tests.rs`).

### F14: Batch manifest normalization rewrites canonical `operation` → `y_transform` on `curve_calculus` / `remove_baseline` and `iterations` on `monte_carlo`
- **Severity:** `P2`
- **Location:** `crates/doc/src/param_spellings.rs` (`canonical_command_param_alias`)
- **Smallest case:** Batch manifest running `transform.run { "kind": "curve_calculus", "operation": "first_derivative" }` failed with `BadInput: unrecognized or inapplicable parameter(s) y_transform`, while Engine, CLI Direct, and MCP succeeded. Caught automatically by our new 4-frontend parity guard!
- **State:** fixed (guarded `TRANSFORM_Y` and `MULTIVARIATE_MAX_ITERS` against colliding canonical kinds across all 36 analysis alias tables; guarded in `param_spellings_tests.rs` and `cross_frontend_parity.rs`).

### F15: CLI Direct (`cmd_commands.rs`) rejects all flattened options on all 11 open-map engine commands + flag-parsing inconsistencies
- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs` (`PropertyLookup`, flag parser)
- **Smallest case:** `curvebook-cli fit.run --sheet-id f1 --source-sheet-id d1 --kind linear --deming true` or `graph.setAxes ...` failed with exit 2 (`unknown flag`), while MCP and batch accepted them; duplicate non-array flags silently overwrote, and `--no-<flag>=false` double-negated.
- **State:** fixed (added open-map flag support when `additionalProperties: true`, added `--params-json <json>`, refused duplicate flags and values on `--no-*` flags, enabled bare `--flag` on `PropKind::Multi` bools; guarded in `cross_frontend_parity.rs` and `cmd_commands.rs` tests).

### F16: Batch `exports[].strict` unreachable dead code, `.tsv` delimiter drop, and duplicate canonical+deprecated alias drop
- **Severity:** `P2`
- **Location:** `crates/format/src/schemas.rs`, `docs/schemas/batch-v1.schema.json`, `crates/format/src/versioned.rs`, `apps/curvebook-cli/src/cmd_run_batch/{manifest,exec}.rs`, `apps/curvebook-cli/src/{cmd_convert,cli_catalog,cmd_bench_perf}.rs`
- **Smallest case:** Batch `exports: [{ "strict": true, ... }]` was always rejected because `strict` was missing from `BATCH_MANIFEST_EXPORT_KEYS`; `inputs: [{ "tsv": "a.tsv" }]` lost tab delimiter on comma-bearing cells; supplying both canonical and deprecated alias keys silently dropped the deprecated value; CLI `--strict` ignored dirty native archives; `cli_catalog.rs` omitted 12 `export`/`convert` flags and mis-listed `.csv`/`.tsv` on `info`.
- **State:** fixed (added `strict` to schema + regenerated `batch-v1.schema.json`, added `is_tsv_hint` tab defaulting, refused duplicate aliases/flags and mismatched `--format` vs extension, honored `--strict` on native archives, synced `cli_catalog.rs`, added `bench --`; guarded in `cross_frontend_parity.rs` and `versioned.rs` tests).

### F17: Nested unknown keys accepted on flat analysis, table, graph, layout, and sheet commands (`A-SYS-1`, `U1`–`U8`, `T1`–`T3`)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/spec_build.rs`, `crates/engine/src/cmd/analysis/regression_fit/overrides.rs`, `crates/engine/src/cmd/helpers.rs`, `crates/engine/src/cmd/graph/{helpers,annotation_patch,axis_series_patch,runners/style_images,runners/mod}.rs`, `crates/engine/src/cmd/sheet/{create_delete,order_extract}.rs`, `crates/engine/src/cmd/table/{simulate,multivariate,import/plate_map}.rs`
- **Smallest case:** Unknown keys inside nested objects (`visible_metrics`, `bootstrap_ci`, `deming_error`, `noise`, `derived_columns[*]`, `graph.applyStyle.style`, `bounds_pt`, `Rgba8`, `start_pt`, `AxisScale::Symlog10`, `multivariate.x_level_order_override`, `x_mode`, `table.simulateDistributions.columns[*].params`, `table.setCategoricalOrder.order_spec`, `table.importPlateMap.template`/`roles[*]`) were silently dropped on flat commands while rejected on strict/full paths.
- **State:** fixed (command-boundary `deserialize_strict` / manual unknown-key validation preserving forward-compatible `crates/doc` archive loading; guarded in `same_everywhere_guard_pass2.rs`).

### F18: Analysis systemic parity bugs (`A-SYS-3`, `A-SYS-4`, `A-SYS-5`, `A-SYS-7`, `A-SYS-8`, `A-SYS-9`, `A-SYS-10`, `kind: "smooth"`, MV `fit.nonlinear`, KM multiplicity)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/{mod,spec_build,compare_groups,key_gates,survival_multivariate,regression_fit/mod,regression_fit/overrides}.rs`
- **Smallest case:** `analysis.updateParams { kind: "math", params: { x_transform: "log10" } }` reproduced CB-2083 (logged Y); `analysis.run { spec, confidence_percent: 90 }` skipped multiplicity threshold sync; `kind: "smooth"` resolved to `FirstDerivative`; 15 contradictory alias / mutually-exclusive pairs silently overwrote one side; `updateParams` switching to `one_sample_*` skipped multi-column `HolmBonferroni` default; `fit.nonlinear` on `MultipleVariables` ignored numeric MV X values.
- **State:** fixed (all resolved in `cmd/analysis/` and `key_gates.rs`; guarded in `same_everywhere_guard_pass2.rs` and `cmd/analysis/tests.rs`).

### F19: Per-`AnalysisKind` mode/method/table-kind silent-ignores across 20 variants + 7 `column_roles.rs` CB-2111 siblings
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/{key_gates,column_roles,compare_groups,descriptive,survival_multivariate,regression_fit/overrides}.rs`
- **Smallest case:** Conditional options silently ignored across 20 `AnalysisKind` variants (`TwoGroupComparison`, `DescriptiveStats`, `BlandAltman`, `MultipleRowTTests`, `OneWayAnova`, `FactorialAnova`, `NestedComparison`, `Contingency`, `KaplanMeier`, `GLM`, `LinearRegression`, `NonlinearRegression`, `PowerAnalysis`, `FitSplineLowess`, `RowStatistics`, `MonteCarloSimulation`, `Ancova`, `CompetingRisks`, `CMH`, `Transform`/`CurveCalculus`), and excess/conflicting `selected_data_sets` silently dropped on 7 role-column analyses.
- **State:** fixed (centralized in `key_gates.rs` and `column_roles.rs` respecting all pinned tests; guarded in `same_everywhere_guard_pass2.rs`).

### F20: Cross-surface export-service, SVG precision, and contradictory `has_header`/`header_rows` bugs
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/{pdf,tabular,ooxml}.rs`, `crates/engine/src/cmd/export.rs`, `crates/svg/src/writer/mod.rs`, `crates/format-xlsx/src/xlsx/mod.rs`, `crates/engine/src/cmd/table/import/{csv,interchange}.rs`, `crates/mcp/src/formats/{open,export}.rs`
- **Smallest case:** PDF `all_graphs: true` + `sheet_id` ignored `all_graphs`; CSV/TSV `tidy: true` on `DataSheet` was silently ignored; `svg_precision` `7`/`8` was validated as `1..=8` everywhere then clamped to `6` in `curvebook-svg`; `export.svg` `outline_text: true` + `embed_fonts: true` silently skipped font embedding; `export.docx`/`pptx` ignored `methods_scope`/`vector_format`/`dpi`/`outline_text` in inapplicable modes; `(has_header: false, header_rows: 2)` resolved with opposite precedence on CSV (`2`) vs XLSX (`0`).
- **State:** fixed (refused inapplicable combinations uniformly across all 4 surfaces, synchronized omitted `tidy` default for `DataSheet` vs `ResultSheet`, raised `MAX_PRECISION` to `8`; guarded in `same_everywhere_guard_pass2.rs`, `cross_frontend_parity.rs`, and `schema_runtime_parity.rs`).

### F21: Engine `table.*` command silent-ignores and CB-2057 parity bugs (`T4`–`T21`)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/*`, `crates/engine/src/cmd/helpers.rs`
- **Smallest case:** `table.importXlsx` `list_sheets`/`list_targets` ignored 20+ import options; `table.randomizeGroups` omitting `scheme` with `block_sizes` inferred `permuted_block` while explicit default `scheme: "complete_balanced"` silently ignored `block_sizes`; `table.importCsv`, `pasteLink`, `relinkSource`, `importTidyLong`, `setSubcolumnMode`, `simulateXy`, `randomSampleRows`, `sortRows`, `clearCells`, `excludeCells*`, `setDisplayDecimals`, `setVariableRole`, `setXCells`, `setCell*`/`paste*`, and `set*Titles` silently ignored mode-inapplicable or conflicting fields.
- **State:** fixed (hardened across `cmd/table/` and synchronized UI callers; guarded in `same_everywhere_guard_pass2.rs`).

### F22: Engine `graph.*`, `layout.*`, `sheet.*`, `project.*`, and `edit.*` silent-ignores and CB-2057 siblings (`G1`–`G13`, `L1`–`L5`, `S1`–`S7`, `P1`–`P2`, `E1`)
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/{graph/*,layout/*,sheet/*,project/*,edit.rs}`
- **Smallest case:** `graph.create` cumulative histogram explicit default `kind: "histogram"` overwrote `XyCurve` → `Bars`, and `one_per_data_set: true` on `FrequencyDistribution` created `Column` instead of `Histogram`; `sheet.delete` omitting `cascade` matched neither `cascade: true` nor `cascade: false`; `graph.initialize` swallowed invalid `kind` when `option_id` set; inapplicable options ignored across `graph.{setSpec,setAxes,setSeries,setRegressionOverlay,addComparisonBrackets,setCompactLetterDisplay,addAnnotation,formatSelectedPoints,unlinkAxes,updateFigureStyle}`, `layout.{addPanel,alignOrigins,equalizeScaling,distribute,create}`, `sheet.{createData,duplicate,clonePipeline,applyPipeline,reorder,clearOrigin}`, `project.{save,open,merge,*Checkpoint}`, and `edit.pasteResultTable`.
- **State:** fixed (honoring all pinned tests + synchronized `ui-state`, `ui-egui`, `ui-nav` callers; guarded in `same_everywhere_guard_pass2.rs`).

### F23: MCP `inspect_project`, `list_commands`, `list_toolsets`, `enable_toolset`, `gui_tools`, `resources`, and `catalog.rs` parity & silent-ignore bugs
- **Severity:** `P2`
- **Location:** `crates/mcp/src/{tools/inspect,live_inspect,tools/catalog,toolsets,gui_tools,resources,formats/export}.rs`
- **Smallest case:** Live-attach `inspect_project` ignored `max_scalars` in `variables.result_scalars`; `list_commands` `detail: "full"` + `include_schemas: false` still emitted UI `params_doc` and accepted contradictory `ui_only: true` + `include_ui: false`; `ui_pointer_gesture` accepted `delta_y` on `click` and `to_x` on `hover`; `graph://?format=svg&dpi=300` ignored `dpi`; `sheet://?detail=summary` ignored `detail` on non-result sheets; `export_file` accepted explicit `false` on inapplicable `grayscale`/`svg_outline_text`/`pdf_outline_text`/`all_graphs` and `catalog.rs` misdocumented `pretty` and `svg_precision` default.
- **State:** fixed (all resolved and guarded by `crates/mcp/tests/mcp_suite/schema_runtime_parity.rs`).

### F24: Standalone Transform modals diverge from Engine / Analyze dialog defaults and `Extract & Rearrange` drops `row_title_column`
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/{mod,state,simulate,random_sample}.rs`
- **Smallest case:** Standalone `TransformValues` opened with `(None, None)` instead of `y_transform: Log10`, `Simulate` defaulted to `"hill_4pl"` instead of `"log_agonist_vs_response_4pl"`, `RandomSample` defaulted to `"5"` instead of `"10"`, `Extract & Rearrange` hardcoded `row_title_column: None`, and `RemoveBaseline` emitted both `baseline_kind` and `baseline_columns`.
- **State:** fixed (guarded by exhaustive 9-variant `TransformModalKind` parity test in `ui_parity_ux.rs`).

### F25: `control_io` (13 protocol methods + 123 `UI_COMMANDS`) and `inspect_bridge` (7 GUI actions) lack unknown-key checks, drop 7 advertised `params_doc` sets, and have routing/option bugs
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/*`, `crates/ui-egui/src/egui_shell/inspect_bridge/{mod,params,input}.rs`
- **Smallest case:** Passing unknown keys to any control method, GUI action, or `UI_COMMANDS` entry succeeded silently; 7 `UI_COMMANDS` handlers (`ui.powerWizard.open`, `ui.layout.equalizeScaling.open`, `ui.table.{randomizeGroups,randomSampleRows,simulateDistributions}`, `ui.graph.{insertModelEquation,create.open}`) ignored advertised `params_doc` keys; `ui.formatPoints.open` ignored `graph_id`/`graph_sheet_id`; `ui.export.figure.open` rejected `"jpg"`/`"jpeg"`; `layout.applyCanvasPreset` host routing defaulted to `"SingleColumn88mm"` vs `"DoubleColumn180mm"`.
- **State:** fixed (added shared `reject_unknown_keys`, wired all 7 prefill handlers in `dialog_params.rs`, extracted `inspect_bridge/params.rs`, aligned host routing; guarded across all 13 methods + 7 actions + 123 `UI_COMMANDS` in `crates/ui-egui/src/control_io/parity_guard_tests.rs`).

### F26: `AnalyzeDialogState::build_analysis_kind` overwrites `desc.visible_metrics` when `normality_only == true` + `ui-state` default drifts (`fit.nonlinear` on MV, `random_sample` seed, `SimulateDistributions` seed)
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/{analysis_catalog,analyze_dialog/build_intent,data_generation,edit_params/mutations}.rs`
- **Smallest case:** Opening `Analyze...` → `Normality & Lognormality Tests` overwrote `desc.visible_metrics` (and leaked saved `custom_upper_percentile`/`significant_digits` defaults) across all 8 archetypes (caught automatically by our new 43-entry `analysis_catalog_parity_tests.rs` guard!); `SimulateDistributionsDialogState::default()` used `seed: 42` vs Engine `1`; `fit.nonlinear` on MV and `transform.random_sample` seed diverged from Engine.
- **State:** fixed (all resolved and guarded by 43-entry × 17-fixture `analysis_catalog_parity_tests.rs` with strict bidirectional `PINNED_DIVERGENCES` allowlist, plus real-engine `Session::execute` tests for Normality with saved Descriptive defaults and `FactorialAnova` multiplicity switches).

### F27: Headless MCP vs live-attach MCP `export_file({ "format": "csv" })` / `tsv` diverges on projects with both `DataSheet` and active `ResultSheet`
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/export.rs`, `crates/ui-egui/src/control_io/export_clipboard.rs`
- **Smallest case:** On a project with `DataSheet` `d1` and active `ResultSheet` `r1`, calling `export_file({ "format": "csv" })` (omitting `sheet_id` and `tidy`) exported `r1` in wide format in headless MCP vs tidy long format in live-attach MCP. Caught by the Pass 2 Blind Searcher and Independent Reviewer.
- **State:** fixed (both headless MCP and live-attach `doc.export` now resolve the tabular target via shared `curvebook_engine::services::resolve_csv_export_target(..., true)` matching `into_artifact_request(doc, true)`; guarded in `mcp_suite/schema_runtime_parity.rs` and `control_io/parity_guard_tests.rs`).

### F28: Live desktop `--control` (`apps/curvebook`) `ui.screenshot` and `ui.inspect` bypass `inspect_bridge/params.rs` validation and drop flat viewport overrides
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/live_control/ui_dispatch.rs` (`handle_live_ui_screenshot`, `handle_live_ui_inspect`), `crates/ui-egui/src/control_bridge.rs`
- **Smallest case:** Sending `{ "method": "ui.screenshot", "params": { "bogus": true } }`, `{ "region": "canvas", "target": "dialog" }`, `{ "dpi": 144, "scale_factor": 2.0 }`, or `{ "scale_factor": 100.0 }` to live desktop `--control` succeeded silently (or clamped), while offscreen `inspect_bridge` refused all four; sending flat viewport keys (`width`/`height`/`scale_factor`) to live `ui.inspect` was silently overwritten by window metrics. Caught by the Pass 2 Blind Searcher and Independent Reviewer.
- **State:** fixed (exported `parse_screenshot_params_with_defaults` and `has_explicit_viewport_override` via `control_bridge`, removed 70 LOC of duplicate parsing in `ui_dispatch.rs` [shrinking it below 1,200 LOC and removing its stale `xtask/file-size-baseline.tsv` entry], aligned viewport bounds to `[160, 16384] x [120, 16384]`, `scale_factor [0.5, 8.0]`; guarded in `apps/curvebook/src/live_control/tests.rs`).

## Final report

```text
IMPROVEMENT RUN 2026-12-29 · class same-everywhere (Pass 1 + thorough Pass 2 + Maintainer Decisions)
Started / deadline / ended: 12:52 CET / 19:52 CET / 17:45 CET
Result: Built and proved a 3/3 engine guard plus 3 new cross-frontend/MCP/UI-catalog/control_io guards, fixed all 28 verified parity and silent-ignore bugs (including a P1 Deming regression wrong-slope bug and all 8 approved maintainer decisions), upgraded `same-everywhere` to `guarded` in `docs/audit/classes.md`, and verified all policy gates, `docs-site --check`, 12-crate clippy, and test suites green.
Guard: 4 automated guard suites — (1) `crates/engine/tests/core_suite/same_everywhere_guard.rs` + `same_everywhere_guard_pass2.rs` (12 tests, 2,521 LOC across 2 files, 0.28s; all 153/153 commands with 0 exceptions + ~300+ swept/positive-controlled cases); (2) `apps/curvebook-cli/tests/cli_suite/cross_frontend_parity.rs` (3 tests, 817 LOC; 10-step Engine vs CLI Direct vs Batch vs MCP parity incl. omitted-`sheet_id` `info.setConstant` and default 300 DPI / Deflate PNG & TIFF exports + `cli_catalog`/`batch-v1.schema.json`); (3) `crates/mcp/tests/mcp_suite/schema_runtime_parity.rs` (669 LOC; all core + 7 GUI MCP tools, resources, headless-vs-live parity, 300 DPI / Deflate / StrictLimits defaults); (4) `crates/ui-state/src/dialogs_canvas/analysis_catalog_parity_tests.rs` (677 LOC; 43 catalog entries × 17 fixtures across 8 archetypes, only approved sheet-adaptive GUI defaults in `PINNED_DIVERGENCES`) + `crates/ui-egui/src/control_io/parity_guard_tests.rs` (456 LOC; 13 methods + 7 GUI actions + all `UI_COMMANDS`) + `ui_parity_ux.rs` + `apps/curvebook/src/live_control/tests.rs`.
Proof on old code: 3 of 3 known bugs caught with zero adaptations · missed: none (`cda244eab` CB-2057: 2 passed / 4 failed; `350d33f6c` CB-2083: 2 passed / 4 failed; `c77d6cf1f` CB-2111: 3 passed / 3 failed)
Found today: 28 (1 P1, 26 P2, 1 P3) · fixed 28 (F1–F28) · left 0
Blind search: Pass 1 Blind Searcher found 3 logged decisions + 2 new guard gaps (F8, F9 — both fixed and added to guard). Pass 2 Blind Searcher (on rebased Pass 2 branch) found 4 logged decisions (now resolved via `/grill-me`) + 2 real new bugs (F27 headless vs live-attach MCP CSV/TSV omitted-`tidy` divergence; F28 live desktop `--control` `ui.screenshot`/`ui.inspect` bypassing `inspect_bridge/params.rs`), both fixed and guarded.
Checks: Rebased onto `origin/main` `1dccb941a`: `cargo fmt --all -- --check` ok; `cargo xtask layers` ok (45/45 packages); `cargo xtask commands --check` ok (153 commands); `cargo xtask schemas --check` ok (6 schemas); `cargo xtask ui-commands --check` ok; `cargo xtask brands` ok (0/2855); `cargo xtask docs-site --check` ok (65 pages, 100% registry coverage); `cargo xtask assets`/`cleanroom`/`design-tokens`/`secrets`/`licenses`/`telemetry` + `i18n` ok; `cargo clippy --locked` across all 12 touched crates `--all-targets -- -D warnings` ok (0 warnings); tests ok: `curvebook-engine` 171 lib + 666 `core_suite` (incl. `same_everywhere_guard` 12/12 in 0.28s & `typed_command_parity` 7/7), `curvebook-cli` 163/163, `curvebook-mcp` 101 lib + 147 `mcp_suite`, `curvebook-ui-state` 98/98, `curvebook-ui-egui` 647 lib + 820 `ui_shell_suite` + 6 `human_wf_suite` (`wf05`/`wf22`/`wf23`/`wf38`/`wf44`/`wf46`), `curvebook` 180 lib (plus `curvebook-stats` 323, `curvebook-doc` 245, `curvebook-format` 270, `curvebook-format-xlsx` 57, `curvebook-svg` 59, `curvebook-ui-nav` 13). Not run locally: `actionlint`/`shellcheck`/`cargo-deny` (not installed in local `PATH`; covered by hosted CI).
Pull request: https://github.com/HauserGroup/curvebook/pull/742 (Pass 1, merged at `bff73ec3a`) and https://github.com/HauserGroup/curvebook/pull/744 (Pass 2 + all 8 maintainer decisions, draft on `bugfix/run-2026-12-29-same-everywhere-pass2`; stale remote branch `bugfix/run-2026-12-29-same-everywhere` deleted)
Decisions for you: none (all 8 resolved via `/grill-me` and implemented on PR #744; Group II legacy compat tolerances and Desktop sheet-adaptive UX explicitly preserved as approved)
Not done: nothing
Next class: honest-methods
```
