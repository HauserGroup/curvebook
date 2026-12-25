# CurveBook Audit Ledger

Append-only ledger for verified code-audit findings. Once findings are remediated, distill recurring classes into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md) and reset this ledger.

## Rules

- **Audit Passes:**
  1. **Pass 1:** Bugs and unintended behaviour
  2. **Pass 2:** Hardening and robustness
  3. **Pass 3:** Performance
  4. **Pass 4:** Simplification and maintainability
- **Severity Scale:**
  - `P0` — Crash, data loss, corruption, or security bypass
  - `P1` — Wrong scientific/statistical result, major functional bug, or severe robustness gap
  - `P2` — Moderate bug, edge-case gap, or meaningful performance/maintainability issue
  - `P3` — Minor issue or low-risk cleanup
- **Finding IDs:** Sequential starting at `CB-1408` (`CB-001`–`CB-1407` were remediated; recurring classes distilled into [docs/pitfalls.md](../pitfalls.md) and [docs/pitfalls-engineering.md](../pitfalls-engineering.md)). Zero gaps or duplicates (`CB-1416`–`CB-1428` belong to the unmerged branch `audit/v0.3.0-pass1-wave`).

### Entry Template

```markdown
### CB-NNN — Short description
- **Severity:** `P1` | `P2` | `P3`
- **Location:** `path/to/file.rs:line` (`symbol`)
- **Evidence:** What the code does and why it is wrong.
- **Trigger / Impact:** Concrete scenario and user/system impact.
- **Suggested Fix:** Minimal, targeted remediation.
```

---

## Findings

### Audit wave `70a9bb6d..770073d4` (Passes 1–4)

_Line numbers in this wave refer to `770073d4`. Scope: every non-moved line added or changed in `70a9bb6d..770073d4` (chiefly the #588 remediation commit `b1afc5be`, plus `594f3acd`, `770073d4`, and the `harfrust`/`vello_cpu` bumps), including a check of each wave-1 finding (`CB-1335`–`CB-1377`) that #588 marks as remediated; an incomplete fix is recorded as a new finding. Findings are appended here as each area is verified._

_Progress: this wave was interrupted on 2026-12-20 and resumed on 2026-12-23. Findings below were re-checked at `ba7c061d` and use its line numbers._

#### Remediation check of `CB-1335`–`CB-1377`

- Fixed (`CB-1337`, `CB-1341` UI part, `CB-1346`–`CB-1348`, `CB-1359`–`CB-1362`, `CB-1364`, `CB-1367`–`CB-1369`, `CB-1372`, `CB-1374`, `CB-1376`, `CB-1377`): established by one reviewer reading the code at `770073d4`, without a second check.
- Fixed (`CB-1335`, `CB-1336`, `CB-1338`–`CB-1340`, `CB-1343`, `CB-1344`, `CB-1349`–`CB-1358`, `CB-1365`, `CB-1371`, `CB-1373`): checked at `ba7c061d` by reading the cited code. For `CB-1371`, all 74 workflow path filters were also matched against the tracked files, and none is dead. Tests were read, not run.
- Incomplete: `CB-1342` (see `CB-1505`), `CB-1363` (see `CB-1502`), `CB-1366` (see `CB-1507`), `CB-1370` (see `CB-1506`) and `CB-1375` (see `CB-1503`). `CB-1345` is fixed except that `column_source_is_categorical_reflects_source_flag_for_grid_and_single_col` (`crates/stats/src/pvalue_stack.rs:741`) still tests only that a stored field is returned.

### CB-1502 — Incomplete fix of CB-1363: the retired `file.saveAs` and `file.openUnpackedDir` spellings remain in seven hard-coded lists
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/menus/mod.rs:36,42,114,117`; `crates/ui-egui/src/control_io/host_routing/command_routes.rs:199,203`; `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:579`; `crates/ui-state/src/dialogs_canvas/notices.rs:52`; `apps/curvebook/src/desktop_host/file_ops.rs:662,667`; `apps/curvebook/src/desktop_host/runtime.rs:399,403`
- **Evidence:** The fix made `file.save_as` and `file.open_unpacked_dir` the only registered IDs, but kept both spellings in every match list. No production code emits the camelCase forms, and `UI_COMMANDS` does not contain them. The requested single mapping was not added.
- **Trigger / Impact:** Dead branches, and each new list must still repeat two spellings by hand; a list that names only one silently breaks an entry point, which is the drift the original finding described.
- **Suggested Fix:** Delete the camelCase spellings, or normalise them once where external command IDs enter and match only the registered ID afterwards.

### CB-1503 — Incomplete fix of CB-1375: contingency CI indicators stay English, and the Analyze picker's disabled reason is a button label
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/contingency.rs:119-120,149`; `crates/ui-egui/src/egui_shell/stats_modals/analyze_picker.rs:157`
- **Evidence:** The section title, its tooltip and the chip tooltip `"Read-only indicator: computed automatically for 2×2 tables."` are still English literals. The picker's "Search box is empty" reason was replaced by `tr(locale, "nav.search_clear")`, whose text is "Clear search": the action's own name, not why it is unavailable.
- **Trigger / Impact:** Non-English users see English text in the contingency dialog, and in every locale the disabled Clear button explains itself with its own label.
- **Suggested Fix:** Add catalogue keys for the contingency strings and for an "empty search" reason, and look them up with `tr`.

### CB-1504 — `cargo xtask citations` never scans `crates/monte-carlo`
- **Severity:** `P3`
- **Location:** `xtask/src/citations/mod.rs:17-33` (`NUMERICAL_SRC_DIRS`), `:34-53` (`ORACLE_CRATE_DIRS`)
- **Evidence:** `AGENTS.md` lists `monte-carlo` among the `D1` crates, but neither list names it, although every other numerical crate is present. Only the crate root carries references; `resample.rs` (bootstrap and multinomial kernels) and `report.rs` (summary statistics) have none of their own.
- **Trigger / Impact:** A Monte Carlo routine added without a citation, or a test with an unexplained numeric literal, passes the gate that is meant to enforce `D1`.
- **Suggested Fix:** Add `crates/monte-carlo/src` and `crates/monte-carlo` to the two lists, and add the citations or allowlist reasons the gate then asks for.

### CB-1505 — Incomplete fix of CB-1342: `run_anova_analysis` is still a dispatcher that only tests call
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/lib.rs:159` (`run_anova_analysis`); `crates/stats/src/lib.rs:167-205` (`run_analysis_cancellable`)
- **Evidence:** The categorical, power, regression, multivariate and survival arms now delegate to their crates. The ANOVA family does not: production calls `run_one_way_anova`, `run_factorial_anova`, `run_nested_analysis` and `run_ancova_analysis` itself, and every caller of `run_anova_analysis` is in `crates/stats-anova/tests/`.
- **Trigger / Impact:** The ANOVA oracle suites exercise a copy of the summary-mode check and finalize step, so a fault in the shipped arms is not caught there.
- **Suggested Fix:** Delegate the four ANOVA kinds to `run_anova_analysis`, as the other families do.

### CB-1506 — Incomplete fix of CB-1370: the build-slot documentation still describes locations the code no longer uses
- **Severity:** `P3`
- **Location:** `docs/pitfalls-engineering.md:26`; `docs/ci.md:243`; `AGENTS.md:94`; `xtask/src/slot_lock.rs:175-193` (`resolve_unix_slot_root_with_env`)
- **Evidence:** The code now puts slots under `$XDG_CACHE_HOME/curvebook-slots` or `/tmp/cb-slots-<uid>`, and never under `$XDG_RUNTIME_DIR`. The pitfalls guide still names `$XDG_RUNTIME_DIR/curvebook-slots`, and the other two pages tell agents to use the shared, fixed paths `/tmp/cb-slot-1` to `/tmp/cb-slot-3`.
- **Trigger / Impact:** Someone following the documentation sets `CARGO_TARGET_DIR` by hand to a path outside the per-user lock, so two sessions can overwrite each other's build output.
- **Suggested Fix:** Describe the per-user root on all three pages, and recommend letting `cargo xtask ci quick` pick the slot.

### CB-1507 — Incomplete fix of CB-1366: the analysis dialogs keep a one-step copy of the source-table resolver
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/helpers.rs:570` (`resolve_source_data_sheet`); `crates/doc/src/project.rs:743` (`resolve_source_data_sheet_slices`)
- **Evidence:** The engine and methods report now share the `curvebook-doc` resolver, which walks upstream through result sheets and stops at a failed one. The dialog helper looks only at the named sheet and its own `analyzable_data`: it does not walk further, and does not check for a failed result.
- **Trigger / Impact:** For an analysis whose source is a result sheet without its own output table, the dialog finds no source table although the engine does; for a failed source that still holds an output table, the dialog offers columns the engine refuses.
- **Suggested Fix:** Replace the helper with `ProjectDocument::resolve_source_data_sheet`.

#### Area: tooling, CI, packaging and scripts (`b1afc5be`)

### CB-1508 — The workflow secret gate misses `toJSON(secrets)` and workflow-level `env:`
- **Severity:** `P2`
- **Location:** `xtask/src/workflow_security.rs:110-202` (`extract_secret_refs_from_expr`), `:204` (`record_expr_secret_refs`), `:217` (`collect_job_secret_refs`)
- **Evidence:** The rewrite claims to catch every form of secret reference, but it records one only when `secrets` is followed by `.` or `[`, and returns early for any line outside a job. Both gaps were reproduced at `ba7c061d` with a temporary workflow file: `T: ${{ secrets.DEPLOY }}` in a step is rejected, while `T: ${{ toJSON(secrets) }}` in the same step, and `secrets.DEPLOY` in the top-level `env:` block, both give "0 violations". No current workflow uses either form.
- **Trigger / Impact:** A pull request that exposes every repository secret to a job, or one secret to all jobs, passes the gate that requires a protected environment.
- **Suggested Fix:** Treat a bare `secrets` identifier as `<dynamic>`, and apply references in the top-level `env:` to every job; add both cases to the existing test table.

### CB-1509 — `clean-worktrees.sh --prune-slots` never finds the build slots that `xtask` creates
- **Severity:** `P3`
- **Location:** `scripts/clean-worktrees.sh:197-199`; `xtask/src/slot_lock.rs:175-193`
- **Evidence:** The script looks only at `/tmp/cb-slot-*`. Since the per-user slot root was introduced, `cargo xtask ci quick` builds in `/tmp/cb-slots-<uid>/cb-slot-<k>` or `$XDG_CACHE_HOME/curvebook-slots/cb-slot-<k>`, and the pattern matches neither.
- **Trigger / Impact:** The option added to reclaim multi-gigabyte build directories reports "(none)" while they keep growing.
- **Suggested Fix:** Also list the per-user roots, and hold the matching `cb-slot-<k>.lock` while deleting a slot.

#### Coverage: tooling, CI, packaging and scripts

- Read in full, all four passes: every change in this range to `xtask/src/`, `scripts/`, `packaging/`, `.githooks/`, `.github/`, `site/search-worker/`, `tools/interop-corpus/`, `deny.toml` and the root `Cargo.toml`; test code in `xtask/tests/` was read for what it asserts. Signing and installer steps were read, not run.
- Checked and not a defect: the pre-commit hook shares one `target/` between worktrees although `workspace_root()` is fixed at compile time. Cargo rebuilds `xtask` when the worktree changes, so the scan covers the committing tree.

#### Area: charts, rendering, text and canvas tools (`b1afc5be`)

### CB-1538 — Pasting dot-decimal data under a decimal-comma locale multiplies some values by 1000 and turns the rest into text, without a warning
- **Severity:** P2
- **Location:** `crates/transform/src/import.rs` (`parse_delimited_text_and_raw_with_blanks`, `thousands` selection); same rule in `crates/tools/src/grid/clipboard.rs` (`parse_tsv_clipboard_with_modes`, added in this range) and `crates/i18n/src/lib.rs` (`effective_thousands_separator`)
- **Evidence:** When the decimal separator is `,`, `.` is always taken as the thousands separator, even if `infer_number_separators` has just reported `.` as the decimal separator of the same block. A temporary probe ran `table.paste` with `decimal_separator: ","` on `1.234`, `0.567`, `12.34`, `2.5`, `1.250`. It stored `1234`, text, text, text, `1250`, with an empty `warnings` list. The import rule predates this range (`1130e972`); this range copied it into the clipboard helper. `cb125_comma_decimal_paste_and_set_cell_parity` fixes the reading of a lone `1.234`, but no test covers a block that contradicts it.
- **Trigger / Impact:** A user with a decimal-comma locale pastes instrument output written with decimal points. Values with exactly three decimals are stored 1000 times too large, next to cells that became text.
- **Suggested Fix:** Keep the locale rule for ambiguous blocks. When other tokens in the block can only be dot decimals (`0.567`, `12.34`), read the block as dot decimal or stop and ask, and return a warning either way. Use one helper for all three places.

### CB-1539 — Page layouts drop inlay bounds, so the overlap check never reports a legend, equation or result table covering data in a panel
- **Severity:** P3
- **Location:** `crates/chart/src/multivariate_layout/layout_sheet.rs` (panel placement, both the moved and the borrowed sub-scene branch); `crates/chart-core/src/scene_preflight.rs` (`detect_inlay_overlaps`)
- **Evidence:** This range added `ChartScene::inlay_bounds` and `inlay_primitive_spans`, and `detect_inlay_overlaps` returns early when `inlay_bounds` is empty. Panel placement copies primitives, raster layers, plotted points, warnings and bracket labels into the page scene, but neither inlay field. `layout.applyCanvasPreset` and the export checks run `preflight_check_scene` on that page scene.
- **Trigger / Impact:** A graph that reports `inlay_overlap` on its own sheet reports nothing once it is placed on a page, which is usually the version that is published.
- **Suggested Fix:** Transform and append each panel's inlay bounds, offset its primitive spans, and compare inlays against the plot area of their own panel. Add a layout test that expects `inlay_overlap`.

### CB-1540 — Categorical summary bars below the axis minimum are drawn as a thin bar on the axis
- **Severity:** P3
- **Location:** `crates/chart/src/multivariate_layout/categorical_summary.rs` (`draw_categorical_summary_slot`, `BarWithReplicates`)
- **Evidence:** When zero is outside the axis, the bar base is `domain_min`. For a centre below `domain_min`, `map_interval(domain_min, center)` still returns a zero-length span, because the interval touches the segment edge, and the height is then raised to 0.5 pt. Before this range, `map_value(center)` returned `None` and no bar was drawn.
- **Trigger / Impact:** With a manual axis minimum above a group mean (linear or log), that group shows a sliver that looks like a value at the axis minimum. No warning is raised.
- **Suggested Fix:** Skip the bar when the centre is below the base on that axis, and add an off-axis warning. Test with a manual minimum above one group mean.

### CB-1541 — The categorical connecting line still bridges a group whose centre is off the axis
- **Severity:** P3
- **Location:** `crates/chart/src/multivariate_layout/categorical_summary.rs` (`compile_categorical_summary`, `emit_categorical_connecting_line`)
- **Evidence:** A centre that does not map (inside an axis break or outside the limits) is left out of `line_centers`. The line builder splits only where the segment index changes, so two mapped neighbours on the same segment are joined across the missing group. `emit_before_after_trajectory` in `crates/chart-core/src/column_grouped/items.rs`, changed for the same reason, ends the run at an unmapped point.
- **Trigger / Impact:** Groups with means 5, 50 and 6 on an axis broken from 10 to 90 are drawn with a straight line from the first to the third, hiding that the second is missing.
- **Suggested Fix:** Push a gap marker for unmapped centres and end the run there, as the sibling does.

### CB-1542 — Survival step lookup scans the whole number-at-risk schedule for every curve point
- **Severity:** P3
- **Location:** `crates/chart-core/src/survival_cat/survival.rs` (`build_km_from_result_sheet`, `lookup_step_greenwood_se`)
- **Evidence:** Each curve point runs a linear `find` over `nar_se` (or `computed_steps`). Both lists hold one entry per event time and are already in time order, so the work grows with the square of the number of event times. The result-sheet scan is new in this range.
- **Trigger / Impact:** Cohorts with thousands of distinct times repeat this on every scene compile. Found by reading; not timed.
- **Suggested Fix:** Walk both ordered lists together, or use `partition_point`.

### CB-1543 — Duplicate group-closing code in the SVG writer, and clipboard parsers that only tests call
- **Severity:** P3
- **Location:** `crates/svg/src/writer/mod.rs` (`render_svg_core`, `PopClip` and `PopGroup`); `crates/tools/src/grid/clipboard.rs` (`parse_tsv_clipboard`, `parse_tsv_clipboard_with_modes`, `parse_tsv_clipboard_for_sheet`)
- **Evidence:** The two SVG arms are the same close-and-reopen block of about 35 lines and differ only in the frame variant searched for. The three clipboard parsers have no caller outside `crates/tools`' own tests; grid paste goes through `table.paste` and `crates/transform/src/import.rs`. This range changed and tested the unused copy.
- **Trigger / Impact:** Fixes can land in one copy only, and tests of the unused parser say nothing about real paste behaviour.
- **Suggested Fix:** Move the SVG block into one method that takes the frame kind. Delete the unused parsers and move their useful cases to `table.paste` tests.

#### Coverage: charts, rendering, text and canvas tools
- Read for all four passes: the `b1afc5be` changes in `chart-core`, `chart`, `render`, `svg`, `pdf`, `text`, `tools` and `palette`, mostly as diffs, with the current code opened for each finding.
- No defect found in: axis-segment splitting for bars, boxes, violins and confidence bands; forest plot intervals and pooled diamonds; Greenwood standard errors rebuilt from the number-at-risk table; tail shading; EMF text spacing and blending; raster image bounds guards; PDF image reuse; SVG primitive budget; snapping guides; curve hit-testing under clips.
- CB-1538 was reproduced with a temporary probe test, since removed. The others were confirmed by reading.

#### Area: statistics crates (`b1afc5be`)

### CB-1544 — Multiple linear regression on a constant response can report R² = 1 and P = 0
- **Severity:** P1
- **Location:** `crates/stats-regression/src/regression/linear.rs` (`compute_linear_fit_summary`, `need_scaled_ss`)
- **Evidence:** The scaled branch meant for underflow is entered when `max_w_dev > 0.0 && !ss_total.is_normal()`. Zero is not a normal number, so an exact zero total sum of squares also enters it. When the rounded mean of a constant response differs from it by one unit in the last place, every deviation is that same rounding error. The scaled branch divides by it and treats it as real variation. A temporary probe ran `multiple_linear_regression` with an intercept and X = 1..n on 11 constant values and n = 3 to 12: 17 of 110 designs returned R² = 1 with F from 1e89 to infinity and P at or near 0. Examples: Y = 0.1 with n = 3, 6 and 12; Y = 7.4 with n = 3; Y = 98.6 with n = 6.
- **Trigger / Impact:** A response that never varies is reported as perfectly and very significantly explained by the predictors. The correct result is R² = 0, F = 0, P = 1, or not defined.
- **Suggested Fix:** Enter the scaled branch only for real underflow or overflow: a non-zero largest deviation whose square is not normal. Treat the total as zero when the largest deviation is within a few rounding units of the largest weighted response. Test constant responses, including 0.1 × 3, 0.7 × 6 and 7.4 × 12.

### CB-1545 — The Cox score-statistic failure test never runs the Cox fit
- **Severity:** P3
- **Location:** `crates/stats-survival/src/survival/cox_tests.rs` (`solve_quad_form_failure_propagates_nan_score_stat`); `crates/stats-survival/src/survival/cox.rs` (`score_chi2`, `score_p`)
- **Evidence:** The test calls `solve_quad_form`, applies its own `unwrap_or(f64::NAN)` and asserts that the result is NaN. The fallback in `cox.rs` and the `score_p` guard are never executed.
- **Trigger / Impact:** Putting back the old zero fallback in `cox.rs`, which reported chi-square 0 and P = 1, would still pass this test.
- **Suggested Fix:** Move the score statistic and its P value into a helper that `cox.rs` calls, and test that helper with a failing solve.

### CB-1546 — The P-value clause formatter is copied across the statistics crates
- **Severity:** P3
- **Location:** `format_checklist_p_clause` in `crates/stats-anova/src/lib.rs`, `crates/stats-regression/src/lib.rs` and `crates/stats-survival/src/lib.rs`; inline versions in `crates/stats` and `crates/stats-categorical`
- **Evidence:** The three functions have the same body. `crates/stats` and `crates/stats-categorical` repeat the rule inline, and some of those copies check only for `<`, not `>`. `format_diag_p_eq` in `crates/chart` is another copy.
- **Trigger / Impact:** No wrong output found. A change to how bounds are written has to be repeated in every copy.
- **Suggested Fix:** Put one clause helper beside `format_checklist_p_value` in `crates/math/src/format.rs` and use it everywhere.

### CB-1547 — Two unused ANOVA effect-size fields are kept alive by a discard statement
- **Severity:** P3
- **Location:** `crates/stats-anova/src/effect_sizes.rs` (`NormalizedAnovaSs`)
- **Evidence:** `let _ = (norm.ss_error, norm.ss_total);` is the only read of those fields and exists only to silence the unused-field lint.
- **Trigger / Impact:** No numerical effect; it hides dead code.
- **Suggested Fix:** Remove both fields and the statement.

#### Coverage: statistics crates
- Production changes in `stats`, `stats-core`, `stats-anova`, `stats-categorical`, `stats-power`, `stats-regression`, `stats-survival` and `stats-multivariate` were read for all four passes. Changed tests in `stats` and `stats-anova` were only sampled. No oracle values were regenerated.
- New pooled code in `stats` uses `sd` where it used `ss_within`. The two agree, because `SummarizedPoint` always builds `ss_within` as `df_within * sd²`.
- `crates/math` and `crates/monte-carlo` were read earlier in this wave with no findings.
- CB-1544 was reproduced with a temporary probe test, since removed. The others were confirmed by reading.

#### Area: curve fitting and transforms (`b1afc5be`)

### CB-1548 — The Hougaard skewness diagnostic becomes meaningless for every parameter when one estimate is close to zero
- **Severity:** P2
- **Location:** `crates/fit/src/diagnostics.rs` (`compute_hougaard_skewness_into`, `steps`); warning in `crates/fit/src/result/checklist.rs`
- **Evidence:** The finite-difference step changed from `1e-4 * max(|t|, 1)` to about `2^-12 * |t|`. For a location parameter near zero the step is far too small for the size of the predictions, so rounding noise is divided by a tiny squared step and then spread to every parameter. A temporary probe used a sigmoid with Top = 100, 21 points and sigma = 3, and read the skewness of Bottom and LogEC50. Bottom = 2 gave -0.011 and 0.012. Bottom = 1e-4 gave 0.08 and -10. Bottom = 1e-5 gave -404 and -681. Bottom = 1e-6 gave -28,256 and -8,462. The doc comment still describes the old step.
- **Trigger / Impact:** A fit with a baseline, intercept or LogEC50 very near zero shows wrong skewness values and a false "Strong parameter nonlinearity" warning. Estimates, standard errors and intervals are not affected.
- **Suggested Fix:** Base the step on parameter uncertainty as well as size, for example the larger of `2^-12 * |t|` and a small fraction of its standard error. That keeps the small-unit behaviour the change was made for. Test Bottom near 1e-6 and LogEC50 near 0, and correct the doc comment.

### CB-1549 — Area under the curve and curve calculus count pooled X points as observations, but count omissions per replicate
- **Severity:** P2
- **Location:** `crates/transform-curve/src/curve/auc.rs`, `crates/transform-curve/src/curve/calculus.rs`, `crates/transform-curve/src/curve/mod.rs` (`compute_xy_observation_accounting`); text in `crates/methods-report/src/accounting.rs`
- **Evidence:** The area analysis passes `n_points`, the number of distinct X knots, and curve calculus passes the length of a series with one mean Y per row. The accounting helper counts excluded and missing values per replicate cell. The methods report prints the first number as "observation(s) analyzed". Points removed by the X window are not counted as omitted. The new tests use single values, one series and no window.
- **Trigger / Impact:** Ten X values in triplicate with one replicate excluded are reported as 10 observations analysed and 1 omitted, when 29 were used. This text is written for manuscripts.
- **Suggested Fix:** Count active replicate values with a usable X inside the window, and report values outside it as out of range. Add a triplicate test and a window test.

### CB-1550 — `$row` and `$index` evaluate as the first row for excluded cells
- **Severity:** P3
- **Location:** `crates/transform/src/ops/math.rs` (`elementwise` branches, `eval_user_expr`); `crates/transform-formula/src/context.rs` (`expr_uses_column_or_window_ops`)
- **Evidence:** Excluded cells now take a one-cell scalar path when the expression is judged elementwise, and every variable counts as elementwise, including `$row` and `$index`. The scalar environment binds neither, so `eval_var_ref` falls back to a one-row column and returns 1 or 0.
- **Trigger / Impact:** For `y - 0.5 * $row` with row 7 excluded, the derived cell holds `y - 0.5` instead of `y - 3.5`. The value stays excluded, so results change only if someone includes that cell in the derived sheet.
- **Suggested Fix:** Bind `$row` and `$index` from the row location in `eval_user_expr`; `eval_var_ref` already looks for those bindings.

### CB-1551 — The simulation dialog suggests parameters that its three-parameter models now reject
- **Severity:** P3
- **Location:** `crates/transform/src/simulate.rs` (`compile_hill`, `compile_log_dose_response`); `crates/ui-egui/src/egui_shell/transform_modals/simulate.rs` (parameter field)
- **Evidence:** Fixed-slope models now reject `HillSlope` as an unrecognized parameter. The dialog shows the same hint for every model: `Bottom=0, Top=100, LogEC50=-6, HillSlope=1`.
- **Trigger / Impact:** Choosing the three-parameter sigmoid and typing the suggested text gives an error, as does switching from four to three parameters with text already typed. Saved simulations that carry the parameter probably fail on their next recalculation; that was not run.
- **Suggested Fix:** Make the hint depend on the model, and accept values that match the fixed ones, such as `HillSlope=1`.

### CB-1552 — The replaced Hessian reduction path has no production caller, but the tests still check it instead of its replacement
- **Severity:** P3
- **Location:** `crates/fit/src/solver/identifiability.rs` (`assemble_objective_hessian`, `greedy_hessian_reduction`, `equilibrate_hessian_for_reduction`); `crates/fit/tests/core_suite/d1_r18_2_identifiability_compare.rs`
- **Evidence:** The solver now calls `greedy_hessian_reduction_from_jacobian`. The older functions are only re-exported and called from that test file. The new function has one unit test of its own.
- **Trigger / Impact:** Most reduction checks would not notice a regression in the code that ships.
- **Suggested Fix:** Point those tests at the new function, then delete the old ones and their exports.

#### Coverage: curve fitting and transforms
- Production changes in `fit`, `fit-models`, `transform`, `transform-core`, `transform-curve` and `transform-formula` were read for all four passes. Changed tests were opened only where tied to a finding, and citations were not checked systematically.
- CB-1548 was reproduced with a temporary probe test, since removed. The others were confirmed by reading.

#### Area: engine, documents, file formats, platform and automation (`b1afc5be`)

### CB-1553 — Projects saved by 0.2.0 with a zero tick interval, a negative axis gap or a reversed colour range no longer open
- **Severity:** P2
- **Location:** `crates/doc/src/graph/axis.rs` (`AxisSpec::validate_geometry_and_bounds`); `crates/doc/src/graph/validation.rs` (`domain_clamp`); `crates/doc/src/graph/sheet.rs` (`GraphSheet::validate_with_mode`)
- **Evidence:** This range made `gap_width_pt < 0`, `major_tick_interval <= 0` and a reversed `domain_clamp` hard errors. In `Normalize` mode, used on load, `validate_with_mode` repairs only the title, notes and origin, then runs the strict check. Version 0.2.0 required only finite values, and its tick code ignored intervals that were not above zero.
- **Trigger / Impact:** In 0.2.0 an automation call could set `major_tick_interval: 0`, render and save. The current version refuses the whole project because of one axis setting. The interface did not produce these axis values.
- **Suggested Fix:** In `Normalize` mode, clear the interval, reset the gap to its default and swap the reversed range, each with a load warning. Keep the strict errors for commands. Add a load test for each case.

### CB-1554 — Inserting a column in a Grouped table silently removes or misdirects cell comparison brackets
- **Severity:** P2
- **Location:** `crates/engine/src/cmd/table/convert/remap_graph.rs` (`remap_graph_comparisons_and_equations_for_conversion`); `crates/engine/src/cmd/table/convert/mod.rs` (`remap_result_and_graph_dependents`)
- **Evidence:** The new code sends `group_a` and `group_b` through the data-set column plan. Brackets are matched to comparison records by those numbers, and for two-way cell comparisons the records use flat cell indices (`flatten_cell_index` in `crates/stats-anova/src/posthoc/factorial_families.rs`), not columns. Indices at or past the old column count fail to map and the bracket is dropped. Smaller ones are mapped as if they were columns. The warnings go to `scratch_warnings`, which is discarded.
- **Trigger / Impact:** Three rows, two data sets, a two-way ANOVA with cell comparisons and brackets on every row: after a column insert, the brackets for rows 2 and 3 disappear without a message.
- **Suggested Fix:** For a Grouped source, decode the flat index with the old column count, map the column part and encode it with the new count. Return the warnings to the command.

### CB-1555 — The methods report can name the wrong control group for factorial comparisons
- **Severity:** P2
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`append_grouped_factorial_control_clause`)
- **Evidence:** When `control_factor` is `None`, the new code guesses from the raw table: rows if the index is below the row count, otherwise columns. The analysis searches the fitted factors in order, after dropping blank rows (`crates/stats-anova/src/sheet/factorial/mod.rs`). Before this range nothing was printed for `None`. The interface only copies an existing `control_factor`, so `None` is the usual case.
- **Trigger / Impact:** With two filled rows, a blank third row, three data sets and control index 2, the comparisons use column 3 but the report names row 3. Three-way designs are affected too, because their first fitted factor is not the rows. This text is written for manuscripts.
- **Suggested Fix:** Store the resolved factor and level label on the result when the comparisons run, and print those. Until then, print no control clause for `None`.

### CB-1556 — Deleting an analysis silently points a simulation's tracked value at a different analysis
- **Severity:** P2
- **Location:** `crates/engine/src/cmd/sheet/create_delete.rs` (`prune_deleted_sheets`); `crates/monte-carlo/src/chain.rs` (`resolve_tracked_scalars`)
- **Evidence:** The new code sets `scalar.result_sheet_id = None` when the tracked sheet is deleted. `None` means "use the downstream sheet", so the lookup falls back to `downstream_result_sheet_id`. Before this range the stale id was kept and the simulation failed with a clear message.
- **Trigger / Impact:** A simulation with downstream sheet A also tracks R² from sheet B, under a label naming B. After B is deleted, the recalculated simulation summarises A's R² under B's label and uses it in hit rules.
- **Suggested Fix:** Remove the tracked value and the hit rules that use it, with a warning, or keep the stale id so the failure stays visible.

### CB-1557 — Padding for a CSV column window is not charged to the import budget
- **Severity:** P2
- **Location:** `crates/format-core/src/csv/import.rs` (`import_csv_sheets_with_filter`, `col_window` padding)
- **Evidence:** `max_fields` limits scanned fields only. Every active row is then resized to `target_width` before any cell limit is checked. The padding is older; this range rewrote the path and left it uncharged.
- **Trigger / Impact:** One row of 1,024 fields followed by a million short rows, imported with a window of 0 to 1023, asks for about a billion fields from a file of about 1 MB. The process can run out of memory. Found by reading; not run.
- **Suggested Fix:** Reject when rows times `target_width` exceeds `max_fields`, or read missing fields as blank without padding.

### CB-1558 — The field budget for XY CSV imports grew from 11 million to 522 million
- **Severity:** P3
- **Location:** `crates/format-core/src/csv/import.rs` (`prefix_cols`, `max_fields`)
- **Evidence:** `prefix_cols` for XY changed from 1 to `MAX_SUBCOLUMNS` (512) and also multiplies the field budget, which is now 10 million plus one million times 512.
- **Trigger / Impact:** A comma-dense XY file of tens of megabytes can now hold tens of millions of fields in memory before the cell limit rejects it.
- **Suggested Fix:** Use 512 for the column limit only, and base the field budget on the detected number of X subcolumns.

#### Coverage: engine, documents, file formats, platform and automation
- Production changes in `engine`, `doc`, `format`, `format-core`, `format-archive`, `format-pzfx`, `format-xlsx`, `platform`, `mcp`, `methods-report` and `apps/curvebook-cli` were read for all four passes. Performance and simplification were checked while reading, not as separate sweeps. Separate test files and the generated interface catalogue were not reviewed.
- All six findings were confirmed by reading the current code; none was run.

#### Area: desktop app, operating-system integration and shared interface crates (`b1afc5be`)

### CB-1559 — A failed Linux system print is reported as opened, with no fallback
- **Severity:** P2
- **Location:** `crates/ui-os/src/os_integration/printing.rs` (`launch_xdg_print_portal_async_with`, `try_launch_xdg_print_portal_async`, `open_os_print_dialog_impl`)
- **Evidence:** The wait for the print portal moved to a worker thread. The function returns "opened system print dialog" as soon as the request is sent, and the caller drops the worker's handle, so its result is never read. A response code of 2 or more, or a lost reply, used to return `None` and open the PDF viewer instead.
- **Trigger / Impact:** On Linux, when the portal accepts the request and then fails, the user sees a success message, nothing prints and no viewer opens. The worker also deletes the staged PDF.
- **Suggested Fix:** Open the viewer from the worker on failure, while the staged file still exists, or send the outcome back to the window as a notice. Test with a mock portal that returns code 2.

### CB-1560 — A clipboard owner that does not answer can block Linux copy and paste for about a minute
- **Severity:** P2
- **Location:** `crates/ui-os/src/os_integration/clipboard/mod.rs` (`linux_clipboard_image_candidates` and the image read loop)
- **Evidence:** Image paste now tries three formats with up to two tools each, in sequence. The loop ignores errors, including timeouts, and moves on. Each try uses the default process limits (10 s idle), while the interface waits only `BINARY_OP_TIMEOUT` (10 s). The shared clipboard worker stays busy until the loop ends.
- **Trigger / Impact:** With Wayland and X11 both present and an unresponsive clipboard owner, paste gives up after 10 s, but later clipboard operations can be refused for up to about 60 s in total. The figures come from the limits and were not measured.
- **Suggested Fix:** Give all tries one shared deadline no longer than `BINARY_OP_TIMEOUT` and stop at the first timeout, or ask once which formats are available.

### CB-1561 — The first automation command's preference change is not saved at once
- **Severity:** P3
- **Location:** `apps/curvebook/src/control_server.rs` (`maybe_persist_changed_control_prefs`, `make_control_pref_persist_hook`)
- **Evidence:** The comparison baseline is captured inside a hook that runs after the command, so for a window's first command the baseline already contains the change. The test-only `serve_control_with_pref_persistence` captures the baseline first, so tests using it do not exercise the shipped behaviour. The late capture is older; the new per-window map repeats it for every window.
- **Trigger / Impact:** If the first control command changes the theme or language, nothing is written until a clean exit. The change is lost on a crash.
- **Suggested Fix:** Capture the baseline before dispatch, and make the tests use the production hook.

### CB-1562 — A recovery-journal error while opening a file leaves the window half-updated
- **Severity:** P3
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs` (load into the current window, `checkpoint_recovery_journal_from_saved_file`)
- **Evidence:** The new project replaces the old one before the checkpoint. A checkpoint error returns early and skips the cached file identity, journal path, lease and concurrent-open updates. The older `checkpoint_recovery_journal` branch has the same order; this range added the same exit for clean project files.
- **Trigger / Impact:** With a full disk, the user is told that opening failed although the new project is showing, and the cached identity still names the previous file. Found by reading; not reproduced.
- **Suggested Fix:** Finish the updates first and turn a checkpoint failure into a recovery warning, in both branches.

### CB-1563 — Two widget regression tests pass without the changes they cover
- **Severity:** P3
- **Location:** `crates/ui-kit/src/widgets/controls.rs` (`tick_slider_handles_nanomolar_range_without_collapsing`); `crates/ui-kit/src/widgets/choices_tabs.rs` (`offscreen_choice_row_culls_before_text_layout_and_reserves_height`)
- **Evidence:** The slider test uses a range of 0 to 1e-9, where the old `span.max(1e-9)` gives the same span, and it sends no input, so the old 1e-6 update threshold is never reached. The row test checks reserved height and the absence of an entry, which the old code already satisfied; it does not check that text layout was skipped.
- **Trigger / Impact:** Either change could be undone without a failing test.
- **Suggested Fix:** Drag the slider within a range such as 0 to 1e-10 and assert the returned value. For the row, assert that no text was laid out, or rename the test.

#### Coverage: desktop app, operating-system integration and shared interface crates
- All production changes in `apps/curvebook`, `ui-os`, `ui-kit`, `ui-nav` and `i18n/src` were read for all four passes. `ui-state` did not exist in this commit. Added tests were read for what they assert, except `apps/curvebook/src/tests.rs`, which was only skimmed.
- Windows and Linux code was checked by reading only. All five findings were confirmed in the current code; none was run.

#### Area: main interface crate (`b1afc5be`)

### CB-1564 — Replace All under a decimal-comma locale turns numbers into text or multiplies them by 1,000
- **Severity:** P1
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/find_replace.rs` (`apply_find_replace_on_active_sheet`, `cell_raw_find_text`)
- **Evidence:** The text being edited is `v.to_string()`, which always uses a decimal point. This range now sends the edited text with the locale's decimal separator, so the engine reads `.` as a thousands separator. A temporary probe with a decimal-comma setting replaced `1` with `2`: 1.5 became the text "2.5", 0.1 became the text "0.2", and 1.234 became the number 2234. Before this range no separator was sent and the default, a point, was correct. Find Previous (`app_modals/unsaved_find.rs`) searches locale-formatted text instead, so it and Find Next disagree on what matches.
- **Trigger / Impact:** Any Replace All that touches a decimal number in such a locale. Values change silently or drop out of analyses as text. Undo restores them.
- **Suggested Fix:** Format numeric cells with the locale's separator before matching and replacing, and use one shared matcher for Next, Previous and Replace All. Test 1.5 and 1.234 under a decimal-comma locale.

### CB-1565 — Moving a layout panel forward or backward leaves the selection on a different panel
- **Severity:** P2
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/task_bar.rs` (forward and backward actions); `crates/ui-egui/src/egui_shell/canvas_view/context_menus.rs` (`LayoutCtxAction::Reorder`); `crates/ui-egui/src/egui_shell/trailing_studio/page_layout_grid.rs`
- **Evidence:** `layout.reorderPanel` moves the item to a new index, but none of the callers updates `selected_panel_index`. This range added that correction for reordered graph annotations and for deleted layout panels, not for reordered panels. The gap itself is older.
- **Trigger / Impact:** With two panels, select the first, click Forward, then Delete: the other panel is deleted. Undo restores it.
- **Suggested Fix:** Set the selection to the moved item's new index for all reorder actions.

### CB-1566 — "Reset Defaults" in the import wizard makes a loaded CSV file parse as tab-separated
- **Severity:** P2
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/steps.rs` (`reset_wizard_defaults` and its test)
- **Evidence:** The reset keeps the file and its text but takes the delimiter, decimal separator and header rows from `ImportState::default()`. Detected values are set only while a file loads (`import_state/source_load.rs`). The new test expects a tab for the text `A,B\n1,2\n`, so it locks the fault in.
- **Trigger / Impact:** Load a comma-separated file and click Reset Defaults: the table collapses into one column until the user sets the delimiter again. Decimal-comma files lose that setting too.
- **Suggested Fix:** Run the same detection after a reset as on load, and correct the test.

### CB-1567 — Styling points from an unplotted column can style another series
- **Severity:** P2
- **Location:** `crates/ui-egui/src/modal_predicates.rs` (`resolve_format_points_targets_for_graph`, `sync_format_points_fallback_targets`); `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/context_menus.rs` (`grid.ctx.style_points`)
- **Evidence:** The context menu now correctly finds no points for an unplotted column, but it still opens the dialog. On OK, an empty list triggers a fallback that uses the column number as the series number, limited to the last series (`graph_target_for_coord`). Brushed points also use the column number.
- **Trigger / Impact:** A graph plots columns 1 and 3. Right-click a cell in column 2, choose the command, set a style and press OK: the style goes to column 3's series.
- **Suggested Fix:** Disable the menu item with a reason when the column is not plotted, and use the new source-and-column lookup in the fallback for both cases.

### CB-1568 — Plate values written back to the import text box cannot be read again under a decimal-comma locale
- **Severity:** P2
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/mod.rs` (`sync_reshape_drafts_from_app`); `crates/ui-egui/src/egui_shell/intents/executors/modals.rs` (plate paste); parser in `crates/ui-egui/src/import_state/reshape.rs`
- **Evidence:** The box is filled with decimal points joined by `", "`, and each edit parses the whole box with a comma as decimal separator. In a temporary probe, `1.5, NA, 3` was rejected ("invalid plate numeric token `1.5,`") and `1.234, 2.345, 7` was read as 1234, 2345 and 7. This range localised the neighbouring X minimum and maximum but not these values; the line itself is older.
- **Trigger / Impact:** In such a locale, paste a plate and correct one well in the box. Usually the edit is refused. If every value is a whole number or has exactly three decimals, the three-decimal values become 1,000 times too large.
- **Suggested Fix:** Write both drafts with the locale's decimal separator and `; ` between values, and test that the text reads back to the same numbers.

### CB-1569 — Floating notes on data and result sheets show constants from the first Info sheet
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/floating_notes.rs` (`render_floating_note_body_and_resize`)
- **Evidence:** The owner is looked up with `doc.info_sheet(sheet_id)`, which finds nothing unless the note is on an Info sheet, and the resolver then uses the first Info sheet in the project. `paired_info_sheet_id` already gives the right sheet for tables and results, and graph text uses it.
- **Trigger / Impact:** In a project with two Info sheets, a note with `{{info:Dose}}` on a table paired with the second sheet shows the first sheet's value.
- **Suggested Fix:** Fall back to `doc.paired_info_sheet_id(sheet_id)` when the note is not on an Info sheet.

#### Coverage: main interface crate
- The production changes in `crates/ui-egui/src` were read for all four passes. `plate_editor.rs` and `info_view.rs` were read for added lines only, since most of their change was moved code. Separate test files were not reviewed.
- CB-1564 and CB-1568 were reproduced with temporary probe tests, since removed. The others were confirmed by reading.
- With this area, every changed production area of `70a9bb6d..770073d4` has been reviewed, within the limits given in each coverage note.

_Remediation: every finding in this wave (`CB-1502`–`CB-1509`, `CB-1538`–`CB-1569`) is fixed and verified on branch `audit/post-66bcaf8d-wave`._

### Audit wave PRs `#590`–`#607` (`4674f475..bf3ec824`, Passes 1–4)

_Line numbers in this wave refer to `bf3ec824` unless a PR head SHA is given. Scope: every line added or changed by PRs #590–#607 as landed on `main` (`4674f475`, `c0dbbbbf`, `75b88be1`, `03f3da18`, `5776f9b7`, `43e6c4ff`, `330c8e5d`, `b5ab9799`, `3cf2a6fc`, `476f061e`, `f97764aa`, `90a9f231`, `fbeacf9e`, `89e8971c`, `1cab69bd`, `1ca823f0`, `7e269638`), the direct `main` commits `c64707f1` and `bf3ec824`, and open PR #607. The entries directly below come from Pass 1 (bugs and unintended behaviour); Passes 2–4 follow at the end of this section. Module-split PRs are checked for lines that were removed without reappearing. Findings are appended as each PR is audited._

#### PR #599 (`03f3da18`)

### CB-1408 — v13→v14 migration keeps the old `12.0 pt` protrusion-grid gutter sentinel as an explicit override
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/migration.rs:128` (`migrate_v13_to_v14`); `crates/doc/src/layout_grid.rs:152`; `crates/chart/src/multivariate_layout/protrusions.rs:623`
- **Evidence:** #599 turned `ProtrusionGridSpec::{col_gap_pt,row_gap_pt}` from `f64` (default `12.0`, always serialized, where `12.0` meant "inherit `LayoutSpec::{col,row}_gutter_pt`") into `Option<f64>` (`None` inherits). Every older file therefore stores `"col_gap_pt": 12.0`, which now deserializes as `Some(12.0)`. `migrate_v13_to_v14` strips the other v13 default sentinels (error bars, `bracket_step_pt`, CLD `offset_pt`) but never touches `layout_sheets[].spec.protrusion_grid`.
- **Trigger / Impact:** Open a pre-v14 layout whose layout gutter is not `12 pt` (e.g. `col_gutter_pt = 24`) with the protrusion grid enabled: the grid now uses `12 pt` gutters instead of the layout gutter it rendered with before, silently changing figure geometry; later edits to the layout gutter no longer reach the grid.
- **Suggested Fix:** In `migrate_v13_to_v14`, remove `protrusion_grid.col_gap_pt` / `row_gap_pt` when they equal `12.0` (within `1e-9`), and add a migration test with a non-default layout gutter.

### CB-1409 — Archetype conversion skips spec remapping for frozen result sheets, leaving stale column indices
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs:197` (`remap_result_and_graph_dependents`)
- **Evidence:** #599 added `|| rs.frozen` to the skip condition, so a frozen result sheet's `analysis` column references and `eliminated_outliers[].col` are not passed through `remap_analysis_spec_for_conversion` / `plan.map_one`. The new pre-check in `exec_convert_archetype` only refuses conversions where a frozen result would be *broken*; results whose columns are merely renumbered pass the check and keep the old indices.
- **Trigger / Impact:** Freeze a result that analyses columns of a sheet, convert that sheet to an archetype whose column plan reorders/renumbers columns, then unfreeze: the recalculated analysis reads the wrong columns (and outlier exclusions point at the wrong column) with no warning — a wrong scientific result.
- **Suggested Fix:** Keep remapping the spec and outlier references for frozen sheets (they are references, not computed outputs), or refuse the conversion when any frozen result references the converted sheet.

### CB-1410 — Re-freezing an already frozen, stale result sheet fails with `Conflict`
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/sheet/order_extract.rs:114` (`set_sheet_frozen_typed`)
- **Evidence:** The new guard rejects `frozen == true` whenever `status != UpToDate`. A sheet that is already frozen and has become `FrozenStale` (the normal state after an upstream edit) fails the guard, so `sheet.freeze` is no longer idempotent.
- **Trigger / Impact:** A script or MCP agent that calls `sheet.freeze` on all results (or the GUI toggle state replaying freeze) gets `Conflict: cannot freeze result sheet … while its status is FrozenStale` for sheets that are already frozen.
- **Suggested Fix:** Return early (no-op success) when `rs.frozen` is already `true`, or allow `FrozenStale` when `rs.frozen`.

#### PR #595 (`4674f475`)

### CB-1411 — Removing the thread-local LegacyV1 axis mode drops it for estimation-plot and fallback axes
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/two_group.rs:388`, `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/multi_group.rs:297-447`, `crates/chart-core/src/column_grouped/mod.rs:621-625`, `crates/chart-core/src/histogram.rs:444-445`
- **Evidence:** #595 deleted `scales::with_legacy_v1_axis_mode(...)`, which wrapped every graph compile in `compile_graph_*` (including `on_multivariate`), and replaced it with an explicit `legacy_v1` argument on `build_with_legacy_v1_mode` / `build_exact_with_legacy_v1_mode`. Only the chart-core XY, column/grouped, histogram and survival paths were migrated; the remaining `SegmentedAxis::build` / `build_exact` calls now hard-code `legacy_v1_axis_mode = false`, enabling the UnifiedV1 `prev_nice_linear_step` tick tightening and zero-clamped autorange.
- **Trigger / Impact:** A migrated (pre-v12, `LegacyV1`) Gardner–Altman / Cumming estimation plot changes its effect-axis ticks after upgrading, breaking the `F2.11` "LegacyV1 renders bit-identically" guarantee.
- **Suggested Fix:** Pass `matches!(graph.spec.figure_style.profile, LegacyV1)` through the remaining call sites (or make the non-legacy `build`/`build_exact` crate-private so every caller must choose).

### CB-1412 — K-means validity "ULP dust" floor uses raw-coordinate scale on Cosine/Pearson distance matrices
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:683` (`PrecomputedValidityContext::build`), used at `:626` (`compute_dunn_index`) and `:966` (McClain, point-biserial)
- **Evidence:** `dist_floor = 64·ε·max|x|` is derived from the raw coordinates, but Dunn, McClain and point-biserial compare it with entries of `dist_mat`, which is built with the user-selected `ClusterDistance` (`pairwise_distance_matrix(rows, distance)` at `:1472`). Cosine and Pearson distances are bounded in `[0, 2]` regardless of coordinate magnitude, so the floor is in the wrong units.
- **Trigger / Impact:** Cluster raw intensities around `1e10`–`1e13` (e.g. mass-spec or count data) with Cosine distance: `dist_floor` becomes `1e-4`–`0.1`, larger than typical cosine diameters/means, so Dunn, McClain and point-biserial are silently reported as missing (`None`) and drop out of the consensus-k vote.
- **Suggested Fix:** Derive the distance floor from the distance matrix itself (e.g. `64·ε·max_dist`) for non-Euclidean metrics, and keep the coordinate-scale floor only for Euclidean/WCSS quantities; add a Cosine test with large-magnitude rows.

#### PR #601 (`1cab69bd`)

### CB-1413 — Symbol-shape inspector resolves the selected series' shape cycle against slot `0`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/series_controls.rs:222` (`render_symbol_controls`, `uniform_shape`)
- **Evidence:** `uniform_shape` calls `resolved_series_marker(doc, gs, s, i)` with `i` from `targets.iter().enumerate()`. When "apply to all" is off, `targets` is `std::slice::from_ref(series)` (`data_tab/mod.rs:364`), so `i == 0` instead of `sel_idx`. `resolved_series_marker` uses `series.palette_slot.unwrap_or(series_idx)` to pick both the default shape and the custom `shape_cycle` entry.
- **Trigger / Impact:** With a graph-level custom marker shape cycle and a series whose `palette_slot` is `None` (e.g. built before slot binding, or imported), selecting series 2 highlights the shape chip for slot 0 instead of the shape the chart actually draws, so the inspector disagrees with the canvas.
- **Suggested Fix:** Enumerate with the real series index (`if apply_all { i } else { sel_idx }`), as `sample_marker` already does with `sel_idx`.

#### PR #604 (`1ca823f0`)

### CB-1414 — Per-frame `follow_locale` font reinstall drops the `--ttf-font` UI font override
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window.rs:570` (per-frame call), `crates/ui-egui/src/egui_shell/fonts/mod.rs` (`follow_locale`), `apps/curvebook/src/gui_window/scale_and_app.rs:22-44` (`build_egui_font_definitions` / `install_desktop_font_definitions`)
- **Evidence:** At startup the desktop installs `default_egui_font_definitions_cached()` with the validated `--ttf-font` bytes prepended as `cli-ttf-override` to both `Proportional` and `Monospace`, via `install_font_definitions`, which records `CjkFontPrecedence::Default`. #604 now calls `follow_locale(&ctx, &win.app().locale)` every frame. Whenever the active locale maps to a different precedence group (`ja`, `ko`, `zh-CN`, `zh-TW`), or later when the user switches between groups, `follow_locale` calls `ctx.set_fonts(cached_font_bundle_for_precedence(target).clone())` (or a fresh build when `CURVEBOOK_FONTS_DIR` is set). Neither path knows about `cli-ttf-override`, so the user font is removed from every family.
- **Trigger / Impact:** Launch with `--ttf-font MyFont.ttf` and a Japanese/Korean/Chinese UI locale: the first frame drops the override and the UI renders in the platform fallback face. With an English locale the override survives only until the user picks a CJK locale (and switching back to English does not restore it).
- **Suggested Fix:** Keep the extra-TTF bytes on the host and re-prepend them after each precedence switch (e.g. pass a hook or the extra font into `follow_locale`), or build the CJK-ordered bundle by reordering the fallback entries inside the already-installed definitions instead of replacing them.

#### PR #606 (`7e269638`)

### CB-1415 — Help & Feedback redesign silently drops the "Copy Env Info" bug-report action
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/help_modals.rs:308` (`render_help_links_body`); removed from `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs` (`render_feedback_section`, `format_env_info`, widget `dialog.help.copy_env`)
- **Evidence:** Before #606 the Feedback & Support card had GitHub Issues, Email, and a `dialog.help.copy_env` button that copied `CurveBook <version> (<build sha>)\nOS: <os> (<arch>)` to the clipboard. The rewritten `render_help_links_body` keeps `dialog.help.github_issues` and `dialog.help.email` and adds `dialog.help.releases`, but no replacement for the env-info copy; `format_env_info` is deleted and nothing else in `crates/ui-egui/src` writes version + OS/arch to the clipboard. The PR title and tests only describe adding the Releases link.
- **Trigger / Impact:** Users filing a GitHub issue from Help & Feedback can no longer paste the exact build SHA and platform; the About dialog shows the version line but has no copy action, so bug reports lose the build identifier the triage flow relied on.
- **Suggested Fix:** Restore a "Copy environment info" action in the support card (reusing `format_about_version_line` plus `std::env::consts::{OS, ARCH}`), or record the intentional removal in the PR/STATUS notes.

#### Wave coverage (Pass 1 complete)
- Reviewed line by line with no further findings: `#604` dirty-rect partial patching (stale worker results commit only on an exact `RasterRequestKey` match), premultiplied `RasterWords` path, gallery thumbnail settle delay, pan reuse, i18n deflate catalog, screen-density PPI probe; `#605` closed-form gradients and D'Agostino rationalization; `#603`; `#602` nextest serialization; `#600` doc links; `c64707f1`; `bf3ec824`; open `#607` (SHA-pinned Actions bumps only).
- Mechanical refactors checked for removed-but-not-re-added lines: `#592`, `#594`, `#597`, `#598` (bodies identical apart from visibility, tupled parameters, and `get()` in place of indexing); `#593` (tests moved to `telemetry_tests.rs`, gate logic unchanged); `#591` (duplicate helpers were byte-identical); `#596` (127 named tests merged into matrix tests; sampled `audit_74_*` and `fa_sec13_*` assertions survive verbatim).
- Pass 2 (hunks no finding touched) found nothing new: `#599` gutter `Option` plumbing, `is_computed_readable` methods-report switch, Monte Carlo scratch unfreeze, Apply Style From error-bar roles; `#601` v13→v14 error-bar/bracket/CLD sentinel stripping and `style_overrides` flags; `#595` accept-errno split and batch-eligibility parse; `#603` checklist copy; `#605` D'Agostino `w2 - 1` rewrite.

#### Passes 2–4 for PRs `#595`–`#606`

_Added later than the Pass 1 entries above and checked against `ba7c061d`._

### CB-1570 — "Actual Print Size" is wrong at any interface scale other than 100%
- **Severity:** P2
- **Location:** `apps/curvebook/src/gui_window/screen_density.rs` (`resolve_effective_ppi`); `crates/ui-egui/src/egui_shell/canvas_view/state.rs` (`actual_print_size_scale`)
- **Evidence:** The zoom is `ppi / 72` in interface points, and an interface point grows with the interface scale (`ctx.set_zoom_factor`). The operating-system probe divides by the full scale factor, but the 96 PPI fallback and `display_ppi_override` are used unchanged. The override can be set only by editing the preferences file. Introduced in `#604`.
- **Trigger / Impact:** Whenever the fallback is used, a 150% interface scale draws the page 1.5 times the size it has at 100%, although the command promises physical size.
- **Suggested Fix:** Divide the fallback and the override by the zoom factor, and add a calibration control or document the preference.

### CB-1571 — Graphs with two or three replicates per row take quadratic time to build
- **Severity:** P2
- **Location:** `crates/chart-core/src/xy/series.rs` (`emit_xy_markers`)
- **Evidence:** For each row whose default error bar is omitted, the loop walks every replicate in the series and skips those of other rows. A temporary probe timed `compile_graph` in a development build. With duplicates it took 0.07 s, 0.24 s, 0.95 s and 3.8 s for 5,000, 10,000, 20,000 and 40,000 rows. With four replicates, which avoid this path, 40,000 rows took 0.43 s. Introduced in `#599`.
- **Trigger / Impact:** A large XY table with duplicates or triplicates and default error bars is slow to draw, and slow again each time the scene is rebuilt.
- **Suggested Fix:** Replicates are stored in row order, so find each row's range once or with a binary search.

### CB-1572 — The ambiguous-fit banner shortens data set names that contain brackets
- **Severity:** P3
- **Location:** `crates/ui-state/src/dialogs_canvas/workspace_dialogs/assumption_banner.rs` (`extract_bracketed_dataset_name`)
- **Evidence:** Row labels have the form `name [data set]`, and the function splits at the last `[`. Introduced in `#603`.
- **Trigger / Impact:** `LogEC50 [Drug A [nM]]` is reported as `nM]`. Data sets with the same ending merge, so the count can be wrong too. This path is used only when the checklist text does not list the data sets.
- **Suggested Fix:** Split at the first ` [`.

### CB-1573 — A second launch is told its files were accepted even when they are dropped
- **Severity:** P3
- **Location:** `apps/curvebook/src/single_instance.rs` (`enqueue_paths`, `handle_handoff_connection`)
- **Evidence:** `enqueue_paths` uses `try_send` on a queue of 16 and only logs a failure. The handler then always replies `ok: true`. Introduced in `#595`.
- **Trigger / Impact:** If the queue is full or its thread has ended, the second process exits successfully and the files never open. Unlikely in practice.
- **Suggested Fix:** Return the queue result and reply `ok: false` on failure.

### CB-1574 — Gallery cards copy the whole thumbnail cache every frame while waiting
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster/gallery_thumb.rs` (callers of `get_stale_entry` and `get_stale_texture`)
- **Evidence:** Both calls use `get_temp`, which clones the cache to read one entry. The lines just above read it in place. The first call came with `#604`; the second is older.
- **Trigger / Impact:** Every visible card does this on each frame while a pointer is held, an edit settles or a render is pending.
- **Suggested Fix:** Read in place through `data_mut`, and merge the two near-identical getters.

### CB-1575 — Partial canvas redraw is budgeted from the wrong timings
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster/partial_patch.rs` (`try_apply_dirty_rect_patch`)
- **Evidence:** The estimate uses the worker's shared `last_render_ms`, which any render overwrites, including a thumbnail. The other limit, `last_patch_ms_per_mpx`, changes only after a successful patch and is carried over full renders. Introduced in `#604`.
- **Trigger / Impact:** After a cheap thumbnail, a first patch of a heavy graph can run on the interface thread. After one slow small patch, larger patches on that sheet stay off.
- **Suggested Fix:** Keep the full-render time per canvas and clear the patch rate after a full render.

### CB-1576 — The Apply Style dialog copies its cached preview graph every frame
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/apply_style.rs` (`ApplyStylePreviewCache`)
- **Evidence:** `get_temp` clones the key and a full `GraphSpec` on every frame, whether or not the key matches. CB-1526 covers the key of the same cache. Introduced in `#599`.
- **Trigger / Impact:** Repeated copying while the dialog is open, largest for graphs with many series or point overrides.
- **Suggested Fix:** Keep the preview in an `Arc`.

### CB-1577 — The font warm-up is never started, so font discovery runs on the interface thread
- **Severity:** P3
- **Location:** `crates/ui-os/src/font_discovery.rs` (`start_host_font_warmup`, `wait_for_host_fonts`); `crates/ui-egui/src/egui_shell/fonts/mod.rs` (`follow_locale`, `build_egui_font_definitions_for_locale`)
- **Evidence:** Only a unit test starts the warm-up, although the comment on `wait_for_host_fonts` relies on it. If fonts have not been loaded yet, `follow_locale` reads them on the interface thread. `build_egui_font_definitions_for_locale` has no caller. Introduced in `#604`.
- **Trigger / Impact:** A pause when fonts are first needed. At launch in Japanese, Korean or Chinese, the default font set is built first and then replaced.
- **Suggested Fix:** Start the warm-up early in `main` and install the fonts for the saved language once, or delete the unused functions.

### CB-1578 — The raster refactor left an unused flag, an unused method and test-only functions
- **Severity:** P3
- **Location:** `crates/render/src/rasterizer/mod.rs` (`RasterWords`); `crates/render/src/rasterizer/session.rs` (`render_scene_viewport`); conversions in `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs`; `crates/i18n/src/lib.rs` (`try_tr_in_slices`)
- **Evidence:** `premultiplied` is only ever set to `true`, `expected_pixel_len` has no caller, and `render_scene_viewport` is called only from tests. Introduced in `#604`.
- **Trigger / Impact:** The renderer tests exercise an entry point the app does not use.
- **Suggested Fix:** Remove the flag and unused functions, share one conversion, and point the tests at `render_viewport_words`.

### CB-1579 — Removing a tooltip helper copied its body into 11 places
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/` (`checkpoints.rs`, `import_dialogs.rs`, `data_export_dialogs.rs`, `preferences.rs`, `print.rs`)
- **Evidence:** Each former call is now the same block starting with `let _btn = ...`. The same change added `FormCtx::modal_button_with_tooltip` but did not use it here. Introduced in `#601`.
- **Trigger / Impact:** Changes to button or tooltip behaviour must be repeated by hand.
- **Suggested Fix:** Use one `FormCtx` method for these dialogs.

### CB-1580 — The Help and Cite dialogs contain untranslated text
- **Severity:** P3
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/help_modals.rs`; `crates/ui-egui/src/egui_shell/app_modals/about_cite.rs`
- **Evidence:** "Copy environment info", "(opens in browser)", "Opens …" and "Plain text for Methods and Acknowledgments" are English literals, and the catalogue has no `dialog.help` or `dialog.manual` keys. Introduced in `#606`.
- **Trigger / Impact:** Mixed-language dialogs in every other language, including the names read by screen readers.
- **Suggested Fix:** Add catalogue keys.

#### Coverage: Passes 2–4 for PRs `#595`–`#606`
- Read: `#604`, `#605`, `#603`, `c64707f1` and `bf3ec824` in full; `#599` in all changed crates; `#601` in the chart, document, engine and format crates; and the production code of `#595`.
- Read in part: the interface changes in `#601`, where repeated tooltip and translation call sites were sampled, and the citation dialog in `#606`. Renamed tests in `#595` were not all opened. `#602` has no application code. PRs that only moved code were not read again.
- CB-1571 was measured with a temporary probe test, since removed. The others were confirmed by reading.

_Remediation: every Passes 2–4 finding in this wave (`CB-1570`–`CB-1580`) is fixed and verified on branch `audit/post-66bcaf8d-wave`._

### Audit wave `v0.3.0..66bcaf8d` (Passes 1–4)

_Line numbers in this wave refer to `66bcaf8d`. Scope: every line added or changed on `main` after the `v0.3.0` tag (`051ee3e1`), 25 commits. IDs start at `CB-1429` because `CB-1416`–`CB-1428` are held by the separate, unmerged wave on branch `audit/v0.3.0-pass1-wave`. "Reproduced" means the behaviour was observed by running code at `66bcaf8d`; "traced" means it was established by reading the code path only. Findings are appended as each area is verified._

#### Live `.xlsx` links (`ce3457e3`, `629de12e` / #631)

### CB-1429 — Refreshing a linked `.xlsx` import moves X (or time, or slice values) into the Y columns
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/import/interchange.rs:565` (`exec_import_xlsx`); `crates/engine/src/dag/links.rs:735` (`refresh_single_region`, `TypedGrid` arm)
- **Evidence:** The first import builds the sheet with `assemble_datasheet`, which sends column 1 to `x_cells` (XY), `times` (Survival) or the slice column (Parts of whole). The stored link is a plain overwrite anchored at data cell `(0, 0)`, and refresh runs the generic grid pipeline, which only writes data-set columns. Reproduced: an unchanged workbook `A,B,C,D` imported as XY has data sets `B,C,D`; after `project.recalculate {include_external_links:true}` it has `A,B,C,D`, with X values as the first Y series and `warnings=[]`. Survival, Parts of whole, XY with row titles and XY `MeanSdN` (subcolumns also regroup) change the same way. Column, Grouped, Contingency, Multiple variables and Nested were stable.
- **Trigger / Impact:** Import a workbook with `link: true` (XY is the default archetype) and press Refresh, even with no edit to the file. Every series shifts by one, and dependent fits and analyses recalculate on the wrong columns without a warning. The X column itself never updates from the file.
- **Suggested Fix:** Refresh through the same assembly as the import, or persist the X/time/slice column in the link's placement and write it on refresh. Test that import followed by refresh of an unchanged file is a no-op for every archetype and subcolumn mode.

### CB-1430 — A linked Excel table without a header row loses its first data row on refresh
- **Severity:** `P1`
- **Location:** `crates/format-xlsx/src/xlsx/targets.rs:369` (`extract_xlsx_typed_grid`); `crates/engine/src/cmd/table/import/interchange.rs:576`; `crates/engine/src/cmd/table/import/paste_link.rs:382`
- **Evidence:** For `headerRowCount="0"` tables extraction uses `effective_header_rows = 0` and prepends no header row, but the persisted link keeps `header_rows ≥ 1` with `propagate_title_header = true`, so the pipeline promotes the first data row to titles. Reproduced: three rows `1,2,3 / 10,20,30 / …` become two rows with column titles `1`, `10`, `100`, `7`; no warning.
- **Trigger / Impact:** Link any Excel table whose header row is switched off, then refresh: *n* drops by one in every column.
- **Suggested Fix:** Return the effective header count from extraction and drive `propagate_title_header` from it at import, paste, refresh and relink.

### CB-1431 — `row_match` on a linked workbook with row titles filters the wrong column on refresh and empties the table
- **Severity:** `P1`
- **Location:** `crates/engine/src/dag/links.rs:735` (`refresh_single_region`); `crates/format-xlsx/src/xlsx/targets.rs:441`; `crates/transform/src/import.rs:750` (`apply_stage2_row_match`)
- **Evidence:** At import `row_match.column` counts the row-title column; on refresh that column has already been stripped, so the same index points one column to the right. Reproduced: `Id,Grp,V` with `has_row_titles` and `row_match {column:1, equals:"y"}` imports `V = 2, 4`; refreshing the unchanged file leaves both cells empty (`rows_after: 0`, `warnings=[]`).
- **Trigger / Impact:** Refresh silently clears the data, or keeps the wrong rows when the neighbouring column happens to match.
- **Suggested Fix:** Apply `row_match` before stripping row titles, or rebase the persisted index. Warn when a refresh takes a populated region to zero rows.

### CB-1432 — Row titles are written unfiltered, so they label the wrong rows after a filter
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/import/provenance.rs:152` (`apply_row_titles_to_sheet`); callers in `crates/engine/src/dag/links.rs`, `relink.rs`, `import/mod.rs`
- **Evidence:** Titles are split off before the pipeline, then written from the region's first row without following the rows the pipeline dropped. Reproduced with `table.pasteLink`: rows `r1..r4 = 1..4` with `decimate_every_k: 2` place values `1, 3` beside titles `r1, r2` (should be `r1, r3`). With `propagate_title_header: false` the header occupies row 1 and all titles are one row off (`r1` labels the header text). Titles past a shrunken range are also kept: after the source shrank to one row, `r2` and `r3` remained beside empty cells.
- **Trigger / Impact:** Subject or sample identifiers sit beside another subject's values.
- **Suggested Fix:** Carry titles through the pipeline as a parallel column (as `row_headers` already is), and clear the titles of rows the region no longer owns.

### CB-1433 — Error cells and other extraction warnings are dropped when pasting, relinking or refreshing a link
- **Severity:** `P2`
- **Location:** `crates/format-xlsx/src/xlsx/targets.rs:114` (`XlsxExtractedGrid::warnings`); `crates/engine/src/dag/links.rs` (`resolve_refresh_source`)
- **Evidence:** Nothing outside the format crate reads the `warnings` of the extracted grid. Reproduced: with a `#DIV/0!` cell in the workbook, plain import warns (`1 error cell(s) (first: B3=#DIV/0!)`); `table.pasteLink` and a refresh return `warnings=[]` and store the text `#DIV/0!` in the cell.
- **Trigger / Impact:** A value that turns into an Excel error disappears from the analysis on refresh, and *n* falls without notice.
- **Suggested Fix:** Return the extraction warnings from the resolver and append them to the command outcome (pitfall #10).

### CB-1434 — Drawing a linked sheet hashes the whole linked file on every frame
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/external_links.rs:73` (`resolve_external_link_display_path`); callers `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:135`, `crates/ui-egui/src/egui_shell/data_grid/linked_regions.rs:81`
- **Evidence:** Traced. To learn whether the project-relative candidate exists, the helper calls `FileFingerprint::capture`, which opens the file and computes its SHA-256 (`crates/platform/src/fs/mod.rs:120`). The bottom banner and the link chips call it for each external region while painting, with no cache. `snapshot_authorized_external_link_fingerprints` and the focus probe also hash every linked file on the UI thread.
- **Trigger / Impact:** In a saved project, each frame reads and hashes the full workbook (up to the archive limit) at least twice per linked region. Large files or network shares make the window stall (pitfall #20).
- **Suggested Fix:** Use a metadata existence check and cache the authorization state by document revision and grant set.

### CB-1435 — Saving or importing hides the "linked file changed" banner although the data was not refreshed
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/app_commands.rs:461` (`finish_ui_command_execution`); `crates/ui-egui/src/app_methods.rs:93`
- **Evidence:** Traced. `project.save`, `table.importCsv`, `table.importXlsx`, `table.pasteLink`, `table.relinkSource` and any `project.recalculate` (also without `include_external_links`) re-baseline the fingerprints of all authorized files and clear `changed_files`.
- **Trigger / Impact:** A colleague updates the workbook, the banner appears, the user presses Save: the banner is gone for good and the project keeps old values that look current.
- **Suggested Fix:** Re-baseline only the files a command actually read.

### CB-1436 — `{{file:name}}` and the other file hooks are never resolved in graphs, layouts or exports
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/scales/template_hooks.rs:36` (`resolve_template_hooks_with_context`); `crates/ui-egui/src/egui_shell/info_view.rs:580`
- **Evidence:** Traced. The context-taking resolver and `FileHookContext` have no caller outside chart-core's own tests; every render path uses `resolve_template_hooks`, which passes `None`, and the module's test states that path hooks then remain literal. `docs/file-formats.md:99` says the tokens are resolved at render and export time, and the Info sheet offers "Copy {{file:name}}". `{{file:saved_date}}` returns nothing even in the Info preview (`info_view_refs.rs:321`).
- **Trigger / Impact:** A user pastes the offered token into a figure title and the exported figure prints `{{file:name}}`.
- **Suggested Fix:** Pass a `FileHookContext` from the host through the render and export entry points; until then remove the copy action and correct the document.

### CB-1437 — "Unlink Region" removes every link on the sheet, and can act on a sheet that is not active
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/ui_commands.rs:214` (`dispatch_ui_links_unlink_region`); `crates/ui-egui/src/control_io/host_routing/command_routes.rs:139` (`resolve_linked_sheet_id`); `crates/engine/src/cmd/table/exclude_clear.rs:570`
- **Evidence:** Traced. The menu command sends no `region_id`, and `table.clearCells {unlink:true}` without one runs `linked_regions.clear()`, internal links included. If the active sheet has no link, the route picks the first sheet in the project that has one. `ui.links.relinkExternal` uses the same fallback and reaches only the first external region.
- **Trigger / Impact:** With several linked regions, one click freezes them all; on an unlinked sheet, the click detaches another sheet's links out of sight. Undo restores them.
- **Suggested Fix:** Use the region under the selection, ask when there are several, and disable the command when the active sheet has no link.

### CB-1438 — Sheet-scoped defined names always resolve to the first match
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/preview_eval.rs:257`; `crates/engine/src/cmd/table/import/interchange.rs:493`; `paste_link.rs:292`; `relink.rs:121`
- **Evidence:** Every shorthand builds `XlsxLinkTarget::DefinedName { scope_sheet: None }`, and `table.importXlsx` has no parameter for the scope. Reproduced: a workbook with `Vals` scoped to `Plain` and to `Run2` lists both targets, but importing `Vals` always reads `Plain`; `scope_sheet` is rejected as an unknown field. Only a raw `link_spec` can express it.
- **Trigger / Impact:** Copying a worksheet in Excel duplicates its names per sheet. Picking the second entry in the import dialog reads the first sheet's data.
- **Suggested Fix:** Carry `scope_sheet` through the picker, the command parameters and the relink dialog; fail when an unscoped name is ambiguous.

### CB-1439 — Defined names on sheets such as `Sheet1 (2)` are not offered and cannot be linked
- **Severity:** `P2`
- **Location:** `crates/format-xlsx/src/xlsx/targets.rs:498` (`parse_single_area_formula`)
- **Evidence:** The parser rejects any reference that contains `(`, `,` or `[` before it looks at quoting, so a quoted sheet name with one of these characters is treated as a formula. Reproduced: `'Run (2)'!$A$1:$D$4` gives "defined name `Paren` not found".
- **Trigger / Impact:** Excel names copied sheets `Name (2)`, so their named ranges are missing with a misleading error.
- **Suggested Fix:** Parse the quoted sheet name first and apply the character checks to the range part only.

### CB-1440 — An unreadable linked workbook aborts the whole recalculation
- **Severity:** `P3`
- **Location:** `crates/engine/src/dag/links.rs` (`resolve_refresh_source`, `Err(err) => return Err(..)`)
- **Evidence:** Missing files, unauthorized paths, missing targets and uncached formulas each become a warning with cached cells kept. A workbook that fails to parse is returned as an error instead. Reproduced: `project.recalculate` fails with `invalid ZIP archive` and names neither the file nor the region.
- **Trigger / Impact:** One half-written or damaged file blocks the refresh of every other link.
- **Suggested Fix:** Treat read and parse failures as a per-region warning with the path.

### CB-1441 — Save As to a distant folder keeps the old relative path, which then shadows the real file
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/provenance.rs:85` (`refresh_external_link_relative_paths`)
- **Evidence:** The slot is only overwritten when a new relative path of at most three parent hops exists; otherwise the old one stays. Refresh prefers the relative candidate. Reproduced: after saving five folders away, with another `w.xlsx` beside the project, refresh targeted that file and reported it as unauthorized instead of reading the authorized original.
- **Trigger / Impact:** A valid link stops refreshing, and the approval prompt offers a different file with the same name.
- **Suggested Fix:** Store `None` when no relative path can be computed.

### CB-1442 — A dismissed "linked file changed" banner returns at every refocus
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/app_methods.rs:108` (`probe_authorized_external_links_on_focus`)
- **Evidence:** Traced. The probe keeps the old baseline and sets `dismissed = false` whenever the file still differs, although the dismiss action is documented as lasting until the next detected modification.
- **Trigger / Impact:** The banner reappears each time the window regains focus five seconds or more after the last probe.
- **Suggested Fix:** Remember the fingerprint that was dismissed and reopen only when it changes.

### CB-1443 — Link provenance constants overwrite user values and can name a sheet that was not read
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/provenance.rs:113` (`upsert_external_source_info_constants`); `crates/engine/src/cmd/table/import/interchange.rs:636`
- **Evidence:** Traced. Recording is on by default for links and replaces any existing `Source File` / `Source Location` constant; two links on one sheet overwrite each other. A non-link import with `record_source_constants: true` and no named sheet records `Sheet1` whatever the workbook's sheet is called. `LinkedDataRegion::last_refreshed_at` is persisted but never written.
- **Trigger / Impact:** Hand-entered metadata is lost, and the Info sheet can state a wrong source.
- **Suggested Fix:** Leave user-entered values alone, take the location from the sheet actually read, key constants per region, and set or remove `last_refreshed_at`.

#### Coverage: live `.xlsx` links
- Read: `link_types.rs`, target extraction, paste/relink/refresh/provenance, path authorization, v14→v15 migration, the external-link dialogs, focus probe and host routes.
- Checked and refuted: older releases refuse v15 files; `.cbtemplate` export strips external links; desktop Save refreshes relative paths; external files are read only on explicit refresh; uncached formulas keep cached cells.
- Not reviewed line by line: the import wizard stage widgets and the new tests' assertion strength.

#### Interop, images and imported table metadata (`561c8d7e` / #616, `e9b4a638` / #632)

### CB-1444 — Projects holding a large progressive or CMYK JPEG saved by 0.3.0 no longer open
- **Severity:** `P1`
- **Location:** `crates/format-core/src/image_asset.rs:168` (`validate_image_asset_parts`); `crates/doc/src/image_probe.rs:304` (`probe_jpeg`); `crates/format-core/src/archive/validation.rs:133`
- **Evidence:** The new header pre-check charges progressive and CMYK JPEGs for decoder working memory against the unchanged 64 MiB output limit, and runs on every stored asset at open, where one failure aborts the whole load. Reproduced with two real files (4000×3000 progressive, 3000×3000 CMYK): `v0.3.0` ingests, saves and reopens both projects; at `66bcaf8d` both fail with `failed header pre-check: image/jpeg estimated decode size 72064000 bytes (4000x3000) exceeds limit 67108864 bytes`. The TIFF compression allowlist and the stricter JPEG marker walk apply at the same point (traced only).
- **Trigger / Impact:** Insert a 12-megapixel progressive photo in 0.3.0, save, upgrade: no table, analysis or figure in the project can be reached. The file itself is undamaged and still opens in 0.3.0. Inserting such a photo is refused too.
- **Suggested Fix:** Keep the strict budget at ingest and before decoding, but on open keep the asset, warn, and draw a placeholder. Give working memory its own, larger limit. Test with a real progressive file written by 0.3.0.

### CB-1445 — Imported format metadata makes average-bins pruning (and other shape-changing transforms) fail
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/prune.rs:63` (`PruneMethod::AverageBins`); `crates/transform/src/ops/math.rs` (`retain_single_xy_dataset`); `crates/doc/src/links.rs:221` (`DataSheet::validate`)
- **Evidence:** The transform clones the source sheet with its new `format_metadata`, shortens the rows, then validates; only `plate_well_origins` is cleared. Reproduced: `prune_rows` with `average_window: true` on a 24-row XY table with X-error metadata fails with `format_metadata.x_error_cells exceeds table row count`. The Scatchard path is the same pattern, traced only.
- **Trigger / Impact:** Tables imported from `.prism` files or `.pzfx` files that carry alignments, date errors or elapsed-time labels cannot be binned; the same import worked in 0.3.0.
- **Suggested Fix:** Clear or remap `format_metadata` wherever an operation changes the table shape.

### CB-1446 — Imported format metadata stays on the old rows after inserting or sorting rows
- **Severity:** `P2`
- **Location:** `crates/doc/src/links.rs:594` (`shift_rows_down`), `:633` (`permute_rows`)
- **Evidence:** Exclusion notes and plate origins are remapped; `format_metadata` (X errors, time labels, alignments, scientific and section-title ranges) is not. Reproduced for insertion: after `table.insertRows {at_row: 0}` the first stored X error is still at row 0. Sorting and column edits traced only.
- **Trigger / Impact:** X errors and date labels are saved against the wrong observations. Nothing displays them yet, so the harm is latent, but it is persisted in the project.
- **Suggested Fix:** Remap it beside its two peers, or drop the row-bound parts on reorder (pitfall #18).

### CB-1447 — X errors from `date_se` columns are stored but neither used nor reported
- **Severity:** `P2`
- **Location:** `crates/format-archive/src/import/external.rs` (`extract_xy_x_subcolumns`); `crates/format-archive/src/export/preflight.rs:122`; `crates/format-pzfx/src/export.rs` (`collect_sheet_metadata_preflight_notes`)
- **Evidence:** Traced. 0.3.0 warned that the secondary `date_se` column was not represented. The warning was removed and the values moved to `x_error_cells`, which no table view, graph, analysis or exporter reads. The export preflights do not list the field.
- **Trigger / Impact:** Imported X errors are invisible with no notice, and exporting drops them silently (pitfall #10).
- **Suggested Fix:** Warn that the values are kept but not shown or used, and add the field to both preflights.

### CB-1448 — File-format reference omits two persisted schema v15 fields
- **Severity:** `P3`
- **Location:** `docs/file-formats.md:97`
- **Evidence:** `DataSheet.format_metadata` and `InfoSheet.alert_text` appear in `docs/schemas/document.schema.json` and nowhere else under `docs/`.
- **Trigger / Impact:** The canonical format reference is incomplete.
- **Suggested Fix:** Add both with their meaning and bounds.

#### Coverage: interop, images and imported table metadata
- Read: `table_format.rs`, `image_probe.rs`, `image_asset.rs`, and the import/export diffs of `format-archive`, `format-pzfx`, `format-core` and `format-xlsx`.
- Checked and refuted: swapped fields in the context-struct refactors; importer metadata exceeding table bounds; missing schema bump; probe overflow or unbounded scans; dropped import warnings in the `.prism`, `.pzfx` and `.xlsx` engine paths.
- Open: `.pzfx` title colours now import as colour tags, and dark-mode legibility and every title consumer were not checked; cosmetic cell attributes now count toward a 65,536-range budget that fails the import when exceeded, and no realistic file was shown to reach it.
- Not reviewed: most test bodies in `crates/format*`; CLI and MCP import wrappers beyond a search.

#### Numerics and analysis dialogs (`3e23b677` / #633, `860360ad` / #626, `18e19558` / #620, `15958f62` / #623)

### CB-1449 — Preselected-pair picker compares different cells than the ones chosen on three-way ANOVA
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/factorial_mv.rs:256` (`collect_factorial_cell_labels`); `crates/stats-anova/src/sheet/factorial/grouped.rs:688`, `:755`
- **Evidence:** The picker numbers cells `row * columns + column`; the three-way kernel uses radices `[2, 2, rows]`, that is `column * rows + row`. The picker never checks `three_way`. Reproduced on the kernel side: for a 4-column, 3-row table, pair `(0, 1)` — which the picker labels "Row 1 / Col 1" vs "Row 1 / Col 2" — returns `A1:B1:Row 1 vs. A1:B1:Row 2`. The picker's labels are from reading.
- **Trigger / Impact:** The dialog yields a valid-looking *P* value for a contrast the user did not pick, adjusted over the wrong family; only the result row label shows it. `P2` rather than `P1` because no dialog control creates a three-way design, so it needs an analysis made by automation.
- **Suggested Fix:** Export one flat-cell-index helper from the kernel crate and use it in both places.

### CB-1450 — Preselected-pair picker shows anonymous "Cell 1" to "Cell 6" for Multiple Variables designs
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/factorial_mv.rs:263`
- **Evidence:** Traced. Every table type except Grouped falls back to six generic labels, while the kernel indexes the real factor-level combinations.
- **Trigger / Impact:** Users cannot tell which cells a pair compares; cells past the sixth cannot be chosen; a 2×2 design offers cells 5 and 6, which the engine rejects.
- **Suggested Fix:** Build labels from the ordered factor levels, or disable the mode with a reason.

### CB-1451 — A parameter-ordering constraint makes the whole fit fail when comparing with a simpler equation
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/comparison.rs:130` (`filter_config_rules_for_alt_model`)
- **Evidence:** Per-parameter rules are filtered to those the alternative model has; relational constraints are not. Reproduced: `two_phase_decay` compared with `one_phase_decay` by AICc converges, and adding `KFast > KSlow` turns the run into `Unknown parameter KFast in relational constraint`. The primary fit is lost as well, because only errors named `comparison` are downgraded. The kernel gap predates 0.3.0; #633 made it reachable from the dialog, which leaves OK enabled.
- **Trigger / Impact:** The ordinary "one or two phases?" question fails as soon as the phases are ordered.
- **Suggested Fix:** Also drop constraints whose parameters are absent from the alternative model, and state in the result that they were dropped.

### CB-1452 — "Save to Library" silently clears the open fit's constraints and fixed values
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/user_equations.rs:83` (`apply_loaded_user_equation_to_modal`), called at `:154`
- **Evidence:** Save reuses the Load helper, which clears parameter rules, relational constraints and their drafts. Reproduced for a relational constraint: one before Save, none after, no error or notice. Parameter rules are cleared on the adjacent line.
- **Trigger / Impact:** Fix `Bottom = 0`, save the equation, press OK: the fit runs unconstrained and reports different estimates.
- **Suggested Fix:** On Save update only the id, name, category and `equation_id`; clear rules only on Load.

### CB-1453 — Columns named "Dependency …" show small results as `0.0000`
- **Severity:** `P2`
- **Location:** `crates/doc/src/result/rounding.rs:53` (`classify_diagnostic_fixed_label`)
- **Evidence:** The four-decimal rule for fit diagnostics matches label text in every result tab, including user-supplied column titles. Reproduced: in a descriptive-statistics tab a column titled `Dependency score` gets four fixed decimals for the value `3.2e-5`, and its neighbour `Control` gets none. Names containing `Hougaard` or `|g1|` match too.
- **Trigger / Impact:** Small non-zero statistics display as `0.0000` on screen and in the results report. Stored and exported values are unaffected.
- **Suggested Fix:** Apply the rule only to the nonlinear-parameters tab.

### CB-1454 — Normalize dialog hides a custom 0% anchor
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/normalize.rs:126` (`render_normalize_body`)
- **Evidence:** Traced. The "(Custom: …)" label for the 0% anchor moved inside the branch that has just set the choice, so its condition can never hold. The 100% block below it was converted correctly.
- **Trigger / Impact:** Editing an analysis with a custom 0% anchor shows three unselected options and no hint of the active value, inviting an accidental overwrite.
- **Suggested Fix:** Move the label out of the click branch, as in the 100% block.

### CB-1455 — Removing a row-filter rule leaves it active in the filter formula
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mv_filter.rs:300`
- **Evidence:** Traced. Remove deletes the rule from the list but does not rebuild the formula, which is what the analysis uses. When the last rule goes, so does the only Apply Rule button.
- **Trigger / Impact:** Rows stay filtered by a rule no longer shown. The formula text still shows it, but nothing says the two differ.
- **Suggested Fix:** Rebuild the formula when it still equals the one generated from the rules; otherwise mark it as differing.

### CB-1456 — Overwriting a library equation from the dialog erases its description and origin
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/user_equations.rs:137`; `crates/engine/src/services/equation_library.rs:398`
- **Evidence:** Traced. The dialog sends neither the description nor the built-in origin, and the store replaces the whole entry.
- **Trigger / Impact:** Both fields are lost from the library file.
- **Suggested Fix:** Preserve omitted fields when overwriting.

### CB-1457 — Deleting a library equation has no confirmation and no undo
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/user_equations.rs:352`
- **Evidence:** Traced. One click removes the entry from the user-wide library file, which neither Undo nor Cancel restores.
- **Trigger / Impact:** A misclick loses the equation unless a project still embeds it.
- **Suggested Fix:** Confirm, or offer Restore while the dialog is open.

### CB-1458 — Clearing the PCA parallel-analysis seed turns parallel analysis off
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/factorial_mv.rs:630`
- **Evidence:** Traced. The optional seed doubles as the on/off flag, so an empty field while retyping removes the field and unticks the option.
- **Trigger / Impact:** Component retention falls back to another rule; the only sign is the unticked box.
- **Suggested Fix:** Treat an empty seed as a field error.

### CB-1459 — Comparison-family choices the engine rejects are offered without a warning
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/factorial_mv.rs:508`; `crates/stats-anova/src/posthoc/factorial_families.rs:147`, `:640`
- **Evidence:** Traced. Only Dunnett with preselected pairs is caught in the dialog. The engine also rejects Newman–Keuls and Duncan with preselected pairs, and control or selected-pair targets with the one-factor and single-family modes.
- **Trigger / Impact:** OK is enabled and the analysis then fails; no wrong numbers result.
- **Suggested Fix:** Disable the incompatible choices with a reason.

#### Coverage: numerics and analysis dialogs
- Read: the `fit`, `fit-models`, `stats`, `stats-anova`, `stats-regression`, `transform*` and `methods-report` diffs; the fit, statistics, transform and power dialogs.
- Checked and refuted: length mismatches hidden by the `indexing_slicing` rewrites; swapped arguments in the context structs; rounding leaking into stored or exported values; two-way pair indices with blank rows or column subsets; weakened assertions in the numeric crates.
- Pre-existing, not counted: the methods report prints `<` constraints as `lhs < rhs + margin` while the solver enforces `rhs - margin` (`crates/methods-report/src/describe_regression.rs`); this is now reachable from the dialog and deserves its own check.
- No change in range: `math`, `monte-carlo`, `stats-core`, `stats-power`, `stats-survival`, `stats-categorical`, `stats-multivariate`.
- Not reviewed: accuracy of translated strings; several transform and ANOVA dialog test files.

#### Canvas and page layout (`3be44aa5` / #614, `b7ccaf58` / #613, `18e19558` / #620)

### CB-1460 — Deleting a panel just after nudging it brings the panel back
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/nudge.rs:123` (`flush_pending_nudge`); `crates/ui-egui/src/egui_shell/canvas_view/layout_hud.rs:352`
- **Evidence:** Reproduced at the command level: Arrow then Delete 0.1 s later queues `layout.removePanel` followed by a `layout.setSpec` holding the old item list with the deleted panel at its nudged position. The pending nudge commits the whole array from the document before the delete.
- **Trigger / Impact:** Delete within 350 ms of an arrow key announces a removal, but the panel stays.
- **Suggested Fix:** Drop the pending nudge when its target is deleted, and commit nudges as a change to one item.

### CB-1461 — Deleting a graph annotation just after nudging it moves the next annotation
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view.rs:248` (`on_graph_annotation_removed`)
- **Evidence:** Reproduced that the pending nudge survives the removal. Traced from there: it then commits to whichever annotation took the deleted index, giving it the deleted object's position and, for shapes, tables and images, its size.
- **Trigger / Impact:** An untouched object jumps to where the deleted one was.
- **Suggested Fix:** Clear or re-index the pending nudge in the same function as the other indices.

### CB-1462 — Distribute collapses a grid of panels into overlapping panels
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout/panels.rs:587` (`exec_layout_distribute`)
- **Evidence:** Reproduced: a 2×2 grid at x = 0, 0, 250, 250 (width 200) becomes x = 0, 83.3, 166.7, 250. All items are treated as one row, which gives a negative gap that is not refused, although an explicit negative gap is.
- **Trigger / Impact:** The menu command sends no panel selection, so it breaks any multi-row layout; callouts and images are included. One Undo restores it.
- **Suggested Fix:** Distribute per row or column band, and refuse when the computed gap is negative.

### CB-1463 — Pasting an untouched graph style thickens the target's lines
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph_style_patch.rs:267` (`first_series_line_width_pt`)
- **Evidence:** Reproduced: with no line-width override on either graph, copy and paste sets the target's `data_line_pt` to `1.5`. That raw stored width is the renderer's "inherit" value; the inherited role is 1.0 pt.
- **Trigger / Impact:** Lines go from 1.0 to 1.5 pt, no longer match the donor, and carry an explicit override. This is the default-value sentinel of pitfall #34.
- **Suggested Fix:** Copy role overrides only, or series widths flagged as overridden.

### CB-1464 — Undo just after a nudge undoes the previous edit instead
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/nudge.rs:207` (`check_nudge_flush_triggers`)
- **Evidence:** Traced. Undo does not see the pending nudge, so it reverts the earlier edit; the nudge then commits as a new edit.
- **Trigger / Impact:** The wrong edit is undone and can probably no longer be redone.
- **Suggested Fix:** Treat a pending nudge as a pending edit: Undo cancels it, and save or close flushes it.

### CB-1465 — Pasting a graph style overwrites error-bar styling set on individual series
- **Severity:** `P3`
- **Location:** `crates/doc/src/graph_style_patch.rs:436` (`apply_style`)
- **Evidence:** Traced. Lines and markers respect per-series overrides; error-bar dash, width and cap are written unconditionally, and only for Y bars. `graph.applyStyleFrom` keeps them.
- **Trigger / Impact:** Custom error bars are lost, and X and Y bars can end up different.
- **Suggested Fix:** Set the figure-level roles only.

### CB-1466 — Shift-constrained dragging is pulled off its axis by snapping
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/layout_hud.rs:314`; `crates/ui-egui/src/egui_shell/canvas_view/embedded_objects.rs:262`
- **Evidence:** Traced. The constraint is applied first, then snapping may move both axes.
- **Trigger / Impact:** A horizontal Shift-drag can jump vertically near another object's edge.
- **Suggested Fix:** Discard snaps that leave the constrained direction.

### CB-1467 — Holding an arrow key can create two undo steps
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/nudge.rs:220`
- **Evidence:** Traced. The nudge expires 350 ms after the last key event without checking whether the key is still down.
- **Trigger / Impact:** Occurs only where the system's initial key-repeat delay exceeds 350 ms; one Undo then leaves the object 1 pt off.
- **Suggested Fix:** Do not expire while an arrow key is held.

### CB-1468 — Alt-drag duplication is announced as a move
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/nudge.rs:382`, `:444`
- **Evidence:** Traced. Both duplicate branches use the "moved" announcement, and the layout one names the original.
- **Trigger / Impact:** Screen-reader users are told the original moved.
- **Suggested Fix:** Add a localized "duplicated" message naming the copy.

### CB-1469 — Stepper names for screen readers are partly hardcoded English
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/helpers/layout.rs:645` (`studio_stepper`)
- **Evidence:** Traced. `Decrease` and `Increase` are joined to a localized tooltip.
- **Trigger / Impact:** Mixed-language names in every non-English locale.
- **Suggested Fix:** Use localized format strings.

#### Coverage: canvas and page layout
- Read: style copy/paste, nudging, guide editor, distance guides, layout and graph command diffs, canvas and inspector diffs.
- Checked and refuted: shortcuts firing in text fields; `graph.applyStyle` skipping validation; titles or data bindings carried by style paste; duplicate panel ids; drag offsets under zoom; guides leaking into the document.
- Not settled: whether arrow keys in the series colour popup skip a row (`data_tab/palette.rs:353`, the same mechanism as the Command Palette finding below, not run); whether opening the text editor after Alt-dragging a callout is intended.
- Not reviewed: most of `trailing_studio/table_selection.rs`.

#### Export and rendering (`561c8d7e` / #616, `b7ccaf58` / #613)

### CB-1470 — Strict export refuses healthy figures because notices count as defects
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/mod.rs:366` (`is_informational_export_warning`)
- **Evidence:** Only `custom_bracket_labels` is exempt. Reproduced: `nested_summary_level`, `estimation_plot_ks_median_shift` and `imported_result_provenance` are all refused. Traced: the first is emitted for every nested box or violin graph, including when all groups are large enough.
- **Trigger / Impact:** `strict: true` or `--strict` can never succeed for these figures, and the advice to resolve the issue cannot be followed, so users drop strict mode and lose its real checks.
- **Suggested Fix:** Put a severity on `ChartWarning`, or exempt pure notices and give the low-*n* case its own code.

### CB-1471 — SVG export with embedded fonts drops kerning, ligature and mark-placement tables
- **Severity:** `P3`
- **Location:** `crates/text/src/embed.rs:156` (`subset_sfnt`)
- **Evidence:** Traced. The subset restores only `cmap` and `OS/2`; `GSUB`, `GPOS`, `GDEF` and `kern` are not carried over. 0.3.0 embedded the whole face. Which of these tables the bundled export faces contain was not checked.
- **Trigger / Impact:** With `embed_fonts: true` and live text, spacing may differ from the canvas and other formats. Off by default.
- **Suggested Fix:** Keep the layout tables with a layout-aware subset, or embed the whole face for combining marks and complex scripts.

### CB-1472 — PDF text shaping ignores an exhausted shaping budget
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/text_shaping.rs:71`
- **Evidence:** Traced. Only the error return is checked. The sibling at `crates/text/src/shaping/ot_shape.rs:161` also requires `allocation_successful()`, and an existing test there shows a hostile font returning success with that flag false.
- **Trigger / Impact:** A pathological custom font could give truncated text in a PDF instead of the per-character fallback.
- **Suggested Fix:** Add the same check.

### CB-1473 — `convert --strict` is ignored for `.pzfx` and `.prism` output
- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/cmd_convert.rs:542`
- **Evidence:** Traced. This branch writes the file and returns its dropped-feature warnings without reading the strict flag. The flag is also missing from the CLI catalogue and the reference pages.
- **Trigger / Impact:** A script relying on `--strict` gets a success exit although content was dropped.
- **Suggested Fix:** Refuse before writing when there are warnings, or reject the combination; document the flag.

#### Coverage: export and rendering
- Read: PDF, SVG, PNG, TIFF, EMF and text-crate diffs, export services and dialogs.
- Checked and refuted: TIFF tag order and strip counts; PNG colour type; PDF optional-content balance; swapped fields in the writer refactors; font checksum and `cmap` building; raster export skipping strict checks.
- Not checked: no exported file was opened in an external viewer; clipboard encoding by the operating system; the test diffs `ui_shaping.rs` and `equations_and_overlays.rs`.

#### Platform, live control and MCP (`561c8d7e` / #616, `3be44aa5` / #614, `922934f1` / #618, `b7ccaf58` / #613)

### CB-1474 — On macOS `xtask` no longer compiles on its own, which breaks the pre-commit hook and every documented gate
- **Severity:** `P2`
- **Location:** `crates/platform/Cargo.toml:33`; `crates/platform/src/fs/hardening.rs:98`
- **Evidence:** The new macOS dependency on `rustix` turns off default features and enables only `fs`, but the code converts its error into `std::io::Error`, which needs `std`. Reproduced: `cargo check --locked -p xtask` fails with three `E0277` errors. It compiles beside `curvebook-mcp`, and `cargo check -p curvebook-platform` alone passes too, because other packages switch the feature on; that hides it from larger builds.
- **Trigger / Impact:** On a Mac `git commit` with the repository hook fails, as does any `cargo run -p xtask` gate. The macOS release job runs `cargo run --locked -p xtask -- release-scan` (`.github/workflows/release.yml:393`, `:549`) and should fail the same way; that job was not run.
- **Suggested Fix:** `features = ["fs", "std"]`; tested locally, and it builds. Add a macOS CI step that builds `xtask` alone.

### CB-1475 — Paste Graph Style and Distribute are listed as read-only but change the document
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/host_routing/classify.rs:158`, `:161` (`is_read_only_ui_command`); `apps/curvebook/src/desktop_host/session.rs:84` (`is_pure_ui_command`)
- **Evidence:** Reproduced that both are classified read-only; both handlers run mutating engine commands. The consequences are traced: the desktop host skips the recovery checkpoint for "pure" commands, an atomic batch takes no baseline for them, and the background-task guard lets them through.
- **Trigger / Impact:** After a crash the edit is missing from recovery, and a following native-menu Undo can replay against an earlier edit. A failed atomic batch reports a rollback while keeping the style change. A running background analysis can have its result discarded.
- **Suggested Fix:** Remove both entries, and add a test that runs every listed command and asserts the mutation counter is unchanged.

### CB-1476 — Live MCP clients can keep a stale sheet list after a failed batch or a new project
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/mod.rs:964`, `:912` (`live_tool_result_reports_sheet_change`)
- **Evidence:** Traced. One check still compares with the old name `command_batch`, so `run_command_batch` misses it; the other special-cases only `open_file`, not `create_project`.
- **Trigger / Impact:** No list-changed notice after a non-atomic batch creates sheets and then fails, or when `create_project` is the first change.
- **Suggested Fix:** Compare canonical tool names and include `create_project`.

### CB-1477 — The single-instance handshake sent a reusable secret to any local program that connected
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/single_instance.rs` (`write_hello`)
- **Evidence:** Confirmed by test. The primary sent its fixed `hello` value before any authentication, and a secondary launch accepted any listener that repeated it.
- **Trigger / Impact:** Another local account could collect the value, wait for a descriptor left behind by a crash, and then receive the token and the opened file paths.
- **Fix:** Reuse the challenge-response in `crates/platform/src/control_auth.rs`; neither the token nor any reusable value crosses the socket.

### CB-1478 — The control handshake let a local program test weak custom tokens offline
- **Severity:** `P3`
- **Location:** `crates/platform/src/control_auth.rs` (`from_token`, `server_proof`)
- **Evidence:** Traced. The server returns a keyed proof to an unauthenticated peer, and user-supplied tokens had no minimum length.
- **Trigger / Impact:** A short custom token could be guessed without meeting the retry limits. Generated tokens were unaffected.
- **Fix:** Reject supplied tokens shorter than `MIN_CONTROL_TOKEN_BYTES`.

### CB-1479 — MCP error messages name tools that are no longer listed
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/mod.rs:999`, `:1009`, `:1011`; `crates/mcp/src/protocol/live_resources.rs:267`; `crates/mcp/src/resources.rs:112`
- **Evidence:** Traced. The messages recommend `command_run`, `command_list` and `export`; the advertised names are `run_command`, `list_commands` and `export_file`. The old names still work as aliases.
- **Trigger / Impact:** Clients that check names against the tool list cannot follow the advice.
- **Suggested Fix:** Update the strings and test them against the tool list.

### CB-1480 — A new MCP client blames the token when the desktop app is older
- **Severity:** `P3`
- **Location:** `crates/mcp/src/tools/live_control.rs:529` (`perform_mutual_auth_handshake_with_nonce`), `:942` (`parse_control_error`)
- **Evidence:** Traced against the 0.3.0 source; the version pair was not run. The older app rejects the unknown handshake as unauthorized.
- **Trigger / Impact:** After updating only the CLI, a correct token is reported as wrong.
- **Suggested Fix:** Mention a possible version mismatch.

### CB-1481 — Live `create_project` checks for unsaved changes and discards them in separate steps
- **Severity:** `P3`
- **Location:** `crates/mcp/src/tools/dispatch.rs:124` (`handle_create_project`)
- **Evidence:** Traced. It reads the dirty flag, then sends an unconditional `project.new`.
- **Trigger / Impact:** An edit made in the window between the two requests is dropped although the caller asked for a refusal. Undo normally restores it.
- **Suggested Fix:** Check the condition inside the desktop's own request.

### CB-1482 — `write_staged_sibling` lost its documentation to a private enum
- **Severity:** `P3`
- **Location:** `crates/platform/src/fs/atomic.rs:147`
- **Evidence:** `StageError` was inserted between the doc comment and the function.
- **Trigger / Impact:** The function's contract on naming, permissions and cleanup is attached to the wrong item.
- **Suggested Fix:** Move the enum above the comment.

#### Coverage: platform, live control and MCP
- Read: file hardening and atomic writes, control authentication, live control, single-instance hand-off, menus, batch and export services, MCP protocol and tools.
- Checked and refuted: handshake replay or downgrade; unlimited pre-auth attempts; lost replies at shutdown; the macOS fallback overwriting an existing file; `create_project` bypassing the path policy.
- Pre-existing, not counted: `live_request_blocked_by_background_task` (`apps/curvebook/src/live_control/mod.rs:306`) matches names that are not the wire method names, so those requests are not blocked; copying a deny-delete ACL to a staged file leaves the temporary file behind.
- Not exercised: Windows-only code and native macOS menus.

#### Shell, widgets and import preview (`095f16cf` / #621, `18e19558` / #620, `d192e057` / #617, `a40a024a` / #624)

### CB-1483 — Armed shortcut capture binds the first key typed into the search box
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/preferences.rs:72`; `crates/ui-egui/src/egui_shell/app_modals/preferences_shortcuts.rs` (`apply_captured_shortcut`)
- **Evidence:** Traced. Capture now applies the key at once, does not check for a focused text field, and is not disarmed by clicking into the search or combination field. Bare letters are accepted.
- **Trigger / Impact:** Typing "save" after arming binds `S` to the selected command. Cancel discards it; OK keeps it.
- **Suggested Fix:** Disarm when a text field gains focus.

### CB-1484 — Tab in the Command Palette skips every other stop
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/command_palette/mod.rs:548` (`cycle_palette_focus`)
- **Evidence:** Reproduced: Tab goes from the query to stop 2, then stop 4; Shift+Tab goes to stop 3. egui applies its own focus move on top of the requested one. The existing test passes because it only checks that focus stays inside the palette.
- **Trigger / Impact:** Keyboard users cannot step through the scope filters in order.
- **Suggested Fix:** Reset egui's focus direction after requesting focus, and assert the exact next stop.

### CB-1485 — A spinner's "invalid value" error follows the control to other sheets and dialogs
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/unit_spinners/mod.rs:28` (`scrub_invalid_err_key`)
- **Evidence:** Traced. The message is keyed by widget id only and cleared only by using the same control.
- **Trigger / Impact:** A valid value on another graph is shown in red with an error about text typed elsewhere.
- **Suggested Fix:** Store the owner and value with the message and drop it when either changes.

### CB-1486 — Info buttons under segmented choices are positioned from test-only data
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/form_ctx/choices.rs:655` (`segmented_row`)
- **Evidence:** Traced. Positions come from inspection records, which normal desktop frames do not collect (`apps/curvebook/src/gui_window.rs:641`), so the app uses equal-width slots while tests see exact positions. This is what pitfall #33 forbids. The visible offset was not measured.
- **Trigger / Impact:** In the ANOVA Design tab an info button can sit under the wrong choice.
- **Suggested Fix:** Return the segment rectangles from the control.

### CB-1487 — Edit › Paste is greyed out on graphs and layouts although pasting works there
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/menus/menu_bar.rs:97` (`host_routed_tooltip`)
- **Evidence:** Traced. Paste is enabled only for an editable data table, while Cmd/Ctrl+V and the palette paste canvas objects.
- **Trigger / Impact:** The menu contradicts the shortcut. The former enabled state was no better: on the desktop it pasted into the first data table.
- **Suggested Fix:** Enable it for figure sheets and route it to the canvas paste.

### CB-1488 — The cell-range box is editable but ignored for Excel tables and defined names
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/import_preview.rs:502`; `crates/ui-egui/src/import_state/preview_eval.rs:283`
- **Evidence:** Traced. The enabled state ignores the target mode, while the range is dropped for named targets and the explanatory notice is suppressed.
- **Trigger / Impact:** A typed range has no effect and nothing says so. Preview and import agree, so no wrong data is imported.
- **Suggested Fix:** Disable the box in those modes with a reason.

### CB-1489 — The `.xlsx` preview parses the workbook twice per option change
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/import_state/preview_eval.rs:308` (`compute_xlsx_preview`)
- **Evidence:** Traced. A second extraction runs on the interface thread only to obtain formula counts. Cost not measured.
- **Trigger / Impact:** Extra delay while editing options on large workbooks.
- **Suggested Fix:** Return the counts from the import report.

### CB-1490 — A treatment group can have the same colour as positive controls on the plate map
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/plate_editor.rs:115` (`group_color_index`), `:955`
- **Evidence:** Traced. Controls use palette slot 3; group names hash to any slot except 0, at the same tint.
- **Trigger / Impact:** About one group name in seven looks identical to controls; tags and tooltips still differ.
- **Suggested Fix:** Reserve slot 3, or give controls a pattern.

### CB-1491 — New interface text bypasses translation
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/linked_regions.rs:43`; `crates/ui-egui/src/egui_shell/import_preview.rs:503`; `crates/ui-egui/src/egui_shell/unit_spinners/mod.rs:192`; `crates/ui-egui/src/egui_shell/plate_editor.rs`; `crates/ui-egui/src/egui_shell/form_ctx/mod.rs:52`
- **Evidence:** Traced. Link prompts, range reasons and spinner errors are English literals, and numeric-error text for three languages is written in Rust instead of the catalogue.
- **Trigger / Impact:** Mixed-language dialogs that the translation gates cannot see.
- **Suggested Fix:** Move the strings to catalogue keys.

### CB-1492 — The UI command table is exempt from formatting and lost its field documentation
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/menus/ui_commands.rs:49`
- **Evidence:** `#[rustfmt::skip]` was added to the registry, and doc-comment lines in the file fell from 11 to 1, including those on `HeadlessReach`. The file is 1,113 lines against a ceiling of 1,200.
- **Trigger / Impact:** Contributors must choose a `HeadlessReach` variant without its explanation. Maintainability only.
- **Suggested Fix:** Move the types to a sibling module with their docs and drop the skip.

#### Coverage: shell, widgets and import preview
- Read: `ui-kit`, `ui-nav`, `ui-state`, dock, palette, welcome hub, gallery, plate editor, import preview, menus, dialogs.
- Checked and refuted: Clone Options keys reaching the Welcome hub; progress dialog losing cancel or reduced motion; swapped fields in the refactors; German shortcut names; unsaved-changes prompt after the `file.new` change.
- Not checked: rendered appearance (contrast, clipping); added test bodies beyond the palette and progress tests.

#### Tests, tooling and documentation (`c37299ef` / #627, `561c8d7e` / #616, `3e23b677` / #633, `18e19558` / #620)

### CB-1493 — Scripts using the old fit tab titles now fail
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/helpers.rs:310` (`select_result_tab`)
- **Evidence:** Traced. #627 changed titles such as "Best-fit values" to "Best-Fit Values", and this lookup is case-sensitive.
- **Trigger / Impact:** `sheet.extractResultTab` and `table.pasteLink` with an old title return `NotFound`. Ids and saved links still work.
- **Suggested Fix:** Ignore ASCII case when comparing titles.

### CB-1494 — Result-tab titles are re-cased in some places only
- **Severity:** `P3`
- **Location:** `crates/transform-curve/src/spline/execute.rs:242`; `crates/methods-report/src/describe_regression.rs:748`; `crates/i18n/locales/catalog.tsv:1020`
- **Evidence:** Splines still emit "Interpolated unknowns" while fits emit "Interpolated Unknowns"; the report and checkbox still say "Cleaned data".
- **Trigger / Impact:** The same tab has two spellings. Cosmetic.
- **Suggested Fix:** Update the three strings.

### CB-1495 — The control-protocol reference omits challenge-response sign-in
- **Severity:** `P3`
- **Location:** `docs/reference/automation/control-and-batch.md`
- **Evidence:** `auth_challenge` appears nowhere under `docs/`, although the transport accepts it.
- **Trigger / Impact:** Client authors cannot find the form that keeps the raw token off the socket.
- **Suggested Fix:** Document both methods with one example.

### CB-1496 — Roadmap and status pages are out of date
- **Severity:** `P3`
- **Location:** `docs/STATUS.md:17`, `:30`; `docs/ROADMAP.md:5`, `:125`, `:134`, `:158`
- **Evidence:** The schema version is 15; the status page and roadmap baseline say v14. `R34.10`, `R34.13` and `R35.1` are on `main` with every box ticked but still read "in progress".
- **Trigger / Impact:** Finished work looks claimed, and the live-health page states a wrong version.
- **Suggested Fix:** Correct the version and close the finished items.

### CB-1497 — Unreleased notes and guides miss schema v15 and new features
- **Severity:** `P3`
- **Location:** `docs/release/unreleased-notes.md:7`; `docs/reference/using-the-app.md:74`; `docs/reference/automation/mcp.md:88`
- **Evidence:** The notes describe only the v14 change and mention neither v15 nor live `.xlsx` links. The Arrange row omits distribution, and the containment text names delimited files only.
- **Trigger / Impact:** If released as is, users sharing files with 0.3.0 colleagues are not warned that 0.3.0 refuses v15 files.
- **Suggested Fix:** Add a v15 "Action needed" item, the new features, and `.xlsx` in the containment text.

### CB-1498 — Some new tests do not check the feature they are named for
- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/human_wf_suite/human_wf_user_equations_and_options.rs:398`; `crates/ui-egui/tests/ui_shell_suite/toolbar_icons_and_labels.rs:596`
- **Evidence:** The factorial workflow compares only `MS residual`, which does not depend on the comparison family or chosen pairs, and it has no missing cell and switches REML off. The split-button test skips any pair whose controls are not found.
- **Trigger / Impact:** The options could stop working with the tests still green (pitfalls #7, #25).
- **Suggested Fix:** Compare an adjusted *P* value, add a missing cell with REML on, and require every button pair to be seen.

### CB-1499 — The live-Excel workflow test never calls `finish()`
- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/human_wf_suite/xlsx_live_link_wf.rs:93`
- **Evidence:** It ends with `Ok(())`, so the up-to-date, background-panic, locale and paint-budget checks do not run. Pitfall #7 requires the call.
- **Trigger / Impact:** Stale or failed downstream results after relinking would go unnoticed.
- **Suggested Fix:** End with `run.finish()`.

### CB-1500 — The visible-control sweep accepts any wide rectangle for radio buttons
- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/ui_shell_suite/gui_sanity_sweeps.rs:889` (`shape_has_visible_affordance`)
- **Evidence:** Traced. The new radio rule has no maximum width, so a painted row behind an invisible radio passes. No control that is wrongly passed today was found.
- **Trigger / Impact:** The sweep can miss the defect it exists for (pitfall #16).
- **Suggested Fix:** Accept a wide rectangle only when it is the shared track of several radios.

### CB-1501 — Two English strings changed without their translations
- **Severity:** `P3`
- **Location:** `crates/i18n/locales/catalog.tsv:1502`, `:2659`
- **Evidence:** Other languages still name a "model / link field", and most still show the internal id `(info.setConstant)` in a tooltip.
- **Trigger / Impact:** Outdated button name and an engine command id visible to users.
- **Suggested Fix:** Remove the id and retranslate the button.

#### Coverage: tests, tooling and documentation
- Read: the `xtask` and packaging diffs, documentation diffs, every changed-test hunk with removed lines, and the new link, target, metadata and workflow tests. Scripted checks covered catalogue structure, schema keys, and removed or ignored tests.
- Checked and refuted: gates failing open after the indexing rewrites; loosened baselines; deleted or ignored tests; renamed MCP tools breaking old callers; removed catalogue keys still in use.
- Pre-existing, not counted: six tests in `human_wf_import_export.rs` also omit `finish()`; `docs/evidence/overview.md` still says schema v13.
- Not reviewed: many added-only test bodies; translations outside Danish, German, Spanish and French; PowerShell scripts were read, not run.

_Wave method: eight area reviews by reading, then each recorded finding was re-checked against the source or by a throwaway test. The full test suites, linters and hosted CI were not run for this wave, and the desktop app was not driven by hand._

_Remediation: every finding in this wave is fixed in the pull request that records it, except `CB-1477` and `CB-1478`, which were first withheld and are fixed in a later change._

### Audit wave `66bcaf8d..ba7c061d` (Passes 1–4)

_Line numbers in this wave refer to `ba7c061d`. Scope: every non-moved line added or changed in the eight commits after `66bcaf8d`: `bb6e4b23` (#635), `946341ed` (#638), `a24226ba` (#637), `15e75692` (#636, including whether each `CB-1429`–`CB-1501` fix is complete), `3106c5dc` (#640), `fd0a12d9` (#641), `29328652` (#642) and `ba7c061d` (#639). An incomplete fix is recorded as a new finding. Findings are appended as each area is verified; until a coverage note appears below, the wave is in progress._

#### Local handshakes (`29328652` / #642)

- Coverage: `apps/curvebook/src/single_instance.rs`, `crates/platform/src/control_auth.rs` and every caller of `ControlAuth::from_token` read in full, all four passes. `CB-1477` and `CB-1478` are completely fixed: the proof is bound to both nonces and to a role-specific label, the pending challenge is single-use, one deadline covers both lines, and every path that accepts a supplied token applies the minimum length. No new findings.

#### Area: UI and chart remediation, refactor and corpus fetcher (`15e756929` UI side, `a24226ba8`, `bb6e4b237`)

### CB-1510 — The corpus fetcher accepts truncated downloads and rewrites the checksum list from what is on disk
- **Severity:** `P2`
- **Location:** `tools/interop-corpus/scripts/fetch_corpus.py:234` (`download_file`), `:290` (`build_provenance`)
- **Evidence:** `download_file` never compares the bytes received with the manifest's `bytes`. Python's `HTTPResponse.read(amt)` ends quietly when a connection closes early; reproduced on Python 3.15 with a 5-byte body under `Content-Length: 100`. The short file is renamed into place, hashed and written to `provenance.tsv` as `new`. A normal run also replaces the recorded SHA-256 of any cached file that has the right size, and writes both lists even when `fail > 0`, leaving out every row that failed.
- **Trigger / Impact:** A dropped connection, or a cached file altered at equal length, is recorded as good with exit code 0. One failed download removes that file's pinned hash.
- **Suggested Fix:** Require the received size to equal the expected size, check the checksum supplied by the archive's API, refuse to change an existing hash without an explicit flag, and keep the old lists when anything failed.

### CB-1511 — The corpus fetcher can send the archive token to another host
- **Severity:** `P3`
- **Location:** `tools/interop-corpus/scripts/fetch_corpus.py:96` (`validate_https_url`), `:234` (`download_file`)
- **Evidence:** The download URL comes from the manifest, and only its scheme is checked before `Authorization: Bearer <token>` is attached. The standard redirect handler copies all headers except content length and type to the new address, and that address is not checked again, so it may be another host or plain `http`.
- **Trigger / Impact:** With a token set, a host named in an edited manifest, or a redirect target, receives it.
- **Suggested Fix:** Attach the token only for the archive's own host, and use a redirect handler that requires HTTPS and drops the header when the host changes.

### CB-1512 — Incomplete fix of CB-1464: keyboard Undo and Redo still ignore a pending nudge
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs:639`, `:645`, `:695`; `apps/curvebook/src/gui_window.rs:196`, `:216`
- **Evidence:** The menu bar, ribbon and palette now ask `EguiShellViewState::has_pending_edit`, which includes a canvas nudge. The shortcut handler and the native-menu state still ask `trailing_studio.has_effective_pending_edit`, which does not. With an empty undo stack the shortcut therefore queues nothing. For Redo it queues the command, and the frame-end flush then places the nudge ahead of it as a new edit. Save and close are not affected; they commit the nudge first.
- **Trigger / Impact:** Open a saved project, nudge a panel, and press Undo before the 350 ms pause ends: nothing is undone, and the nudge is committed afterwards.
- **Suggested Fix:** Use `has_pending_edit` at all five places, and test the shortcut with an empty undo stack.

### CB-1513 — Incomplete fix of CB-1455: removing the last filter rule can leave a filter active without the notice
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/mv_filter.rs:317-337`
- **Evidence:** Remove rebuilds the formula only if it equals the one generated from the current rules. If it differs, a notice should say so, but the notice is shown only while `filter_rows` is not empty. Editing a rule's value does not update the formula until Apply Rule is pressed, so an ordinary edit is enough to make the two differ.
- **Trigger / Impact:** Apply `Dose > 0`, change the value to 5 without applying, then remove the rule. The formula keeps filtering rows with no rule and no notice; only the formula field shows it.
- **Suggested Fix:** Also show the notice when the rule list is empty after a removal and the formula is not.

### CB-1514 — Roadmap item R35.4 is finished but still reads "in progress"
- **Severity:** `P3`
- **Location:** `docs/ROADMAP.md:31`, `:139-140`
- **Evidence:** `a24226ba8` removed the last baseline entries, yet the item is still listed as claimed and in progress, and its gate-table row remains. This is the pattern of CB-1496.
- **Trigger / Impact:** Finished work looks claimed.
- **Suggested Fix:** Remove the item and its table row.

#### Coverage: UI and chart remediation, refactor and corpus fetcher

- `bb6e4b237` and the production code of `a24226ba8` were read in full; the refactor's call sites use named fields and no changed argument or default was found. For `15e756929` the desktop, chart, PDF, text and UI diffs were read. The reformatted UI command table was compared by script for command IDs only.
- Remediation read as fixed for the UI or chart side: CB-1434–CB-1438, CB-1442, CB-1444, CB-1448–CB-1450, CB-1452, CB-1454, CB-1456–CB-1461, CB-1466–CB-1472, CB-1475, CB-1483–CB-1492, CB-1494–CB-1501. These are the reviewer's verdicts from reading; no tests were run. Incomplete: CB-1455 and CB-1464 (above).

#### Area: new dialogs, donor files and figure controls (`3106c5dc`, `fd0a12d9`, `ba7c061d`)

### CB-1515 — The "versus control" contrast picker uses the wrong control when a fit covers some of the data sets
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/compare.rs:65-69`, `:262-272`, `:304-338`; `crates/fit/src/solver/contrasts.rs:550-551`
- **Evidence:** The picker lists only `spec.selected_data_sets` and stores the position in that list as `control_dataset_index`. The solver looks for the curve whose `data_set_index`, the column index in the source table, equals that number. The column remapper also treats it as a column index.
- **Trigger / Impact:** Fit columns 1, 2 and 3 of a table that starts at 0, and pick the second listed curve (column 2). Position 1 is stored, so column 1 becomes the control. Estimates, signs and *P* values then answer a different question from the one shown in the dialog; only the labels in the result table reveal it. Picking the first listed curve stores 0, and the contrasts are skipped with a checklist note. The workflow test selects all data sets, where the two meanings agree.
- **Suggested Fix:** Carry column index and title together, store the column index, and default to the first selected column. Test with a subset.

### CB-1516 — Cloning or applying a pipeline from another file can bind graphs to unrelated sheets in the open project
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs:781` (`clone_downstream_graphs_from_slice`), `:821` (`clone_downstream_layouts_from_slice`), `:597` (`clone_downstream_results_from_slice`); `crates/engine/src/cmd/sheet/apply_pipeline.rs:408-530`
- **Evidence:** A donor graph is copied if any one of its references is in the cloned family, and only references in `id_map` are rewritten. Its other references keep the donor file's sheet IDs. `project.merge` guards against exactly this with `plan_dangling_host_collision_remap` (`crates/engine/src/cmd/project/io.rs:247`); the donor paths have no such step and no warning. Reproduced: with a donor and an open project that both hold `data-1` and `data-2`, `sheet.clonePipeline` of `data-1` returned a graph whose series point at `data-1-1` and the open project's `data-2`, with an empty warning list.
- **Trigger / Impact:** The donor graph overlays `data-1` and `data-2`. Clone `data-1` into a project that has its own `data-2`, and the new graph plots the open project's unrelated data as the second series. Without such a sheet the reference dangles.
- **Suggested Fix:** For external donors, clone the referenced sheets, or isolate or drop references outside the map and warn. Reuse the merge helper.

### CB-1517 — Pictures are lost when a graph or layout is copied from another file
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs:385` (`clone_family_into_doc`); `crates/engine/src/cmd/sheet/apply_pipeline.rs:450`, `:527`
- **Evidence:** Embedded images refer to `ProjectDocument.image_assets` by ID. Nothing under `crates/engine/src/cmd/sheet` reads or copies that store, while `project.merge` does.
- **Trigger / Impact:** The copied figure and its exports lack the picture.
- **Suggested Fix:** Copy the referenced assets within the existing count and byte limits.

### CB-1518 — The "Axis Stroke" control has no effect on most graphs
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/figure_style_section.rs:205-221`
- **Evidence:** It writes `stroke_roles.axis_pt`. In the chart crates that value is read only for the parts-of-whole axis, a legend stroke, and brackets without a stored width. XY and column axes are drawn with `AxisSpec.stroke_width_pt`.
- **Trigger / Impact:** Setting Axis Stroke to 3 pt on an XY graph is saved but changes nothing on the axes.
- **Suggested Fix:** Let axes without an explicit width inherit `axis_pt`, or hide the control where it is ignored.

### CB-1519 — Custom bracket text from one graph can overwrite every bracket label on another
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/legends_annotations_canvas.rs:504-517`, `:586-596`
- **Evidence:** One draft text and one custom-mode flag serve all graphs. On a graph change they are replaced only if the new graph has a custom label, and the flag is cleared only if it has no brackets. When the text box loses focus the draft is written to every bracket whose label differs, whether or not the user typed anything.
- **Trigger / Impact:** After using custom text on graph A, click into and out of the box on graph B: all of B's star or *P* labels become A's text. On a graph with different custom labels, the same action replaces them all with the first one. The change can be undone, but a wrong significance label can reach a figure.
- **Suggested Fix:** Keep draft and flag per graph, commit only after an edit, and show a mixed state.

### CB-1520 — Leaving the layout row or column label box splits labels at commas and drops blank ones
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/page_layout_grid.rs:294-296` (`parse_comma_labels`), `:361-366`, `:385-390`
- **Evidence:** Labels are joined with `", "`, split on every comma with empty parts removed, and saved when the box loses focus if the result differs. The renderer places labels by position and skips blank ones on purpose (`crates/chart/src/multivariate_layout/layout_sheet.rs:477-481`).
- **Trigger / Impact:** Visiting the box without typing turns `10 µM, 24 h` into two labels, and `["", "Treated"]` into `["Treated"]`, which then labels the first row instead of the second.
- **Suggested Fix:** Use one field per row and column, or an editor that keeps blanks and commas, and commit only after an edit.

### CB-1521 — "Restore Original Defaults" in the export dialog sets a size that distorts the figure
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/modals.rs:492-496`
- **Evidence:** It assigns `ExportFigureState::default()`, a fixed pixel size. Opening the dialog afterwards calls `seed_from_sheet` to match the figure's shape; Restore does not. The rasterizer scales width and height independently (`crates/render/src/rasterizer/session.rs:138-139`).
- **Trigger / Impact:** Restore, then export a PNG: any figure whose shape is not 3:2 is stretched. A portrait page comes out far too wide.
- **Suggested Fix:** Call `seed_from_sheet` after restoring.

### CB-1522 — Spaces cannot be typed in the retrodesign source field
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/power_studio/retrodesign.rs:274-299` (`render_source_input`)
- **Evidence:** The text is rebuilt from the saved state each frame, and every change saves `draft.trim()`, so a trailing space is gone before the next key.
- **Trigger / Impact:** "Smith 2020" is stored as "Smith2020". Tests insert the text in one step and miss it.
- **Suggested Fix:** Keep the raw text while editing and trim on commit.

### CB-1523 — Enter does not load a donor file, and OK can use a different file from the one shown
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/donor_picker.rs:187`; `crates/ui-egui/src/egui_shell/welcome_hub/gallery/clone_pipeline.rs:471`
- **Evidence:** Both test `has_focus()` together with Enter after the field has been drawn, but egui 0.38 gives up focus on Enter inside a single-line field, so the test is false. Editing the path does not clear the donor already loaded.
- **Trigger / Impact:** Load one file, type another path, press Enter and then OK: the first file is applied while the box shows the second.
- **Suggested Fix:** Load on `lost_focus()` with Enter, and disable OK while the text differs from the loaded path.

### CB-1524 — Loading a donor file blocks the interface
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/modals.rs:567-607`; `apps/curvebook/src/gui_window/background_task.rs:46-62`
- **Evidence:** The donor archive is read and parsed in the intent handler on the interface thread, and parsed again by the command on OK. `sheet.clonePipeline` runs in the background; `sheet.applyPipeline` and `graph.applyStyleFrom` are not in that list.
- **Trigger / Impact:** A large project, or one on a slow network folder, freezes the window without progress or cancel (pitfall #20). The delay was not measured.
- **Suggested Fix:** Load through the background runner, and offload both commands when `donor_path` is set.

### CB-1525 — Figure-style spinners change a value when the field is only visited, and "Fit Curve" shows the wrong width
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/figure_style_section.rs:54`, `:241-258`; `crates/chart-core/src/figure_style.rs:473-481`
- **Evidence:** Stroke roles step by 0.25 but use one decimal, and the field saves its rounded text when it loses focus. Separately, the fit-curve field shows `fit_curve_pt` (1.5 by default) while XY fits are drawn with `resolve_xy_fit_curve_pt()`, which gives 1.75.
- **Trigger / Impact:** A 1.25 pt line loses its second decimal after a click in and out. Entering 1.5 for an XY fit is ignored because the field already shows 1.5.
- **Suggested Fix:** Use two decimals for strokes, save only edited text, and show the XY value on XY graphs.

### CB-1526 — Style and clone previews can describe the wrong donor
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/apply_style.rs:281-310`; `crates/ui-egui/src/egui_shell/welcome_hub/gallery/clone_pipeline.rs:215-222`
- **Evidence:** The style preview is cached by path and graph ID, not by load. The clone summary looks up an external donor's sheet ID in the open project.
- **Trigger / Impact:** Reloading a donor that changed on disk keeps the old preview. The clone summary omits the replicate override or describes an unrelated table with the same ID.
- **Suggested Fix:** Add a load counter to the key, and build the summary from the loaded donor.

### CB-1527 — Retrodesign for a range of effects reports the midpoint without saying so
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/power_studio/retrodesign.rs:117`, `:305`, `:429`
- **Evidence:** The sidebar, readout strip and graph marker use `range_points[len / 2]` under the label for the planned design. The exaggeration axis stops at 10 without marking clipped values.
- **Trigger / Impact:** The headline Type S and exaggeration look better than at the low end of the range the user entered. The range table is correct.
- **Suggested Fix:** Name the assumed effect beside each readout or show the span, and mark clipped values.

### CB-1528 — Incomplete fix of CB-1491: new dialog text bypasses the translation catalogue
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/form_ctx/mod.rs:52-59`; `crates/ui-egui/src/egui_shell/power_studio/retrodesign.rs:537-575`; `crates/ui-egui/src/egui_shell/welcome_hub/gallery/clone_pipeline.rs:210`, `:233-243`; `crates/ui-egui/src/egui_shell/intents/executors/modals.rs:573`
- **Evidence:** A new numeric message has its German, Spanish and French text written in Rust, and the retrodesign legend and the clone and donor messages are English literals.
- **Trigger / Impact:** Dialogs mix languages, and the translation gate cannot see it.
- **Suggested Fix:** Move the strings to catalogue keys.

### CB-1529 — The clone-override test checks a test-only copy that contradicts the shipped rule
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/welcome_hub/gallery/clone_pipeline.rs:122-160`; `crates/ui-egui/src/egui_shell/welcome_hub/tests.rs:273-289`
- **Evidence:** The test calls `clone_override_replicates_capability`, which is `#[cfg(test)]`; the dialog uses `info_override_capability`. For a Column table with cleared values the test expects an error, while the shipped function returns `Ok(1..=3)`.
- **Trigger / Impact:** The assertions pass whatever the dialog does.
- **Suggested Fix:** Delete the copy and test the shipped function.

#### Coverage: new dialogs, donor files and figure controls

- Production changes in all three commits were read in full, all four passes. The donor-cloning and layout/export workflow tests were skimmed; `power_wizard_tests.rs`, `makie_inspector_wiring.rs`, generated files, translation accuracy and rendered appearance were not checked.
- Read as sound: donor path containment and limits, single-step undo, Type S and Type M formulas, locale-safe number parsing, and linked-axis propagation. CB-1445, CB-1446, CB-1452, CB-1485 and CB-1492 read as fixed.

#### Area: numerics, linked files and automation (`946341ed`, `15e75692` engine side)

_CB-1530 and CB-1533–CB-1535 were reproduced at `ba7c061d` with temporary engine tests, which were then removed._

### CB-1530 — Deming fit from duplicates drops incomplete specimens without reporting them
- **Severity:** `P2`
- **Location:** `crates/fit/src/result/linear.rs:379-393` (`extract_deming_duplicate_datasets`), `:470-471`, `:606-608` (`build_deming_result_sheet`)
- **Evidence:** A row that lacks any of its four replicates is skipped without being counted; only rows outside the X range are. Reproduced with six specimens, one without its second Y reading: the accounting said 5 analyzed and 0 omitted in every category. The AUC on the same sheet still used all six rows (35.5, against about 24 for the five fitted).
- **Trigger / Impact:** The sample size falls silently, and two outputs on one sheet describe different data.
- **Suggested Fix:** Count incomplete rows in the accounting, and compute the AUC from the pair means that were fitted.

### CB-1531 — The methods report gives the first data set's Deming error SDs as if they applied to all
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe_regression.rs:149-153`
- **Evidence:** The values are found by key alone, ignoring `data_set_index`, although each data set estimates its own SD_X, SD_Y and lambda.
- **Trigger / Impact:** With two or more Y data sets, text meant for a manuscript states one set of values that is wrong for all but the first (pitfall #10).
- **Suggested Fix:** List the values per data set, or refer to the table when there is more than one.

### CB-1532 — The one-way ANOVA sphericity control shows the wrong state and has no effect once `sphericity_correction` is set
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/mutations.rs:514-534` (`set_geisser_greenhouse`); `crates/ui-egui/src/egui_shell/stat_anova_modal/design_tab.rs:377-384`; `crates/doc/src/analysis/biostats_anova.rs:178`
- **Evidence:** The new `sphericity_correction` field takes precedence over the older `geisser_greenhouse` flag. The dialog reads and writes only the older flag, and no UI code reads or clears the new field for one-way designs.
- **Trigger / Impact:** Create a repeated-measures analysis with `huynh_feldt` through the CLI or MCP and open it in the dialog. It shows a different choice, and changing that choice still runs Huynh-Feldt, so the reported *P* does not match the dialog.
- **Suggested Fix:** Set or clear the new field in `set_geisser_greenhouse`, and show the state from `effective_sphericity_correction()`.

### CB-1533 — Incomplete fix of CB-1430: with `header_rows: 0`, a refresh turns the header into a data row
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/import/interchange.rs:520`, `:552`; `crates/format-xlsx/src/xlsx/mod.rs:541`
- **Evidence:** `has_header` defaults to true, so the import uses `header_rows.max(1)` and the stored link says one header row, but `propagate_title_header` is `has_header && header_rows > 0`, which is false. Reproduced on an unchanged workbook: a column read as 1, 2, 3 became blank, 1, 2, 3 after refresh, with no warning.
- **Trigger / Impact:** Every value moves down one row, so exclusions and row titles no longer match their data.
- **Suggested Fix:** Compute the effective header count once and use it in all three places. Consider treating an explicit 0 as "no header".

### CB-1534 — Incomplete fix of CB-1443: each refresh can add another `Source File` pair to the Info sheet
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/import/provenance.rs:140-147`, `:175-183` (`source_identity`)
- **Evidence:** A pair is recognised only if its recorded location begins with the link's own target text, compared case-sensitively, while worksheet lookup ignores case and the recorded text uses the workbook's spelling. Reproduced by linking `sheets: ["assay"]` to a worksheet named `Assay`: each refresh of the unchanged file added a pair, giving four after three refreshes. Separately, the identity of a defined name omits its sheet scope, so two links to the same name on different sheets share a pair.
- **Trigger / Impact:** The Info sheet fills with duplicate source constants.
- **Suggested Fix:** Store the resolved sheet name in the link, or key the pair by link ID.

### CB-1535 — Incomplete fix of CB-1440: a linked file that cannot be read still aborts the whole refresh
- **Severity:** `P2`
- **Location:** `crates/engine/src/dag/links.rs:530`, `:559` (`resolve_refresh_source`)
- **Evidence:** Decode and parse failures now become a warning, but the read itself still ends in `?`, and `read_binary_file_if_exists` returns "missing" only for an absent file. Reproduced by removing read permission: `project.recalculate` with external links failed with an I/O error instead of the warning.
- **Trigger / Impact:** One file that is locked, unreadable or over the size limit stops every other link from refreshing.
- **Suggested Fix:** Map read errors to `Unreadable` for both source types; keep path-policy errors as failures.

### CB-1536 — The run-blocked ANOVA sheet does not say which correction its headline *P* uses
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/sheet/one_way/rm.rs:610-617`, `:627-680`
- **Evidence:** The scalar "P value" follows the chosen sphericity correction, while the table column "P value" is always uncorrected. The only footnote describes run blocking.
- **Trigger / Impact:** With a correction selected, the sheet shows two different numbers under the same name.
- **Suggested Fix:** Add the correction footnote used for column tables.

### CB-1537 — A Q-Q graph can plot X values under a Y data set's name
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/mod.rs:339-357` (`resolve_selected_dataset_from_seen`); `crates/stats-core/src/series_extract.rs:509`, `:599`
- **Evidence:** The graph matches rows by data-set title and otherwise takes the label at the same position. Per-subcolumn aggregation names the series `Title:1`, `Title:2`, so the title never matches, and `include_x_column` puts the X series first. The displayed name still comes from the Y data set. Established by reading; not run.
- **Trigger / Impact:** For an XY table with replicates, per-subcolumn aggregation and the X column included, the graph for the first Y data set shows the distribution of X labelled as Y.
- **Suggested Fix:** Match `Title:n` before falling back to position, and leave X out of the fallback.

#### Coverage: numerics, linked files and automation

- Production changes of `946341ed` outside the UI and the engine, format, transform, stats, fit, platform, MCP and CLI changes of `15e75692` were read, all four passes. Test bodies were read only in part, and moved code in `transform/src/import/growth.rs` and `testkit/src/sfnt.rs` was not reviewed.
- Read as sound: Working-Hotelling multipliers, Clopper-Pearson intervals, Huynh-Feldt epsilon and degrees of freedom, Dahlberg SD, the Deming lambda convention and jackknife, and the independence of the new R oracles.
- Remediation read as fixed: CB-1429, CB-1431–CB-1433, CB-1438, CB-1439, CB-1441, CB-1444–CB-1447, CB-1451, CB-1453, CB-1456, CB-1462, CB-1463, CB-1465, CB-1470, CB-1473, CB-1474, CB-1476, CB-1479–CB-1482, CB-1493. Incomplete: CB-1430, CB-1440, CB-1443 (above). These verdicts come from reading.
- With this area the four passes over `66bcaf8d..ba7c061d` are complete.

_Remediation: every finding in this wave (`CB-1510`–`CB-1537`) is fixed and verified on branch `audit/post-66bcaf8d-wave`._

### Audit wave: whole sections at `ba7c061d` (Passes 1–4)

_Scope: all current production code in each section, not only recent changes. Sections are taken in order of risk: numerical code first, then saving and loading, then the engine and interface. Findings are added as each section is verified. "Reproduced" means the behaviour was observed by running code; everything else was confirmed by reading._

#### Section: regression, power and categorical statistics

##### Pass 1: bugs

### CB-1581 — Out-of-sample prediction intervals ignore the weighting of a weighted linear fit
- **Severity:** `P2`
- **Location:** `crates/stats-regression/src/glm_ext/diagnostics_oos.rs:403` (`predict_linear_oos`); `crates/stats-regression/src/regression/sheet/mod.rs:542-552`
- **Evidence:** The interval uses `sqrt(mse + var_fit)`, that is, a new observation with weight 1. The doc comment says "at unit weight", but the result tab shows only "95% PI". Reproduced with weights 1/Y², X = 1, 2, 5, 10, 20, 50, 100 and Y = 2.2, 3.7, 10.8, 19, 42, 96, 210: at X = 80 the fit is 159.385, the confidence half-width 14.576 and the prediction half-width 14.577. With the variance MSE·fit² implied by the weights, the prediction half-width is about 33.6.
- **Trigger / Impact:** Any weighted linear model with rows to predict. The prediction interval collapses onto the confidence interval and is far too narrow.
- **Suggested Fix:** Use the weight implied at the new row, or leave the interval out and say why when the weight is unknown.

### CB-1582 — Passing–Bablok reports method bias when the confidence interval is unbounded
- **Severity:** `P2`
- **Location:** `crates/stats-regression/src/regression/passing_bablok.rs:304`, `:600-623`, `:704-708`
- **Evidence:** `prop_ok` and `sys_ok` require finite limits, and every other case prints "CI excludes 1 (proportional bias)" and "CI excludes 0 (systematic bias)". Reproduced with X = 1, 1, 2, 3, 4 and Y = 1, 1.1, 2, 3, 4: slope 1, intercept 0 and both intervals (−inf, inf), which the sheet code then words as excluding identity. The fallback at line 304 also discards a limit that is finite (here 0.9).
- **Trigger / Impact:** Small data sets with tied X values. Near-perfect agreement is described as bias in the table and in the checklist.
- **Suggested Fix:** Test containment with infinite limits allowed, keep a finite limit, and say "interval unbounded; no conclusion" when neither limit exists.

### CB-1583 — The Baptista–Pike odds-ratio interval can stop at an inner root and be too short
- **Severity:** `P2`
- **Location:** `crates/stats-categorical/src/categorical/ratios_nnt.rs:511` (`baptista_pike_solve_side`)
- **Evidence:** The exact *P* value is not monotone in the odds ratio, but the search accepts the first step where *P* falls below alpha and solves there. Reproduced: `[[35,26],[1,35]]` returns a lower limit of 7.2357, while an independent evaluation accepts odds ratios from 6.5506 to 6.5685 as well; `[[2,23],[24,24]]` returns an upper limit of 0.41206, while 0.43578 to 0.43628 is also accepted.
- **Trigger / Impact:** Rare (3 of 1,500 random tables in the reviewer's scan, not repeated). The interval leaves out odds ratios that the test does not reject, so it is no longer guaranteed to cover. The reciprocal interval inherits the error.
- **Suggested Fix:** Scan the jump points outward and take the outermost accepted value, then refine.

### CB-1584 — A logistic model without an intercept is wrongly reported as separated
- **Severity:** `P2`
- **Location:** `crates/stats-regression/src/regression/logistic.rs:53` (`has_logistic_separation`), `:280`, `:313`
- **Evidence:** The check accepts any threshold between the two groups. Without an intercept only a threshold at zero separates them. Reproduced with X = 1–6, Y = 0, 0, 0, 1, 1, 1 and no intercept: `separation_detected: true`, `converged: false`, slope 0.21450 and SE 0.23951. The maximum-likelihood fit exists (reference values from R: slope 0.21637, SE 0.24003).
- **Trigger / Impact:** The user gets a separation warning and a ridge-shrunk estimate for an ordinary model.
- **Suggested Fix:** Pass whether the design has an intercept and compare with zero when it does not. Test both cases.

### CB-1585 — Poisson regression fails when one group has only zero counts
- **Severity:** `P2`
- **Location:** `crates/stats-regression/src/regression/poisson.rs` (`multiple_poisson_regression_with_options`); `crates/stats-regression/src/regression/logistic.rs:610` (`invert_glm_fisher_information`)
- **Evidence:** Reproduced with X = 0, 0, 0, 1, 1, 1 and Y = 0, 0, 0, 3, 5, 4: `SingularMatrix { rank: 1, expected_rank: 2 }`. The sheet has wording for exactly this case ("possible zero-count boundary separation", `sheet/families.rs:432`), but the analysis fails before it is reached.
- **Trigger / Impact:** A control group with no events, which is common in count data, gives a linear-algebra error with no explanation or remedy.
- **Suggested Fix:** Detect the zero-count boundary and return either a typed explanation or the fit with unavailable standard errors and the existing warning.

### CB-1586 — The Passing–Bablok confidence band is much wider than the interval pair supports
- **Severity:** `P3`
- **Location:** `crates/stats-regression/src/regression/passing_bablok.rs:660-667`
- **Evidence:** The band is the range over all four combinations of slope and intercept limits, although the lower intercept limit belongs to the upper slope limit. Reproduced limits for X = 10, 10, 20, 30, 40, 50 and Y = 10, 11, 20, 31, 39, 51 are slope (0.9, 1.2) and intercept (−4.5, 2.5). At X = 30 the band is therefore 22.5 to 38.5, against 29.5 to 31.5 from the paired lines.
- **Trigger / Impact:** The plotted band overstates the uncertainty, most of all in the middle of the data.
- **Suggested Fix:** Use the paired lines, or a bootstrap band, and name the method in the caption.

### CB-1587 — Floating-point rounding adds one subject to the second group
- **Severity:** `P3`
- **Location:** `crates/stats-power/src/power/sheet.rs:83` (`checked_two_sample_or_total_counts`)
- **Evidence:** `(n1 as f64 * ratio).ceil()` has no tolerance. 100 × 1.1 is 110.00000000000001 and gives 111; 100 × 0.07 gives 8 instead of 7. The arithmetic was run; the sheet was not.
- **Trigger / Impact:** The reported sample size is one too high for common allocation ratios.
- **Suggested Fix:** Round to the nearest integer when the product is within a relative tolerance of it, then apply the ceiling.

### CB-1588 — Design analysis is always two-sided, with no label, beside a one-sided power analysis
- **Severity:** `P3`
- **Location:** `crates/stats-power/src/power/sheet.rs:439` (`compute_design_analysis`), `:920-985`; `crates/stats-power/src/retrodesign.rs:137`
- **Evidence:** `ctx.tail_mode` is never read, and the two-sided threshold is always used. The rows and tabs ("Design-analysis power (at assumed D)", "Power") do not say so.
- **Trigger / Impact:** With a one-sided test the sheet shows two powers that differ for no stated reason.
- **Suggested Fix:** Support the one-sided threshold, or label the block "two-sided".

##### Pass 2: hardening

### CB-1589 — Histogram bins collapse for large values with a narrow bin width
- **Severity:** `P3`
- **Location:** `crates/stats-categorical/src/frequency.rs:520` (`edge_fuzz`)
- **Evidence:** The tolerance is `1e-12 * max(bin_width, |edge|)`, so it exceeds the bin width once the edge is about 10¹² bin widths. Reproduced with the ten values 10¹³ + 0…9 and width 1: all ten fall in the first bin.
- **Trigger / Impact:** Large offsets such as nanosecond time stamps give a wrong histogram without a warning.
- **Suggested Fix:** Cap the tolerance at a small fraction of the bin width.

##### Pass 4: simplification

### CB-1590 — Count-model residual formulas exist in two copies that already differ
- **Severity:** `P3`
- **Location:** `crates/stats-regression/src/regression/sheet/families.rs:345`, `:565`; `crates/stats-regression/src/glm_ext/diagnostics_oos.rs:272` (`poisson_row_stats`)
- **Evidence:** The sheet computes Pearson and deviance residuals itself and returns no value for a zero mean. The diagnostics helper raises the mean to 1e-12 instead.
- **Trigger / Impact:** The residual table and the diagnostics table can disagree for the same row.
- **Suggested Fix:** Use one helper with one rule for vanishing means.

#### Coverage: regression, power and categorical statistics

- All production code in `stats-regression`, `stats-power` and `stats-categorical` was read, except `power/tests.rs`, the `lib.rs` files and the oracle data. Integration tests were searched, not read. No performance finding.
- Reproduced: CB-1581 (fit and half-widths), CB-1582 (intervals; wording read), CB-1583, CB-1584, CB-1585, CB-1586 (limits; band worked out from them), CB-1589. Read only: CB-1588, CB-1590 and the sheet output of CB-1587.
- Read as sound: ROC, contingency and Fisher labels, kappa, noncentral distributions, Welch power, log-rank sample size, HC1, Hosmer–Lemeshow, quasi-Poisson, negative binomial theta and likelihood ratio, profile intervals, and the Passing–Bablok offset, rank interval and CUSUM.

#### Section: saving, loading and recovery

##### Pass 1: bugs

### CB-1591 — A project with an uneven linked CSV over 10,000 cells saves but will not open again
- **Severity:** `P1`
- **Location:** `crates/format-core/src/archive/streaming.rs:713` (`LegacyDataSheetSeed`, `linked_regions`); `crates/transform/src/import.rs` (`place_grid`, `is_ragged`); `crates/doc/src/project_checks.rs` (linked-region validation)
- **Evidence:** If any row has a different width, the link stores every cell coordinate in `owned_cells`. Reading limits every nested array under `linked_regions` to 10,000 items, but validation allows `MAX_SHEET_CELLS` and saving does not check. Reproduced end to end with `table.pasteLink`, `project.save` and `project.open`: 3 columns × 3,400 rows with one short row (10,199 cells) links and saves normally, then fails to open with "JSON array length exceeds limit 10000". The same file without the short row opens, and so does a 3,000-row file with it.
- **Trigger / Impact:** One missing trailing value in a linked file. The user learns of it only on the next open, and the error suggests a damaged file. The data is still in the archive. v0.3.0 has the same limit, so affected files may already exist.
- **Suggested Fix:** Raise the limit for `owned_cells` to `MAX_SHEET_CELLS`, which also makes existing files openable, and keep the region count limited separately. Add a save-and-open test above both 10,000 and 100,000 cells.

### CB-1592 — v0.3.0 projects with more than 64 MiB of checkpoints cannot be opened after upgrading
- **Severity:** `P1`
- **Location:** `crates/format-core/src/archive/streaming.rs` (`HybridDocumentSeed`); `crates/format-core/src/archive/streaming_dom.rs:7-20` (`JsonDomBudget::for_doc_len`)
- **Evidence:** Current files read checkpoints as typed values; older schemas send them through a JSON budget capped at 64 MiB. v0.3.0 writes schema 14 and reads its own checkpoints through the typed path, so it accepts such files. Reproduced with five checkpoints: 5 × 16 MiB opens as schema 15 and fails as schema 14 with "JSON DOM allocation exceeds migration memory budget"; 5 × 12 MiB opens as both. The snapshots were padded with white space in place of image data, and the schema number was changed by hand; no file written by v0.3.0 was used.
- **Trigger / Impact:** Checkpoints include embedded images as text, so a 12 MB image and five checkpoints are enough. The file is intact but the new release refuses it.
- **Suggested Fix:** Read `checkpoints` as typed values in the older-schema path too, under the existing checkpoint size limit. Review the same budget for each checkpoint's own snapshot.

### CB-1593 — A manifest above 4 MiB can be saved but not opened
- **Severity:** `P3`
- **Location:** `crates/format-core/src/archive/io.rs:248`, `:927` (`validate_archive_save_limits`)
- **Evidence:** Opening enforces `MAX_MANIFEST_BYTES`; the save path does not check it. Established by reading; not run.
- **Trigger / Impact:** Needs hundreds of sheets with very long titles full of characters that expand when escaped, so it is unlikely, but the saved file cannot be opened.
- **Suggested Fix:** Check the limit when saving and return the usual size error.

##### Pass 2: hardening

### CB-1594 — Saving a `.curvebook.d` project checks for outside changes before taking the lock
- **Severity:** `P3`
- **Location:** `crates/engine/src/path_policy/mod.rs:613` (`guard_unpacked_project_write_in`), `:784-786`, `:828-830`
- **Evidence:** The fingerprint is compared before `save_project_unpacked_dir_in` runs and is not compared again inside it. The new fingerprint is captured after the save returns. The single-file path repeats the check under its lock. Established by reading; not run.
- **Trigger / Impact:** Another process or a version-control checkout that changes the folder in either gap is overwritten, or taken as this session's own version, without a conflict message.
- **Suggested Fix:** Pass the expected fingerprint into the save, compare under the lock, and compute the new one before releasing it.

### CB-1595 — A new recovery journal is not synced into its folder
- **Severity:** `P3`
- **Location:** `crates/format/src/recovery/backend_dir.rs:410` (`open_or_get_journal_handle`), `:812` (`append_journal_line`)
- **Evidence:** `clear_journal` deletes the file and syncs the folder. The next edit creates it again and syncs only the file's data; other file creations in the module also call `sync_dir`. Established by reading; the effect depends on the file system.
- **Trigger / Impact:** After a power loss the journal may be missing, and recovery returns to the last snapshot without the later edits or a warning. An ordinary crash is not affected.
- **Suggested Fix:** Sync the folder once when the journal is created.

#### Coverage: saving, loading and recovery

- Read in full: `format-core` archive reading, writing, migration, validation and unpacked saves, ZIP parsing and writing, `platform/src/fs` (locks, sweep, atomic writes), `engine` undo, recovery, effects and project commands, and `format/src/recovery`. Read in part: `zip/index.rs`, `unpacked/mod.rs`, `platform/src/fs/read.rs`, `engine/src/lib.rs`, `path_policy`, `doc/src/project.rs`, `transform/src/import.rs` and the desktop recovery code. Not read: `confined_fs.rs`, `private_fs`, `zip/cp437.rs`, `services/formats.rs`, `doc/src/ids.rs`, `runtime.rs` and the tests.
- Reproduced: CB-1591 and CB-1592. The others were read only. No performance or simplification finding, and no timings were taken.
- Read as sound: exact number round trips, field-complete saving, ZIP entry checks, the atomic write order, unpacked commit and rollback, undo symmetry, snapshot order, journal truncation after a failed write, and the guard against overwriting newer files.

#### Section: curve-fit models and custom equations

##### Pass 1: bugs

### CB-1596 — Fixing or bounding one parameter also changes another whose name differs only in case
- **Severity:** `P1`
- **Location:** `crates/fit/src/solver/layout.rs:210-211` (`build_with_ordinal_offset`), `:782-796` (`validate_rules_and_mandatory_constants`), `:945-951` (relational constraints); same pattern in `crates/fit/src/solver/datasets.rs:1251` and `crates/fit/src/solver/comparison.rs:636`
- **Evidence:** Custom equations treat `K` and `k` as different parameters, but the solver looks up rules and constraints with `eq_ignore_ascii_case` and takes the first match. Reproduced with `Y = K*Y0/((K-Y0)*exp(-k*X)+Y0)` on exact data (K = 100, Y0 = 5, k = 0.5). With no rules the fit recovers all three. Fixing only `k` at 0.5 gives K = 0.5, shown as "K (Constant)", and Y0 = 5.45. Fixing only `K` at 100 gives k = 100. Both finish as up to date with no warning. Rules for both names are refused as duplicates, so there is no way round it. The constraint `Y0 < k` is applied to `K` instead: the fit returns Y0 = 5 and k = 0.5.
- **Trigger / Impact:** Logistic growth written with the usual symbols K and k, and any other equation with such a pair. The estimates are wrong and the fit looks successful.
- **Suggested Fix:** Match the exact name first and fall back to ignoring case only when one parameter fits. Use one shared lookup in the solver, the comparison code and duplicate detection.

### CB-1597 — Equation text on a graph prints the value of `K` in place of `k`
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/equation_box/mod.rs:244` (`collect_dataset_scalars_with_doc`); `crates/fit-models/src/tex_format.rs:266` (`TexEquationCtx::find`)
- **Evidence:** Parameter values are de-duplicated by lower-cased name, so the second of `K` and `k` is dropped, and the lookup then falls back to a match that ignores case. Reproduced with the unconstrained fit above: the substituted equation reads `exp(-100 · X)` instead of `exp(-0.5 · X)`. `find` also tries the normalised per-data-set name before the exact name, so fits with several data sets need the same fix (read only).
- **Trigger / Impact:** The results table is right, but the equation printed on the figure is wrong.
- **Suggested Fix:** De-duplicate by exact name, and look up the exact per-data-set name, then the exact name, then the normalised forms.

### CB-1598 — Copies of twelve built-in concentration equations fail when the data include X = 0
- **Severity:** `P2`
- **Location:** `crates/fit-models/src/library/formulas.rs` (`STATIC_FORMULAS`, rows with `EC50 / X`); `crates/engine/src/services/equation_library.rs:662` (`clone_builtin_equation_template`)
- **Evidence:** The built-in models handle zero concentration; the copied text divides by X. Reproduced by copying every built-in and evaluating both at X = 0: the built-in gives a value and the copy none for `agonist_vs_response_normalized_var`, `agonist_vs_response_5pl`, `agonist_vs_response_ecf`, `bell_shaped_dose_response_conc`, `biphasic_dose_response_conc`, `ec50_shift_gaddum_schild_conc`, `ec50_shift_gaddum_schild_unity_conc`, `ec50_shift_ratio_conc`, `allosteric_ec50_shift_conc`, `operational_model_agonist_conc`, `operational_model_depletion_conc` and `inhibitor_vs_response_normalized_var`. A full fit of the first with a zero-dose row works as the built-in and fails as the copy with "Starting parameters evaluate outside model domain".
- **Trigger / Impact:** A zero-dose control is routine, so copying a working equation gives one that cannot fit the same table.
- **Suggested Fix:** Write these rows in the multiplied-out form already used by `agonist_vs_response_4pl`, and test every copy against its built-in at X = 0.

### CB-1599 — Constraints written in words lose the case of the second parameter
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/dsl/statements/compile.rs:236` (`parse_prose_constraint`)
- **Evidence:** The rest of the line is lower-cased before the second name is looked up. Reproduced: `Y0 must be less than K` compiles to a constraint on `k`, while `Y0 < K` compiles correctly, and `k must be less than K` is refused as self-referential.
- **Trigger / Impact:** A valid constraint is refused. The wrong binding is hidden today because CB-1596 turns `k` back into `K`; fixing CB-1596 alone would make it take effect.
- **Suggested Fix:** Match the keywords without regard to case but take the names from the original text. Fix together with CB-1596.

### CB-1600 — An expression without `Y =` cannot be used beside an implicit equation
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/dsl/statements/filters.rs:534-539` (`target_expr_for_kind`)
- **Evidence:** One implicit branch makes the whole model implicit, and a bare expression is then solved as "expression = 0" instead of "Y = expression". Reproduced with `<A> Y = Bmax*(X - Y)/(Kd + X - Y)`: `<B> A0*exp(-k*X)` gives no value, while `<B> Y = A0*exp(-k*X)` gives 0.2707.
- **Trigger / Impact:** The fit fails although `docs/reference/fitting.md` says that a bare right-hand side also works.
- **Suggested Fix:** Treat a bare branch that does not mention `Y` as `Y = expression`.

### CB-1601 — Grouped-table regression uses the row number as X for rows without a numeric title
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/types.rs:815-823` (`extract_from_grouped_with_accounting`)
- **Evidence:** The fallback `row as f64` applies row by row, even when other rows have real numeric titles, and nothing is recorded in the accounting. Established by reading; not run. An existing test pins this behaviour, so the change needs a decision.
- **Trigger / Impact:** Row titles 0, 10, 100 and "Vehicle" put the vehicle row into the fit as a dose of 3.
- **Suggested Fix:** Use row numbers only when no row has a numeric title. Otherwise leave the row out and count it as omitted.

### CB-1602 — Exponential growth and two-phase decay omit the derived values their entries list
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/library/curves/mod.rs:91`, `:104` (`emit_doubling_time: false`); `crates/fit-models/src/library/curves/decay_assoc.rs` (`TwoPhaseDecay`); `crates/fit-models/src/library/formulas.rs:245`, `:268`
- **Evidence:** The formula table lists a doubling time for exponential growth and two half-lives and a span for two-phase decay. Reproduced: both built-ins return no derived values, while `log_exponential_growth` returns two.
- **Trigger / Impact:** The doubling time and half-lives are missing from the results, although a copy of the same equation defines them.
- **Suggested Fix:** Emit them, and test that each built-in's derived names match its table entry.

### CB-1603 — "Beta growth then decay" never decays
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/library/curves/growth.rs:397-409` (`BetaGrowthDecay`)
- **Evidence:** The model returns `Ym` for every time after `te`. Reproduced: Ym = 100, te = 10, tm = 5 gives 100 at X = 13. This is the form the code cites; the name is what misleads.
- **Trigger / Impact:** A user who picks it for data that fall after the peak gets a flat line.
- **Suggested Fix:** Rename it to say that it levels off, and keep the identifier.

#### Coverage: curve-fit models and custom equations

- All production code in `fit-models` was read (models, formula table, equation language, equation text), except the message text in `error.rs`. In `fit`, `chart-core` and `engine` only the code behind these findings was read; the solver is not covered yet.
- Reproduced: all except CB-1601. Built-in gradients were checked by derivation, not by finite differences, and the special functions were not compared with an outside reference.
- No separate hardening, performance or simplification finding. CB-1598 and CB-1602 share a cause: the formula table and the model code are kept by hand and have drifted.
- Read as sound: operator precedence, implicit roots, the ODE solver and its cache key, budgets, bounds and constraint cycles, starting values, data-set filters, and the enzyme, binding, kinetic, allosteric and operational equations.

#### Section: core statistics and descriptives

##### Pass 1: bugs

### CB-1604 — The default bootstrap interval for a median is lopsided, and missing when the median equals the minimum
- **Severity:** `P2`
- **Location:** `crates/stats/src/bootstrap/resampling.rs:79-82` (`finalize_bootstrap_interval_core`); `crates/stats/src/bootstrap/bca.rs:155` (`bca_adjusted_quantiles`)
- **Evidence:** The bias correction counts only replicates strictly below the estimate. Bootstrap medians often equal the estimate, and every tie then counts as "above". Reproduced with the default settings (BCa, 2,000 resamples, seed 42): 1–5 gives [1, 4]; 1–9, symmetric about 5, gives [2, 7], while the negated data give [−8, −3], which mirrors to [3, 8]. The data 1, 1, 1, 1, 5, 6, 7 fail with `ZeroVariance` ("degenerate bootstrap distribution"), although the negated data give [−7, −1].
- **Trigger / Impact:** Medians of small samples, using the default method. The interval depends on the sign of the data. The same code serves median differences and Cliff's delta, which can also tie; those were not run.
- **Suggested Fix:** Count ties as one half, document the rule, and keep `ZeroVariance` for replicates that are all equal. Test that negating the data mirrors the interval.

### CB-1605 — An interaction without both main effects silently forces one group's slope
- **Severity:** `P2`
- **Location:** `crates/stats-core/src/formula_design.rs:423-442` (`compile_formula_design`), `:170-189` (column budget)
- **Evidence:** Interactions always use k − 1 columns for a factor, which is right only when the other main effect is in the model. With g = A×4, B×4, x = 1–4 twice and y = 2.1, 3.9, 6.2, 7.8, 1.2, 0.9, 1.1, 0.8, the formula `g + g:x` should give a slope per group and a residual sum of squares of 0.132, as the full model does. Reproduced through the design builder with sum-to-zero coding: 8.596. With reference coding, group A's slope is fixed at 0 and the sum is 18.95 (worked out by hand).
- **Trigger / Impact:** Linear, logistic, count and Cox models given such a formula through a command or a stored analysis; the desktop interface has no control for it. Estimates, standard errors and *P* values are wrong for the model that was asked for, with no warning.
- **Suggested Fix:** Use full coding for the factor when the matching main effect is absent, or refuse the formula and name the missing term. Update the column budget to match.

### CB-1606 — Letters drawn at a custom FDR cutoff are captioned as α
- **Severity:** `P3`
- **Location:** `crates/stats/src/cld.rs:745-746` (`describe_cld_source`), `:384-385` (`build_significance_matrix`)
- **Evidence:** The override branch always returns "not FDR", although the cutoff is compared with FDR-adjusted values. Reproduced: with Q = 0.05 the caption ends "Benjamini–Hochberg FDR, Q = 0.05"; with an override of 0.01 it ends "Benjamini–Hochberg FDR, α = 0.01". The two-stage method behaves the same way, and `pvalue_stack.rs:629` says that its values are valid only at the Q they were computed for.
- **Trigger / Impact:** The caption names the wrong error rate. For the two-stage method the letters can also differ from a real run at the new Q (read only).
- **Suggested Fix:** Keep the FDR flag when a cutoff is overridden. For the two-stage method, recompute or refuse.

##### Pass 2: hardening

### CB-1607 — A profile interval that cannot be computed is reported as unbounded
- **Severity:** `P3`
- **Location:** `crates/stats-core/src/primitives/regression.rs:101-152` (`solve_profile_ci_bound`)
- **Evidence:** The exit that returns `NaN` needs the step to shrink below 1e-10 of its start, but 32 halvings reach only 2.3e-10. Reproduced: when every evaluation fails, the function returns −inf and inf.
- **Trigger / Impact:** "Not computed" would read as "no limit". No data set that makes every refit fail is known.
- **Suggested Fix:** Return `NaN` when no evaluation succeeded, and test it with a function that always fails.

##### Pass 4: simplification

### CB-1608 — Lognormal ANOVA and row-test functions are used only by their own tests
- **Severity:** `P3`
- **Location:** `crates/stats/src/lognormal.rs` (`lognormal_one_way_ordinary`, `lognormal_one_way_welch_bf`, `lognormal_one_way_rm`, `multiple_row_lognormal_t_tests`, `back_transform_pairwise_contrasts`)
- **Evidence:** A search of `crates` and `apps` finds callers only in `prop_stats.rs` and `lognormal_anova_kmeans_oracles.rs`. The application uses `curvebook-stats-anova` and `two_group/multiple_row.rs` instead.
- **Trigger / Impact:** The reference tests check code that users never run, and the two versions can drift apart.
- **Suggested Fix:** Point the tests at `run_analysis` and delete the unused functions.

#### Coverage: core statistics and descriptives

- All production code in `stats` and `stats-core` was read. `bootstrap_tests.rs` and inline tests were searched only; `multiplicity_tests.rs` and `two_group/tests.rs` were not read, nor were the `curvebook-math` routines called from here.
- Reproduced: CB-1604, CB-1605, CB-1606 (caption) and CB-1607. CB-1608 was confirmed by search. No performance finding.
- Read as sound: *t* tests and their intervals, rank tests and exact *P* values, Kolmogorov–Smirnov, Brunner–Munzel, Yuen, equivalence tests, Bland–Altman, variance tests, descriptive moments, outlier tests, the *P*-value adjustments (Hommel was compared with brute force on 20,000 random families by the reviewer), post hoc tests and the letter-display algorithm.

#### Section: ANOVA

##### Pass 1: bugs

### CB-1609 — Unequal-variance post hoc tests can call identical groups different when the model leaves out an interaction
- **Severity:** `P1`
- **Location:** `crates/stats-anova/src/posthoc/mod.rs:263-372` (`OlsPostHocModel::eval_contrast_from_tuples`, `unequal_var` branch)
- **Evidence:** The difference comes from the fitted model, but the standard error and df use only the cells named in the comparison. They match only when the model contains every interaction. Reproduced with Games–Howell and `max_interaction_order: 1` on A1B1 = A2B1 = {4.9, 5.0, 5.1}, A1B2 = {−7, 8, 14} and A2B2 = {1, 12, 23}. A1 vs A2 within B1 gives difference −3.5, SE 0.082 and adjusted *P* = 3.3e-6, although the two cells hold the same data. The difference depends on all four cells, and its standard error is 4.45. With the interaction in the model, the difference is 0 and *P* = 1.
- **Trigger / Impact:** Games–Howell, Tamhane T2 or Dunnett T3 with an interaction order below the number of factors, or with a formula that leaves terms out. The default order is 2, so three-factor designs that are not repeated-measures should be affected by default (traced, not run). Nothing warns the user.
- **Suggested Fix:** Write each difference as weights on the cell means and use those weights for the variance and df. Otherwise refuse these methods unless the model is full. Test with cells of very different spread.

### CB-1610 — Run-blocked contrasts ignore the chosen correction
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/sheet/one_way/rm.rs:557-735` (`run_grouped_run_blocked_anova_sheet`)
- **Evidence:** Only the control column is read from the multiplicity settings. Reproduced with four runs and four conditions: None, Bonferroni and Dunnett give identical tables (condition 3 vs 1, *P* = 0.0146 each time; Bonferroni over three contrasts would give 0.044). No note says that the values are unadjusted.
- **Trigger / Impact:** Repeated-measures one-way ANOVA on a grouped table. A user who asked for family-wise control gets raw *P* values without being told.
- **Suggested Fix:** Send the contrasts through the shared comparison code, or refuse the method. At the least, label the values and intervals as unadjusted.

### CB-1611 — AR(1) with two matched factors depends on the order of the columns
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/sheet/factorial/reml.rs:213-227` (`resolve_unstructured_rm_clusters`, used by the AR(1) branch); `crates/stats-anova/src/reml/ar1.rs:48-73` (`validate_ar1_spacing`)
- **Evidence:** Time is numbered `row × columns + column`, so the last column of one row and the first column of the next count as neighbours. The combined labels are not numbers, so the equal-spacing check is skipped. Reproduced with four subjects in a 2 × 3 design: moving the first column to the end changes the row effect from F = 7.78 (*P* = 0.014, ρ = 0.60) to F = 12.51 (*P* = 0.0025, ρ = 0.76), and the interaction *P* from 0.40 to 0.031.
- **Trigger / Impact:** Any repeated-measures design with two or more within-subject factors and AR(1) covariance. Results change with an arbitrary column order, and the sheet does not say which order was used.
- **Suggested Fix:** Refuse AR(1) when more than one factor is within-subject, or ask which factor is time and apply AR(1) within the levels of the other.

### CB-1612 — A small-sample fallback is reported as REML with Kenward–Roger df
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/reml_unstructured.rs:1232-1262`; `crates/stats-anova/src/sheet/one_way/reml_emit.rs:283-325`
- **Evidence:** With fewer subjects than timepoints, or too few residual df, no REML fit runs. The code uses a shrunken moment estimate, sets `converged = true` with 0 iterations, and uses N − p as the df. Reproduced with four subjects and five timepoints: denominator df = 15, labelled "Kenward–Roger df = 15.00", in tabs titled "(REML)" with AIC and BIC. A warning mentions a "shrinkage fallback" and possibly unreliable uncertainty, but not that REML was skipped or that the df treat repeated measurements as independent.
- **Trigger / Impact:** Small repeated-measures studies with unstructured covariance. In the reviewer's R simulation of the same method, the false-positive rate at 5% was 8.5–9.6%; I did not rerun it.
- **Suggested Fix:** Return an error or leave out *P* values, and suggest compound symmetry. If the fallback stays, name it, drop the REML, Kenward–Roger and AIC/BIC labels, and use no more than the between-subject df.

### CB-1613 — The checklist says the model was kept when a random term was dropped
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/sheet/one_way/reml_emit.rs:107-131` (`append_reml_boundary_checklist`), `:206-225` (`emit_multi_vc_rm_reml_with_policy`)
- **Evidence:** The checklist text ignores the zero-variance policy. Reproduced: with `DropZeroRandomTerm` the footnote says "dropped and the reduced mixed model was refitted", and with `LegacyFallback` it says "fell back to ordinary OLS". In both cases the checklist says "the specified model was retained without automatic simplification".
- **Trigger / Impact:** Either policy with a zero variance estimate. The sheet contradicts itself about which model gave its *P* values.
- **Suggested Fix:** Build both sentences from the policy that actually ran.

### CB-1614 — Two-level simple effects are labelled Scheffé but use Šidák
- **Severity:** `P2`
- **Location:** `crates/stats-anova/src/posthoc/families.rs:1081-1084`, `:74-80` (`effective_multiplicity_spec_for_tab`)
- **Evidence:** When the compared factor has two levels, Scheffé is replaced by Šidák, but the footnote is built from the requested method. Reproduced in a 3 × 2 design: *t* = 2 on 12 df gives adjusted *P* = 0.1921, which is 1 − (1 − 0.0687)³, and the footnote says "Correction: Scheffe".
- **Trigger / Impact:** Factorial designs with a two-level factor and Scheffé selected. The reported method is not the one that was used.
- **Suggested Fix:** Pass the method that ran to the table builder, as one-way ANOVA does, and note the replacement.

### CB-1615 — Balanced three-way repeated-measures ANOVA ignores the requested interaction order
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/sheet/factorial/grouped.rs:614-650`; `crates/stats-anova/src/sheet/factorial/mv.rs:154`
- **Evidence:** The classical path always fits the full model. Reproduced with `max_interaction_order: 2`: complete data report the three-way interaction, and removing one value moves the analysis to REML and the row disappears. The formula setting is not passed either (read only).
- **Trigger / Impact:** The model depends on whether a value is missing, and the sheet does not say so.
- **Suggested Fix:** Use the classical path only when the full model was asked for, or state in the sheet that the full model was fitted.

### CB-1616 — Repeated-measures REML with unequal group sizes is described as balanced
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/sheet/factorial/reml.rs:579`; `crates/stats-anova/src/sheet/factorial/mod.rs:275-282`
- **Evidence:** `unbalanced` is set only from missing cells, not from the number of subjects per group. Found by reading; not run.
- **Trigger / Impact:** For example, three complete subjects in one group and five in the other: the checklist would say "Balanced cell sizes; Type I and Type III sums of squares coincide."
- **Suggested Fix:** Set the flag from the actual cell counts.

### CB-1617 — The nested ANOVA table mixes two methods without a note
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/sheet/nested.rs:117-145`
- **Evidence:** SS, df and MS are the classical values, while F and *P* come from REML. Reproduced: MS(groups) = 12 and MS(subclusters) = 0.0042 imply F = 2880, but the table shows F = 9.24 and has no footnote.
- **Trigger / Impact:** Most visible when the subcluster variance is estimated as zero. The REML value is the sensible one, but the table looks wrong.
- **Suggested Fix:** Add a footnote naming the source of F and *P*, and show the denominator df in the row.

### CB-1618 — Reversing the comparison direction scrambles names that contain " vs. "
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/posthoc/factorial_families.rs:187-215` (`swap_standard_multiplicity_outputs`)
- **Evidence:** The label is split at the first " vs. ". Reproduced: levels "WT vs. KO" and "X" give "KO vs. X vs. WT" instead of "X vs. WT vs. KO".
- **Trigger / Impact:** The numbers are right, but the row names the wrong groups.
- **Suggested Fix:** Build the label from the two stored group names.

### CB-1619 — The Friedman result does not say that its P value is approximate
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/sheet/one_way/rm.rs:507-534`
- **Evidence:** `p_value_method` is not set and no note is shown; Kruskal–Wallis sets it. Reproduced with three subjects in perfect agreement over three conditions: *P* = 0.0498 from chi-square, where the exact value is 6/216 = 0.0278.
- **Trigger / Impact:** Small studies, where the approximation is poor.
- **Suggested Fix:** Set `AsymptoticChiSquare` and add the note. An exact small-sample *P* value would be a separate improvement.

##### Pass 4: simplification

### CB-1620 — Duplicated helpers in the ANOVA code
- **Severity:** `P3`
- **Location:** `crates/stats-anova/src/posthoc/mod.rs:217`, `:246` (`factorial_pair_cells_exist`, `pair_cells_exist`); `crates/stats-anova/src/sheet/factorial/grouped.rs:386` (`collect_dropped_row_tp_labels`) and `reml.rs:230` (`declared_grouped_rows`); `CriticalValueMemo::get`
- **Evidence:** The first pair builds the same cells and tests for them. The second pair repeats the same rule for which empty rows count. `CriticalValueMemo::get` is called only by tests and carries an `allow(dead_code)`.
- **Trigger / Impact:** Maintenance only.
- **Suggested Fix:** Keep one helper of each pair, and make the memo function test-only or remove it.

#### Coverage: ANOVA

- All production code in `stats-anova` was read, except `results.rs` after line 310. The test files were not reviewed.
- Reproduced: CB-1609–CB-1615 and CB-1617–CB-1619. CB-1616 and CB-1620 rest on reading.
- No hardening or performance finding; nothing was timed.
- Read as sound: one-way, Welch, Brown–Forsythe and trimmed-means ANOVA; effect sizes; sphericity corrections; factorial Type I and III sums of squares; two- and three-way repeated measures; nested ANOVA; Kruskal–Wallis; ANCOVA; the REML likelihoods and the Kenward–Roger and Satterthwaite df.

#### Section: survival, clustering and multivariate

##### Pass 1: bugs

### CB-1621 — Cluster ANOVA gives a constant variable P = 0
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:1704-1711` (`kmeans_feature_anova`)
- **Evidence:** The test for "no variation" is exact, but rounding leaves tiny sums of squares. Reproduced: a column that is 0.1 everywhere gives F = ∞ and *P* = 0 with clusters of 5 and 5, and *P* = 0.016 with 3 and 3. A constant 37.2 with 3 and 3 also gives *P* = 0.
- **Trigger / Impact:** The cluster ANOVA table with a constant variable, for some values and cluster sizes.
- **Suggested Fix:** Treat a column as constant when its maximum equals its minimum, or compare the sums with a rounding limit based on the data.

### CB-1622 — Cluster ANOVA shows P values that are not valid tests, without a warning
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/sheet/mod.rs:466-483`
- **Evidence:** The clusters were chosen to separate these same variables, so F does not follow its usual distribution. Reproduced on 299 data sets of pure noise (30 rows, 3 variables, *k* = 2): every one had at least one variable with *P* < 0.05, and so did 593 of the 897 variables. The tab has no footnote and the checklist does not mention it.
- **Trigger / Impact:** Any use of the table. Noise looks like strong evidence.
- **Suggested Fix:** Drop *P* and the stars, or add a clear footnote that F is only descriptive.

### CB-1623 — Cosine and Pearson k-means can keep the worse grouping
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/clustering.rs:533-551` (`kmeans_pp_lloyd_unchecked`), used by `kmeans_multistart_core`
- **Evidence:** The algorithm minimises the sum of 1 − cos, but starts are compared by the sum of (1 − cos)². Reproduced with six rows and *k* = 2: the four end results have sums of 1.30, 1.46, 2.29 and 2.52, but the squared score is lowest for the 2.52 one. Two of the five multi-start runs returned that worst grouping.
- **Trigger / Impact:** Consensus clustering with cosine or Pearson distance. "Total WCSS" and the elbow curve also report the squared quantity, for all runs with these distances.
- **Suggested Fix:** Sum the distance unsquared, as Manhattan does, and name the quantity in the label.

### CB-1624 — The nested Cox comparison gives a P value for models that are not nested
- **Severity:** `P2`
- **Location:** `crates/stats-survival/src/survival/sheet/cox_sheet.rs:217-263` (`append_cox_nested_comparison`); the same gap in `crates/stats-regression/src/regression/sheet/mod.rs:317-357` (`append_linear_nested_comparison`)
- **Evidence:** Only the number of parameters, convergence and the order of the likelihoods are checked. Reproduced: `x1 + x2` against `x3` gives χ² = 5.61, df 1, *P* = 0.018 under the title "Nested Cox PH likelihood-ratio test", with no footnote. The linear version has no nesting check either, and turns a negative difference into F = 0 (read only).
- **Trigger / Impact:** The user picks two models that do not contain each other. The test does not apply, so the *P* value means nothing.
- **Suggested Fix:** Check that every column of the smaller model lies in the column space of the larger one. If not, leave out the test, say why, and keep AICc.

### CB-1625 — Ordinary k-means uses a single random start
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:444-459` (`kmeans_with_algorithm_from_dist`), called from `sheet/mod.rs:331`, `:342`, `:360`
- **Evidence:** Consensus mode uses eight starts; the ordinary fit and the sweep use one. Reproduced on 200 simulated data sets with six clusters, using one fixed seed: the single start was more than 5% above the best of 50 starts in 163 of them, and the elbow curve rose with *k* in 15. The reviewer's separate simulation gave 35% and 21%, so the rate depends on the seed and data.
- **Trigger / Impact:** Every k-means analysis without consensus. The grouping can be clearly worse than the best one, can change when consensus is turned on, and the sheet does not mention the single start.
- **Suggested Fix:** Use the multi-start routine for all paths and state the number of starts. Some stored test results will change.

### CB-1626 — The Marriott index votes for the smallest k when it underflows
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:857`, `:1354-1386` (`vote_second_diff`)
- **Evidence:** Reproduced with 90 rows, 20 variables and three clear clusters: the vote is 3. With the same data multiplied by 1e-10, every value is 0 and the vote is 2.
- **Trigger / Impact:** Many variables in very small units. The vote should not depend on units.
- **Suggested Fix:** Vote on the value relative to the total scatter, and show nothing when the displayed value underflows.

### CB-1627 — The proportional-hazards check says "no violation" when it cannot be computed
- **Severity:** `P3`
- **Location:** `crates/stats-survival/src/survival/cox.rs:1145-1153` (`schoenfeld_schur_score_tests`)
- **Evidence:** A variance of zero or below gives a statistic of 0 and *P* = 1. Reproduced with seven subjects whose covariate varies at only one event time: the fit converges and the global test gives χ² = 0, *P* = 1. The checklist then uses its "No violation detected" text, although it has a "test unavailable" branch.
- **Trigger / Impact:** Small studies in which the covariate varies at one event time only.
- **Suggested Fix:** Return `NaN` when the variance is negligible compared with its starting value. One existing test expects *P* = 1 here and must be changed on purpose.

### CB-1628 — Some clustering results are on a changed scale without saying so
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/clustering.rs:218` (`recompute_cluster_centroid`); `sheet/mod.rs:394`; `sheet/clustering.rs:102-170` (`append_column_hierarchical_tabs`)
- **Evidence:** Cosine and Pearson centroids are means of rows scaled to length 1, but the header says only "Centroid (X)". Column clustering standardises each column first, while row clustering does not. Reproduced: neither table has a footnote. With both directions selected, one cut height is applied to both scales (read only).
- **Trigger / Impact:** Centroids look like values in the user's units, and column distances cannot be reproduced from the table.
- **Suggested Fix:** Show centroids in data units or add a footnote. State the standardisation and the shared cut height.

### CB-1629 — The hazard-ratio table does not say which group is A
- **Severity:** `P3`
- **Location:** `crates/stats-survival/src/survival/sheet/km_sheet.rs:604-668`
- **Evidence:** Reproduced: the rows are "Log-rank", "Mantel-Haenszel" and "Peto one-step", and the columns say "Group A" and "Group B". No label, footnote or checklist item names the groups or gives the direction of the ratio.
- **Trigger / Impact:** A ratio of 0.5 can be read either way. If neither median is reached, the table offers no clue.
- **Suggested Fix:** Add a footnote naming groups A and B and stating that the ratio is A relative to B.

### CB-1630 — The Frey index can never suggest a single cluster
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:1404`, `:1553-1571`
- **Evidence:** At *k* = 1 the distance between clusters is set to 0 instead of "none", which makes the index negative there. Reproduced on noise: in all 6 of 600 runs where the index was at least 1 for every *k* from 2, it voted for 2 instead of using the code's own message "suggests k = 1". The original paper was not checked.
- **Trigger / Impact:** Adds a vote for two clusters when the index found none. Rare in this test.
- **Suggested Fix:** Leave the value empty at *k* = 1, and recheck the stored consensus result that counts Frey among the votes for 2.

##### Pass 2: hardening

### CB-1631 — Consensus clustering fails from 1,415 rows although 2,000 are allowed
- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:1147-1153`, `:1539-1542`
- **Evidence:** The gap statistic has a work limit of 50 million, and 25 × 1,415² is just above it. Its error stops the whole analysis. Reproduced: 1,414 rows work; 1,415 rows fail with `InvalidParameter { name: "gap_work" }`.
- **Trigger / Impact:** Data sets of 1,415–2,000 rows with consensus turned on. The user gets no clusters at all, although the other 16 indices could be computed.
- **Suggested Fix:** Check the limit first, record the gap vote as skipped with a reason, and continue.

### CB-1632 — One Hartigan check compares two different units
- **Severity:** `P3`
- **Location:** `crates/stats-multivariate/src/multivariate/kmeans_consensus.rs:1398` (`build_k1_validity_indices`)
- **Evidence:** For cosine and Pearson distance, a sum of squares in data units is compared with a limit in cosine units. Reproduced with two clear clusters: the vote is 2, but it becomes 4 when the data are multiplied by 1e-14. For *k* ≥ 2 the code uses the right limit (`coord_floor`).
- **Trigger / Impact:** Only extremely small values.
- **Suggested Fix:** Use `coord_floor` in both comparisons.

#### Coverage: survival, clustering and multivariate

- All production code in `stats-survival` and `stats-multivariate` was read, except the end of `stats-multivariate/src/lib.rs` and of `multivariate/mod.rs`. Integration tests were searched only.
- Reproduced: all twelve findings, apart from the parts marked "read only".
- No performance or simplification finding; nothing was timed.
- Read as sound: Kaplan–Meier estimates and intervals, restricted mean survival, log-rank and Gehan tests, hazard ratios, Cox likelihood and residuals, competing risks, MANOVA, principal components, correlation matrices, multiple imputation, hierarchical clustering and the other cluster indices.

#### Section: curve-fitting solver (`crates/fit/src`)

##### Pass 1: bugs

### CB-1633 — Row-means mode makes interpolated-unknown intervals too narrow
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/curves.rs` (`inverse_targets`, `interpolate_x_from_y`), `crates/fit/src/linear.rs` (`interpolate_x_list`), `crates/fit/src/result/linear.rs`
- **Evidence:** With `ReplicateFitMode::RowMeansOnly` the residual SD is the SD of a row mean. Unknowns are not collapsed the same way: a single unknown replicate is given that SD as if it were a row mean, and a mean of *m* unknowns divides the variance by *m* a second time (`sigma * sqrt(inv_w_raw / observations + quad)`). Probe, 2,000 simulated data sets (straight line, 10 X values, 3 replicates, 3 unknown replicates, one fixed seed): the 95% calibration interval covered the true X in 4,767 of 6,000 single unknowns (79%) and 1,597 of 2,000 means of three (80%). Individual-replicates mode on the same design gave 95% and 95%. The nonlinear path was run; the linear path was only read.
- **Trigger / Impact:** Fit a standard curve with "row means only" and interpolate unknowns. The calibration interval is too narrow, with no note.
- **Suggested Fix:** Treat an unknown row as one observation in this mode. For single replicates, withhold the interval or add the within-row variance, and say so in a footnote.

### CB-1634 — Horizontal-line comparison for a fully shared curve uses a null model that is not nested
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/comparison.rs` (`compare_vs_horizontal_line`, `horizontal_null_solver_config`, `classify_vs_horizontal`)
- **Evidence:** The null fit has no parameter rules, so each data set gets its own mean even when every curve parameter is shared. Reproduced with X = 1..6, A: Y = X, B: Y = X + 4 and a shared line: curve SS 48 with 10 df, null also 10 df, so no F test is run (P = N/A), ΔAICc = +3.79, and the report says "Not distinguishable from horizontal line". Against one common mean (SS 83, 11 df) the nested test is F(1, 10) = 7.29, P ≈ 0.022 (hand calculation). `horizontal_mean` reports only the first data set's mean (3.5) under the label "Pooled datasets".
- **Trigger / Impact:** Global fit with all parameters shared and data sets at different heights. A real slope is reported as flat, and the test is silently replaced by an AICc comparison.
- **Suggested Fix:** Share the null mean when all curve parameters are shared; otherwise pick a nested null or state that none exists. Report every fitted mean.

### CB-1635 — Fitting several polynomials with outlier detection on marks good fits as ambiguous
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/datasets.rs` (`solve_single_dataset_unit`, `solve_independent_batch`)
- **Evidence:** The centred polynomial solve is used only when `seed_override` is `None`. The outlier prefilter always passes a seed, so the final fit runs on raw powers of X. Reproduced with two `polynomial_2` data sets, X = 2000..2019: without outlier detection both converge, dependency 0.557 / 0 / 0.557. With "count only" or "eliminate", estimates and SEs are the same but every dependency is 1.000000 and every parameter is flagged `Ambiguous` and `UnboundedCi`. One data set alone is unaffected.
- **Trigger / Impact:** Turning on outlier detection for two or more data sets with X far from zero (years, temperatures in kelvin) makes a sound fit look unidentifiable.
- **Suggested Fix:** Convert the seed to the centred basis and keep the centred solve.

### CB-1636 — A curve with no residual degrees of freedom is reported as distinct from a horizontal line
- **Severity:** `P2`
- **Location:** `crates/fit/src/solver/comparison.rs` (`classify_vs_horizontal`), `crates/fit/src/solver/comparison_horizontal.rs` (`finalize_horizontal_line_report`)
- **Evidence:** With df = 0 there is no P value and no AICc, and the missing result falls through to `DistinctFromHorizontalLine`. Reproduced with a straight line through two points: "Distinct from horizontal line (P = N/A, ΔAICc = N/A)". Two such data sets give "All 2 datasets significantly outperform a horizontal line (P < 0.05)".
- **Trigger / Impact:** Any exactly determined fit. The report claims significance although no test was possible.
- **Suggested Fix:** Add a "not testable" class for a missing P value and AICc, and exclude it from the summary's significance claim.

### CB-1637 — The table of interpolated unknowns passed to later analyses carries the narrower interval without a label
- **Severity:** `P3`
- **Location:** `crates/fit/src/result/aux_tabs.rs` (`append_nonlinear_interpolated_tab`)
- **Evidence:** The result tab shows both the mean-response interval and the calibration interval. The follow-on table copies only `ci_lower` / `ci_upper`. Reproduced for one replicate at Y = 7.0: the table holds 3.402–3.565, while the calibration interval is 3.190–3.777. The table has no notes and does not name the interval.
- **Trigger / Impact:** Transforming or plotting interpolated concentrations from this table shows about a quarter of the calibration interval's width in this example.
- **Suggested Fix:** Pass on the calibration interval, or name the interval in a floating note.

### CB-1638 — Chi-square and F density curves start at zero where the density is infinite
- **Severity:** `P3`
- **Location:** `crates/fit/src/distribution_plot.rs` (`eval_continuous_point`)
- **Evidence:** A non-finite density is replaced by 0.0. Reproduced at X = 0 with default ranges: chi-square df = 1 gives 0.0 then 1.669 at the next grid point; F(1, 10) gives 0.0 then 1.133. Chi-square df = 2 is correct (0.5).
- **Trigger / Impact:** Plotting chi-square with df < 2 or F with numerator df < 2 draws a false rise from zero.
- **Suggested Fix:** Start the grid just above zero, or leave the point out.

##### Pass 2: hardening

### CB-1639 — Strict constraints between parameters use a fixed gap that swamps very small values
- **Severity:** `P3`
- **Location:** `crates/fit/src/solver/layout.rs` (`strict_above`, `strict_below`, `u_init`)
- **Evidence:** A strict `B > A` is enforced with a gap of at least `1e-12` in data units. Reproduced with `Y = A*X + B*(1-X)` and `B > A`, data scaled so the least-squares answer is A = 1.002, B = 1.502 times the scale. Scales 1 and 1e-9 are right. At 1e-12 the fit returns 0.752 and 1.752; at 1e-13 it returns −3.748 and 6.252. All report `Converged`. `u_init` also moves a start value by a fixed 0.01 when the bound is below 1e-6; that did not change the answers in this probe.
- **Trigger / Impact:** Custom equations with strict constraints on picomolar or smaller values in molar units. The constraint then changes the estimates without warning.
- **Suggested Fix:** Scale the gap and the start offset to the parameter values, or use the next representable number.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: curve-fitting solver

One reviewer read all production code in `crates/fit/src`; test files were skipped apart from one horizontal-line test. All seven findings were reproduced with temporary probes in `curvebook-fit`, removed afterwards. Read as sound, not run: the main and simplex solver steps, Poisson and robust fitting, identifiability, pooled df, confidence and prediction bands, nesting guards in model comparison, contrasts, information criteria, runs test, lack of fit, linear least squares and Deming regression.

#### Section: engine recalculation, undo and table edits (`crates/engine/src`)

CB-1640 to CB-1644 share one cause: analyses and graphs store positions (rows, columns, cells, levels), and table edits update only some of them. One shared remap step would be safer than separate fixes.

##### Pass 1: bugs

### CB-1640 — Sorting or inserting rows leaves analyses pointing at the wrong rows
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/structure.rs` (`remap_after_insert_rows`), `crates/engine/src/cmd/table/sort_rows.rs`
- **Evidence:** Both paths move links and graph point formatting, but not row numbers stored in analysis settings. Two cases were reproduced:
  - Grouped table with rows Vehicle, Low, High and a two-way ANOVA with Dunnett against row 0. After `table.sortRows` by row title, every comparison is against High.
  - Baseline removal with `RowRangeMean` rows 0–2 on 1, 2, 3, 10, 20 gives −1, 0, 1, 8, 18. After `table.insertRows` at row 0, the same values give −0.5, 0.5, 1.5, 8.5, 18.5, because the window now holds the blank row and two of the three baseline rows.
  - Both results are `UpToDate` with no warning. By reading only: `selected_pairs`, `preselected_pairs` and `nnt_treatment_row` have the same gap.
- **Trigger / Impact:** Sorting or inserting rows silently changes the control group or the baseline. The comparison labels do show the new control; the baseline result shows nothing.
- **Suggested Fix:** Add one row remap for analysis settings, used by insert and sort. If a sorted baseline window is no longer contiguous, refuse the sort or mark the result failed.

### CB-1641 — Inserting a column in a grouped table changes the control or the cells a two-way ANOVA compares
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/remap_analysis.rs` (`FactorialAnova` arm)
- **Evidence:** With `control_factor: None` the control is shifted as a column number, although the analysis resolves it as a row. `preselected_pairs` hold `row * columns + column` and are not re-encoded for the new column count. Reproduced on a 3 × 2 table after inserting a blank first column:
  - Dunnett against Low (index 1) becomes Dunnett against High, at once and without a warning.
  - The chosen pair Vehicle:C1 vs Low:C1 fails while the new column is blank. Once it is filled the result is `UpToDate` and compares Vehicle:New vs Vehicle:C2.
  - CB-1554 (graph brackets) and CB-1555 (methods text) are separate.
- **Trigger / Impact:** Adding a column to a grouped table with an existing two-way ANOVA. The comparisons answer a different question.
- **Suggested Fix:** Resolve the factor as the analysis does before remapping, and re-encode the pairs with the old and new column counts.

### CB-1642 — Inserting a column does not update analyses and graphs built on a transformed copy of the table
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/table/convert/mod.rs` (`remap_result_and_graph_dependents`)
- **Evidence:** Only analyses and graphs that use the edited sheet directly are remapped. Reproduced with columns A, B, C, a log transform of all columns, and a t test on the transform comparing B with C. After `table.insertColumn` at 0 the transform holds New, A, B, C, the selection is still `[1, 2]`, and the test compares A with B (P changes from 0.0068 to 0.0071) with no warning. The graph on the transform keeps its old column numbers 0–2, so it shows New, A, B.
- **Trigger / Impact:** The common chain table → transform → test or graph. By reading only: point formatting on such graphs is not moved by row edits either.
- **Suggested Fix:** Walk downstream results in dependency order and work out each transform's output columns. Warn where that is not possible.

### CB-1643 — Changing the level order moves the control group in a multiple-variables factorial ANOVA
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/multivariate.rs` (`exec_set_categorical_order`)
- **Evidence:** Controls and pairs are stored as positions in the level order, and the command changes only the order. Reproduced with Dose levels Vehicle, Low, High and Dunnett against level 0: after `table.setCategoricalOrder` with `alphabetical`, every comparison is against High, `UpToDate`, no warning.
- **Trigger / Impact:** Reordering levels for display changes the analysis.
- **Suggested Fix:** Remap level positions by label in dependent factorial analyses.

### CB-1644 — A two-group test with default columns switches groups when a column is inserted
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/convert/remap_analysis.rs` (`map_selected_data_sets`), `crates/stats/src/two_group/sheet/extract.rs` (`extract_two_group_wide_columns`)
- **Evidence:** An empty selection means "the first two columns" and stays empty after an insert. Reproduced with columns A and B and an unpaired t test without a selection: after inserting a first column the test fails with a warning, and once the column is filled it compares New with A instead of A with B.
- **Trigger / Impact:** Inserting a column before the second group of a default test.
- **Suggested Fix:** Save the default pair when the test is created, as multiple-variables tables do, or make it explicit on insert.

### CB-1645 — Undoing a cell edit does not restore point formatting that the edit removed
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/cells.rs` (`prepare_fast_set_cell_typed`), `crates/engine/src/undo.rs` (`SingleCellDelta`), `crates/engine/src/cmd/graph/point_overrides.rs` (`prune_out_of_bounds_point_overrides`)
- **Evidence:** The fast path is avoided only for formatting on the edited sheet's own graphs. Recalculation deletes formatting that is out of range on any graph, and the undo record holds no graph sheets. Reproduced with a filter `[A] > 0` on five rows and a coloured fifth point: setting one value to −1 leaves 4 rows and no formatting; undo restores 5 rows but not the formatting.
- **Trigger / Impact:** Edit and undo on a table feeding a filtered graph loses formatting for good.
- **Suggested Fix:** Use the full snapshot when a downstream graph has point formatting, or store those graphs in the undo record.

### CB-1646 — Duplicating a sheet with an old-format link erases typed cells in the link area
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs` (`exec_sheet_duplicate`), `crates/engine/src/cmd/table/import/relink.rs` (`exec_relink_source`)
- **Evidence:** Links from old files carry a marker (`legacy_unverified_links`) that protects typed cells on first refresh. Duplicating copies the link but not the marker. Reproduced with a typed 999 in the link area: the copy still has it after `sheet.duplicate`, then loses it on `project.recalculate`, while the original keeps it. By reading only: `table.relinkSource` clears the same area on the original without the protecting step; the attempt to run this did not get as far as relinking.
- **Trigger / Impact:** Projects migrated from the older link format. Typed data disappear without a warning.
- **Suggested Fix:** Copy the marker with each region, and run the protecting step when relinking.

### CB-1647 — A link can be created with the wrong source kind and then stops following its cells
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/paste_link.rs` (`resolve_internal_link_kind`)
- **Evidence:** An explicit `source_kind` is not checked against the source sheet, and the code that moves links matches only the data-sheet kind. Reproduced with a link to rows 2–4 of a data sheet: with `analyzable_result` the link is accepted, and after inserting a row above the source it reads 2, 3, 4 instead of 3, 4, 5. The default kind follows correctly.
- **Trigger / Impact:** Automation callers only.
- **Suggested Fix:** Reject a kind that does not match the sheet, also inside `link_spec`.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

### CB-1648 — Link and CSV import commands keep their own rollback copies
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/relink.rs` (`prev_ds`), `crates/engine/src/cmd/table/import/csv.rs` (`pre_import_snapshot`, `pre_info_snapshot`), `crates/engine/src/cmd/table/import/paste_link.rs` (`prev_ds`)
- **Evidence:** `Session::execute` restores the whole document on any error (`restore_before` in `crates/engine/src/lib.rs`), yet these handlers also restore sheets by hand. In `csv.rs` and `paste_link.rs` the copy is also used to compare old and new state, so only the restore code is redundant there. Read only; the cost was not measured.
- **Trigger / Impact:** Mostly extra code that can drift. See pitfall 28.
- **Suggested Fix:** Remove the manual restores after checking that every caller goes through the session.

##### Pass 4: simplification

### CB-1649 — Results and graphs are cloned by two near-identical pairs of functions
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/sheet/clone_family.rs` (`clone_downstream_results`, `clone_downstream_graphs` and their `_from_slice` versions)
- **Evidence:** Each pair repeats the same ID allocation, remapping and note rewriting and differs only in where the source sheets come from. The layout function already calls its slice version. Read only.
- **Trigger / Impact:** A new reference field handled in one copy can be missed in the other.
- **Suggested Fix:** Have the document versions call the slice versions.

#### Coverage: engine recalculation, undo and table edits

- Read in full by one reviewer: `dag`, `undo.rs`, `lib.rs`, `services/batch.rs`, most of `cmd/table` including `import` and `convert`, and in `cmd/sheet` the create, clone, order and note commands.
- Not read: `cmd/sheet/apply_pipeline.rs`, the end of `convert/remap_graph.rs`, the test files, and the rest of the engine.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: CB-1640 to CB-1647, apart from the parts marked "by reading only".
- Rejected after probing: tidy import of JSON numbers with a comma decimal separator gives the right numbers; renaming a table did not change frozen results' titles, because automatic titles do not contain the table title. The rename code does lack a frozen check, which matters only if such a title is stored in the file.
- Read as sound, not run: dependency order and cycle checks, frozen and imported sheets, recalculation fingerprints, batch rollback, direct dependents after a column insert, table conversions, variable renames, deletion, and plate-map import.

#### Section: maths routines, formulas and Monte Carlo (`crates/math`, `crates/transform-formula`, `crates/monte-carlo`)

##### Pass 1: bugs

### CB-1650 — Bootstrapping a principal component analysis on a Column table destroys the pairing between columns
- **Severity:** `P1`
- **Location:** `crates/monte-carlo/src/lib.rs` (`infer_bootstrap_design_context`), `crates/monte-carlo/src/resample.rs` (`resample_column_table`)
- **Evidence:** Rows are kept together only for paired two-group tests, Bland–Altman, Passing–Bablok and repeated-measures designs. Every other analysis falls into `_ => {}` and each column is resampled on its own, although multivariate analyses read Column tables row by row. Reproduced with ten nearly collinear rows (r = 0.998, first component 99.9% of the variance), 2,000 iterations: the same data give a mean first-component share of 99.9% from a Multiple Variables table and 63.6% (SD 9.5%) from a Column table.
- **Trigger / Impact:** Monte Carlo on a PCA of a Column table. The result describes unrelated columns and is shown as up to date; the checklist mentions independent resampling only as information. A correlation matrix is resampled the same way, but exposes no value that can be tracked, so its Monte Carlo summary is unaffected today.
- **Suggested Fix:** Keep rows together for `Multivariate`, and replace `_ => {}` with an exhaustive match. Decide the case for generalized linear models, row statistics and multiple row t tests at the same time; those were not traced.

### CB-1651 — Bootstraps of XY, Multiple Variables and Survival tables also draw blank rows
- **Severity:** `P2`
- **Location:** `crates/monte-carlo/src/resample.rs` (`resample_xy_table`, `resample_mv_table`, `resample_survival_table`)
- **Evidence:** Rows are drawn from the full table height, so the number of real points varies between iterations. The paired Column path filters blank rows first. Reproduced on XY with five points and a linear fit, 4,000 iterations: SD of the slope 0.206 with 11 failed iterations; with seven blank rows below, 0.234 with 257 failed. Multiple Variables and Survival use the same code and were only read.
- **Trigger / Impact:** New tables start with 12 rows, so this is the normal case for small data sets. Trailing blank rows change the answer.
- **Suggested Fix:** Draw only from rows with usable data, as `resample_column_paired` does.

### CB-1652 — Parts-of-whole bootstrap gives meaningless results for fractions and percentages
- **Severity:** `P2`
- **Location:** `crates/monte-carlo/src/resample.rs` (`resample_multinomial_cols`)
- **Evidence:** The sample size is the sum of each cell rounded to a whole number, with no check that cells are counts. Reproduced with 500 iterations each:
  - 0.4, 0.3, 0.2, 0.1 gives a size of 0, so every iteration returns the original data and every SD is 0.
  - 0.5, 0.3, 0.2, 0 gives a size of 1, so each iteration puts everything in one slice.
  - 12.5, 37.5, 25, 25 gives a size of 101.
  - The checklist says "Multinomial slice counts" in every case.
- **Trigger / Impact:** Slices entered as fractions or percentages, which is common.
- **Suggested Fix:** Refuse non-integer cells with a clear message before the first iteration.

### CB-1653 — Rolling SD of constant data is not zero, and a rolling z-score then reports ±2.58
- **Severity:** `P2`
- **Location:** `crates/transform-formula/src/agg.rs` (`MomentsAgg::combine`), `crates/transform-formula/src/window.rs` (`compute_center_or_z_from_agg`)
- **Evidence:** The running mean picks up rounding error, so the SD is tiny but not 0, and the z-score is blanked only when the SD is exactly 0. Reproduced with ten rows of 0.1 and a frame of the current and five preceding rows: SD 5.4e-18 and z = −2.58 in rows 6–9. With 0.7, z = +2.58. With 0.5 the values are blank, as they are without a frame.
- **Trigger / Impact:** Any flat stretch in a series can show convincing outlier scores.
- **Suggested Fix:** Track the smallest and largest value and return an SD of 0 when they are equal.

### CB-1654 — `NOT (A + B) > 10` is read as `(NOT (A + B)) > 10`
- **Severity:** `P3`
- **Location:** `crates/transform-formula/src/parser/parse.rs` (`parse_prefix`)
- **Evidence:** `not` followed by a bracket is always treated as a function. `docs/reference/tables.md` says `NOT` binds more loosely than comparisons. Reproduced with A + B = 5: the bracketed form gives 0; `NOT A + B > 10` and `NOT ((A + B) > 10)` give 1.
- **Trigger / Impact:** The bracketed form can never be true, so a filter written this way drops every row.
- **Suggested Fix:** Treat `not (` as the operator, or document the exception.

### CB-1655 — A variable cannot be renamed when a formula writes its name in different letter case
- **Severity:** `P3`
- **Location:** `crates/transform-formula/src/parser/rewrite.rs` (`rewrite_formula_column_refs`), `crates/engine/src/cmd/table/titles.rs`
- **Evidence:** Formulas find columns regardless of case, but the rename matches exactly. Reproduced with a column `Dose` and the formula `dose * 2`: renaming to `Conc` fails with "would no longer resolve", and the advice to choose unique titles cannot help.
- **Trigger / Impact:** Blocked rename; no data are changed.
- **Suggested Fix:** Accept a unique match that ignores case in both places.

##### Pass 2: hardening

### CB-1656 — Monte Carlo reports a 0% hit rate and "up to date" when no iteration was usable
- **Severity:** `P2`
- **Location:** `crates/monte-carlo/src/report.rs` (`build_monte_carlo_result_sheet`), `crates/monte-carlo/src/lib.rs` (`run_monte_carlo_with_executor`)
- **Evidence:** With nothing retained the hit rate is set to 0 instead of left undefined. Reproduced with a misspelled tracked name: 0 of 50 iterations retained, `HitRate` = 0, status `UpToDate`, no command warning. A checklist warning gives the counts. By reading only: failure messages from the iterations are discarded.
- **Trigger / Impact:** A power study with a wrong name or failing analyses reads as 0% power, and anything linked to `HitRate` receives 0.
- **Suggested Fix:** Leave the hit rate empty, mark the result failed, and keep the first failure message.

### CB-1657 — "Simulated SD" is recorded as 0 when it is undefined
- **Severity:** `P3`
- **Location:** `crates/monte-carlo/src/chain.rs` (`extract_builtin_summary`)
- **Evidence:** `stats.sd.or(Some(0.0))`. Reproduced with a table holding one value: the SD is 0 in all 50 iterations.
- **Trigger / Impact:** Tables with one active value. The report suggests no variation.
- **Suggested Fix:** Return the missing value, and leave the SD out when a table can hold only one value.

### CB-1658 — `hyp2f1` returns wrong values without an error for very large parameters
- **Severity:** `P3`
- **Location:** `crates/math/src/special/hypergeom/mod.rs` (`integrate_log_sum_exp_trap`)
- **Evidence:** If the integral has not settled after the last refinement, the last value is returned as a success. Reproduced through the formula function: `hyp2f1(1, 1e12, 2e12, 0.9)` = 2.029, expected about 1.818; `hyp2f1(1, 1e13, 3e13, 0.9)` = 3.3e-5, expected about 1.429 (large-parameter limits). At 1e8 the value is right to about 1e-8. The confluent function U shares the code and was only read.
- **Trigger / Impact:** Extreme parameters only.
- **Suggested Fix:** Return `NotConverged` when the last change exceeds a loose limit such as 1e-8.

### CB-1659 — Dunnett P values are off by up to about 20% in the far tail for very unbalanced designs
- **Severity:** `P3`
- **Location:** `crates/math/src/dist/dunnett.rs` (`integrate_z0_with_scales`)
- **Evidence:** Extra integration panels are added only above a treatment-to-control size ratio of about 624. Reproduced against an independent integration in R (two-sided):

  | Design | CurveBook | Reference | Error |
  |---|---|---|---|
  | ratio 99, 5 treatments, df = ∞, d = 4 | 1.0816e-4 | 9.850e-5 | +9.8% |
  | ratio 600, 2 treatments, df = ∞, d = 4 | 5.455e-5 | 6.949e-5 | −21.5% |
  | n = 1200 vs 2, 2 treatments, df = 2399, d = 3.5 | 4.877e-4 | 5.145e-4 | −5.2% |
  | n = 1000 vs 10, 3 treatments, df = 3006, d = 4 | 9.151e-5 | 8.907e-5 | +2.7% |
  | ratio 9, 3 treatments, df = ∞, d = 4 | 1.3902e-4 | 1.3902e-4 | < 0.001% |
- **Trigger / Impact:** Very small P values with a tiny control group. The reviewer's port found at most 0.1% error near P = 0.05; that was not rerun.
- **Suggested Fix:** Add the extra panels from a ratio of about 10, or always.

### CB-1660 — Flagged fits kept in a Monte Carlo summary are not counted
- **Severity:** `P3`
- **Location:** `crates/monte-carlo/src/lib.rs` (`run_monte_carlo_with_executor`), `crates/monte-carlo/src/report.rs`
- **Evidence:** With exclusion off, which is the default, flagged fits are marked only in the iteration list. Reproduced with 100 iterations of a decay fit: 52 are labelled flagged, while the overview shows 0 under "Excluded iterations (Flagged/Ambiguous/Unconverged)" and the checklist does not mention them. With exclusion on, the 52 are reported. `docs/reference/analyses/transforms.md` says the overview counts flagged iterations.
- **Trigger / Impact:** Summaries can rest largely on poor fits without saying so.
- **Suggested Fix:** Add a row for retained flagged iterations and a checklist warning when it is above 0.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: maths routines, formulas and Monte Carlo

- One reviewer read all production code in the three crates. Tests in `math` and `transform-formula` were not audited.
- Reproduced with temporary probes in `curvebook-engine` and `curvebook-math`, removed afterwards: all eleven findings, apart from the parts marked as only read.
- Seen, not recorded as a finding: `0 < A < 10` is read as `(0 < A) < 10`, which is always true for a non-missing A. The documentation does not say how chained comparisons behave.
- Reported sound by the reviewer, not rerun: error, gamma, beta and Bessel functions, normal, t, F and chi-square tails, noncentral distributions, studentized range, normality constants, quantiles, root finding, matrix decompositions, random number generation, formula budgets and cancellation, window frames, and iteration seeds.

_Remediation: every finding in this wave (`CB-1581`–`CB-1660`, completing all 159 findings `CB-1502`–`CB-1660`: 12 `P1`, 64 `P2`, 83 `P3`) is fixed and verified on branch `audit/post-66bcaf8d-wave`._

#### Section: file access, export and automation

##### Pass 1: bugs

### CB-1661 — A save that reached the disk can be reported as a retryable failure
- **Severity:** `P2`
- **Location:** `crates/platform/src/fs/atomic.rs` and `crates/platform/src/confined_fs.rs` (`write_atomic_guarded_with_hook`), `crates/engine/src/path_policy/mod.rs` (`map_write_platform_err`), `crates/engine/src/cmd/project/io.rs` (`exec_project_save`)
- **Evidence:** By reading. After the rename, syncing the folder and reading the file's metadata can still fail. That error is mapped to `io_error` with `retryable: true`, and the session keeps the old file fingerprint.
- **Trigger / Impact:** A disk error or full disk right after the rename. The new file is in place, but the save is reported as failed, and a retry is refused because the file was "modified externally".
- **Suggested Fix:** Treat failures after the rename as a successful save with a durability warning, and store the new fingerprint.

### CB-1662 — Saving to a relative path removes the portable path of every linked file
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/project/io.rs` (`exec_project_save`), `crates/engine/src/cmd/table/import/provenance.rs` (`refresh_external_link_relative_paths`, `compute_project_relative_link_path`)
- **Evidence:** Without a path restriction the save path is used as typed, and a folder that is not absolute gives no relative link path. Reproduced: a project saved with an absolute path keeps `book.xlsx`; saved again through a relative path, the link's relative path is gone in memory and in the file. By reading: the links are changed before the write, so a failed save changes them too.
- **Trigger / Impact:** Command-line and scripted saves with a relative path. If the project folder is later moved, the links no longer find files that moved with it.
- **Suggested Fix:** Make the save path absolute first, and change the links only after the write succeeds.

### CB-1663 — A live atomic batch is reported as rolled back when the connection was lost
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/live_control.rs` (`execute_live_command_batch`)
- **Evidence:** Reproduced with a test desktop that reads the batch and closes the connection: the reply has `rolled_back: true`, `session_rolled_back: true` and `failed_index: 0`, while its own advice says the desktop may have applied the request.
- **Trigger / Impact:** Connection loss or timeout after the batch was sent. A client that trusts the flags repeats a batch that may already have been applied.
- **Suggested Fix:** Report the outcome as unknown when no reply was received.

### CB-1664 — A batch that ran is reported only as too large when its reply does not fit
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/live_control.rs` (`execute_live_command_batch`), `crates/mcp/src/tools/batch.rs` (`execute_batch_items`), `crates/ui-egui/src/control_io/dispatch.rs` (`handle_command_batch`)
- **Evidence:** Reproduced on the live route, atomic and not: the test desktop returns a successful but oversized reply, and the result is `resource_limit` with advice to split the batch. Nothing says the commands ran. The headless and desktop routes were only read.
- **Trigger / Impact:** Batches with large results. Following the advice applies the commands twice.
- **Suggested Fix:** State that the batch was committed, and return the list of completed commands without their payloads.

### CB-1665 — A live CSV import that succeeded can be returned as a retryable error
- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/open.rs` (`apply_csv_import_live`)
- **Evidence:** After the import, the document is inspected, and a failure of that step is returned as the result of the tool. Reproduced for append and replace: the test desktop accepts the import and then disappears; the tool returns `io_error` with `retryable: true`. The equivalent function for other formats ignores the failure.
- **Trigger / Impact:** Connection loss between the two steps. Retrying an append adds the data twice.
- **Suggested Fix:** Return success without the inspection details.

### CB-1666 — `inspect_project` shows an empty project when the desktop cannot be inspected
- **Severity:** `P2`
- **Location:** `crates/mcp/src/tools/inspect.rs` (`handle_doc_inspect`)
- **Evidence:** An error from the live inspection is replaced by an empty object. Reproduced: the tool succeeds with an empty title, `dirty: false` and `total_sheet_count: 0`.
- **Trigger / Impact:** Connection loss or a failed inspection. A client can conclude that there is no unsaved work and replace the project.
- **Suggested Fix:** Return the error.

### CB-1667 — Saving discards finished background results that have not been collected
- **Severity:** `P3`
- **Location:** `crates/mcp/src/tools/mod.rs` (`mutate_active_session`), `crates/mcp/src/formats/save.rs`, `crates/mcp/src/formats/open.rs`
- **Evidence:** The change counter is raised before the operation runs. Reproduced: a finished analysis task is readable, but after a save it becomes a `conflict` saying the project was modified while the task was running. By reading: a failed save or failed append import has the same effect.
- **Trigger / Impact:** A client that saves before collecting a result loses it and is told to run the task again.
- **Suggested Fix:** Use `try_mutate_active_session`, and do not discard tasks that already finished.

### CB-1668 — Saves inside a permitted folder drop macOS file metadata
- **Severity:** `P3`
- **Location:** `crates/platform/src/confined_fs.rs` (`write_atomic_guarded_with_hook`)
- **Evidence:** The function ignores `preserve_os_metadata`, which `crates/engine/src/path_policy/mod.rs` requests. Reproduced by overwriting a file that has an extended attribute: the unrestricted write keeps it, the confined write loses it.
- **Trigger / Impact:** Finder tags, comments and access rules disappear when automation overwrites a file.
- **Suggested Fix:** Copy the metadata before the rename, as `fs/atomic.rs` does.

### CB-1669 — A large screenshot saved to a file is returned as an error that advises saving to a file
- **Severity:** `P3`
- **Location:** `crates/mcp/src/gui_tools.rs` (`format_screenshot_result`)
- **Evidence:** The inline size limit is applied even when `path` was given. Reproduced at this function with an image just above 6 MiB: `resource_limit`, "Pass `path` to write the PNG screenshot to disk". That the desktop has already written the file was only read.
- **Trigger / Impact:** Large screenshots. The file exists but the call fails.
- **Suggested Fix:** Skip the inline limit and return the path when one was given.

### CB-1670 — Clients are not told when some commands add or rename sheets
- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/mod.rs` (`command_id_may_change_sheet_inventory`)
- **Evidence:** The commands are listed by hand. Reproduced: `table.simulateXy`, `graph.setSpec`, `graph.initialize` and `layout.setSpec` change the resource list without a `resources/list_changed` notification; `sheet.createData` sends one.
- **Trigger / Impact:** Clients that cache the list show missing sheets or old titles.
- **Suggested Fix:** Compare the sheet list before and after each command.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: file access, export and automation

- One reviewer read the engine's path policy, crash guard, export, project, image, access and effect code and the parts of `Session` that use them; all production code in `crates/platform`; and `crates/mcp` except the generated `ui_catalog.rs`. `tools/catalog.rs`, `prompts.rs` and the end of `tools/inspect.rs` were skimmed. Tests were not audited.
- Reproduced with temporary probes, removed afterwards: CB-1662 to CB-1670, apart from the parts marked as only read. CB-1661 was only read.
- Not settled: finished task results are limited by number, not size; opening a folder on Windows when the path contains spaces needs a check on Windows.
- Reported sound by the reviewer, not rerun: private files, the subprocess runner, control authentication, locks, task states, cancellation, single-command replies, separate read and write roots, and resources.

#### Section: data transforms, conversions and imports

##### Pass 1: bugs

### CB-1671 — Transformed confidence intervals can exclude the estimate
- **Severity:** `P1`
- **Location:** `crates/transform/src/ops/math.rs` (`convert_parametric_row_to_asymmetric_ci`, `transform_explicit_limits`, `transform_mean_low_high`, `transform_parametric_summary`)
- **Evidence:** Only the two ends of the interval are transformed, then sorted. That is wrong when the interval contains a turning point or a point where the function is undefined. Reproduced with asymmetric endpoints and no warning: mean 1, SD 0.5, n 3 under the reciprocal gives 1 with limits −4.13 to 0.446; mean 0, SD 1, n 5 under the square gives 0 with both limits 1.54. With the default setting, the square of mean 0, SD 1 is stored with SD 0. Tables with explicit limits were only read.
- **Trigger / Impact:** Reciprocal, square and similar transforms of summary data whose interval crosses 0. The stored interval is wrong, and so are plots and analyses that use it.
- **Suggested Fix:** Check whether the interval contains a turning point or an undefined point. Include the turning point's value, or leave the limits empty with a warning.

### CB-1672 — The asymmetric interval option is ignored when only some columns are selected
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/math.rs` (`transform_datasets_with_ci`)
- **Evidence:** The option applies only when every data set is selected. Reproduced with three columns of mean 10, SD 2, n 4 and log10: with all selected the result has limits 0.8336 to 1.1200; with two selected it is mean and SD 0.0880. No warning.
- **Trigger / Impact:** Transforming a subset of columns gives a different kind of error than requested.
- **Suggested Fix:** Convert the selected columns, or refuse the combination.

### CB-1673 — Derived columns change value when the filter mentions them
- **Severity:** `P2`
- **Location:** `crates/transform/src/ops/select.rs` (`prepare_select_input`)
- **Evidence:** Derived columns are calculated after filtering, unless the filter refers to one, in which case all are calculated before it. Reproduced with A = 1, 2, 10, B = 1, 1, 0 and D = `A / max(A) OVER ()`: the filter `B > 0` gives D = 0.5, 1; `B > 0 and D >= 0` keeps the same rows but gives D = 0.1, 0.2.
- **Trigger / Impact:** Derived columns that summarise several rows, such as normalising to a maximum or mean.
- **Suggested Fix:** Use one documented order, or require the user to choose.

### CB-1674 — Converting a grouped table pools groups that share a title without warning
- **Severity:** `P2`
- **Location:** `crates/transform/src/archetype_convert/to_mv.rs` (`convert_grouped_reps_to_mv`, `convert_grouped_summary_to_mv`)
- **Evidence:** Reproduced with two columns titled `Drug` holding 1 and 9: both rows get the factor level `Drug`, and the result says `lossy: false` with no warnings. The conversion from XY tables warns. The summary version was only read.
- **Trigger / Impact:** Repeated titles. Two groups become one in later analyses.
- **Suggested Fix:** Give the same warning as the XY conversion.

### CB-1675 — Wrapping imported values into rows shifts them after blank or missing cells
- **Severity:** `P2`
- **Location:** `crates/transform/src/import.rs` (`apply_stage3_reshape`), `crates/ui-egui/src/import_state/preview_eval.rs` (`RowWrapBlock`)
- **Evidence:** Reproduced for a linked file `1,2,3`, blank line, `4,5,6` wrapped at 3 per row: the table holds 1, 2, 3 / empty, 4, 5 / 6, with or without skipping blanks. By reading: the preview and unlinked import drop every empty value, which gives 1, 2, 3 / 4, 5, 6 here, but turns `1,,3,4` at 2 per row into 1, 3 / 4.
- **Trigger / Impact:** Plate or block data with blank lines or missing wells. Values land in the wrong column, and the preview differs from the linked result.
- **Suggested Fix:** Use one function for both: drop blank lines, and keep missing cells inside a line.

### CB-1676 — Stacking imported columns closes gaps in short rows
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs` (`apply_stage3_reshape`, `ByColumns`)
- **Evidence:** Reproduced with lines `1,2`, `3`, `5,6` stacked at 3 per column: the second column is 2, 6 instead of 2, empty, 6.
- **Trigger / Impact:** Files with uneven line lengths. Later values move up a row.
- **Suggested Fix:** Fill short lines with empty cells before stacking.

### CB-1677 — Column titles of linked imports are read as data
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs` (`apply_stage2_filter`, `header_cell_title`)
- **Evidence:** Reproduced: the titles `0.10` and `007` become `0.1` and `7`, and `NA` and `Drug*` are dropped, so the target keeps its old titles.
- **Trigger / Impact:** Concentrations, codes or marked names used as titles.
- **Suggested Fix:** Take titles from the original text.

### CB-1678 — Importing long-format data to a column table ignores the X column
- **Severity:** `P3`
- **Location:** `crates/transform/src/tidy.rs` (`pivot_tidy_to_column`)
- **Evidence:** Reproduced with group A at dose 1 (value 10) and dose 100 (value 90), and no replicate column: both become replicates of A, without a warning.
- **Trigger / Impact:** Different doses or times are pooled into one group.
- **Suggested Fix:** Warn, or split the groups by X.

### CB-1679 — Unstacked rows are labelled with one group's identifiers
- **Severity:** `P3`
- **Location:** `crates/transform/src/mv_pivot.rs` (`execute_column_pivot`)
- **Evidence:** The first group with a value in a row sets its title. Reproduced with Alice and Bob in A, Carl and Dan in B: the rows are titled Alice and Bob, and also hold Carl's and Dan's values.
- **Trigger / Impact:** Unpaired data with a row title column. Values appear to belong to the wrong subject.
- **Suggested Fix:** Use a title only when all groups agree on it.

### CB-1680 — Converting to a grouped table ignores the chosen category order
- **Severity:** `P3`
- **Location:** `crates/transform/src/mv_pivot.rs` (`pivot_mv_one_factor_to_grouped`, `pivot_mv_summary_to_grouped`)
- **Evidence:** Reproduced with the order Vehicle, Low, High: the rows come out as High, Low, Vehicle, their order in the data. The summary version was only read.
- **Trigger / Impact:** Wrong order in tables and graphs, and possibly the wrong first or control group.
- **Suggested Fix:** Use `ordered_active_levels`, as the other conversions do.

### CB-1681 — "Append rows" leaves a gap when the table has empty rows at the end
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs` (`place_grid`)
- **Evidence:** `PlacementMode::AppendRows` in `crates/doc/src/link_types.rs` is documented as starting after the last non-empty row. Reproduced with 5 filled rows of 12: the new values start at row 13.
- **Trigger / Impact:** Any table with spare rows.
- **Suggested Fix:** Start after the last non-empty row.

### CB-1682 — A plate group can merge with another group named like its dilution
- **Severity:** `P3`
- **Location:** `crates/transform/src/plate.rs` (`build_plate_column_sheet`, `ensure_column_bucket`)
- **Evidence:** Groups with several dilutions get titles such as `Drug (1)`. Reproduced with `Drug` at dilutions 1 and 2 and a separate group named `Drug (1)`: 10 and 99 end up in the same column, with no warning about the merge.
- **Trigger / Impact:** Rare, because it needs a matching name.
- **Suggested Fix:** Identify columns by group and dilution, and make the titles unique afterwards.

##### Pass 2: hardening

### CB-1683 — One blank line makes some linked imports fail
- **Severity:** `P3`
- **Location:** `crates/transform/src/import.rs` (`unstack_grid_by_group`, `apply_grid_baseline`)
- **Evidence:** Reproduced: unstacking `1,A`, blank line, `2,B` fails with "unstack_group_column 1 out of bounds", and a baseline fails with "missing active numeric value". Without the blank line the unstacking works.
- **Trigger / Impact:** Files with blank lines. The error does not point to the cause.
- **Suggested Fix:** Drop blank lines before these steps.

### CB-1684 — One unusable series stops the derivative of every series
- **Severity:** `P3`
- **Location:** `crates/transform-curve/src/curve/calculus.rs` (`apply_curve_calculus_selected`)
- **Evidence:** Reproduced with a good series and one holding a single point: the first derivative fails with "differentiation requires at least 2 points". The good series alone works, and the integral handles both.
- **Trigger / Impact:** Tables with an empty or nearly empty column. The message does not name the series.
- **Suggested Fix:** Leave the unusable series empty with a warning, as the area analysis does.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: data transforms, conversions and imports

- One reviewer read all production code in `crates/transform`, and in `crates/transform-curve` the calculus, smoothing and LOWESS code and `auc.rs` to about line 900. The rest of `auc.rs`, the other spline files and the tests were not read.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: all fourteen findings, apart from the parts marked as only read.
- Reported sound by the reviewer, not rerun: area under the curve, derivatives, smoothing, curve extraction, randomization, simulation, link cycles and limits, and the other conversions.

#### Section: analysis and graph commands

##### Pass 1: bugs

### CB-1685 — Changing the selected columns of an analysis can leave the old variable in use
- **Severity:** `P1`
- **Location:** `crates/engine/src/cmd/analysis/spec_build.rs` (`persist_default_mv_columns`), `compare_groups.rs`, `survival_multivariate.rs` and `regression_fit/mod.rs` in the same folder
- **Evidence:** For Multiple Variables tables, the columns chosen by default are stored in separate fields that override the selection. Reproduced with Group, Weight and Height: a Welch t test uses Height (P = 1.0). `analysis.updateParams` with columns 0 and 1 succeeds and stores that selection, but still tests Height. A new analysis of the same columns tests Weight (P = 0.0012). Survival, regression and `analysis.retargetData` were only read.
- **Trigger / Impact:** The update is reported as successful, but the result is for a variable the user did not choose.
- **Suggested Fix:** Clear the default columns when the selection or source changes, or record which ones the user set.

### CB-1686 — A custom equation is reported under the name of the built-in model it replaced
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/analysis/regression_fit/mod.rs` (`reconcile_updated_nonlinear_equation_id`), `crates/methods-report/src/describe_regression.rs` (`resolve_equation_description`)
- **Evidence:** Reproduced: a 4PL fit updated with `custom_dsl: "Y = A*X + B"` fits the line, but the title still says 4PL, and the methods report names the four-parameter model followed by "Equation: Y = A*X + B".
- **Trigger / Impact:** Contradictory methods text that can be copied into a paper.
- **Suggested Fix:** Replace the equation ID when only the equation text changes, and name it as custom in the report.

### CB-1687 — The histogram's Y title can describe a different quantity than the bars
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`configure_histogram_from_frequency_spec`), `crates/engine/src/cmd/graph_presets.rs` (`apply_graph_preset_inner`), `crates/chart-core/src/histogram.rs` (`extract_from_frequency_result`)
- **Evidence:** The title comes from the analysis, while the bars follow the graph's cumulative setting. Reproduced in the stored graph: counts with the cumulative preset are titled "Number of values", and cumulative counts with the plain preset are titled "Cumulative count". That the drawing follows the graph setting was read.
- **Trigger / Impact:** Choosing a preset that differs from the analysis gives a mislabelled figure.
- **Suggested Fix:** Set the title from the quantity that is drawn, unless the user wrote their own.

### CB-1688 — Word export leaves out the notes under result tables
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/ooxml.rs` (`result_sheet_to_docx_tabs`, `append_report_blocks_to_docx`), `crates/format-xlsx/src/ooxml/docx.rs`
- **Evidence:** Reproduced with a Welch ANOVA: the notes naming the test and the Games–Howell correction are missing from the document, also with the full report included. No warning is given.
- **Trigger / Impact:** Every exported result with notes. Information about corrections and assumptions is lost.
- **Suggested Fix:** Write the notes below each table.

### CB-1689 — `graph.setSpec` ignores linked axes
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`exec_graph_set_spec`)
- **Evidence:** Reproduced with two graphs whose Y axes are linked. A logarithmic scale is refused by `graph.setAxes`, but `graph.setSpec` applies it to one graph only. New limits of 1 to 50 update both graphs through `setAxes`. Through `setSpec` they apply to one graph (1–50 against 0–70), or, when the link has fixed limits, are stored but not drawn.
- **Trigger / Impact:** Scripted edits. Panels presented as sharing an axis no longer do.
- **Suggested Fix:** Apply the checks and synchronisation of `setAxes`.

### CB-1690 — Linking axes does not align graphs that have their own limits
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/runners/axes_advisories.rs` (`exec_graph_link_axes`)
- **Evidence:** Reproduced with limits 0–10 and 0–100: linking succeeds, and the graphs are still drawn with those different ranges.
- **Trigger / Impact:** Linked panels with different scales, without a warning.
- **Suggested Fix:** Use a shared range, or warn.

### CB-1691 — Choosing a multiple-comparison method by name changes the control group
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/compare_groups.rs` (`apply_multiplicity_override`)
- **Evidence:** Reproduced with the third group as control: changing Holm to Dunnett makes the first group the control. Changing Dunnett, with the third group as control, to Holm removes the control, so 3 comparisons are reported instead of 2.
- **Trigger / Impact:** The method change silently changes which comparisons are made.
- **Suggested Fix:** Carry the control over when both methods support one.

### CB-1692 — Clearing a one-sided alternative leaves a one-sided test in the other direction
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/compare_groups.rs` (`apply_compare_groups_overrides`), `crates/doc/src/analysis/biostats.rs` (`effective_alternative`)
- **Evidence:** Reproduced with an unpaired t test: P is 0.0025 two-sided and 0.0013 with `alternative: "less"`. Setting `alternative: null` then gives 0.9987, the "greater" test. By reading: `two_tailed: true` together with `"less"` is accepted.
- **Trigger / Impact:** Scripts that reset the option by sending null.
- **Suggested Fix:** Return to a two-sided test on null, and refuse contradictory options.

### CB-1693 — `analyze.run` does not mention failed analyses
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/analysis/mod.rs` (`exec_analyze_run`)
- **Evidence:** Only the number of recalculated sheets is returned. Reproduced with a t test that failed because its data were removed: the command succeeds with `recalculated_sheets: 0` and nothing else.
- **Trigger / Impact:** Scripts take the project to be up to date.
- **Suggested Fix:** Return the failed sheets and warnings, as other commands do.

### CB-1694 — CSV export does not warn that a result is out of date
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/export/tabular.rs` (`export_csv_artifact`)
- **Evidence:** Reproduced with a result waiting for recalculation: Word export returns `pending_result_sheet`, `table.exportCsv` returns no warning.
- **Trigger / Impact:** Outdated numbers can be exported unnoticed.
- **Suggested Fix:** Add the same warning to CSV, TSV and JSON export.

### CB-1695 — Marker changes on raincloud plots are accepted but not applied
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/axis_series_patch.rs` (`apply_marker_to_gdo`)
- **Evidence:** Plot types without a listed case are checked against a temporary marker that is then discarded. Reproduced: setting the size to 13 pt succeeds, and the series is unchanged.
- **Trigger / Impact:** Raincloud plots, which do have markers.
- **Suggested Fix:** Handle raincloud, and return an error for types without markers.

### CB-1696 — An error bar choice is dropped on stacked graphs
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph_presets.rs` (`validate_graph_preset_options`, `apply_graph_preset_inner`)
- **Evidence:** The option is checked against the default arrangement but applied to the current one. Reproduced: `graph.setKind` with `kind: "grouped"` and `error_bar_metric: "Sem"` on a stacked graph succeeds and returns `error_bar_metric: null`.
- **Trigger / Impact:** The request is ignored without a reason.
- **Suggested Fix:** Check against the arrangement that will be used.

### CB-1697 — An invalid graph type is ignored when a preset is given
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs` (`exec_graph_set_kind`, `exec_graph_create`)
- **Evidence:** Reproduced with `graph.setKind` and the preset `col.violin`: both `kind: "no_such_kind"` and `kind: "survival"` succeed and give a column graph. `graph.create` was only read.
- **Trigger / Impact:** Mistakes in scripts stay hidden.
- **Suggested Fix:** Refuse unknown types and types the preset does not support.

### CB-1698 — Resetting the style keeps the old palette position
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph_presets.rs` (`apply_graph_preset_inner`)
- **Evidence:** Reproduced: a series bound to palette position 3 gets the colour of position 0 after a reset, but stays bound to 3. By reading: the style override flags are kept too, and a later palette change can use the old position.
- **Trigger / Impact:** Colours can jump on the next palette change.
- **Suggested Fix:** Reset the position and the flags with the colour.

### CB-1699 — Comparison brackets can be added for groups that do not exist
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/overlays.rs` (`exec_graph_add_comparison_brackets`)
- **Evidence:** Reproduced with a three-group ANOVA: a bracket between groups 7 and 9 is accepted and counted as added.
- **Trigger / Impact:** The command reports success for a comparison the result does not contain.
- **Suggested Fix:** Require the pair to be in the result.

### CB-1700 — Proportional resizing leaves the width of lines and arrows unchanged
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/helpers.rs` (`resize_graph_annotation`, `resize_graph_spec`)
- **Evidence:** Reproduced: axis and bar outlines are scaled by 0.99, while a 2 pt arrow stays at 2 pt. By reading: the font of embedded tables and the sizes in the figure style are not scaled either.
- **Trigger / Impact:** Proportions change, most visibly with large size changes.
- **Suggested Fix:** Scale every stored size in this mode.

##### Pass 2: hardening

### CB-1701 — Two programs can overwrite each other's saved equations
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/equation_library.rs` (`save`, `delete`, `persist_store`)
- **Evidence:** By reading. The library is loaded, changed and written back without a lock or a check that the file is unchanged.
- **Trigger / Impact:** The desktop app and an automation server saving equations at the same moment. One equation is lost.
- **Suggested Fix:** Write only if the file still matches what was loaded, and otherwise load it again and retry.

##### Pass 3: performance

### CB-1702 — Exporting linked graphs takes quadratic time
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/lib.rs` (`resolve_linked_graph_for_compile`)
- **Evidence:** Every graph recalculates the range of all graphs in its link group. Reproduced with 3 × 400 values per graph, development build, one run:

  | Graphs | Preparing all, unlinked | Preparing all, linked | PDF, unlinked | PDF, linked |
  |---|---|---|---|---|
  | 5 | 8.5 ms | 16.9 ms | 89 ms | 82 ms |
  | 10 | 11.2 ms | 57.8 ms | 165 ms | 188 ms |
  | 20 | 22.4 ms | 202.9 ms | 313 ms | 500 ms |
- **Trigger / Impact:** Noticeable only with many linked graphs or large tables.
- **Suggested Fix:** Calculate each group's range once per export.

##### Pass 4: simplification

### CB-1703 — Export code is duplicated, and one PDF route is used only by tests
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/export/pdf.rs`, `raster.rs` and `ooxml.rs`
- **Evidence:** By reading. The `all_graphs` and `sheet_ids` routes repeat the same work, and only the first falls back to the project title. No production code sets `all_graphs`. The check for transparent fills is written twice.
- **Trigger / Impact:** The copies already differ.
- **Suggested Fix:** Turn `all_graphs` into a list of sheets and use one route. Share the transparency check.

#### Coverage: analysis and graph commands

- One reviewer read the apply pipeline, the end of graph remapping, the analysis, graph and info commands, and the engine services except `batch.rs`. Tests were not audited.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: CB-1685 to CB-1700 and CB-1702, apart from the parts marked as only read. CB-1701 and CB-1703 were only read.
- The reviewer rated CB-1685 as P2. It is recorded as P1 because an explicit choice of variable is ignored without an error.
- Rejected: a project with an unknown file extension reporting an unrelated error. Tried with a newer file version and with damaged content; both gave the right message.
- Not settled: the histogram setup when one graph is created per data set, and `graph.setSeries` entries that name no series.
- Reported sound by the reviewer, not rerun: protection of frozen results, overlay source checks, point style remapping, image insertion, constants, fit diagnostics, strict export, and export size limits.

#### Section: document model

##### Pass 1: bugs

### CB-1704 — Pasted numbers with thousands commas can be read 1,000 times too small
- **Severity:** `P2`
- **Location:** `crates/doc/src/cell.rs` (`infer_number_separators`)
- **Evidence:** If every sampled comma number also fits thousands grouping (`1,234`) and none has a decimal point, the comma is taken as the decimal separator for all delimiters except the comma. Reproduced: `table.paste` of the tab-separated rows `1,234  12,345` and `2,500  10,100` stores 1.234, 12.345, 2.5 and 10.1. Adding a third row with 999 and 800 changes nothing. The reply does not mention the choice.
- **Trigger / Impact:** Cell counts pasted by automation with thousands commas. `1,234` is ambiguous, so either reading can be wrong; the defect is that the guess is silent. The reviewer reports that the desktop paste uses the locale instead, and that `table.importCsv` shares the guess. Neither was run.
- **Suggested Fix:** Detect that both readings fit. Keep the point as the decimal separator, or return a warning that names the assumption.

### CB-1705 — Copying a graph's style replaces a custom bubble or summary colour
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph/style.rs` (`GraphSpec::apply_style_from_with_reset`)
- **Evidence:** The colour of a multiple-variables graph is set to the first palette colour without checking whether it was custom. Ordinary series and `recolor_palette_bound_series` do check. Reproduced: colour `#0C2238`, then `graph.applyStyleFrom` without a reset, gives `#0072B2`.
- **Trigger / Impact:** The function promises to keep custom settings unless a reset is requested. The colour is lost even when both graphs use the same palette.
- **Suggested Fix:** Use the checks from `recolor_palette_bound_series`, and count a custom colour as a kept setting.

### CB-1706 — Resetting custom styles reports a line width as reset but keeps it
- **Severity:** `P2`
- **Location:** `crates/doc/src/graph/style.rs` (`GraphSpec::reset_element_overrides`); `crates/chart-core/src/figure_style.rs` (`resolve_data_line_pt`)
- **Evidence:** The reset clears the flag that marks the width as custom, but not the width. The renderer treats any width other than 1.5 pt as custom. Reproduced: after `graph.applyStyleFrom` with `reset_target_overrides: true`, the reply counts one reset and the stored width is still 3 pt. That it is drawn at 3 pt was only read.
- **Trigger / Impact:** The line keeps its width after a reset. Later style copies no longer see it as custom, because the flag is gone.
- **Suggested Fix:** Reset the width with the flag, or let the renderer use only the flag.

### CB-1707 — A data column titled "Se" changes the rounding of other columns
- **Severity:** `P2`
- **Location:** `crates/doc/src/result/rounding.rs` (`is_se_header`, `is_se_paired_column_header`, `ResultTabSeContext::from_tab`)
- **Evidence:** Columns are recognised as standard errors by their title, also in tables whose columns carry the user's own titles. Columns whose title contains `ci`, `mean`, `diff` and similar are then rounded to match. "Calcium" contains `ci`. Reproduced on the descriptive statistics of columns "Se" (mean 118.36) and "Calcium" (mean 2.354): the calcium mean, median, minimum and maximum get 0 decimals. With the first column renamed "Sx", the mean gets 3 decimals and the others keep the default.
- **Trigger / Impact:** Selenium next to calcium in a trace element table. A calcium mean of 2.354 is shown as 2. Stored values are correct, and so are the single values listed in the generated report.
- **Suggested Fix:** Match columns by title only in tables whose headers CurveBook writes itself.

### CB-1708 — Changing the palette makes see-through points and lines opaque
- **Severity:** `P3`
- **Location:** `crates/doc/src/graph/series.rs` (`recolor_gdo`)
- **Evidence:** Bars, boxes and violins keep their transparency. Points, connecting lines, dot plots, before-after lines and survival steps do not. Reproduced on an XY graph: `graph.setSeries` with `alpha: 0.4`, then a new palette, changes the alpha of marker and line from 102 to 255. By reading, a filled area under a line also keeps the old palette's colour.
- **Trigger / Impact:** Overlapping points merge again after a palette change.
- **Suggested Fix:** Keep the alpha in every branch, and recolour the filled area.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

### CB-1709 — Graph styles are copied by two separate code paths that already differ
- **Severity:** `P3`
- **Location:** `crates/doc/src/graph/style.rs`; `crates/doc/src/graph_style_patch.rs`; `crates/doc/src/delimited.rs` (`format_linked_paste_tsv_cell`); `crates/doc/src/cell.rs` (`infer_number_separators`)
- **Evidence:** By reading. `graph.applyStyle` copies the aspect mode and `graph.applyStyleFrom` does not. Several helpers are duplicated word for word. `format_linked_paste_tsv_cell` is used only by its own test, and the last branch of `infer_number_separators` cannot be reached.
- **Trigger / Impact:** The same donor graph gives different results by route, and style fixes such as CB-1705 must be made twice. See also CB-1465.
- **Suggested Fix:** Share one copier, and delete the unused function and branch.

#### Coverage: document model

- One reviewer read `crates/doc/src` without the analysis specifications, plus the file migrations in `format-core`. `schema.rs` was read up to line 480, and `error.rs`, `error_code.rs` and `lib.rs` in part. Test files were not audited.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: CB-1704 to CB-1708, apart from the parts marked as only read. CB-1709 was only read.
- Reported sound by the reviewer, not rerun: migrations, axis links, row and column remapping, number scanning, survival and contingency checks, analysed column lists, physical units, image header checks, column profiles, copy-on-write buffers and citations.

#### Section: chart scales and scene

##### Pass 1: bugs

### CB-1710 — Different axis ticks can get the same label
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/scales/ticks.rs` (`format_tick_series_rich`)
- **Evidence:** Power-of-ten and SI-prefix labels are rounded one at a time, without checking that neighbours stay distinct. Reproduced: with powers of ten, an axis from 100,000 to 100,040 labels all five ticks 10⁵. With SI prefixes, 10,000 to 10,002 gives "10 k", "10.001 k", "10.001 k", "10.002 k", "10.002 k".
- **Trigger / Impact:** A narrow range far from zero in either format. The axis cannot be read, and there is no warning.
- **Suggested Fix:** Add decimals until all labels in the series differ, or fall back to plain numbers.

### CB-1711 — Tables placed in a figure leave out rows without saying so
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/cartesian.rs` (`extract_data_sheet_grid`, `MAX_EMBEDDED_ROWS`); `crates/chart-core/src/xy/legend_format.rs`
- **Evidence:** The row limit is applied before the selected rows are picked. Reproduced without any warning: selecting row 25 of a 30-row table draws only the headers, the whole table shows 7 rows, and a comparisons table with 10 rows shows 6. By reading, column tables show only the first replicate.
- **Trigger / Impact:** Any data or results table beyond the limit. A reader of the figure cannot tell that comparisons are missing.
- **Suggested Fix:** Select rows first, then limit. Add a "+4 more rows" line and a chart warning.

### CB-1712 — Histogram curves above the axis maximum are drawn flat along the edge
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/histogram.rs` (`render_histogram_xy_curve`, step outline and Gaussian overlay)
- **Evidence:** Values outside the axis are moved to the nearest edge and drawn as ordinary points. Reproduced: a bin with 50 counts and Y max 10 is drawn as a marker at 10, without a warning. The step outline, the Gaussian curve and lines across an axis break were only read.
- **Trigger / Impact:** A Y maximum below the tallest bin. The plot shows a count that is not in the data.
- **Suggested Fix:** Clip the curve at the plot edge, start a new line at breaks, and warn about hidden values.

### CB-1713 — A histogram marks excluded values from columns it does not plot
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/histogram.rs` (`collect_histogram_excluded_values`)
- **Evidence:** Excluded values are collected from all columns, not from the plotted series. Reproduced: a histogram of column A gains an excluded-value mark when a value in column B is excluded.
- **Trigger / Impact:** One histogram per column from a shared table, with an exclusion in another column.
- **Suggested Fix:** Collect only from the plotted columns.

### CB-1714 — Extra ticks ignore the axis multiplier
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/ticks.rs` (`compute_additional_ticks_for_segments`)
- **Evidence:** Reproduced: an axis that reads 0 to 5 with "×10⁶" labels an extra tick at 2,500,000 as "2.5e6" instead of "2.5".
- **Trigger / Impact:** Extra ticks without their own label on an axis with a shared multiplier.
- **Suggested Fix:** Divide by the same multiplier as the regular ticks.

### CB-1715 — A symmetric-log axis can draw a zero below its own end
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/symlog_ticks.rs`
- **Evidence:** Reproduced: with a linear threshold of 1e-4 and limits 2e-4 to 1e6, a "0" label is drawn about 7 pt outside the axis.
- **Trigger / Impact:** A symmetric-log axis with a small lower limit that excludes zero.
- **Suggested Fix:** Drop ticks outside the limits.

### CB-1716 — Cumulative histogram curves are shifted half a bin to the left
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/histogram.rs` (cumulative curve)
- **Evidence:** Cumulative counts are plotted at bin centres, although each count holds only at the bin's upper edge. Reproduced: bins 0–1 and 1–2 give points at 0.5 and 1.5 instead of 1 and 2.
- **Trigger / Impact:** Reading a median or percentile from the curve gives a value half a bin too low.
- **Suggested Fix:** Plot cumulative counts at the upper edges, starting from zero at the first lower edge.

### CB-1717 — The legend merges series with different marker shapes
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/legend_merge.rs`
- **Evidence:** Reproduced: two series named "Control", one with circles and one with squares, become a single circle entry.
- **Trigger / Impact:** Graphs that repeat a series name and tell the series apart by shape. The squares are not explained.
- **Suggested Fix:** Merge only entries whose shape, fill and line also match.

### CB-1718 — Photos can appear rotated
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/image_decode.rs` (`decode_asset_rgba8`)
- **Evidence:** By reading. The orientation tag that cameras and phones store in JPEG files is not used.
- **Trigger / Impact:** A phone photo of a gel or plate placed in a layout.
- **Suggested Fix:** Apply the orientation when decoding.

##### Pass 2: hardening

### CB-1719 — Formatting selected points ignores some options without an error
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/runners/point_format.rs` (`parse_override_entries`)
- **Evidence:** Reproduced with `graph.formatSelectedPoints`: shared style fields such as `hidden: true` are ignored when `overrides` is also given, and `clear: true` is ignored with `mode: "merge"`. Both calls report success.
- **Trigger / Impact:** Scripts and AI assistants believe the points were changed.
- **Suggested Fix:** Combine the options, or reject combinations that are not supported.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: chart scales and scene

- One reviewer read the shared half of `crates/chart-core/src` in full apart from about ten lines of `dispersion.rs`. Test files were not audited. CB-1719 is a leftover from the graph command section.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: all except CB-1718 and the parts marked as only read.
- Not settled: custom model parameters named like fit statistics (AUC, BIC) may be shown as symbols in equation boxes.
- Reported sound by the reviewer, not rerun: tick placement, clipping, error-bar limits, colour and bubble mapping, hatching, image budgets, equation parsing and linked axes.

#### Section: layouts and analysis specifications

##### Pass 1: bugs

### CB-1720 — Units in column titles are ignored when they set a fit constant
- **Severity:** `P1`
- **Location:** `crates/doc/src/analysis/hook_parser.rs` (`parse_strict_number_with_unit`); `crates/fit/src/solver/layout.rs`
- **Evidence:** The unit after the number is accepted and then dropped. Reproduced with competitive inhibition and columns "0 nM", "100 nM" and "1 uM": the fit converges with Ki 0.054, where the data were made with 50. With the last title written "1000 nM", Ki is 50. No warning is given. The user guide lists `nM` and `uM` among the accepted suffixes.
- **Trigger / Impact:** Mixed units across inhibitor columns, a common way to label a dilution series. The reported constant is about 1,000 times too small. The only trace is that the constant is listed as 1 for "1 uM".
- **Suggested Fix:** Convert to a common unit, or stop the fit when the titles use different units.

### CB-1721 — Equalize Scaling reports equal plot sizes that are not drawn
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout/panels.rs` (`exec_layout_equalize_scaling`); `crates/chart/src/multivariate_layout/layout_sheet.rs`
- **Evidence:** Reproduced on two graphs with different left margins: both panels are reported at 157.1 pt plot width, but one is drawn at 111.7 pt. With the alignment grid switched on, 157.1 pt is reported and 110 pt drawn.
- **Trigger / Impact:** Panels meant for comparison keep different scales while the command reports success.
- **Suggested Fix:** Use one shared calculation for sizing and drawing, and report the drawn width.

### CB-1722 — Pictures with a locked aspect ratio are distorted by page changes
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout/mod.rs` (`resize_layout_spec`); `crates/engine/src/cmd/graph/helpers.rs`
- **Evidence:** Width and height are scaled separately without checking the lock. Reproduced: a locked square picture becomes 103.4 × 200 pt after a layout page change. On a graph, 60 × 60 pt becomes 121.5 × 226.8 pt with a full-page preset.
- **Trigger / Impact:** Blots, micrographs and structures are stretched when the page size changes.
- **Suggested Fix:** Scale locked pictures by one factor and centre them.

### CB-1723 — Suggested reviewer text describes methods that were not used
- **Severity:** `P2`
- **Location:** `crates/doc/src/analysis/assumptions.rs` (`default_rationales_for_kind`); `crates/ui-egui/src/egui_shell/results_interpret.rs`
- **Evidence:** The texts are chosen from the type of analysis, not from what ran. Reproduced at function level: a classical repeated-measures ANOVA with unadjusted Fisher LSD tests returns the texts for REML with Kenward-Roger and for family-wise error control. That the results drawer shows and copies them was only read.
- **Trigger / Impact:** The copied sentence states, for example, that comparisons controlled the family-wise error rate when they did not.
- **Suggested Fix:** Choose the texts from the executed method stored with the result.

### CB-1724 — Mixed-model results still list the assumptions of the classical test
- **Severity:** `P2`
- **Location:** `crates/doc/src/analysis/assumptions.rs` (`one_way_assumptions`); `crates/stats-core/src/common.rs`
- **Evidence:** Reproduced: with one blank cell, the repeated-measures analysis switches to mixed-effects REML and says so in its title, but the assumptions still say that the classical F test assumes sphericity. The factorial version was only read.
- **Trigger / Impact:** Repeated measures with missing values. The assumptions describe a test that did not run.
- **Suggested Fix:** Build the assumptions from the executed method, together with CB-1723.

### CB-1725 — Setting a page size on a landscape layout can swap width and height
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/layout/mod.rs` (`layout.setSpec`)
- **Evidence:** Reproduced on a landscape layout: `spec` with width 100 and height 200 gives a page of 200 × 100 mm. The same numbers as top-level parameters give 100 × 200 mm.
- **Trigger / Impact:** Scripts that send a partial `spec`. The reply reports success.
- **Suggested Fix:** Treat both forms alike, and set the orientation from the size.

### CB-1726 — Changing the unit of a layout changes its physical size
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/layout/mod.rs` (`layout.setSpec`)
- **Evidence:** Reproduced: a layout 174 mm wide becomes 174 inches wide (12,528 pt) when only the unit is changed.
- **Trigger / Impact:** Automation that switches units without repeating the size.
- **Suggested Fix:** Convert the stored size when only the unit changes.

### CB-1727 — Resizing a cropped picture changes the crop or fails
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/image.rs`
- **Evidence:** Crop margins are kept in points. Reproduced: a crop of 50 out of 200 pt stays 50 pt when the width is halved, so half the picture is hidden instead of a quarter. A width of 40 pt gives an error about the crop margins.
- **Trigger / Impact:** Shrinking a cropped picture to fit a panel.
- **Suggested Fix:** Scale the crop margins with the picture.

### CB-1728 — Deming regression is titled "Simple linear regression"
- **Severity:** `P3`
- **Location:** `crates/doc/src/analysis` (`derive_auto_title`)
- **Evidence:** Reproduced: a Deming analysis without a given title gets this name.
- **Trigger / Impact:** The two methods cannot be told apart in the sheet list.
- **Suggested Fix:** Add a title for Deming regression.

### CB-1729 — Adding a layout panel drops some options
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/layout/panels.rs` (`layout.addPanel`)
- **Evidence:** Reproduced: `badge_override` and `scale_percent` are ignored for tables, and `markdown` is ignored for graphs. The reply gives no `panel_id`.
- **Trigger / Impact:** Scripts believe the panel was labelled or scaled, and must search for its identifier.
- **Suggested Fix:** Apply or reject each option, and return the identifier.

### CB-1730 — Panel settings survive when a layout's panels are replaced
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/layout/mod.rs` (`layout.setSpec`); `crates/format-core/src/archive/mod.rs`
- **Evidence:** Reproduced: after `spec: {"items": []}`, the list of panels that keep their own axis label still holds "panel-2". The next panels are named panel-1 and panel-2, so the new second panel inherits the setting. By reading, opening a file has the same gap.
- **Trigger / Impact:** A rebuilt layout behaves as if old settings were chosen for the new panels.
- **Suggested Fix:** Remove settings for panels that no longer exist, as `layout.removePanel` does.

### CB-1731 — Repeated-measures ANOVA gives two answers about grouped tables
- **Severity:** `P3`
- **Location:** `crates/doc/src/analysis/descriptor` (`is_compatible_with`)
- **Evidence:** Reproduced at function level: the compatibility check accepts grouped tables, while the listed table types are only column and multiple-variables tables. By reading, the Analyze dialog follows the list.
- **Trigger / Impact:** Automation accepts a combination that the dialog hides.
- **Suggested Fix:** Derive both answers from one table.

##### Pass 2: hardening

### CB-1732 — Outlier removal is ignored for Poisson and robust fits without notice
- **Severity:** `P3`
- **Location:** `crates/fit/src/solver/results.rs` (`effective_outlier_handling`)
- **Evidence:** Reproduced: with outlier removal requested, the results of Poisson and robust fits do not mention outliers at all. The least-squares results do.
- **Trigger / Impact:** The user believes outliers were checked and removed.
- **Suggested Fix:** Reject the combination, or state in the results that the option was not used.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: layouts and analysis specifications

- One reviewer read the layout commands, `batch.rs` and nearly all analysis specification files. Not viewed: about 150 lines of `table_core.rs`, about 200 lines of `descriptor/types.rs`, and test files.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: all entries, apart from the parts marked as only read. CB-1723 and CB-1731 were reproduced at function level, not in the app.
- Reported sound by the reviewer, not rerun: panel order and lettering, removing panels, atomic batches with undo, file defaults and the Deming calculation.

#### Section: chart families

##### Pass 1: bugs

### CB-1733 — Survival curves stop early when the time axis is shortened or broken
- **Severity:** `P1`
- **Location:** `crates/chart-core/src/survival_cat/survival.rs` (`build_km_step_path`)
- **Evidence:** The line is drawn from step to step, and the flat part after the last visible step is added only when no later step exists. Reproduced with steps at 10 and 20: with the axis ending at 15, the curve stops at 10. With breaks, the flat part from 10 to 12 is missing, and so is the whole segment from 14 to 18. No warning is given. By reading, the same happens when the next step falls below the Y minimum.
- **Trigger / Impact:** Setting a maximum follow-up time, which is routine in survival figures. The curve suggests that follow-up ended earlier than it did.
- **Suggested Fix:** Extend the line at its current level to the end of each axis segment, and draw it in segments without steps.

### CB-1734 — Bars start at the wrong end when zero is not in the first axis segment
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/column_grouped/items.rs` (`render_bar_item_oriented`); `crates/chart-core/src/xy/series.rs` (`render_xy_bars`); `crates/chart/src/multivariate_layout/categorical_summary.rs`
- **Evidence:** The baseline is zero only if the first segment contains it, and otherwise the bottom of that segment. Reproduced: on a broken axis (-100 to -50 and -10 to 100), a bar of 30 is drawn from -100 up to 30. On an axis from -100 to -50, the bar for -60 is taller than the bar for -90. The copies for XY bars and multiple-variables bars were only read.
- **Trigger / Impact:** Negative values with a broken axis or limits below zero. The larger effect looks smaller. The broken axis gives only the general advice about bars, and the second case gives none.
- **Suggested Fix:** Use zero if any segment contains it, otherwise the end nearest zero. Share one function between the three copies.

### CB-1735 — Comparison brackets land on the wrong group when two columns share a title
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/column_grouped/brackets_cld.rs` (`find_ungrouped_slot_for_record`, `find_matched_index`)
- **Evidence:** Groups are found by title, and the first match wins. Reproduced with columns Ctrl, Drug, Drug: "P = 0.9882" and "P < 0.0001" are both drawn between Ctrl and the first Drug column. The third comparison is missing, and there is no warning.
- **Trigger / Impact:** A P value is shown for the wrong comparison.
- **Suggested Fix:** Match by column position first, and use the title only as a check.

### CB-1736 — Horizontal estimation plots show a mean difference labelled Hodges–Lehmann
- **Severity:** `P2`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/estimation_plot/multi_group.rs` (`build_cumming_contrasts`)
- **Evidence:** For Brunner-Munzel and Kolmogorov-Smirnov results, the code falls back to a bootstrapped mean difference but keeps the label. Reproduced with 1, 2, 3, 4, 5 against 2, 3, 4, 5, 60: the estimate is drawn at 11.8, the mean difference. The vertical plot states a Hodges–Lehmann difference of 1. The Mann-Whitney plot is correct.
- **Trigger / Impact:** Turning the plot on its side changes the effect size, most with skewed data.
- **Suggested Fix:** Calculate the Hodges–Lehmann difference for these methods too, as the vertical plot does.

### CB-1737 — Residual plots are wrong for very small X values
- **Severity:** `P2`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/mod.rs` (`ols_residuals`)
- **Evidence:** The slope is set to zero when the spread of X is below a fixed limit of 1e-12. Reproduced: a perfect line with X from 1e-7 to 5e-7 gives residuals from -2 to 2. The same data multiplied by 10⁷ give zero.
- **Trigger / Impact:** Concentrations in mol/L. A good fit looks badly wrong. This is pitfall 22.
- **Suggested Fix:** Compare the spread with the size of X, or treat only zero as degenerate.

### CB-1738 — Survival graphs ignore the event codes of the analysis
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/survival_cat/survival.rs` (`build_km_from_survival_table`)
- **Evidence:** The curve comes from the analysis, but censoring marks and the observations come from the table's own codes. Reproduced: with the codes swapped in the analysis, censoring marks sit on the drops of the curve. With codes 1 and 2, the analysis succeeds, but the graph is empty with a warning about invalid cells.
- **Trigger / Impact:** Follow-up curves with swapped codes, and data coded 1 and 2.
- **Suggested Fix:** Read the observations with the codes stored in the linked analysis.

### CB-1739 — P values stay on the graph after the data have changed
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/column_grouped/brackets_cld.rs` (`resolve_brackets`, `resolve_cld_overlay`); `crates/chart-core/src/xy/fit_overlay.rs`
- **Evidence:** Only failed results are checked, not outdated ones. Reproduced: after freezing the result and changing a column to match the control, the result is marked as frozen and outdated. The graph still shows "P < 0.0001" and gives no warning. Letters and fitted curves were only read.
- **Trigger / Impact:** An exported figure can combine new data with old statistics.
- **Suggested Fix:** Add a chart warning for every outdated result that a graph uses.

### CB-1740 — Words in titles and labels change how a forest plot is calculated
- **Severity:** `P2`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/roc_forest.rs` (`push_validated_forest_entry`, automatic ratio detection)
- **Evidence:** An axis title that contains "OR", "HR" or "Ratio" anywhere is taken to mean ratios. Reproduced: the title "SCORE change" switches to a log axis, and the pooled estimate changes from 2.00 [1.71, 2.29] to 2.13 [1.84, 2.46]. A row named "Pooled plasma" is drawn as a summary diamond, and the real pooled row disappears.
- **Trigger / Impact:** Renaming an axis changes a reported number, without a warning.
- **Suggested Fix:** Match whole words at most, and show the chosen scale as a setting. Mark summary rows explicitly instead of by name.

### CB-1741 — Grouped bars at numeric positions overlap when spacing is uneven
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/mod.rs` (`extract_grouped_items`)
- **Evidence:** Each cluster is as wide as the gap to the next row, and the last one gets a width of 1. Reproduced with rows at 1, 10 and 100: the first bar of dose 10 is drawn to the left of dose 1, and the bars of dose 100 lie on top of each other.
- **Trigger / Impact:** XY data converted to a grouped table, with the axis format changed from row titles to numbers.
- **Suggested Fix:** Use the smallest gap between neighbouring rows for all clusters.

### CB-1742 — Thin slices shift the rest of a stacked fraction bar
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/survival_cat/parts_of_whole.rs`
- **Evidence:** Slices of 0.5 pt or less are skipped without moving the position forward. Reproduced: after 50 slices of 0.1 %, the 95 % slice starts at 0 instead of 5 %, and the bar ends short of its axis.
- **Trigger / Impact:** Compositions with many rare parts.
- **Suggested Fix:** Move the position forward for every slice.

### CB-1743 — Error bars stop at an axis break
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/xy/summary_stats.rs` (`emit_directional_error_bar`)
- **Evidence:** An error bar is drawn only within the segment that holds the mean. Reproduced: with a mean of 8 and an upper end near 55 on an axis from 0 to 10 and 50 to 100, the bar ends at 10 without a cap.
- **Trigger / Impact:** Broken axes with large errors. The spread looks smaller than it is, and only the general advice about broken bars is given.
- **Suggested Fix:** Continue the bar in the later segments.

### CB-1744 — Box plot whiskers can be drawn inside the box
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/items.rs` (`compute_box_whiskers`)
- **Evidence:** The Tukey whisker ends at the last value within the limit, even if that value lies below the top of the box. Reproduced with 0, 0, 0, 0, 0, 100: the box reaches 25, and the upper whisker runs back down to 0.
- **Trigger / Impact:** Small samples with one extreme value.
- **Suggested Fix:** Never let a whisker end inside the box.

### CB-1745 — The caption of nested box plots reports error bars that are not drawn
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/nested.rs` (`nested_graph_unit_summary`)
- **Evidence:** Reproduced: a nested box plot with error bars set to SD gets the caption "error bars show SD of unit means", but no error bars are drawn. The renderer uses the same function for violin plots.
- **Trigger / Impact:** Switching a nested bar graph with explicit error bars to boxes.
- **Suggested Fix:** Skip the error bar text for box, violin and raincloud plots.

### CB-1746 — Shaded ranges disappear when their first limit is off the axis
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/xy/chrome.rs` (`emit_thresholds`)
- **Evidence:** Reproduced: a range shaded from 0 to 50 is missing when the axis runs from 10 to 60, and no warning mentions it. By reading, the shading also ends at an axis break.
- **Trigger / Impact:** A normal range or detection limit vanishes after zooming.
- **Suggested Fix:** Shade the part of the range that is visible in each segment.

### CB-1747 — Excluded points outside the automatic range are not shown
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/xy/series.rs` (`collect_xy_domain_values`); `crates/chart-core/src/column_grouped/mod.rs`; `crates/chart/src/multivariate_layout/categorical_summary.rs`
- **Evidence:** The axis range ignores excluded points, and marks outside the range are not drawn. Reproduced on an XY graph: excluding the last point ends the axis before it, so no mark is drawn, whatever its Y value. No warning is given. The other graph types were only read.
- **Trigger / Impact:** Excluded points are drawn so that readers can see them. Extreme values, the most likely to be excluded, are the ones lost.
- **Suggested Fix:** Include shown excluded points in the range, or warn that some lie outside it.

##### Pass 2: hardening

### CB-1748 — Invalid contingency counts are drawn as zero
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/survival_cat/contingency.rs`
- **Evidence:** Errors from reading a count are replaced by zero. Reproduced: a cell with 12.5 is drawn as an empty bar, identical to a count of 0, without a warning.
- **Trigger / Impact:** Percentages or typing errors in a table of counts.
- **Suggested Fix:** Leave the bar out and warn, naming the cell.

### CB-1749 — Forest plots drop rows with an open confidence limit
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/roc_forest.rs` (`extract_forest_entries`)
- **Evidence:** By reading. Only intervals with two finite limits are used. Rows with an unbounded limit are skipped without a warning.
- **Trigger / Impact:** Regression results with a poorly determined coefficient. The least certain row is the one missing.
- **Suggested Fix:** Draw an arrow at the open end, or warn with the row's name.

##### Pass 3: performance

No finding recorded beyond CB-1542.

##### Pass 4: simplification

No separate finding. The three copies of the bar baseline are part of CB-1734.

#### Coverage: chart families

- One reviewer read the chart families in `crates/chart-core/src` and `crates/chart/src`. Read only in part: `multivariate.rs`, `xy/legend_format.rs`, `heatmap_grid.rs`, `param_corr_heatmap.rs`, `pca_biplot.rs`, `protrusions.rs`, `layout_sheet.rs` and `multivariate_layout/mod.rs`. Test files were not audited.
- Reproduced from compiled scenes with temporary probes in `curvebook-engine`, removed afterwards: all except CB-1749 and the parts marked as only read. No exported images were inspected.
- Rejected by the reviewer: XY bars ignoring a chosen median, because no XY preset offers it.

#### Section: splines and shared transform helpers (left over from earlier sections)

##### Pass 1: bugs

### CB-1750 — Values far outside the data are reported as "Interpolated" when the plotted range is wider than the data
- **Severity:** `P2`
- **Location:** `crates/transform-curve/src/spline/execute.rs` (`execute_spline_lowess_cancellable`, `append_interpolated_unknown_rows`)
- **Evidence:** The check for "in domain" uses the plotted range (`plot_x_min`, `plot_x_max`), not the range of the data. Outside the data a spline continues as a straight line, and LOWESS uses its nearest window. Neither is interpolation. The same range is used to solve X from Y.
- **Trigger / Impact:** X = 1, 2, 3 with Y = 1, 3, 2, a natural cubic spline, `plot_x_max = 100`, and an unknown at X = 50. The table gives Y = −80.25 with the status "Interpolated" and no checklist note. Without `plot_x_max` the same row correctly says "Out of domain". Widening a plot therefore changes which unknowns get a value.
- **Suggested Fix:** Compare with the model's data domain, and label values between that and the plotted range "Extrapolated".

### CB-1751 — One column with too few points stops the spline or LOWESS fit of every other column
- **Severity:** `P3`
- **Location:** `crates/transform-curve/src/spline/execute.rs` (`execute_spline_lowess_cancellable`, `obs.len() < 2` and `distinct_x < 2`)
- **Evidence:** A series with fewer than two usable points returns an error for the whole analysis. Area under the curve, in the same crate, marks such a series "Unavailable" and continues. Linear regression also stops with an error (`insufficient_data`), without naming the column.
- **Trigger / Impact:** An XY table with two complete columns and a third with a single value: the spline analysis fails, area under the curve succeeds. The user has to find and deselect the column by hand.
- **Suggested Fix:** Keep the series with an "Unavailable" reason, as `auc.rs` does, and fail only when no series can be fitted.

### CB-1752 — Several X solutions for small concentrations are all listed as "0.000000"
- **Severity:** `P3`
- **Location:** `crates/transform-curve/src/spline/execute.rs` (`append_interpolated_unknown_rows`, `format!("{v:.6}")` and `{x_lo:.4}`)
- **Evidence:** The status text uses six fixed decimals for the solutions and four for the domain limits, whatever the size of X.
- **Trigger / Impact:** X = 1e-9, 2e-9, 3e-9 with Y = 1, 3, 1 and an unknown Y = 2: the status is "Multiple crossings (2): 0.000000, 0.000000". The second solution, 2.5e-9, cannot be read anywhere in the result.
- **Suggested Fix:** Use the significant-digit formatter that `auc.rs` already has (`format_compact_f64`).

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: splines and shared transform helpers

- Read in full: the rest of `crates/transform-curve` (`auc.rs` from line 880, natural, Akima, point-to-point and smoothing splines, inverse solving), `crates/transform-core/src/sheet_helpers.rs`, and the end of `crates/stats-anova/src/results.rs`, which only holds type definitions.
- Reproduced with a temporary probe in `curvebook-engine`, removed afterwards: all three findings, apart from the LOWESS part of CB-1750.
- Read as sound: the natural-spline equations, Akima end conditions, the smoothing penalty, effective df and its search, scaling of lambda back to X units, cubic root finding, area tables and checklist, hook lookup and coordinate remapping.

#### Section: `.pzfx` files and shared XML import

##### Pass 1: bugs

### CB-1753 — A number with a superscript or subscript is imported as a different number
- **Severity:** `P1`
- **Location:** `crates/format-pzfx/src/import/cell_parse.rs` (`parse_pzfx_cell_with_context`); `crates/format-pzfx/src/import/mod.rs` (`parse_info_element`); `crates/format-pzfx/src/export.rs` (`is_pzfx_numeric_looking_text`)
- **Evidence:** The tags are dropped, the text is joined, and the joined text is read as a number. Nothing is counted or reported.
- **Trigger / Impact:** `<d>10<SUP>3</SUP></d>` becomes 103, `<d>5.2<SUP>2</SUP></d>` (a value with a footnote mark) becomes 5.22, and `<d>7<Sub>4</Sub></d>` becomes 74, all without a warning. An info constant `10<SUP>3</SUP>` also becomes 103. CurveBook's own export does the same to its text: a text cell `10<sup>3</sup>` returns as the number 103, and the export notice is empty.
- **Suggested Fix:** Keep a cell as text, with a warning, when a superscript or subscript holds any text. Run the export check on the text as the importer will read it.

### CB-1754 — "1,234" becomes 1234 without a warning when the column shows one or two decimals
- **Severity:** `P2`
- **Location:** `crates/format-pzfx/src/import/cell_parse.rs` (`resolve_ambiguous_three_digit_comma`)
- **Evidence:** If nothing else in the file shows which separator is used, a missing `Decimals` value gives 1234 with a warning, and `Decimals="3"` gives 1.234 with a warning. Every other value takes the thousands branch with the warning switched off.
- **Trigger / Impact:** A column with `Decimals="2"` and the values `1,234` and `5` imports as 1234 and 5, with no warning. If the file uses decimal commas the value is 1000 times too large. The number of decimals shown says little about how the data were stored.
- **Suggested Fix:** Count this branch for the existing warning when `Decimals` is 1 or more.

### CB-1755 — "1,234" in an info constant or a generated X sequence is read as 1234 without a warning
- **Severity:** `P2`
- **Location:** `crates/format-pzfx/src/import/cell_parse.rs` (`parse_pzfx_scalar_f64`)
- **Evidence:** The function gets the "ambiguous" flag that data cells report and discards it. It returns only the number, so callers cannot warn.
- **Trigger / Impact:** A constant `Dose` with value `1,234` becomes 1234 with no warning. The start and step of a generated X column use the same function, so a wrong step would rescale the whole axis (by reading).
- **Suggested Fix:** Return the flag with the value and give the data-cell warning.

### CB-1756 — Upper and lower errors are swapped when their titles stand in the table instead of the column
- **Severity:** `P2`
- **Location:** `crates/format-pzfx/src/import/summary_format.rs` (`normalize_error_subcolumns`); `crates/format-pzfx/src/import/mod.rs` (`apply_dataset_subcolumn_titles`)
- **Evidence:** The order "+Error, −Error" is recognised only from titles inside the column. Titles in the table's `<SubColumnTitles>` are applied afterwards, when the values are already in place.
- **Trigger / Impact:** `YFormat="low-high"`, titles "Mean, +Error, −Error" and values 10, 4, 1. With titles in the column the import swaps them and warns: lower 1, upper 4. With the same titles in the table there is no swap and no warning: the lower error is 4 and is titled "+Error". The bar runs from 6 to 11 instead of 9 to 14.
- **Suggested Fix:** Resolve both kinds of titles first, then decide the order and move values and titles together.

### CB-1757 — CurveBook cannot reopen a large `.pzfx` file that it exported
- **Severity:** `P2`
- **Location:** `crates/format-core/src/xml.rs` (`charge_vec_growth_parts`, `MAX_XML_DOM_BYTES`); `crates/format-pzfx/src/import/mod.rs` (`pzfx_xml_parse_options`)
- **Evidence:** The importer builds the whole XML tree under a 64 MiB limit and charges several hundred bytes for each value. `docs/file-formats.md` states a limit of 10,000,000 cells.
- **Trigger / Impact:** A table of 200 columns by 1000 rows exports to a 3 MB file without a warning. Importing it fails: "parsed XML DOM heap memory 67108883 bytes exceeds budget 67108864 bytes". 150 columns by 1000 rows still works.
- **Suggested Fix:** Stream cells into columns, or store elements with only text without a child list. Until then, warn on export and document the real limit.

### CB-1758 — The export notice says nothing about several things that `.pzfx` export loses
- **Severity:** `P3`
- **Location:** `crates/format-pzfx/src/export.rs` (`collect_sheet_metadata_preflight_notes`, `collect_info_sheet_preflight_notes`); `crates/format-pzfx/src/richtext.rs` (`classify_curvebook_inline_tag`)
- **Evidence:** The notice covers only part of what is dropped. The desktop shows its confirmation only when something is listed, and `convert --strict` relies on the same list.
- **Trigger / Impact:** After export and import, an underlined, coloured title is plain text, the text constant `00451` is the number 451, and the text `2026-01-15` is a date. The notice is empty each time; the `.prism` export does warn about the constants. By reading, scientific-notation flags, alignment, section titles and the alert text of an info sheet are also dropped without a note.
- **Suggested Fix:** Add the missing checks and list every field of the table format metadata, so that a new field cannot be forgotten.

### CB-1759 — An excluded text cell such as "5*" returns as the number 5
- **Severity:** `P3`
- **Location:** `crates/format-pzfx/src/export.rs` (`slice_has_active_asterisk_text`, `write_d_cell`)
- **Evidence:** The check that protects text ending in an asterisk skips excluded cells, and the importer then strips the asterisk.
- **Trigger / Impact:** An excluded text cell `5*` comes back as an excluded number 5, with an empty notice. Results change only if the cell is included again later.
- **Suggested Fix:** Include excluded cells in the check.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

### CB-1760 — Each value in a `.pzfx` file is converted to text and classified four times
- **Severity:** `P3`
- **Location:** `crates/format-pzfx/src/import/cell_parse.rs` (`collect_document_decimal_evidence`, `collect_table_decimal_evidence`, `build_column_parse_context`)
- **Evidence:** Evidence for the decimal separator is collected for the file, again for each table and again for each column, and the cell is then parsed. By reading.
- **Trigger / Impact:** Three unnecessary passes over all cells on each import. The time was not measured.
- **Suggested Fix:** Collect once per column and add up for the table and the file.

##### Pass 4: simplification

No finding recorded.

#### Coverage: `.pzfx` files and shared XML import

- One reviewer read all production code in `crates/format-pzfx` and the XML, rich text, preamble, preflight and shared import code in `crates/format-core`; `error.rs` was skimmed. Test files were not audited.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: all except CB-1760 and the parts marked as only read.
- Reported sound by the reviewer, not rerun: explicit separator settings, exclusions, SD, SEM and CV layouts, XML limits, encodings, entities and escaping.
- Not recorded: X errors without a stated type are read as SD without a warning. A test expects this.

#### Section: `.prism` files

##### Pass 1: bugs

### CB-1761 — Exporting X replicates or summarised X values to `.prism` writes a wrong X or a wrong X error
- **Severity:** `P1`
- **Location:** `crates/format-archive/src/export/data.rs` (`write_xy_x_csv_row`, `write_xy_x_dataset`); `crates/format-archive/src/export/preflight.rs` (`collect_archive_archetype_preflight_notes`)
- **Evidence:** When X has two or more subcolumns, the first two are written as "mean, SD" whatever they contain. Y columns are converted by type; X columns are not. The check only reports layouts with more than two subcolumns.
- **Trigger / Impact:** Results after export and import:
  - X replicates 4 and 6: CurveBook analyses X = 5; the file holds X = 4, SD = 6. No warning.
  - X = 10, SEM = 1: becomes SD = 1. No warning.
  - X = 10 with limits 8 and 13: becomes SD = 8, the lower limit itself. The warning says "truncated to 2 subcolumns".
  - X = 200, CV 5%, n = 4: becomes SD = 5 instead of 10. Same warning.
- **Suggested Fix:** Convert by type (replicates to mean and SD, CV and SEM to SD) and report every type except single values and mean with SD.

### CB-1762 — Elapsed times in days, months or an unknown unit are exported as hours
- **Severity:** `P2`
- **Location:** `crates/format-archive/src/schema.rs` (`elapsed_unit_seconds_factor`); `crates/format-archive/src/export/data.rs` (`normalize_datetime_unit`)
- **Evidence:** Both functions treat any unit they do not know as hours. Such units are common: the `.pzfx` importer uses the X title as the unit, and `x_mode: "time"` sets the unit "Time".
- **Trigger / Impact:** A `.pzfx` table with elapsed X and the title "Time (days)", values 7 and 14, exported to `.prism` and opened again: the unit is now "Hours", and the values are still 7 and 14. No warning. Seven days have become seven hours, so rate constants are 24 times too high.
- **Suggested Fix:** Return nothing for an unknown unit, use the existing plain-number fallback, and add a note.

### CB-1763 — A frozen analysis in a `.prism` file is recalculated on import
- **Severity:** `P2`
- **Location:** `crates/format-archive/src/analyses/import.rs` (`import_external_analyses`)
- **Evidence:** `isFrozen` is read for every sheet but used only for data tables (`external.rs:260`). `ResultSheet::frozen` is never set. By reading.
- **Trigger / Impact:** The author froze a *t* test and then edited the data. CurveBook replaces the stored result with one from the current data. It may warn that values differ, but does not say that the result was frozen.
- **Suggested Fix:** Import such an analysis as a read-only snapshot, with the reason "frozen in the source file".

### CB-1764 — Stored pairwise comparisons can vanish without a warning
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/analyses/translate.rs` (`parse_multiplicity`); `crates/format-archive/src/analyses/crosswalk.rs` (`compare_pairwise_ref`)
- **Evidence:** For an all-pairs design whose test is `NO_TEST`, the import makes a live ANOVA without comparisons. If the file does hold comparisons, the check against the stored results finds no matching pair and returns silently. The same setting blocks the import for "control against all", because real files held comparisons there. By reading; no example file with stored all-pairs comparisons was available.
- **Trigger / Impact:** The project would open with the overall ANOVA only and no message about the missing comparisons.
- **Suggested Fix:** Keep the analysis read-only when stored comparisons have no counterpart, or report them.

### CB-1765 — Large stored result tables are cut off without a warning
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/analyses/import.rs` (`import_result_tabs_3hop`, `load_single_result_tab`); `crates/format-archive/src/analyses/mod.rs`
- **Evidence:** The import keeps at most 32 tabs, 10,000 rows and a fixed number of columns, without a warning or a note on the tab. By reading.
- **Trigger / Impact:** A read-only result with more than 10,000 rows looks complete, and the snapshot is the project's only copy.
- **Suggested Fix:** Warn, and write "first N of M rows" in the footnote.

### CB-1766 — Stored result tables lose a generated X column
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/analyses/import.rs` (`resolve_view_x_width`)
- **Evidence:** X given as start and step takes no column in the stored data. Data tables rebuild it; result tables skip it without a warning. By reading.
- **Trigger / Impact:** The table shows Y values without their X values.
- **Suggested Fix:** Build the column from the start and step.

### CB-1767 — Limits without a central value are lost on export, and a limit on the wrong side is changed
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/export/data.rs` (`write_dataset_cols_csv_row`, `ConvertLimitsToOffsets`)
- **Evidence:** Limits are written as distances from the centre. Without a centre both are left empty; a negative distance is set to 0.
- **Trigger / Impact:** A row with no centre and the limits 8 and 13 comes back empty. A row 10 with limits 11 and 13 comes back with a lower distance of 0, so its lower limit is now 10. The warning says only "converted to high/low offsets".
- **Suggested Fix:** Count and report the affected rows.

### CB-1768 — Text constants such as "00451" open as the number 451
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/import/external.rs` (`parse_info_string_value`)
- **Evidence:** Any text that reads as a number becomes one, without a warning. The export warns that this may happen; the import does not. `.pzfx` import does the same (CB-1758).
- **Trigger / Impact:** The lot number `00451` becomes 451. By reading, identifiers of more than about 15 digits lose digits.
- **Suggested Fix:** Keep the text when the number would not print back the same way.

### CB-1769 — One text cell turns a continuous variable into a categorical one after export
- **Severity:** `P3`
- **Location:** `crates/format-archive/src/export/data.rs` (`write_multivariable_columns_json`)
- **Evidence:** A continuous variable with any text cell is written as categorical and marked as chosen by hand. The export notice does not mention it.
- **Trigger / Impact:** A continuous column 1.2, 3.4, "n.d.", 5.6 comes back as categorical with the choice locked, so models treat it as a factor.
- **Suggested Fix:** Name the variable in the export notice.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded. Two texts are out of date: `analyses/registry.rs:105` and `crosswalk.rs:149` say Type-7 quantiles, but the default is type 6.

#### Coverage: `.prism` files

- One reviewer read all production code in `crates/format-archive` except the end of `lib.rs`, and the engine code that opens these files. Test files were searched only.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: CB-1761, CB-1762 and CB-1767 to CB-1769. CB-1763 to CB-1766 were only read; no archive with these features was built.
- Reported sound by the reviewer, not rerun: mapping of post-tests, control columns and selected pairs, one-tailed designs, FDR levels, read-only marking, disagreement warnings, error order, and archive limits.
- Not settled: whether blank lines in the stored data can shift row exclusions, and how files with CV values are read.

#### Section: delimited text, spreadsheets and Word tables

##### Pass 1: bugs

### CB-1770 — Excluded text cells become active again after a CSV round trip
- **Severity:** `P2`
- **Location:** `crates/format-core/src/csv/mod.rs` (`write_cell`, `can_export_excluded_text_unquoted`); `crates/format-core/src/import_common.rs` (`assemble_tabular_datasheet`); `crates/doc/src/delimited.rs` (`parse_delimited_field_cell_with_mode`)
- **Evidence:** The export marks an excluded text cell with an asterisk. The import of a text column in a "multiple variables" table keeps the asterisk as part of the text and does not exclude the cell. There is no warning.
- **Trigger / Impact:** A group column "ctrl", "drug" and an excluded "ctrl" comes back as "ctrl", "drug" and an active "ctrl\*". An analysis by group now has an extra group and an extra observation. Similarly, `5.1`, `5.3*`, `n/d*` import as three active texts.
- **Suggested Fix:** Treat a trailing asterisk as an exclusion in text columns too, and escape a real one on export; at least warn.

### CB-1771 — Result tables in Word show rounded values
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/ooxml.rs` (`format_docx_number`)
- **Evidence:** Every number that is not whole is rounded to four significant figures. Whole numbers keep all digits.
- **Trigger / Impact:** For the values 12345.6, 12340.1, 12399.2 and 12377 the exported table gives the mean as 12370 (correct: 12365.475), the minimum as 12340 (12340.1) and the maximum as 12400 (12399.2). In the next column the minimum is 12344, exact, but its 25% percentile is 12340. The rounding looks like real digits, and nothing in the document mentions it.
- **Suggested Fix:** Use the number format of the results view. If digits must be limited, never round before the decimal point.

### CB-1772 — Column titles lose everything after their last colon when replicates are chosen
- **Severity:** `P2`
- **Location:** `crates/format-core/src/csv/import.rs` (title assembly, `strip_subcol_suffix`); `crates/format-xlsx/src/xlsx/builder.rs` (`format_header_title`)
- **Evidence:** With more than one subcolumn, a title is cut at its last colon, meant for "Control:Y1", without checking that a known subcolumn name follows.
- **Trigger / Impact:** A grouped table with two replicates and the headings "Dilution 1:10" and "Dilution 1:100" gets two data sets with the same name, "Dilution 1". No warning. The groups can no longer be told apart. Excel import uses the same rule (by reading).
- **Suggested Fix:** Cut only when a known subcolumn name follows the colon.

### CB-1773 — Date headings in Excel files are imported as serial numbers
- **Severity:** `P3`
- **Location:** `crates/format-xlsx/src/xlsx/builder.rs` (`bounded_header_text`, `emit_date_time_column_warning`)
- **Evidence:** Headings use the raw number. The check for date formats starts below the header.
- **Trigger / Impact:** Headings 1 March and 2 March 2024 give data sets named "45352" and "45353", without a warning.
- **Suggested Fix:** Format date headings as dates.

### CB-1774 — Rows hidden in Excel are imported without a notice
- **Severity:** `P3`
- **Location:** `crates/format-xlsx/src/xlsx/worksheet.rs` (`parse_row_attr`)
- **Evidence:** Only the row number is read; `hidden` is ignored.
- **Trigger / Impact:** A row with the value 999 that is hidden, for example by a filter, becomes a normal data row, with no warning.
- **Suggested Fix:** Keep the rows, and warn with their number.

### CB-1775 — One error cell changes the kind of table that Excel import creates
- **Severity:** `P3`
- **Location:** `crates/format-xlsx/src/xlsx/builder.rs` (`infer_xlsx_table_kind`)
- **Evidence:** Error cells count as text when the kind is chosen.
- **Trigger / Impact:** Columns X and Y with one `#DIV/0!` in Y become a "multiple variables" table with a categorical Y. With that cell empty the same sheet becomes an XY table. A warning names the error cell but not this consequence.
- **Suggested Fix:** Treat error cells as empty when choosing the kind.

### CB-1776 — Codes in a file's opening lines are changed into numbers
- **Severity:** `P3`
- **Location:** `crates/format-core/src/preamble.rs` (`parse_preamble_constant_value`)
- **Evidence:** Any value that reads as a number is stored as one.
- **Trigger / Impact:** With "read details from the opening lines" on, `Batch: 007` is stored as 7 and `Plate: 12E4` as 120000. The original text is not kept, and there is no warning.
- **Suggested Fix:** Keep the text when it starts with a zero or contains an exponent.

### CB-1777 — A "sep=;" line is read as the heading row
- **Severity:** `P3`
- **Location:** `crates/format-core/src/csv/import.rs`
- **Evidence:** This first line, which spreadsheet programs use to state the separator, is not recognised.
- **Trigger / Impact:** `sep=;` followed by "Dose;Resp" gives an X column titled "sep=" and a first data row holding the texts "Dose" and "Resp".
- **Suggested Fix:** Recognise the line, use the separator and skip the line.

##### Pass 2: hardening

### CB-1778 — Word export allows more columns than Word can open
- **Severity:** `P3`
- **Location:** `crates/format-xlsx/src/ooxml/docx.rs` (`write_native_table`)
- **Evidence:** The limit is 9,360 columns. Word documents a limit of 63. By reading; no file was opened in Word.
- **Trigger / Impact:** A wide correlation matrix may give a document that Word refuses or repairs.
- **Suggested Fix:** Split tables above 63 columns, or refuse with a clear message.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: delimited text, spreadsheets and Word tables

- One reviewer read the production code for CSV, Excel import, Word and PowerPoint export, plate files, the format registry, versioned files, workspaces, thumbnails and images. The last 75 lines of `schemas.rs` were not read.
- Reproduced with temporary probes in `curvebook-engine`, removed afterwards: CB-1770 to CB-1777.
- Rejected after checking: "result CSV holds only the first tab". The desktop and command-line exports include all tabs unless one is chosen.
- Reported sound by the reviewer, not rerun: number parsing, text decoding, 1904 dates, shared strings, long-format CSV, JSON and plate files.

#### Section: figure export (SVG, PDF, images, EMF)

##### Pass 1: bugs

### CB-1779 — An image exported with a pixel width opens at the wrong physical size
- **Severity:** `P2`
- **Location:** `crates/engine/src/services/export/resolve.rs` (`resolve_strict_raster_target`)
- **Evidence:** When only the pixel size is given, the file is still marked as 300 dpi. The other sizing function calculates the real value.
- **Trigger / Impact:** `export.png` of a 3.5-inch figure with `width_px: 2400` is marked 300 dpi and so opens 8 inches wide; the real resolution is 686 dpi. Placed at "actual size", all text and lines are 2.3 times too large.
- **Suggested Fix:** Calculate the dpi from pixels and figure size when none is given, and share one function.

### CB-1780 — A font chosen inside a text is ignored in PDF and image exports, without a warning
- **Severity:** `P2`
- **Location:** `crates/text/src/shaping/ot_shape.rs` (`resolve_export_face_tier`); `crates/pdf/src/writer/fonts.rs` (`split_span_into_pdf_segments`)
- **Evidence:** The main export font is always tried first, without looking at the font asked for. SVG and EMF write the requested name. By reading.
- **Trigger / Impact:** `<font="Georgia">Dose</font>` is Georgia in SVG but the standard font in PDF and PNG. The same figure differs by format, and no message says so.
- **Suggested Fix:** Look for the named font first; if it is missing, warn.

### CB-1781 — EMF export draws see-through lines and text as solid without a warning
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/export/raster.rs` (`export_emf_artifact`); `crates/engine/src/services/export/ooxml.rs` (`render_ooxml_figure`)
- **Evidence:** The warning about lost transparency looks only at fills, not at lines or text. By reading. Related to CB-1703.
- **Trigger / Impact:** Overlapping half-transparent curves are replaced by solid mixed colours, also in Word and PowerPoint exports, without a message.
- **Suggested Fix:** Include lines and text in the check.

### CB-1782 — Right-to-left text may be reversed in EMF files
- **Severity:** `P3`
- **Location:** `crates/render/src/emf/text.rs` (`emit_text`)
- **Evidence:** Letters are written in display order without telling the reader so. Windows normally orders right-to-left text itself, which would reverse it a second time. By reading; no file was opened on Windows. A test in `raster_and_emf_fidelity.rs` expects the present order.
- **Trigger / Impact:** Hebrew or Arabic labels could be mirrored in Office.
- **Suggested Fix:** Check one file on Windows; then write logical order, or draw such text as outlines.

### CB-1783 — Sharp corners differ between export formats
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/stream.rs` (`emit_stroke_style`); `crates/render/src/emf/handles.rs` (`acquire_pen`); `crates/render/src/rasterizer/vello_backend.rs` (`MITER_LIMIT`)
- **Evidence:** Images and SVG cut off sharp corners at a limit of 4. PDF and EMF never set the limit, so their default of 10 applies. By reading.
- **Trigger / Impact:** A sharp peak in a thick line is flat in PNG and SVG and has a long spike in PDF, up to five line widths.
- **Suggested Fix:** Write the limit of 4 in PDF and EMF.

### CB-1784 — Large pictures look jagged in image exports but smooth on screen
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs` (`draw_raster_image`)
- **Evidence:** Gradual shrinking is switched on only for the screen. Exports sample the full picture directly, and copy all its pixels for each draw. By reading.
- **Trigger / Impact:** A 4000-pixel micrograph in a small panel can show jagged edges and moiré in the published PNG or TIFF.
- **Suggested Fix:** Use the screen method for exports too.

### CB-1785 — EMF files do not choose how pictures are scaled
- **Severity:** `P3`
- **Location:** `crates/render/src/emf/mod.rs` (`emit_setup_records`)
- **Evidence:** No stretch mode is written. The Windows default keeps the darker pixels when it shrinks a colour picture. By reading; not opened on Windows.
- **Trigger / Impact:** Placed images may look dark or coarse in Office.
- **Suggested Fix:** Write the half-tone mode at the start of the file.

### CB-1786 — See-through colours in EMF are mixed with the wrong background after 512 filled shapes
- **Severity:** `P3`
- **Location:** `crates/render/src/emf/path.rs`; `crates/render/src/emf/mod.rs` (`effective_under_color`)
- **Evidence:** Only the first 512 filled shapes are remembered. Later ones are ignored when a colour is mixed. By reading.
- **Trigger / Impact:** In a dense figure, a pale band over a dark bar drawn as shape 600 is mixed with white. The general flattening warning does appear.
- **Suggested Fix:** Keep the latest shapes instead of the first.

##### Pass 2: hardening

### CB-1787 — Two export limits are reported or described wrongly
- **Severity:** `P3`
- **Location:** `crates/svg/src/writer/path.rs` (`write_path_d_into`); `crates/render/src/emf/mod.rs` (`MAX_EMF_CLIP_DEPTH`)
- **Evidence:** An SVG path that is too long gives "invalid scene" instead of "resource limit". The EMF limit for nested clips is 64, although its comment says that it equals the image limit, which is 256.
- **Trigger / Impact:** Callers cannot tell a size limit from a damaged figure, and a deeply nested figure exports as PNG but not as EMF.
- **Suggested Fix:** Return the limit error, and share one constant.

##### Pass 3: performance

No separate finding. See the picture copy in CB-1784.

##### Pass 4: simplification

### CB-1788 — Unused and repeated code in figure export
- **Severity:** `P3`
- **Location:** `crates/pdf/src/writer/stream.rs` (`has_close`); `crates/engine/src/services/export/resolve.rs` and `crates/render/src/rasterizer/mod.rs` (`from_scene_capped`)
- **Evidence:** Glyph outlines are always closed, so the branch that strokes them never runs. The image size is calculated in two places, which led to CB-1779.
- **Trigger / Impact:** Maintenance cost, and rules that differ.
- **Suggested Fix:** Remove the branch and keep one sizing function.

#### Coverage: figure export (SVG, PDF, images, EMF)

- One reviewer read the production code of `crates/svg`, `crates/pdf` and `crates/render` except the end of `mipmap.rs`, the scene types, and the engine's export services. No exported file was opened in another program.
- Reproduced with a temporary probe: CB-1779. The code behind the others was read again before recording.
- Reported sound by the reviewer, not rerun: PDF cross-references, widths and text maps, EMF record sizes, TIFF tags, fill rules, clipping, line caps, rotation, superscripts and transparency in PDF and SVG.

#### Section: text, labels and fonts

##### Pass 1: bugs

### CB-1789 — Footnote and significance stars disappear from labels
- **Severity:** `P2`
- **Location:** `crates/text/src/markup/parser.rs` (`handle_asterisk_run`, `find_closing_star_run`)
- **Evidence:** A star directly after a word and before punctuation may start italic text. The function promises to keep unpaired significance stars, but two marked words form a pair.
- **Trigger / Impact:** "Drug A\*, Drug B\*" is shown as "Drug A, Drug B", with ", Drug B" in italics. "IC50\*, EC50\*" loses both stars. This applies to legends, tick labels, titles and annotations.
- **Suggested Fix:** Let a star before punctuation open italics only at the start or after a space or punctuation.

### CB-1790 — "10^-6.5" is drawn as 10⁻⁶ followed by ".5"
- **Severity:** `P2`
- **Location:** `crates/text/src/markup/parser.rs` (`scan_script_token`)
- **Evidence:** A superscript without braces ends at the decimal point. `10^{-6.5}` is correct.
- **Trigger / Impact:** The label "10^-6.5 M", a common half-log dose, shows 10⁻⁶.5 M. The figure states another number.
- **Suggested Fix:** Continue over a point that is followed by a digit.

### CB-1791 — Fractions next to other text change their value
- **Severity:** `P3`
- **Location:** `crates/text/src/markup/parser.rs` (`emit_parsed_fraction`, `needs_fraction_parens`)
- **Evidence:** Fractions are written on one line as "a/b" without looking at the text around them.
- **Trigger / Impact:** `3\frac{1}{2}` is shown as "31/2". `\frac{1}{2}x` and `\frac{1}{2x}` both become "1/2x".
- **Suggested Fix:** Add parentheses when a letter or digit touches the fraction, and around a denominator with several factors.

### CB-1792 — Moving by word gets stuck on letters with an accent mark, such as x̄
- **Severity:** `P3`
- **Location:** `crates/text/src/edit/cursor.rs` (`move_word_right`); `crates/text/src/edit/mod.rs` (`is_word_char`, `next_word`, `word_at`)
- **Evidence:** The word ends between the letter and its mark, and the cursor is then moved back to the start of the letter.
- **Trigger / Impact:** In "x̄ value" with the cursor at the start, Option+Right does not move it. By reading, deleting a word there removes only the "x" and leaves the bar.
- **Suggested Fix:** Count marks as part of the word before them.

### CB-1793 — Right-to-left labels are measured with other letter shapes than are drawn
- **Severity:** `P3`
- **Location:** `crates/text/src/shaping/ot_shape.rs` (`measure_span_line_em_with_ctx`)
- **Evidence:** Drawing reorders the text first; measuring does not, so the shaper chooses starting and ending forms the wrong way round. By reading.
- **Trigger / Impact:** Centring and legend boxes for Arabic labels use a wrong width. The size of the error depends on the font.
- **Suggested Fix:** Reorder before measuring too.

### CB-1794 — Persian words are joined wrongly in exported figures
- **Severity:** `P3`
- **Location:** `crates/text/src/glyph_paths/mod.rs`; `crates/text/src/metrics/mod.rs` (`is_invisible_ignorable_char`)
- **Evidence:** The invisible characters that prevent or force joining are removed before the letters are shaped. The screen path keeps their effect. By reading.
- **Trigger / Impact:** The export joins letters that the screen shows apart, which is a spelling error in Persian.
- **Suggested Fix:** Pass these two characters to the shaper with zero width.

### CB-1795 — `\varepsilon` and `\varphi` show the wrong form of the letter
- **Severity:** `P3`
- **Location:** `crates/text/src/markup/entities.rs` (`lookup_greek_escape`)
- **Evidence:** They give ϵ and ϕ; in TeX they mean ε and φ. The methods report writes ε as `\varepsilon`.
- **Trigger / Impact:** Text copied from a methods report into a label changes its symbol.
- **Suggested Fix:** Swap the backslash forms and leave the HTML names.

### CB-1796 — Dollar signs disappear when a label holds two prices per unit
- **Severity:** `P3`
- **Location:** `crates/text/src/markup/parser.rs` (`is_math_mode_content`)
- **Evidence:** The text between two dollar signs counts as mathematics if it contains "/" or "-".
- **Trigger / Impact:** "Cost ($/kg) and Price ($/L)" becomes "Cost (/kg) and Price (/L)".
- **Suggested Fix:** Reject a match with unbalanced parentheses.

### CB-1797 — Some font names print the formatting code in the figure
- **Severity:** `P3`
- **Location:** `crates/text/src/markup/textbox.rs` (`sanitize_font_family_attr`); `crates/text/src/markup/parser.rs`
- **Evidence:** The writer accepts names that the reader refuses: commas, letters outside ASCII, and more than 48 characters.
- **Trigger / Impact:** Setting the font "Foo, Bar" through `ui.text.setFont` shows `<font="Foo, Bar">Label` in the figure.
- **Suggested Fix:** Use one rule for both, and return an error for a refused name.

### CB-1798 — Antilog tick labels show nine digits
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/ticks.rs` (`format_tick_series_rich`)
- **Evidence:** The limit of four digits applies to natural-log and reciprocal axes only. By reading.
- **Trigger / Impact:** A tick at −6.5 reads 3.16227766×10⁻⁷. Such labels collide and suggest precision that is not there.
- **Suggested Fix:** Use four digits here too.

### CB-1799 — ¼, ½ and ¾ look the same when no font has them
- **Severity:** `P3`
- **Location:** `crates/text/src/glyph_paths/stroke_tables.rs` (line 348)
- **Evidence:** One drawing, a slash with two dots, serves all three, and they are reported as available.
- **Trigger / Impact:** "¼ dose" and "¾ dose" cannot be told apart in the built-in fallback.
- **Suggested Fix:** Draw the digits, or report the characters as missing.

### CB-1800 — Backspace splits flags and emoji with a skin tone
- **Severity:** `P3`
- **Location:** `crates/text/src/edit/cursor.rs` (`is_cluster_extender`)
- **Evidence:** Skin tones and flag pairs are not treated as one character. For a flag, moving left stops in its middle.
- **Trigger / Impact:** Half a character is left behind.
- **Suggested Fix:** Add both rules.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

### CB-1801 — A second reader for font substitution tables is used only by tests
- **Severity:** `P3`
- **Location:** `crates/text/src/opentype.rs`; `crates/text/src/metrics/sfnt_parse.rs` (`script_metrics`)
- **Evidence:** `substitute_single`, `resolve_script_run` and `substitute_tabular_numerals` have no caller outside the crate's own files and tests.
- **Trigger / Impact:** Extra code to maintain, with tests that protect no drawn output.
- **Suggested Fix:** Remove it.

### CB-1802 — Tick number formats are written twice and have drifted apart
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/ticks.rs`; `crates/text/src/number.rs`
- **Evidence:** Both have power-of-ten, scientific and engineering formats, one with three decimals and one with up to nine.
- **Trigger / Impact:** The same value shows a different number of digits by format.
- **Suggested Fix:** Keep the version in `curvebook-text` and pass the number of digits.

#### Coverage: text, labels and fonts

- One reviewer read all production code in `crates/text` except part of `stroke_tables.rs` (Greek and Cyrillic shapes) and the start of `opentype.rs`.
- Reproduced with a temporary probe: CB-1789 to CB-1792, CB-1795 to CB-1797 and CB-1800. For CB-1797 only the label was drawn; the command was read.
- Reported sound by the reviewer, not rerun: rounding and exponents in numbers, locale separators, limits for damaged fonts, font embedding, and style runs during editing.

#### Section: import and link commands (left over from the engine sections)

##### Pass 1: bugs

### CB-1803 — Refreshing a linked Excel table can turn its headings into data
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/interchange.rs` (`exec_import_xlsx`, `header_rows` and `propagate_title_header` of the stored link)
- **Evidence:** With `link: true` and `header_rows: 0`, the import still takes one heading row, because `has_header` is true by default. The stored link then says "one heading row" but "do not use headings as titles".
- **Trigger / Impact:** The table is correct after the import. The next `table.relinkSource` on the same file puts "X" and "Y" in the first data row, and both variables change from continuous to categorical. No warning. The desktop dialog was not checked.
- **Suggested Fix:** Work out the number of heading rows once and use it for the import and for both link settings, or refuse the combination.

### CB-1804 — With several worksheets, every table is recorded as coming from the first one
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/interchange.rs` (`exec_import_xlsx`, `fallback_target`)
- **Evidence:** One source description is made from the first worksheet and written to the info sheet of every imported table.
- **Trigger / Impact:** Importing the worksheets "S" and "Second" with `record_source_constants: true` gives both info sheets "Source Location = S". The record of origin for the second table is wrong.
- **Suggested Fix:** Use each table's own worksheet name.

### CB-1805 — `table.relinkSource` ignores a new cell range without a worksheet name
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/table/import/relink.rs` (`resolve_shorthand_xlsx_target`)
- **Evidence:** `xlsx_cell_range` is read only together with `xlsx_sheet`. If `xlsx_target` is given, the other target fields are also ignored, although the error text says that only one may be used.
- **Trigger / Impact:** `{"xlsx_cell_range": "A1:B2"}` returns success, but the link still covers the whole worksheet and three rows are placed.
- **Suggested Fix:** Keep the present worksheet when only a range is given, and refuse conflicting fields.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: import and link commands (left over from the engine sections)

- Read in full: `interchange.rs`, `relink.rs`, `paste_link.rs`, `plate_map.rs` and `tidy.rs` in `crates/engine/src/cmd/table/import`.
- All three findings were reproduced with a temporary probe in `curvebook-engine`, removed afterwards.
- Read as sound: rollback after a failed link, checks for overlaps and cycles, plate sources and roles, and long-format mapping. Long-format import with a comma decimal and mixed JSON numbers and text was also run and is correct.

#### Section: side panel for figures and results

##### Pass 1: bugs

### CB-1806 — Turning off the automatic axis range sets a range that differs from the one shown
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/axes_tab/bounds.rs` (`compute_auto_axis_bounds`, `scan_cell_rows`, `default_manual_bounds_for_scale`)
- **Evidence:** The panel works out its own range from table cells and applies it at once. It does not ask for the range that is drawn. Survival, contingency, parts-of-whole and nested tables are not handled and get 0 to 10. For the other tables all subcolumns are read, so SD and n count as values. The zero line of bars is not kept.
- **Trigger / Impact:** One click on "Auto", meant to fine-tune the axis, changes the figure:
  - Survival data to 60 months: the time axis ends at month 10.
  - Survival Y axis: the range becomes 0 to 10. The engine then reads the axis as percent, so a curve that ran from 0 to 1.0 is cut at 10%.
  - Bars of 90, 95 and 100: Y starts at 90, which exaggerates the differences.
- **Suggested Fix:** Use the limits of the axis as drawn.

### CB-1807 — Turning off the automatic colour range of a heat map sets it to −1…1
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs` (range drafts and the "Auto bounds" switch)
- **Evidence:** Without stored limits the fields hold the fixed texts −1 and 1, and the switch applies them at once.
- **Trigger / Impact:** In a heat map with values from 0 to 100, every cell of 1 or more gets the top colour as soon as the switch is turned off.
- **Suggested Fix:** Start from the range that is drawn.

### CB-1808 — The volcano plot panel shows a fold-change cutoff that is not in use, and 0 does not remove it
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/specialized.rs` (`render_volcano_controls`); `crates/chart/src/multivariate_layout/diagnostics/volcano_ba.rs` (`volcano_thresholds`)
- **Evidence:** Without stored cutoffs the panel shows 1.0. The drawing uses the X-axis reference lines if there are any, no cutoff for plain differences, and ±1 only for log2 values. Entering 0 deletes the stored cutoffs, which brings ±1 back.
- **Trigger / Impact:** A user who enters 0 to select by *P* value alone still gets the ±1 lines and the up and down counts that depend on them. On a difference plot the panel says 1.0 while nothing is applied. If the two sides differ, only the upper one is shown, and one step overwrites both.
- **Suggested Fix:** Show the cutoffs in use, add a "no cutoff" choice, and show both sides.

### CB-1809 — With "All series", changing a size or width adds lines or symbols to series that have none
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/mod.rs` (`build_pending_op_command`); `crates/engine/src/cmd/graph/axis_series_patch.rs` (`apply_marker_to_gdo`, `apply_line_to_gdo`)
- **Evidence:** The panel sends the new width to every series, and the engine creates a missing line or symbol. Error bars avoid this by changing only the series that have them.
- **Trigger / Impact:** Series A has points only and series B a line only. Changing the line width for all series joins A's points with a line; changing the symbol size puts symbols on B.
- **Suggested Fix:** Do the same as for error bars, and let only "show symbols" and the line style create them.

### CB-1810 — Removing one fitted curve with "All series" removes all fitted curves
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/series_controls.rs` (`render_regression_overlay_controls`); `crates/engine/src/cmd/graph/overlays.rs` (`exec_graph_set_regression_overlay`)
- **Evidence:** Switching a fit off sends "clear, all series", and the engine then clears every series. Switching a fit on does not pass on the shaded band setting, which the engine sets to off.
- **Trigger / Impact:** Two series have fits from different analyses. Switching off the first also removes the second. Replacing a fit turns a shaded band into outlines.
- **Suggested Fix:** Clear only the series that use the chosen fit, and pass on all settings of the present one.

### CB-1811 — Setting decimals for one column changes other columns and other tables
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/table_selection.rs` (`render_table_display_decimals_section`); `crates/ui-egui/src/egui_shell/data_grid/shared/formatting.rs` (`effective_column_display_decimals`)
- **Evidence:** The value is stored for the column and also for the whole session. The grid uses the session value for each column without its own setting.
- **Trigger / Impact:** After column A is set to 2 decimals, a value of 0.0004 in another table reads "0.00". Undo does not bring it back, and a restart does. Stored values do not change.
- **Suggested Fix:** Remove the session value.

### CB-1812 — The margin buttons rearrange a hand-made layout
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs` (margin buttons, `arrange_layout_grid_items`, `fit_size_in_cell`); `crates/ui-egui/src/egui_shell/trailing_studio/mod.rs` (`PendingStudioEditOp::LayoutMargin`)
- **Evidence:** Each click places all graphs and tables in a grid, 2 by 2 if the layout has none. Panels can shrink but not grow back, because their present size counts as their natural size. The margin shown belongs to the session, not to the layout.
- **Trigger / Impact:** Pressing "+" on a layout placed by hand moves its panels into a grid; undo restores it. In a grid layout, going from 8 to 40 mm and back leaves the graphs small. After a switch to another layout, the panel shows a margin which that page does not have.
- **Suggested Fix:** Store the margin with the layout, do not rearrange layouts without a grid, and use the graph's own size.

### CB-1813 — The line width field shows 1.5 pt for a line drawn at 1.0 pt
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/series_controls.rs` (`render_line_controls`); `crates/chart-core/src/figure_style.rs` (`resolve_data_line_pt`)
- **Evidence:** The panel shows the stored width. The drawing treats a stored 1.5 as "use the figure style", which is 1.0 pt by default. Symbol size and error bars show the real value. Related to CB-1463 and CB-1706.
- **Trigger / Impact:** On a new graph one step down makes the line thicker, from 1.0 to 1.25 pt.
- **Suggested Fix:** Show and step from the width that is drawn.

### CB-1814 — Clicking into a panel's width or height and out again changes it
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs` (`render_panel_dim_drag_row`)
- **Evidence:** The field starts with a rounded number, which is saved when the field loses focus.
- **Trigger / Impact:** A width of 240.9 pt becomes 241 pt, with an undo step, although nothing was typed. Same kind of fault as CB-1525.
- **Suggested Fix:** Save only after typing.

### CB-1815 — Panel width and height do nothing for graphs in an aligned grid
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs` (panel size controls); `crates/chart/src/multivariate_layout/protrusions.rs` (`compile_protrusion_grid_layout`)
- **Evidence:** In this mode the size comes from the graph and its scale, but the fields stay active.
- **Trigger / Impact:** The number changes and the page does not. The new size appears later, when the aligned grid is switched off.
- **Suggested Fix:** Disable the fields and say why.

### CB-1816 — Two controls show a state that is not in effect
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/legends_annotations_canvas.rs` (`cur_pos_lbl`); `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs` (`mv_out_of_range`)
- **Evidence:** A legend position that matches no preset is shown as "Auto". The colour range choice of a multivariate graph starts as "Clamp to bounds" and is not reset when there are no bounds.
- **Trigger / Impact:** A legend placed by hand looks automatic. A graph without colour limits looks limited, and what is shown depends on the graph viewed before.
- **Suggested Fix:** Add "Custom", and take the second state from the graph.

### CB-1817 — Hiding and showing symbols cuts a series off from the figure style
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/mod.rs` (`restore_or_default_marker`); `crates/engine/src/cmd/graph/axis_series_patch.rs` (`apply_marker_to_gdo`)
- **Evidence:** Showing symbols again sends every property, and each one sent is marked as chosen by hand.
- **Trigger / Impact:** Later changes to the marker size in the figure style no longer reach this series.
- **Suggested Fix:** Send only what was chosen by hand before.

### CB-1818 — Error bar and raw data controls appear for graphs that ignore them
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/data_tab/mod.rs` (`render_data_tab`)
- **Evidence:** They are shown for all kinds except heat maps and multiple variables. The code that draws survival, contingency and parts-of-whole graphs does not use them.
- **Trigger / Impact:** Choosing "SEM" on a survival graph adds an undo step and draws nothing. The control that works is elsewhere in the same tab.
- **Suggested Fix:** Show them only where they are drawn.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No separate finding. CB-1806, CB-1807, CB-1808 and CB-1813 share one cause: the panel works out the value in effect by itself. Shared functions that return what is drawn would prevent all four.

#### Coverage: side panel for figures and results

- One reviewer read the production code in `trailing_studio` except the last 350 lines of `mod.rs`, part of `helpers/dropdowns.rs` and the end of `link_axes.rs`.
- The desktop app was not run. The code behind each finding was read again before recording. Reproduced in the engine with a temporary probe: that the patches of CB-1809 add lines and symbols, and that limits of 0 to 10 turn a survival axis into percent (CB-1806).
- Rejected or not settled: formula drafts that may follow the wrong column after a reorder, and renaming an info constant.
- Reported sound by the reviewer, not rerun: colour and opacity edits, linked axes, scale changes, resets, locale in number fields, Escape, custom colour ramps, and drill-back from results.

#### Section: data grid and import dialogs

##### Pass 1: bugs

### CB-1819 — Paste starts at the end of the selection, not at its first cell
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs`; `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs` (`execute_grid_clipboard_paste_with_transpose`)
- **Evidence:** Extending a selection moves the active cell to its far end, and paste starts at the active cell. Pasting in the X column does use the first cell.
- **Trigger / Impact:** Reproduced: with A1 to B3 selected, pasting 777 and 888 writes to B3 and C3. Values land in the wrong cells and overwrite data outside the selection.
- **Suggested Fix:** Start at the top-left cell of the selection, also for "Paste transpose".

### CB-1820 — "Open Plate Map Editor" puts values in the wrong wells
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/import_state/preview_eval.rs` (`extract_plate_values_for_editor`)
- **Evidence:** All cells are read as one long list, whatever the width of the block. The plate size follows from the number of cells alone.
- **Trigger / Impact:** Reproduced: in a block of 8 rows by 10 columns, the value for B1 lands in A11, and B1 gets the value for B3. A plate file with column numbers and row letters opens as a 384-well plate that starts with the numbers 1 to 12.
- **Suggested Fix:** Place values by row and column, remove labels, and refuse shapes that are not a plate.

### CB-1821 — Row filters in the import wizard also act on the title row
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/preview.rs` (`apply_wizard_grid_transforms`)
- **Evidence:** The text filter, the row window and "every k-th row" run over all rows. Splitting and row matching do skip the titles.
- **Trigger / Impact:** Reproduced: with k = 2, titles and rows 1 to 4 become titles, row 2 and row 4; the normal file import keeps rows 1 and 3. A filter text that is not in the titles removes them. By reading: the first remaining data row then becomes the titles.
- **Suggested Fix:** Apply the three filters below the title row.

### CB-1822 — After a failed import, the wizard keeps changed settings
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/commit.rs` (`commit_wizard_import`)
- **Evidence:** The wizard state is replaced by the converted text with the filters cleared before the import runs. Nothing restores it after an error. By reading.
- **Trigger / Impact:** Importing into a frozen table fails. After unfreezing, a second try works on data that was already converted, and transpose or unstack is no longer shown as chosen.
- **Suggested Fix:** Import from a copy, and keep the wizard as it was on error.

### CB-1823 — "Paste with options" ignores the selected cell
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/source_load.rs` (`open_wizard`)
- **Evidence:** Opening does not set the start cell or reset the earlier settings. The start cell is row 1, column 1, or the one used last time. By reading.
- **Trigger / Impact:** With B5 selected, the import overwrites the table from the first cell. The start cell is shown only in step 3.
- **Suggested Fix:** Start at the selection, and reset the settings for each import.

### CB-1824 — Opening and closing an excluded text cell changes its text and includes it again
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shared/formatting.rs` (`initial_edit_text_for_cell`, `parse_inline_cell_with_exclusion`)
- **Evidence:** The editor starts with the displayed text, which has a "*" for excluded cells. In text columns the star is kept as text and the exclusion is dropped.
- **Trigger / Impact:** Reproduced: an excluded "Smith" becomes an included "Smith*" after a double-click and Enter. Analyses then see a new group.
- **Suggested Fix:** Leave the star out of the editor, and write nothing if the text did not change.

### CB-1825 — An open cell editor scrolled out of view blocks the grid and can lose the value
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/inline_edit.rs` (`render_standard_inline_editor`, `begin_inline_edit`)
- **Evidence:** The field is not drawn when its cell is out of view, but the edit stays open. A new edit replaces it without saving. By reading.
- **Trigger / Impact:** Type a value, scroll away, and undo, copy and paste stop working. Double-clicking another cell discards the typed value without a message.
- **Suggested Fix:** Save the value when its cell leaves the view.

### CB-1826 — When undo makes a table shorter, Delete can clear the last row
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs` (`selected_visual_subranges`)
- **Evidence:** The selection is kept after undo, and rows past the end are moved to the last row. By reading.
- **Trigger / Impact:** Paste 10 rows into a table of 5, click row 8, undo, and press Delete. Row 5 is cleared although nothing is highlighted.
- **Suggested Fix:** Drop selected cells that no longer exist.

### CB-1827 — The menu on a row title acts on the cells selected before
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/mod.rs` (row title handler)
- **Evidence:** A right-click on a row title opens "Row N Actions" without selecting that row.
- **Trigger / Impact:** Reproduced: with a cell in row 2 selected, "Exclude" in the menu for row 7 excludes the cell in row 2.
- **Suggested Fix:** Select the row first, as the row number does.

### CB-1828 — A right-click in a block of selected rows reduces it to one row
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/multi_archetype/mod.rs` (`row_already_selected`)
- **Evidence:** The test for "already selected" reads the list of single cells, which is empty for a continuous block.
- **Trigger / Impact:** Reproduced: with rows 3 to 8 selected, a right-click on row number 5 leaves only row 5 selected. Excluding or deleting then covers one row.
- **Suggested Fix:** Test the block as well.

### CB-1829 — Cmd/Ctrl-click after a large selection cuts it to 4,096 cells
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/grid_view/navigation/mod.rs` (`toggle_cmd_selection`)
- **Evidence:** The selection is turned into a list of at most 4,096 cells. A further cell is not added, but becomes the active one. By reading.
- **Trigger / Impact:** After selecting 10,000 rows and adding one cell, excluding or deleting covers the first 4,096 cells only, without a message.
- **Suggested Fix:** Keep blocks as blocks, or refuse the click with a message.

### CB-1830 — "Exclude with reason" covers at most 4,096 cells and no X values
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/exclude_reason.rs`
- **Evidence:** The dialog uses the same limited list, which has no X cells. By reading.
- **Trigger / Impact:** With 10,000 rows selected, the rest stay in the analysis; the dialog does show the smaller number. With X cells selected it shows 0, and OK is disabled.
- **Suggested Fix:** Send blocks, as the plain exclude command does.

### CB-1831 — Save and Quit in the menu ignore a value that is still being typed
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs` (`execute_menu_command_with_params`); `crates/ui-egui/src/egui_shell/inspect_bridge/input.rs` (`commit_active_grid_inline_edit`)
- **Evidence:** The function that should save an open edit handles an older editor, not the one the grid uses. By reading; the native menu was not run.
- **Trigger / Impact:** On macOS, type a value and press Cmd+S: the file lacks it. Quitting then gives no warning.
- **Suggested Fix:** Save the open grid edit before saving, closing and quitting.

### CB-1832 — Choosing another worksheet keeps the title setting of the first one
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/source_load.rs` (`select_single_worksheet`)
- **Evidence:** The number of title rows is detected again, but only stored as information. The import uses the old number. By reading.
- **Trigger / Impact:** If the first sheet has titles and the second has not, the first data row of the second becomes titles. The preview shows this.
- **Suggested Fix:** Use the new number unless the user set it.

### CB-1833 — Ticking "Subtract blank well mean" can replace the plate layout
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/plate_reshape.rs` (blank mean checkbox)
- **Evidence:** If no well is marked as blank, ticking the box replaces all roles with the default layout. By reading.
- **Trigger / Impact:** Samples, doses and controls assigned by hand are lost without a message.
- **Suggested Fix:** Keep the layout and ask for blank wells.

### CB-1834 — The plate import treats row A as blanks by default
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/reshape.rs` (`ImportReshapeState::default`); `crates/ui-egui/src/egui_shell/import_wizard/plate_reshape.rs` (`default_plate_roles`)
- **Evidence:** Blank subtraction is on by default, and the default layout marks all of row A as blank. The engine's default is off. By reading.
- **Trigger / Impact:** Pasting 96 values and pressing Import drops row A and subtracts its mean from all other wells. The assumed layout is shown only on another tab.
- **Suggested Fix:** Start without blanks and without subtraction.

### CB-1835 — Plates with an empty corner well or an empty row are refused
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/reshape.rs` (`parse_plate_values_text_with_locale`); `crates/ui-egui/src/egui_shell/intents/executors/plate_map.rs` (`parse_plate_text_matrix`)
- **Evidence:** Tabs at the ends of a line are removed, and empty lines are skipped, although both stand for empty wells.
- **Trigger / Impact:** Reproduced: a full plate with A1 empty gives 95 values, which the plate import does not accept.
- **Suggested Fix:** Remove only line ends.

### CB-1836 — An invalid row or column range in the wizard imports everything
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/commit.rs` (`parse_opt_window`)
- **Evidence:** A range with start after end counts as "no range", and so does text that is not a number. By reading.
- **Trigger / Impact:** Entering rows 20 to 10 imports the whole source without a message.
- **Suggested Fix:** Show an error and block the import.

### CB-1837 — Cmd/Ctrl+Arrow moves one cell instead of to the edge of the data
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs` (arrow keys)
- **Evidence:** `docs/interface-design.md` promises the jump. The grid looks only at Shift. By reading.
- **Trigger / Impact:** The keyboard route to the end of a long table does not work.
- **Suggested Fix:** Pass the key on to the existing jump function.

### CB-1838 — Choosing another variable discards planned level changes
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/grid_view/variables_dialog.rs` (`open_for_column`); `crates/ui-egui/src/egui_shell/manage_vars_modal.rs`
- **Evidence:** New titles are kept per variable until OK; new level names are cleared. By reading.
- **Trigger / Impact:** Renaming "M" to "Male", clicking another variable and pressing OK loses the new name without a message.
- **Suggested Fix:** Keep them per variable as well.

##### Pass 2: hardening

### CB-1839 — Cutting X values clears them even if copying failed
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/data_grid/shortcuts.rs` (X column copy and cut)
- **Evidence:** The result of writing to the clipboard is ignored. Cutting Y values does stop on an error. By reading.
- **Trigger / Impact:** If the clipboard is not available, the values are removed without being copied. Undo restores them.
- **Suggested Fix:** Stop on an error.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: data grid and import dialogs

- Two reviewers read the grid, the import dialogs, the wizard, the plate editor, find and replace, and variable management. Not read: most of the sample gallery (`welcome_hub/gallery`), `column_profile.rs`, and small parts of five other files.
- Reproduced with temporary tests, mostly through the interface test harness: CB-1819 to CB-1821, CB-1824, CB-1827, CB-1828 and CB-1835. The code behind the others was read again before recording.
- Not settled: whether a live link drops the chosen value column, and the cost of the import preview for large files. An attempt to reproduce CB-1826 failed because of an error in the test itself.

#### Section: figure canvas

##### Pass 1: bugs

### CB-1840 — The canvas can keep an old figure after its analysis changes
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/async_raster.rs` (`compute_sheet_content_rev_recursive`, `hash_single_sheet_payload`)
- **Evidence:** A figure is redrawn when its key changes. The key covers the graph and the sheets it refers to. Survival, volcano and diagnostic graphs also look up analyses of the same table, and these are not in the key.
- **Trigger / Impact:** Reproduced: the key of a survival graph stays the same when the survival analysis of its table is deleted. By reading: after a change of settings, the screen shows the old curves or bands, while an export shows the new ones.
- **Suggested Fix:** Add the analyses of the graph's table to the key.

### CB-1841 — Resizing a text box has no effect
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/embedded_objects.rs` (`commit_graph_embedded_move`)
- **Evidence:** Text boxes have resize handles, but only the new position is stored.
- **Trigger / Impact:** Reproduced: after dragging the lower right handle the size is unchanged, and an undo step was added.
- **Suggested Fix:** Store the size as well.

### CB-1842 — A layout panel dragged out of view does not finish its move
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/layout_hud.rs` (panel loop); `crates/ui-egui/src/egui_shell/canvas_view.rs` (edge scrolling)
- **Evidence:** Panels out of view are skipped, also the one being dragged, so the release is not noticed. Scrolling at the edge does not check whether the button is down. By reading.
- **Trigger / Impact:** The move is lost, and the page keeps scrolling until Escape or another drag.
- **Suggested Fix:** Handle the release for skipped panels too, as graphs do.

### CB-1843 — Axis alignment in layouts is wrong for scaled panels
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/layout_hud.rs` (`collect_layout_snap_plot_origins`, `snap_panel_with_tenth_precision`)
- **Evidence:** The position of the axis within a graph is used without the panel's scale. The page is drawn with the scale. The second step also ignores the setting that turns alignment off. By reading.
- **Trigger / Impact:** With panels at half size, the axes end up next to each other instead of in line, and the guide is drawn on neither.
- **Suggested Fix:** Multiply by the panel scale, and respect the setting.

### CB-1844 — Moving the view of one figure also moves all others
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/workspace.rs` (`CanvasPanDelta`); `crates/ui-egui/src/egui_shell/canvas_view.rs` (`resolve_canvas_pan`)
- **Evidence:** Without split view, the shift is stored once for the whole app and added for every sheet. By reading.
- **Trigger / Impact:** After moving graph A by 300 pt, graph B opens shifted and may be mostly out of view.
- **Suggested Fix:** Store it per sheet.

### CB-1845 — Dragging with the middle button over a panel moves the panel
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/layout_hud.rs` (panels and their handles)
- **Evidence:** The panel accepts a drag with any button; the other objects accept only the left one. The middle button is meant for moving the view. By reading.
- **Trigger / Impact:** A user who wants to move the view changes the layout by accident.
- **Suggested Fix:** Accept only the left button.

### CB-1846 — After undoing a change of order, another object is selected
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/app_commands.rs` (`reset_ephemeral_project_state`)
- **Evidence:** The selection is a position in the list, and undo does not adjust it. CB-1565 covers the change of order itself. By reading.
- **Trigger / Impact:** Bring A in front of B, undo, and press Delete: B is removed.
- **Suggested Fix:** Clear or adjust the selection on undo and redo.

### CB-1847 — "Duplicate" works only once for a layout panel
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/task_bar.rs` (`offset_layout_item`)
- **Evidence:** The copy always gets the same name, and the engine refuses names that exist. The original stays selected. By reading.
- **Trigger / Impact:** A second press gives an error instead of a second copy.
- **Suggested Fix:** Use the existing function that finds a free name.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: figure canvas

- One reviewer read the canvas code, floating notes, split view, inline text and fit range inputs. Partly read: `rasterizer.rs`, `a11y_spatial.rs`, `bottom_banner.rs`, `text_fields.rs`, the command palette and the results hooks.
- Reproduced with temporary tests: CB-1841, and the unchanged key of CB-1840. The code behind the others was read again before recording.
- Not settled: repeated work for model equations while an object is selected, colour bar values with a decimal comma, and the click area of rotated images.

#### Section: remaining chart, document and engine files

##### Pass 1: bugs

### CB-1848 — Error bars from entered limits are captioned "95% CI"
- **Severity:** `P2`
- **Location:** `crates/chart-core/src/scales/dispersion.rs` (`error_bar_metric_label`); `crates/doc/src/cell.rs` (`supports_error_bar_metric`)
- **Evidence:** For tables with a mean and entered limits, the bars always show those limits. The caption names the metric of the graph, which is 95% CI for a new graph.
- **Trigger / Impact:** Reproduced: a new graph of a Mean / Low / High table says "Error bars: 95% CI". If the limits are a range or an SD, the figure makes a false claim.
- **Suggested Fix:** Write "entered limits" for these tables.

### CB-1849 — Two more error bar captions name the wrong quantity
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/dispersion.rs` (`error_bar_metric_label` and its callers)
- **Evidence:** Bars from a %CV column are drawn as the SD but captioned "%CV". Bars around a geometric mean are captioned "SD" or "SEM" without "geometric". By reading.
- **Trigger / Impact:** Mean 50, %CV 10: the bar runs from 45 to 55, and a reader takes the 5 units for 5% points of CV.
- **Suggested Fix:** Use "SD" for the first, and name the geometric SD or SEM.

### CB-1850 — Changing level names or info constants does not report analyses that fail as a result
- **Severity:** `P2`
- **Location:** `crates/engine/src/cmd/table/multivariate.rs` (`exec_recode_levels`); `crates/engine/src/cmd/info.rs`
- **Evidence:** These commands build their own reply and leave out the list of failed analyses, which other table commands include.
- **Trigger / Impact:** Reproduced: merging the two levels of a factor made a dependent regression fail, while the reply had no warning and no failed list. Scripts and MCP clients see success. By reading: the same for info constants.
- **Suggested Fix:** Use the shared reply function.

### CB-1851 — A bubble plot leaves out points that a log axis cannot show, without a warning
- **Severity:** `P2`
- **Location:** `crates/chart/src/multivariate_layout/multivariate.rs` (point loop of the bubble plot)
- **Evidence:** Points that cannot be placed are skipped. Other graphs count them and add a warning.
- **Trigger / Impact:** Reproduced: with Y values 0, 1, 10 and 100 on a log axis, only two of the four points were drawn, and there was no warning. The point at 1 fell just outside the automatic range.
- **Suggested Fix:** Use the shared counter and warning, and choose the range from the points that can be shown.

### CB-1852 — The colour bar of a correlation heat map always says "r"
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/diagnostics/param_corr_heatmap.rs`
- **Evidence:** The title is fixed.
- **Trigger / Impact:** Reproduced: a heat map of Kendall's tau-b is labelled "r". Readers take the values for Pearson coefficients.
- **Suggested Fix:** Use r, ρ or τ-b, depending on the method.

##### Pass 2: hardening

### CB-1853 — A damaged project with an unknown file extension is tried as other formats
- **Severity:** `P3`
- **Location:** `crates/engine/src/services/formats.rs` (`sniff_project_bytes`)
- **Evidence:** If reading as a project fails, the error is dropped and the file is tried as a spreadsheet and then as a `.prism` file. By reading.
- **Trigger / Impact:** For a damaged `study.curvebook.bak`, the message is about another format.
- **Suggested Fix:** Return the project error if the file has a project manifest.

### CB-1854 — `open_file` refuses more than 256 replicates, although 512 are allowed
- **Severity:** `P3`
- **Location:** `crates/mcp/src/formats/open.rs` (`parse_subcolumn_mode`)
- **Evidence:** The limit is written as 256; the document limit is 512. By reading.
- **Trigger / Impact:** A table with 384 replicates per row cannot be opened this way.
- **Suggested Fix:** Use the document limit.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: remaining chart, document and engine files

- One reviewer read the files that earlier sections had left: layouts and aligned grids, several diagnostic plots, captions, the project and error types, format detection, unpacked projects, the ZIP index, mipmaps, MCP prompts and the multivariate modules.
- Reproduced with temporary engine tests: CB-1848, CB-1850, CB-1851 and CB-1852. The code behind the others was read again before recording.
- Rejected: that the plot of a principal component regression includes the outcome. In a test it showed the three predictors only, with the same percentages as the result tables (64.7% and 31.2%).
- Not settled: whether the command line warns about text in numeric CSV columns, as MCP does.
- Not read: `stats-multivariate/src/manova` in this round.

#### Section: methods report, tools, palette and translations

##### Pass 1: bugs

### CB-1855 — After Kruskal–Wallis or Friedman, unadjusted P values are labelled as adjusted
- **Severity:** `P1`
- **Location:** `crates/stats-anova/src/posthoc/families.rs` (`executed_one_way_multiplicity_method`); `crates/stats-core/src/multiplicity_tab.rs`
- **Evidence:** For the table labels, nearly every chosen method is renamed to "Dunn", which stands for the Bonferroni correction. Fisher's LSD runs without a correction.
- **Trigger / Impact:** Reproduced with LSD after Kruskal–Wallis on three groups: *P* = 0.0073 appears under "Adjusted P", and the footnote says that the familywise error rate is controlled. With Bonferroni it would be 0.0219. By reading: Holm, Šídák and similar run as chosen, but the footnote names only Dunn. The methods report is correct and contradicts the table.
- **Suggested Fix:** Return the correction that ran.

### CB-1856 — The methods report calls all P values exact
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/lib.rs` (`build_analysis_lead_runs`); `crates/methods-report/src/describe_groups/two_group.rs`; `crates/methods-report/src/describe_models.rs`
- **Evidence:** The first sentence always says "exact P values". For Mann–Whitney, Wilcoxon and similar tests, the result stores whether *P* was exact or approximate, but the text does not use it.
- **Trigger / Impact:** Reproduced: the sentence appears for Welch's ANOVA, and the Mann–Whitney text does not say how *P* was obtained. For large samples or ties the statement is wrong, and this text is meant for papers.
- **Suggested Fix:** Write "P values", and add the method that was used.

### CB-1857 — A curve drawn without fitting is described as a fit
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe_regression.rs` (`describe_nonlinear_regression`)
- **Evidence:** The option to only draw the curve is not used anywhere in the methods report. By reading.
- **Trigger / Impact:** The text says that data were fitted, that parameters were estimated, and that confidence intervals were computed. None of this happened.
- **Suggested Fix:** Describe the equation and the values used, and say that nothing was estimated.

### CB-1858 — The methods report claims familywise control for Fisher's LSD
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe_groups/correlation.rs` (`describe_multiplicity_runs`); `crates/methods-report/src/lib.rs` (familywise text)
- **Evidence:** The same sentence is used for every method except "none".
- **Trigger / Impact:** Reproduced for Welch's ANOVA, where the table does say "Unadjusted P". With 10 comparisons at 5% each, a paper would claim an overall error rate of 5%.
- **Suggested Fix:** For LSD, write that each comparison was tested without correction.

### CB-1859 — The methods report claims an equal-variance check that may not have run
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/describe_groups/anova.rs` (`describe_one_way_anova`)
- **Evidence:** The text of ordinary ANOVA always says "checked via Brown-Forsythe test". By reading.
- **Trigger / Impact:** With Mean / SD / N data the test cannot run, and the result sheet says so.
- **Suggested Fix:** Mention the test only if it has a result.

### CB-1860 — The methods report gives wrong reasons for tests on contingency tables
- **Severity:** `P3`
- **Location:** `crates/methods-report/src/describe_models.rs` (`describe_contingency`)
- **Evidence:** If Fisher's exact test falls back, the reason given is always "N > 1,000,000". For tables larger than 2×2 the limits are 50,000 observations or 4,096 cells. Yates' correction is mentioned for all sizes, although it is used for 2×2 only. By reading.
- **Trigger / Impact:** A 2×3 table with 60,000 observations is described as having more than a million.
- **Suggested Fix:** Take the reason from the result, and mention Yates only for 2×2 tables.

### CB-1861 — The example figure contradicts itself
- **Severity:** `P3`
- **Location:** `crates/engine/src/examples.rs` (`seed_publication_figure_layout`, `seed_dose_response_4pl`)
- **Evidence:** At 100 nM, compound A has a mean of 9.4% in panel A and 19.5% in panel B. By reading.
- **Trigger / Impact:** Users who open the example see two panels that disagree.
- **Suggested Fix:** Use the same values.

### CB-1862 — Simplified Chinese for Hong Kong and Macau selects Traditional Chinese
- **Severity:** `P3`
- **Location:** `crates/i18n/src/lib.rs` (`normalize_locale`)
- **Evidence:** The region is checked before the script. By reading.
- **Trigger / Impact:** `zh-Hans-HK` gives `zh-TW`.
- **Suggested Fix:** Check for `hans` first.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: methods report, tools, palette and translations

- Two reviewers read the methods report, `tools`, `palette`, `i18n`, the bundled examples, the private and confined file functions, sheet IDs, the rest of the schema file, and the engine's error types. The translation table was checked by script for placeholders, numbers and columns, not for wording.
- Reproduced with temporary engine tests: CB-1855, CB-1856 and CB-1858. The code behind the others was read again before recording.
- Rejected: a wrong alpha in the methods report (the two settings are kept equal), and joined words after pasting into a title (that code is not used for pasting).

_Remediation: every finding in this wave (`CB-1661`–`CB-1862`: 202 findings — 9 `P1`, 86 `P2`, 107 `P3`; combined with `CB-1502`–`CB-1660` completing all 361/361 findings `CB-1502`–`CB-1862`: 21 `P1`, 150 `P2`, 190 `P3`) is fixed and verified on branch `audit/post-66bcaf8d-wave`. Note on `CB-1773`: `TimeOnly` header serials are formatted via exact clock arithmetic and date/date-time header cells now emit an explicit `ImportWarning`, while full `YYYY-MM-DD` Excel calendar-serial conversion is deferred under `AGENTS.md` §1 (no `chrono`, no hand-rolled calendar/leap-year math, and no date crate in `Cargo.lock`)._

#### Section: app dialogs, welcome screen, results and info views

##### Pass 1: bugs

### CB-1863 — "Print / Save as PDF" neither prints nor saves
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/print.rs` (`modal.ok`); `crates/ui-egui/src/egui_shell/dialog_actions.rs` (`ActiveDialog::Print`); `crates/ui-egui/src/app_methods.rs` (`execute_print_dialog_spool`)
- **Evidence:** The option to send the job to the printer is off each time the dialog opens. The button then builds the PDF, throws it away and closes the dialog. The status text is shown only in the dialog that has just closed. By reading.
- **Trigger / Impact:** Open Print and click the main button: there is no print job, no file and no message. "System Print Dialog" works.
- **Suggested Fix:** Open the system print dialog or a Save dialog, and close only after that succeeds.

### CB-1864 — Creating a project from a template replaces unsaved work without asking
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors.rs` (`apply_single_ui_intent`); `crates/ui-egui/src/egui_shell/welcome_hub/hero_recent.rs`; `crates/ui-egui/src/control_io/host_routing/classify.rs` (`command_replaces_project`)
- **Evidence:** The question about unsaved changes is asked for new and opened projects, not for `project.instantiateTemplate`. A function that lists all such commands exists, but only the command palette uses it. By reading.
- **Trigger / Impact:** Choose a starter template while a project has unsaved edits: the project is replaced at once. Undo restores it, unless the new project has been saved over or closed by then.
- **Suggested Fix:** Use the shared list everywhere.

### CB-1865 — Exporting several figures as images stretches those with another shape
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/export_figure.rs` (`build_export_figure_commands`)
- **Evidence:** All selected sheets get the pixel width and height of the sheet that opened the dialog, and the two directions are scaled separately. By reading.
- **Trigger / Impact:** A 4×4 inch graph exported together with a 6×4 inch graph at 300 dpi becomes 1800×1200 pixels instead of 1200×1200. Circles become ellipses.
- **Suggested Fix:** Compute the size for each sheet.

### CB-1866 — High resolution distorts an exported image although the aspect ratio is locked
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/layout_export.rs` (`set_width_preserving_aspect`, `set_height_preserving_aspect`)
- **Evidence:** Width and height are limited to 9,600 pixels separately. By reading.
- **Trigger / Impact:** A 6×4 inch figure at 2,400 dpi should be 14,400×9,600 pixels and becomes 9,600×9,600.
- **Suggested Fix:** Reduce both sides by the same factor, and say that the size was limited.

### CB-1867 — An edited info constant is dropped when another sheet or row is opened
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/info_view.rs` (`sync_notes_draft_with_sheet`, `begin_constant_edit`)
- **Evidence:** Changing the sheet stores open notes but clears an open constant. Editing another row overwrites it. By reading. Same kind of fault as CB-1831.
- **Trigger / Impact:** Change a dilution factor from 10 to 20 and click the results: it is still 10, and linked analyses keep using 10, without a message.
- **Suggested Fix:** Store a valid value when the user leaves the field.

### CB-1868 — Copied results have fewer digits than the table on screen
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/results_hooks.rs` (`format_compact_f64`); `crates/ui-egui/src/egui_shell/results_view/formatting.rs`
- **Evidence:** The screen chooses the digits from the standard error. Copying uses four decimals, or three after the point in scientific notation. The documentation in `crates/doc/src/result/rounding.rs` promises full precision. By reading.
- **Trigger / Impact:** 1523456.1 is shown as 1523456 but copied as `1.523e6`, which a spreadsheet reads as 1523000.
- **Suggested Fix:** Copy full precision, as documented.

### CB-1869 — Saving Preferences can bring back an old interface scale
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/modals.rs` (`ClosePreferences`); `crates/ui-egui/src/egui_shell/app_modals/mod.rs` (`open_preferences`)
- **Evidence:** Saving applies the last scale chosen in the dialog. That value is not cleared after saving or when the dialog is opened again. By reading.
- **Trigger / Impact:** Set 150% and save, reset the zoom by shortcut, then change only the theme: the interface returns to 150%.
- **Suggested Fix:** Clear the value when the dialog opens.

### CB-1870 — Copy can take an old results cell that is no longer highlighted
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/workspace.rs` (`SelectResultTab`); `crates/ui-state/src/dialogs_canvas/results_hooks.rs` (`select_tab`)
- **Evidence:** The selection is stored twice. Changing the tab clears only one of them, because the executor sets the tab number directly. By reading.
- **Trigger / Impact:** Click a cell, visit another tab, come back and copy: one cell is copied instead of the table.
- **Suggested Fix:** Use `select_tab`.

### CB-1871 — Dismissing one message hides all later ones on that sheet
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/workspace.rs` (`DismissDiagnosticBanner`); `crates/ui-egui/src/egui_shell/results_view.rs`; `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs`
- **Evidence:** Only the sheet is stored, not the message. Nothing removes the entry later in the session. By reading. Found by two reviewers.
- **Trigger / Impact:** Dismiss a mild notice, then edit the data so that the fit becomes unreliable or points are cut off: the new warning does not appear.
- **Suggested Fix:** Store the message with the sheet.

### CB-1872 — Actions on several gallery cards include sheets hidden by the search
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/portfolio_gallery/mod.rs` (`selected_ordered`)
- **Evidence:** Selected sheets that a search or filter hides are added to the list. By reading.
- **Trigger / Impact:** Select five graphs, search so that two are shown, and delete: all five go. If nothing depends on them, no list is shown. Undo restores them.
- **Suggested Fix:** Say how many hidden sheets are included, and ask first.

### CB-1873 — Reordering sheets keeps only the last section
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/app_modals/shell_actions.rs` (`render_reorder_body`)
- **Evidence:** Choosing another section replaces the list. By reading. Same pattern as CB-1838.
- **Trigger / Impact:** Reorder tables, switch to graphs, reorder those and confirm: only the graphs change.
- **Suggested Fix:** Keep one list per section.

### CB-1874 — The option "Dates" for a survival table only changes a title
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/welcome_hub/gallery/builders.rs` (`build_empty_create_params`)
- **Evidence:** The choice sets the column title to "Date". Survival analysis accepts elapsed numbers only. By reading.
- **Trigger / Impact:** Users who want to enter start and end dates get a table that cannot use them.
- **Suggested Fix:** Remove the option until dates are supported.

### CB-1875 — Exporting several sheets asks for each file with the same name
- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/runtime.rs` (`dispatch_native_export_spec_dialog`)
- **Evidence:** The suggested name is fixed for the format. By reading.
- **Trigger / Impact:** Six graphs give six dialogs, all suggesting the same name and none naming the graph.
- **Suggested Fix:** Suggest the sheet title, or ask once for a folder.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: app dialogs, welcome screen, results and info views

- One reviewer read the dialogs for export, printing, preferences, checkpoints, links and imports, and the results, info, welcome and gallery views. I checked every recorded claim in the code. No interface tests were run for this section.
- Merged: a click into the export width that changes the size has the cause of CB-1814.
- Checked and sound: the unsaved-changes and write-conflict dialogs, Cancel in Preferences, restoring checkpoints, office and multi-page PDF export, and labels for failed or outdated results.
- Not read: the preview part of the welcome gallery, and parts of the shortcut, recent-files, help and citation views.

#### Section: interface commands and desktop routing

##### Pass 1: bugs

### CB-1876 — Excluding cells from the native menu also excludes cells that were not selected
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/control_io/host_routing/command_routes.rs` (`build_table_context_params`, `table.excludeCells`)
- **Evidence:** The menu uses the rectangle between the first and the last selected cell. Cells picked separately are ignored. The keyboard shortcut uses the right cells. Found by two reviewers.
- **Trigger / Impact:** Reproduced: with rows 1 and 3 selected, the command covers rows 1 to 3. On macOS, row 2 is then left out of every linked analysis without a message.
- **Suggested Fix:** Build the command with the function that the shortcut uses.

### CB-1877 — Paste in the desktop app can write to cells that are not selected
- **Severity:** `P1`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs` (`GridPasteFromClipboard`); `apps/curvebook/src/desktop_host/runtime_clipboard.rs` (`handle_clipboard_paste_with_transpose`)
- **Evidence:** The grid sends the target cell, but the desktop app drops it and uses the last active cell, without checking which sheet it belongs to. A fix for CB-1819 would not reach this path.
- **Trigger / Impact:** Reproduced: with row 8 of column 3 selected on sheet A, a paste on sheet B without a selection wrote to row 8 of column 3 there. By reading: a paste from the context menu goes to the active cell instead of the clicked one, and with an X cell active it goes to the first Y cell. Existing data is overwritten; undo restores it.
- **Suggested Fix:** Pass the target on, and check the sheet.

### CB-1878 — Clusters are assigned to the wrong rows when row titles repeat
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs` (`map_cluster_row_label_to_mv_row`); `crates/stats-multivariate/src/multivariate/sheet/extract.rs`
- **Evidence:** Rows with missing values are left out of the analysis, and the original row number is not kept. Rows are found again by title. By reading.
- **Trigger / Impact:** With titles ctrl, ctrl, ctrl and a missing value in row 2, the cluster of row 3 is written to row 2. Later analyses by cluster use wrong groups.
- **Suggested Fix:** Keep the row number.

### CB-1879 — "Exclude Cells" in the toolbar and in the window menu does nothing
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs` (`push_menu_command_intent`); `crates/ui-egui/src/egui_shell/command_palette/routing.rs` (`resolve_engine_route_with_policy`)
- **Evidence:** The command needs a sheet, but none is supplied, so no command is made. The caller ignores this. Found by two reviewers.
- **Trigger / Impact:** Reproduced: no command is sent. This affects the toolbar everywhere and the menu on Windows and Linux. Users may believe that an outlier is excluded.
- **Suggested Fix:** Supply the selection, and show a message if a menu command cannot run.

### CB-1880 — Copy Graph Style, Paste Graph Style and Copy Troubleshooting Info do nothing in the window menu
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/top_chrome/menu_parity.rs` (`push_menu_command_intent`)
- **Evidence:** Interface commands are recognised by the start of their name. These three do not match and are looked up in the wrong list.
- **Trigger / Impact:** Reproduced: none of the three sends a command. This affects Windows and Linux.
- **Suggested Fix:** Look in the list of interface commands.

### CB-1881 — A value entered during a background analysis is lost
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/gui_window/intent_dispatch.rs` (`partition_pending_intents`)
- **Evidence:** Changes are refused while a background analysis runs, but the cell editor has already closed. By reading.
- **Trigger / Impact:** The cell shows its old value. The notice says to wait, not that the entry was dropped.
- **Suggested Fix:** Keep the editor open, or do not let it open.

### CB-1882 — Cut clears cells even if copying failed
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime_clipboard.rs` (`cut_selection`, `format_os_clipboard_write`)
- **Evidence:** A failure of the system clipboard changes only the name of the result; it still counts as done. Separate blocks are cleared one by one, each as its own undo step. By reading.
- **Trigger / Impact:** If the clipboard is unavailable, the cells are emptied and nothing can be pasted into another program. After cutting three blocks, one undo restores one.
- **Suggested Fix:** Clear only after a successful copy, and as one step.

### CB-1883 — "Larger text" can make a text box smaller
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/control_io/ui_commands/text_and_analyze.rs` (`GraphTextBox`)
- **Evidence:** The step is added to a fixed 8.5 pt if the box has no size of its own, although the figure may use another size. By reading.
- **Trigger / Impact:** With 12 pt annotations, "Larger" gives about 10.5 pt.
- **Suggested Fix:** Start from the size that is drawn.

### CB-1884 — Pasting on a figure can insert an old result table
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/intents/executors/clipboard.rs` (`execute_canvas_paste`)
- **Evidence:** The last copied result table is remembered and never cleared. By reading.
- **Trigger / Impact:** Copy a result table, then text in another program, then paste on a graph: the old table is inserted.
- **Suggested Fix:** Use it only while the clipboard still holds that table.

### CB-1885 — "Append Cluster Column" can overwrite a column of the user
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/control_io/ui_commands/table_and_graph.rs` (`dispatch_ui_append_cluster_column`)
- **Evidence:** An existing column titled "Cluster" is reused, whoever made it. By reading.
- **Trigger / Impact:** A user's own "Cluster" variable is replaced without a message. Undo restores it.
- **Suggested Fix:** Reuse only a column made by this command.

##### Pass 2: hardening

### CB-1886 — Batches sent to the interface skip steps around saving and opening
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/control_io/dispatch.rs` (`try_execute_pure_engine_atomic_batch`)
- **Evidence:** The fast path does not store open notes first and does not reset drafts afterwards. It accepts saving and opening projects. By reading.
- **Trigger / Impact:** A batch that only saves reports success, but the file lacks notes that are still being typed.
- **Suggested Fix:** Leave project commands out of the fast path.

### CB-1887 — Print and find commands ignore parameters
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/control_io/ui_commands/sheet_dialogs.rs` (`dispatch_ui_print_open`, `dispatch_ui_sheet_find`)
- **Evidence:** `bleed_pt` is used only together with `crop_marks`, and `sheet_id` is not read by the find command. By reading.
- **Trigger / Impact:** The commands report success but do something else.
- **Suggested Fix:** Use the parameters, or return an error.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: interface commands and desktop routing

- One reviewer read the command handlers, the routing from menus and shortcuts, the control server, preferences and the clipboard code, and followed them into the desktop app.
- Reproduced with temporary tests in `ui-egui` and in the desktop app: CB-1876, CB-1877, CB-1879 and CB-1880. The code behind the others was read again before recording.
- Shared cause: at least four places build the same command from the selection.
- Checked and sound: background results are discarded if the project changed meanwhile; the control server is local only and limits clients before sign-in; an atomic group restores everything if one step fails.
- Not read: the frame inspection snapshots and the parity checks of the test driver.

#### Section: menus, navigator, search and status bar

##### Pass 1: bugs

### CB-1888 — Zoom buttons in the status bar start from the wrong zoom
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/status_footer/mod.rs` (`render_footer_trailing_controls`)
- **Evidence:** The buttons use the manual zoom, which is 100% while the figure is fitted to the window. The zoom commands use the zoom on screen. By reading.
- **Trigger / Impact:** A figure fitted at 45% jumps to 80% when the user zooms out.
- **Suggested Fix:** Send the zoom commands.

### CB-1889 — Arrow keys go to the navigator if the pointer rests over it
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/leading_dock/state.rs` (`handle_navigator_keyboard`); `crates/ui-egui/src/egui_shell/leading_dock.rs` (`can_rename`)
- **Evidence:** The navigator takes the keys if it has focus or if the pointer is over it. It is drawn before the table and so comes first. By reading.
- **Trigger / Impact:** Click a cell and leave the pointer over the navigator: Down changes the sheet instead of the cell, and F2 renames the sheet instead of editing the cell.
- **Suggested Fix:** Use focus only.

### CB-1890 — Dragging a sheet in the navigator puts it in the wrong place
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/leading_dock/drag_drop.rs`; `crates/ui-nav/src/workspace_nav/mod.rs` (`build_folders`); `crates/engine/src/cmd/sheet/order_extract.rs` (`move_item_to_index`)
- **Evidence:** The position of the target is sent, but the engine removes the sheet first and then inserts it. During a search, positions are counted in the filtered list.
- **Trigger / Impact:** With A, B, C, D, dragging A to the line above D sends position 3. Reproduced in the engine: this gives B, C, D, A instead of B, C, A, D. By reading: with a search active, sheets can land far from the target.
- **Suggested Fix:** Look up the target sheet in the full list, and correct for moves downwards.

### CB-1891 — "Fit range" ignores the right Y axis
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs` (`GraphClipping`)
- **Evidence:** The button appears for manual limits on the right axis too, but resets only the X and left Y axes. By reading.
- **Trigger / Impact:** Points on the right axis stay cut off after the click.
- **Suggested Fix:** Reset the right axis as well, if there is one.

### CB-1892 — Statistics in the status bar lose digits for small values
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/status_footer/quick_stats.rs` (`format_compact_stat`)
- **Evidence:** Values from 0.001 upwards are shown with three decimals. By reading.
- **Trigger / Impact:** A mean of 0.00125 is shown as 0.001.
- **Suggested Fix:** Use significant digits.

##### Pass 2: hardening

### CB-1893 — Custom shortcuts do not supply the current sheet
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/menus/shortcuts.rs` (`handle_key_combo_for_context`); `crates/ui-egui/src/egui_shell/inspect_bridge/shell_frame.rs`
- **Evidence:** The current sheet is added only if the parameters are null, but the function always returns an object. By reading.
- **Trigger / Impact:** A shortcut for a command such as `graph.create` fails, although it works from the command palette.
- **Suggested Fix:** Use the route of the command palette.

##### Pass 3: performance

### CB-1894 — The command palette builds unused parameter descriptions on every key press
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/dialogs_canvas/command_palette.rs` (`collect_matches`)
- **Evidence:** For each match, the parameter schema is built and turned into text. The field is not shown in the palette. By reading, not measured.
- **Trigger / Impact:** Extra work on every key press.
- **Suggested Fix:** Build the text only when it is needed.

##### Pass 4: simplification

No finding recorded.

#### Coverage: menus, navigator, search and status bar

- One reviewer read the menu tables, shortcuts, toolbar, status bar, navigator, command palette, search and shared input fields. I checked every recorded claim in the code.
- The reviewer's reports on Exclude Cells, the graph style commands and dismissed messages are recorded above as CB-1876, CB-1879, CB-1880 and CB-1871.
- Checked and sound: the statistics themselves, default shortcuts without conflicts, deleting and renaming in the navigator, and number fields in all languages.
- Not read: the synonym list, fonts, icons and the performance display.

#### Section: statistics and power dialogs

##### Pass 1: bugs

### CB-1895 — The control group for Dunnett's test is chosen from the wrong list
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/stat_params_tabs.rs` ("Dunnett Control Group Column"); `crates/stats-anova/src/ancova.rs`
- **Evidence:** For ANCOVA, the dialog lists the columns of the table. The analysis reads the number as a group level, in order of appearance. By reading; an engine test in `ancova_multivariate_workflows.rs` confirms the second part.
- **Trigger / Impact:** With columns Score, Group and Age and groups Vehicle, Low and High, choosing "Group" compares everything with Low. There is no error, and the user cannot choose the control by name. Factorial ANOVA on a multiple-variables table uses the same list.
- **Suggested Fix:** List the group levels.

### CB-1896 — Predictor boxes do not change a saved model formula
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/model_formula.rs` (`build_live_symbolic_formula`); `crates/stats-regression/src/regression/design.rs`; `crates/stats-survival/src/survival/sheet/cox_sheet.rs`
- **Evidence:** The analysis uses the saved formula if there is one. The boxes change only the list of predictors, and the preview is built from that list. By reading.
- **Trigger / Impact:** For a model made by script or MCP as x1 + x2 + x1:x2, ticking x3 shows x3 in the preview, but the fit leaves it out. Unticking x2 makes the analysis fail.
- **Suggested Fix:** Show the formula, and update or clear it when predictors change.

### CB-1897 — The "Familywise Alpha" setting has no effect
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal/multiple_comparisons.rs`; `crates/engine/src/cmd/analysis/spec_build.rs` (`has_explicit_alpha_param`, `sync_multiplicity_and_confidence`)
- **Evidence:** The dialog sends the value inside the analysis kind, where the engine does not look for it. The engine then uses 1 − confidence.
- **Trigger / Impact:** Reproduced: 0.01 sent this way was stored as 0.05, without a message. Stars and decisions use 0.05.
- **Suggested Fix:** Let the setting change the confidence level, or make it read-only.

### CB-1898 — Switching "Gaussian" off and on drops the control group
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/mutations.rs` (`set_assume_gaussian`)
- **Evidence:** The control is restored for Dunnett's method only.
- **Trigger / Impact:** Reproduced: Welch's ANOVA with Holm against a control comes back as Holm without a control. With four groups this means six comparisons instead of three, and a stricter correction.
- **Suggested Fix:** Store the control with the method.

### CB-1899 — Power planning for correlation and chi-square fails with pilot data
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/power_wizard.rs` (`set_family`, `build_effect_spec`)
- **Evidence:** The choice is offered for all tests, but these two accept a standardized effect only.
- **Trigger / Impact:** Reproduced for correlation: after entering pilot means for a t test, switching to correlation gives an error. The visible controls do not help.
- **Suggested Fix:** Hide the choice for these tests.

### CB-1900 — Changing the test keeps the old effect size, which then means something else
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/power_wizard.rs` (`default_effect_for_family`)
- **Evidence:** The default of the new test is used only if the current value is zero or invalid.
- **Trigger / Impact:** Reproduced: a d of 0.8 becomes a correlation of 0.8. The plan asks for 10 subjects instead of 85 for the default of 0.3.
- **Suggested Fix:** Reset the effect when its measure changes.

### CB-1901 — Editing a saved survival power analysis adds an event probability
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/power_wizard.rs` (`sync_from_doc_spec`, `to_request`)
- **Evidence:** If the saved analysis has no probability, the dialog keeps its own value, 0.60 at first, and always sends it. By reading; the value sent was confirmed.
- **Trigger / Impact:** The number of subjects rises although nothing was changed.
- **Suggested Fix:** Keep "not set" as such.

### CB-1902 — One-sided designs for a decrease cannot be planned
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/power_studio/stages.rs`; `crates/ui-egui/src/egui_shell/power_studio/inputs.rs`
- **Evidence:** The dialog offers "Less", but effects cannot be set below 0.05.
- **Trigger / Impact:** Reproduced: a t test with "Less" and an effect of 0.8 gives an error. Users must choose "Greater", and the report then states the wrong direction.
- **Suggested Fix:** Allow negative effects, or take the sign from the direction.

### CB-1903 — Ctrl+Shift+Tab goes to the next tab
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal/mod.rs` (`handle_modal_keyboard`); `crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs`; `crates/ui-egui/src/egui_shell/fit_modal/mod.rs`
- **Evidence:** Ctrl+Tab is tested first and also matches with Shift held. By reading.
- **Trigger / Impact:** The shortcut for the previous tab goes the wrong way in three dialogs.
- **Suggested Fix:** Test the combination with Shift first.

### CB-1904 — The comparison method depends on the path through the dialog
- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/mutations.rs` (`set_one_way_method`)
- **Evidence:** Going from Welch to ordinary ANOVA resets Games–Howell to Tukey. Going through Kruskal–Wallis restores Games–Howell. By reading.
- **Trigger / Impact:** The same final choices give different tests.
- **Suggested Fix:** Check the method after restoring it.

### CB-1905 — Spaces are removed while typing the reason for an equivalence margin
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/two_group.rs` (`render_tost_equivalence_fields`)
- **Evidence:** The text is trimmed after every key press. By reading. Same fault as CB-1522.
- **Trigger / Impact:** "10 percent margin" becomes "10percentmargin".
- **Suggested Fix:** Trim when the dialog is confirmed.

### CB-1906 — The Diagnostics tab promises residual plots for every analysis
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/stat_params_tabs.rs` (`render_stat_diagnostics_tab`)
- **Evidence:** All analyses without their own text get the same sentence. By reading.
- **Trigger / Impact:** It appears for contingency tables, clustering and others that have no residuals.
- **Suggested Fix:** Write the text per analysis, or hide the tab.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

### CB-1907 — Unused code for saved defaults, and a second handler for arrow keys
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stat_anova_modal/mod.rs`; `crates/ui-egui/src/egui_shell/fit_modal/mod.rs`; `crates/ui-egui/src/egui_shell/fit_modal/helpers.rs`
- **Evidence:** `saved_default_spec` is read but never set in either dialog. The ANOVA dialog also handles arrow keys that the shared tab bar already handles, using data that normal frames do not record (pitfall #33). By reading.
- **Trigger / Impact:** No visible effect, but the code suggests that defaults are remembered.
- **Suggested Fix:** Remove both.

#### Coverage: statistics and power dialogs

- One reviewer read the dialogs for ANOVA, two groups, contingency tables, survival, regression, multivariate methods and power, and the state behind them.
- Reproduced with temporary tests: CB-1897, CB-1898, CB-1899, CB-1900 and CB-1902. The code behind the others was read again before recording.
- Checked and sound: two-group options and labels, equivalence bounds, bootstrap settings, column roles, pair selection, and the retrospective design view.
- Not settled: whether mixed models keep Tukey when repeated measures change, whether the 2×2 checks count blank rows, and how reversed limits are handled in ranges.

#### Section: fit, transform and graph dialogs

##### Pass 1: bugs

### CB-1908 — Editing one limit of the fit range can leave out the highest dose
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/range_weight.rs` (`render_fit_range_tab`); `crates/ui-egui/src/egui_shell/fit_modal/helpers.rs` (`format_fit_number`)
- **Evidence:** When one limit is edited, both are read again from the text on screen, which has six decimals. The fit compares exactly.
- **Trigger / Impact:** A highest dose of log10(3e-5) = −4.52287875 becomes −4.522879 as soon as the lower limit is edited. The dose then lies above the limit, and all its replicates are left out without a message. The rounding was confirmed in a test; the rest is by reading.
- **Suggested Fix:** Read only the edited field.

### CB-1909 — Setting a start value silently stops a parameter from being shared
- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/helpers.rs` (`update_param_rule`); `crates/fit/src/solver/layout.rs`
- **Evidence:** Some models share parameters between curves by default. The dialog does not show this. When the user sets a start value or a bound, it adds a rule with separate values per curve, which replaces the default. By reading.
- **Trigger / Impact:** In a Schild analysis, a start value for pA2 makes the fit estimate one pA2 per curve instead of one in total. The dialog says "No constraint" before and after.
- **Suggested Fix:** Start from the model's default, and show it.

### CB-1910 — Changing the equation leaves a comparison that refers to the old one
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/model_data.rs`; `crates/fit/src/solver/comparison.rs` (`resolve_canonical_param_name`)
- **Evidence:** Rules and constraints are cleared, but not the comparison question. The parameter it names no longer exists, and this error stops the whole fit. By reading.
- **Trigger / Impact:** Ask whether LogEC50 differs, then choose a model without it: the fit fails, and the dialog does not show the old name.
- **Suggested Fix:** Remove names that the new model does not have.

### CB-1911 — Renaming a parameter in a custom equation makes the fit fail
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/model_data.rs` (custom equation text)
- **Evidence:** Rules for names that no longer occur are kept and not shown.
- **Trigger / Impact:** Give Kd a start value and rename it to K. Reproduced in the engine: a rule for an unknown name is refused. The only way out clears all rules.
- **Suggested Fix:** Remove rules for missing names.

### CB-1912 — The dialog says that outliers are kept while they are removed
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/range_weight.rs` (`render_fit_outlier_controls`); `crates/doc/src/analysis/regression.rs` (`effective_outlier_handling`)
- **Evidence:** With the ROUT method, "None" is treated as "remove", but the dialog still shows "None". A click on the selected method also resets Q to 1%. By reading.
- **Trigger / Impact:** Users who see "None" get estimates without some of their points.
- **Suggested Fix:** Show what will happen, and keep Q.

### CB-1913 — Clicking the current equation clears all constraints
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/model_data.rs`
- **Evidence:** The click is handled without checking whether the equation changed. By reading.
- **Trigger / Impact:** Fix Bottom at 0, go back and click the highlighted equation: the constraint is gone.
- **Suggested Fix:** Do nothing if the equation is the same.

### CB-1914 — Looking at the "Pharmacology & Kinetics" tab changes the X transform
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` (`render_transform_values_body`)
- **Evidence:** Opening the tab sets X to −log10 of a molar concentration. Going back does not undo this. By reading.
- **Trigger / Impact:** With log10(X) chosen, a look at the tab turns X = 10 into 5 instead of 1.
- **Suggested Fix:** Do not change settings when a tab is opened.

### CB-1915 — A kinetics preset is combined with an old "Y × K" step
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` (`apply_math_pharmacology_patch`); `crates/ui-egui/src/egui_shell/transform_modals/mod.rs` (`commit_edit_transform_draft_if_needed`)
- **Evidence:** The preset clears the step in the draft, but the dialog adds it again when it is confirmed. By reading.
- **Trigger / Impact:** Change a saved "Y × 2" to Lineweaver–Burk: Y becomes 2/v, and Vmax reads as half.
- **Suggested Fix:** Clear the chosen step with the preset.

### CB-1916 — Confirming a saved column or 2×2 simulation turns it into an XY curve
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/simulate.rs` (`validate_and_build_simulate_spec`)
- **Evidence:** The dialog always sends no mode, which means an XY curve. By reading.
- **Trigger / Impact:** Open such a simulation, made by script, and press OK without changes: its settings are lost, and later analyses get another table.
- **Suggested Fix:** Keep the mode.

### CB-1917 — Change Graph Type changes settings that the user did not touch
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_type.rs` (`open_for_graph`, `active_graph_type_option_id`)
- **Evidence:** The dialog shows SD if there are no error bars, donut for every parts-of-whole graph, and bars for every histogram. It sends all of this and resets the style. By reading.
- **Trigger / Impact:** Open the dialog on a pie chart and press OK: it becomes a donut. Changing the type of a graph without error bars adds SD bars.
- **Suggested Fix:** Show the real state, and send only changes.

### CB-1918 — "Insert Model Equation" replaces another equation
- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs` (`InsertModelEquationDialogState`)
- **Evidence:** If the graph has any equation, it is updated, even one for another result. The data set cannot be chosen. By reading.
- **Trigger / Impact:** Adding the equation of a second analysis removes the first. The equation of a second curve cannot be inserted.
- **Suggested Fix:** Update only the equation of the same curve, and offer the data sets.

### CB-1919 — The source of significance brackets can be neither seen nor chosen
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/pairwise.rs` (`render_pairwise_body`); `crates/ui-state/src/dialogs_canvas/graph_overlays.rs` (`sync_from_graph`)
- **Evidence:** The first suitable analysis in the project is used, and the dialog does not name it. By reading.
- **Trigger / Impact:** If a table has both a corrected and an uncorrected analysis, the figure may show *P* values from the wrong one.
- **Suggested Fix:** Show the source, and let the user choose.

### CB-1920 — Typing a new image size shrinks the crop
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/graph_modals/canvas_modals.rs` (`apply_format_image_width`, `clamp_image_crop_to_bounds`)
- **Evidence:** Each key press is applied, and the crop is reduced to fit the size typed so far. By reading.
- **Trigger / Impact:** While typing 250, the width is first 8 pt. A crop of 40 pt is cut to 6 pt and stays there.
- **Suggested Fix:** Apply the size when the field is left.

### CB-1921 — "Link Constant from Info Sheet" copies the number
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/transform_modals/transform_values.rs` (`render_inline_hook_picker`)
- **Evidence:** Only the current value is stored. By reading.
- **Trigger / Impact:** Later changes to the constant do not reach the transform.
- **Suggested Fix:** Store a link, or change the label.

### CB-1922 — A custom equation cannot be compared with the built-in one it came from
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/fit_modal/compare.rs` (`render_alternative_equation_picker`)
- **Evidence:** The built-in equation is left out of the list even when a custom one is fitted. By reading.
- **Trigger / Impact:** The most natural comparison is missing.
- **Suggested Fix:** Leave it out only if it is the fitted model.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: fit, transform and graph dialogs

- One reviewer read the dialogs for curve fitting, transforms, graph types, brackets, equations, images and page layout, and the engine code that receives their settings.
- Partly confirmed with temporary tests: the rounding in CB-1908 and the refused rule in CB-1911. The code behind the others was read again before recording. No dialog was operated.
- Checked and sound: normalizing, baseline removal, transposing, row pruning, random samples, creating graphs, bubble plots, and number entry with a decimal comma.
- Not read: the dialog that borrows a style from another project, and part of the user equation library.

#### Section: remaining interface files

##### Pass 1: bugs

### CB-1923 — Splitting an import by a column loses the first data rows when there are 2 or 3 header rows

- **Severity:** `P1`
- **Location:** `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/commit.rs` (`commit_wizard_import`); `crates/ui-egui/src/import_state/command_params.rs` (`build_csv_import_params`)
- **Evidence:** The wizard writes the grid with its header rows already merged back to `raw_text`, but leaves `header_rows` at 2 or 3. The import then merges that many rows a second time. Reproduced in the wizard with two header rows and four data rows, split by the third column: sheet "a" holds one row (2, 20) instead of two, and the lost row became part of the titles ("Dose - Low - 1", "Resp - High - 10").
- **Trigger / Impact:** One data row is lost with two header rows, and two with three, with no warning. It can only be seen in the column titles. The missing row belongs to the first group in the file.
- **Suggested Fix:** Set `header_rows` to 1 when the merged grid is written back, and test the split with 1, 2 and 3 header rows.

### CB-1924 — The import dialog shows one header row but pastes the header as data

- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/mod.rs`; header controls in `crates/ui-egui/src/egui_shell/import_wizard/wizard_stages/`
- **Evidence:** `header_rows` starts at 1 while `placement.propagate_title_header` starts as off. The checkbox changes only the second, the header buttons change both, and `table.paste` reads only the second. Reproduced: pasting `A,B / 1,2 / 3,4` into an existing table without touching the header controls put the text "A" and "B" in row 1 and the numbers in rows 2 and 3.
- **Trigger / Impact:** Titles are not set and each column starts with a text cell, although the dialog shows one header row.
- **Suggested Fix:** Keep one header setting and derive both parameters from it.

### CB-1925 — Text entered under "Missing sentinels" is ignored for live file links

- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/import_state/command_params.rs` (`to_link_spec`)
- **Evidence:** The link copies `self.filter`, but nothing in the interface fills `filter.missing_sentinels`; the dialog keeps its text in another field that only the preview and ordinary import read. By reading.
- **Trigger / Impact:** `-99` is shown as empty in the preview, then linked as the number -99 and used in the analyses.
- **Suggested Fix:** Fill `missing_sentinels` from the dialog field when the link is built.

### CB-1926 — "Auto-Add Brackets" removes brackets that belong to other results

- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/graph_overlays.rs` (`build_auto_add_brackets_intent`); `crates/engine/src/cmd/graph/overlays.rs`
- **Evidence:** The command is sent with `clear_existing: true`, and the engine then clears every comparison on the graph. The callers also pass `significant_only = false`, while the tooltip promises the significant pairs. By reading.
- **Trigger / Impact:** Brackets added by hand or from another analysis disappear, and non-significant pairs are drawn. Undo restores the graph.
- **Suggested Fix:** Remove only brackets from the same result, and make the tooltip and the option agree.

### CB-1927 — Every reopening reports updates to linked sources

- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/status_footer/links.rs` (`collect_project_reopen_rollup`)
- **Evidence:** The function counts any external source, whether or not it changed. By reading.
- **Trigger / Impact:** The message appears each time a project with a link is opened, so a real change is easy to miss.
- **Suggested Fix:** Count only sources whose content changed.

### CB-1928 — Manage Variables ignores a level name that was typed but not staged

- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/manage_vars_modal.rs` (`recode_from_draft`)
- **Evidence:** Apply uses only staged level names. The draft and the search text are also kept when the dialog is opened for another sheet. By reading; the second part was only partly checked.
- **Trigger / Impact:** A typed name is lost without a message, or a draft for one sheet shows up for the next.
- **Suggested Fix:** Stage the open field on Apply and clear the state when the sheet changes.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

### CB-1929 — The result viewer dialog cannot be opened

- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/stats_modals/result_viewer.rs`
- **Evidence:** No production code sets `ActiveDialog::ResultViewer`; a search finds only a test that does. By reading.
- **Trigger / Impact:** The dialog must be maintained and translated although no user can reach it.
- **Suggested Fix:** Remove it, or connect it to a command.

#### Coverage: remaining interface files

Read: the interface files that earlier sections had listed as unread. `specimen.rs` was only skimmed. Not read: the last part of `fonts/assembly.rs` and about 20 lines of `rasterizer.rs`. The first two findings were reproduced in the import wizard; the others were confirmed in the code.

#### Section: remaining engine, statistics and platform files

##### Pass 1: bugs

### CB-1930 — MANOVA reports a significant result for a response that never varies

- **Severity:** `P2`
- **Location:** `crates/stats-multivariate/src/manova.rs`
- **Evidence:** The check for zero variance compares with exactly zero, after rounding errors have entered. Reproduced with groups of 3, 3 and 20 and a second response fixed at 0.7 or 0.1: Pillai F = 3.99, *P* = 0.0073, while the first response alone gives *P* = 0.84. With the constant 0.5 the analysis stops with "sample variance is zero", as it should. Related: CB-1544, CB-1621.
- **Trigger / Impact:** A constant column gives a significant multivariate test that comes entirely from rounding.
- **Suggested Fix:** Compare the variance with the size of the values, and refuse any response without variation.

### CB-1931 — `open_file` with an explicit delimiter misreads decimal commas

- **Severity:** `P2`
- **Location:** `crates/mcp/src/formats/open.rs`; `crates/engine/src/services/export/options.rs` (`parse_csv_delimiter_opt`)
- **Evidence:** Giving a delimiter also fixes the decimal separator to a point, because the options start from the ordinary CSV defaults. Reproduced with `1.234,5`, `1.234` and `0,5` in a semicolon file: with `delimiter: ";"` the cells become text, 1.234 and text; without it they become 1234.5, 1234 and 0.5.
- **Trigger / Impact:** A correct extra argument makes one value 1,000 times too small. The reply warns about the two text cells but not about the wrong number.
- **Suggested Fix:** Set the decimal separator only when the caller gives one; otherwise keep detecting it.

### CB-1932 — `edit.pasteResultTable` ignores `fill_color: null`

- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/edit.rs`
- **Evidence:** The field is an `Option<Value>`, which reads an explicit `null` as "not given". By reading.
- **Trigger / Impact:** A caller cannot ask for no fill; the default is used without a message.
- **Suggested Fix:** Tell a missing field from an explicit `null`.

### CB-1933 — `open_file` ignores `title` for several formats

- **Severity:** `P3`
- **Location:** `crates/mcp/src/tools/catalog.rs`; `crates/mcp/src/formats/open.rs`
- **Evidence:** The parameter is offered for all formats but used only for some, and for workbooks it names the project instead of the sheet. By reading.
- **Trigger / Impact:** The new sheet gets another name than the one asked for.
- **Suggested Fix:** Apply it everywhere, or reject it where it has no meaning.

### CB-1934 — `open_file` drops the warnings from the CSV import

- **Severity:** `P3`
- **Location:** `crates/mcp/src/formats/open.rs` (`execute_csv_import_on_session`)
- **Evidence:** The outcome of `table.importCsv` is discarded. Reproduced with times such as `0:05:00` in X: the command itself advises `convert_x_time_unit`, while `open_file` only says that three text cells were found.
- **Trigger / Impact:** The caller is not told how to repair the import.
- **Suggested Fix:** Add the command's warnings to the reply.

##### Pass 2: hardening

No finding recorded.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: remaining engine, statistics and platform files

A list of 1,090 production files was compared with the earlier coverage notes, and files without a review were read in full. Not read: the generated `crates/mcp/src/ui_catalog.rs`, the Greek and Cyrillic shapes in `crates/text` and the message texts in `fit-models/src/error.rs`. Reproduced: MANOVA and both `open_file` import findings. Not settled: `info.removeConstant` and `layout.removePanel` lack the "may discard data" flag, and unknown nested fields.

#### Section: interface state and shared widgets

##### Pass 1: bugs

### CB-1935 — Changing from principal component regression to PCA still runs the regression

- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/analyze_dialog/selection.rs` (`select_catalog_entry`), `build_intent.rs`
- **Evidence:** The chosen outcome column is kept in `mv_corr.pcr_outcome_column` and always copied to the PCA. Reproduced: after choosing regression with outcome column 3 and then PCA, the command contains `"pcr_outcome_column": 3`.
- **Trigger / Impact:** The user asks for a PCA and gets a regression.
- **Suggested Fix:** Clear the outcome when PCA is chosen, and send it only for the regression.

### CB-1936 — Turning on the mixed model replaces Dunnett's test with all pairs

- **Severity:** `P2`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/mutations.rs` (`set_mixed_effects_reml`); `crates/ui-egui/src/egui_shell/stat_anova_modal/multiple_comparisons.rs`
- **Evidence:** Dunnett is not offered for the mixed model, so the method becomes Bonferroni and the control column is dropped. Reproduced: `Dunnett { control_column: 1 }` becomes `Bonferroni` without a control. The checkbox for comparing with a control is then disabled. Related: CB-1898.
- **Trigger / Impact:** A planned comparison with one control becomes all pairs, with a larger correction and without a message.
- **Suggested Fix:** Keep the control and use a Bonferroni or Holm correction for the comparisons with it, or say that the design changed.

### CB-1937 — Paired tests are blocked by columns that are not in the analysis

- **Severity:** `P2`
- **Location:** `crates/ui-state/src/modal_predicates/mod.rs` (`r1_paired_or_matched_allowed`)
- **Evidence:** The check counts replicates in every column of the table and is not given the selected data sets. By reading.
- **Trigger / Impact:** Two complete columns cannot be compared as pairs if a third, unused column has another number of values.
- **Suggested Fix:** Pass the selected data sets and check only those.

### CB-1938 — The graph of ranks for a signed-rank test shows ranks of another test

- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/edit_params/commit_intents.rs` (`push_ranked_column_graph`)
- **Evidence:** The function ranks all values of all columns together, whatever the test. The Wilcoxon signed-rank test ranks the absolute differences. By reading.
- **Trigger / Impact:** The graph does not show the ranks that the result is based on.
- **Suggested Fix:** Rank the differences for paired tests, or do not offer the graph.

### CB-1939 — An exact binomial test gets a sample-size warning because of a word match

- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/workspace_dialogs/assumption_banner.rs` (`is_inconclusive_info_item`)
- **Evidence:** The function searches the text for "ties", which is also the end of "probabilities". By reading.
- **Trigger / Impact:** A sound result carries a banner about its limitations.
- **Suggested Fix:** Use a typed flag on the checklist item instead of searching English text.

### CB-1940 — Dragging the target power slider stores an unrounded value

- **Severity:** `P3`
- **Location:** `crates/ui-kit/src/widgets/controls.rs` (`tick_slider`)
- **Evidence:** The position is turned into a value without rounding to `step`; only the keyboard uses it. By reading.
- **Trigger / Impact:** The dialog shows 80% but calculates with, for example, 0.8037, so the sample size does not match the text.
- **Suggested Fix:** Round to the step when dragging.

### CB-1941 — Bleed is still applied after crop marks are turned off

- **Severity:** `P3`
- **Location:** `crates/ui-state/src/print_job.rs` (`spool_pdf`); `crates/ui-egui/src/egui_shell/app_modals/print.rs`
- **Evidence:** The field is disabled when crop marks are off, but its value stays in the job and still changes the margin and the page boxes. By reading. Related: CB-1887.
- **Trigger / Impact:** The page is larger than the dialog suggests, and the field that causes it cannot be edited.
- **Suggested Fix:** Ignore the bleed when crop marks are off.

### CB-1942 — The print dialog says 100% while another scale is kept

- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/print_dialog.rs` (`open_for_document`)
- **Evidence:** Opening resets the sheet, title and printer, but not `scale_percent`, while the text "Ready to spool PDF at 100% physical scale" is fixed. By reading.
- **Trigger / Impact:** The next print uses the previous scale.
- **Suggested Fix:** Reset the scale, or show the actual one.

### CB-1943 — The value picker numbers data sets from zero

- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/results_hooks.rs`
- **Evidence:** The label is written as `[ds {index}]` with the internal index. By reading.
- **Trigger / Impact:** The first data set is called 0, so the wrong value is easily chosen.
- **Suggested Fix:** Show the title of the data set, or start at 1.

##### Pass 2: hardening

### CB-1944 — Arrow keys can move the focus away from a slider

- **Severity:** `P3`
- **Location:** `crates/ui-kit/src/widgets/controls.rs` (`tick_slider`)
- **Evidence:** The slider reads the arrow keys but does not lock them to itself, and the toolkit uses the same keys to move the focus. By reading; not tried.
- **Trigger / Impact:** A keyboard user may change the value once and then lose the slider.
- **Suggested Fix:** Lock the arrow keys while the slider has focus.

### CB-1945 — Clicking outside a menu moves the focus back to its button

- **Severity:** `P3`
- **Location:** `crates/ui-kit/src/widgets/action_menu.rs`
- **Evidence:** Escape and an outside click both call `restore_popover_opener`; only an active text field is excepted. Pitfall #34 asks for this on keyboard dismissal only. By reading.
- **Trigger / Impact:** After a click on the canvas, the keyboard still acts on the menu button.
- **Suggested Fix:** Restore the focus only after Escape.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: interface state and shared widgets

`ui-nav` and `ui-state` were read in full and `ui-kit` mostly. Not read: the second half of `icons/svg_parser.rs`, the ends of `buttons.rs` and `working_indicator.rs`, `tokens.rs`, `theme.rs` and `icons/catalog.rs`. The first two findings were reproduced; the others were confirmed in the code.

#### Section: tooling, workflows and website

##### Pass 1: bugs

### CB-1946 — A documentation push can cancel the full test run of the code push before it

- **Severity:** `P2`
- **Location:** `.github/workflows/ci.yml` (`concurrency`, `classify`)
- **Evidence:** All pushes to a branch share one group, and `cancel-in-progress` is on for everything except manual runs. On a push, only the files since the previous push are compared; whether that run finished is not checked. By reading.
- **Trigger / Impact:** A code change merged shortly before a documentation change never gets its full run on `main`, and the last run is green.
- **Suggested Fix:** Do not cancel runs on `main`, or compare with the last commit whose full run passed.

### CB-1947 — Documentation changes skip tests that read the documents

- **Severity:** `P2`
- **Location:** `.github/workflows/ci.yml` (`is_docs_only_path`); `xtask/src/ci_quick.rs` (`WORKSPACE_WIDE_FILES`)
- **Evidence:** Almost everything in `docs/` skips the tests, but some tests read those files, for example `manual_menu_paths.rs` (`docs/reference/`) and `convert_and_info.rs` (`docs/file-formats.md`, `docs/open-pzfx-files.html`). The two lists also differ. By reading.
- **Trigger / Impact:** An error in a manual passes its own check and makes the next, unrelated code change fail.
- **Suggested Fix:** Keep one list of documents that tests read, or move these checks to an `xtask` gate (pitfall #15).

### CB-1948 — Moved files hide their old path from the change checks

- **Severity:** `P3`
- **Location:** `.github/workflows/ci.yml`; `.github/workflows/search-deploy.yml`; `xtask/src/ci_quick.rs`
- **Evidence:** All three use `git diff --name-only`, which prints only the new path of a moved file. Checked in a scratch repository; `--no-renames` prints both.
- **Trigger / Impact:** Moving a file that a crate includes into `docs/` counts as a documentation change and is never compiled.
- **Suggested Fix:** Add `--no-renames` to all three.

### CB-1949 — The mutation test job loses its report when a mutant times out

- **Severity:** `P3`
- **Location:** `.github/workflows/mutants.yml`
- **Evidence:** Only exit codes 0 and 2 are accepted. The tool uses 3 for a timeout, from general knowledge of the tool. The step then stops before the summary, which has a row for timeouts. By reading.
- **Trigger / Impact:** One endless loop loses all results of the weekly run.
- **Suggested Fix:** Accept 3, and upload the report with `if: always()`.

### CB-1950 — The Flatpak package lacks the third-party licence texts

- **Severity:** `P3`
- **Location:** `packaging/linux/flatpak/org.curvebook.CurveBook.yml`; `.github/workflows/flatpak.yml`
- **Evidence:** It installs `LICENSE-MIT`, `LICENSE-APACHE` and `NOTICE`, but not `THIRD-PARTY-LICENSES.html`, and the workflow does not create that file. By reading.
- **Trigger / Impact:** The licence texts of the bundled dependencies are missing from the package.
- **Suggested Fix:** Create and install the file, and check that it is there.

### CB-1951 — The worktree cleanup removes a new worktree without commits

- **Severity:** `P3`
- **Location:** `scripts/clean-worktrees.sh`
- **Evidence:** A branch counts as merged when it is an ancestor of the base. That also holds for a branch that was just created. Ignored files do not stop the removal. By reading.
- **Trigger / Impact:** One agent's cleanup can remove the worktree and branch another agent has just made.
- **Suggested Fix:** Keep branches without commits of their own, or require a minimum age.

##### Pass 2: hardening

### CB-1952 — Reference tests of small *P* values would accept 0

- **Severity:** `P2`
- **Location:** `crates/testkit/src/oracle/validate.rs` (`validate_assertion`); `crates/testkit/src/metrics.rs` (`approx_eq`); case files in `crates/*/tests/oracles/`
- **Evidence:** A value passes if it is within the larger of the absolute and relative tolerance. A script over the case files found 42 assertions where the absolute tolerance is at least as large as every nonzero expected value, and 72 where that holds for at least one element. A second script confirmed the examples: `p_value_profile` 2.7e-20 with tolerance 1e-12, `p_holm_ca` 1.65e-13 with 1e-10, and `p_among_groups_lme` 3.7e-5 with 1e-4. A few of the 72 are rightly about zero.
- **Trigger / Impact:** A *P* value of 0, or one wrong by orders of magnitude, passes its reference test.
- **Suggested Fix:** Use a relative or logarithmic comparison, and let the loader refuse such a tolerance unless the case is marked.

### CB-1953 — The weekly check of reference values cannot see changes below 1e-11

- **Severity:** `P2`
- **Location:** `crates/testkit/reference/check_oracle_drift.py` (`drift_tolerances`)
- **Evidence:** Relative comparisons also get an absolute allowance of 1e-11. By reading. Affected values include 8.2e-25 in `math_src.json` and 1.9e-23 in `contingency.json`.
- **Trigger / Impact:** A tail value that changes, or becomes 0, is reported as unchanged.
- **Suggested Fix:** Use no absolute allowance for relative comparisons unless the value is exactly 0.

### CB-1954 — Four reference values name a script that does not compute them

- **Severity:** `P2`
- **Location:** `crates/fit/tests/oracles/linear_and_fieller.json`; `crates/fit/tests/reference/linear_fieller_oracles.R`; `crates/testkit/reference/check_oracle_drift.py`
- **Evidence:** A search finds `deming_50_digit_high_lambda_sy_x`, `fieller_weak_y8_two_rays`, `fieller_weak_y15_two_rays` and `fieller_weak_y_neg10_two_rays` only in the case file and the tests. The scripts update the file in place, so a case that no script sets keeps its value and passes the weekly check.
- **Trigger / Impact:** The values cannot be reproduced and could be typed by hand, which pitfall #8 forbids. They were not shown to be wrong.
- **Suggested Fix:** Add the four calculations, and fail the check for any case that no script sets.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: tooling, workflows and website

Read in full: all workflows and actions, most of the packaging, the search worker, the main `xtask` gates, the shared test helpers, the scripts and the fuzz targets. Not read: several smaller `xtask` modules and its tests, the remaining interop tools, the icon and store generators, and the text of the web pages. Checked and in order: pinned actions, read-only permissions, the release sequence, and the secrets, clean-room, licence and telemetry gates. No workflow was run.

#### Section: tests of the engine, document, chart and format crates

##### Pass 1: bugs

### CB-1955 — Tests of invalid files pass for the wrong reason

- **Severity:** `P2`
- **Location:** `crates/doc/tests/doc_suite/error_and_schema.rs` (`forged_sheet`), `sheet_and_table_invariants.rs` (`bad_line`); `crates/format/tests/format_suite/schema_and_migrations.rs` (`seq_bomb`, `v_curr_array_bomb`), `archive_and_csv.rs` (`forged_mv`); `crates/engine/tests/core_suite/path_policy_regression.rs`
- **Evidence:** The tests only ask for some error, and the input is wrong for another reason too. `forged_sheet` lacks the required fields `role_inferred` and `level_order`; `bad_line` uses the unknown value `MeanTrajectory`; `seq_bomb` uses the unknown mode `Numeric`; `v_curr_array_bomb` is only a list, never a project. By reading; the last two files were not rechecked.
- **Trigger / Impact:** The checks for uneven columns, negative line width and too many elements could be removed without a failing test. This is pitfall #25.
- **Suggested Fix:** Start from a valid object that loads, change one field, and check the exact error.

### CB-1956 — Known import errors are recorded only in tests, under old IDs

- **Severity:** `P2`
- **Location:** `crates/engine/tests/core_suite/data_ingestion_locale_matrix.rs`; `crates/format/tests/format_suite/ingestion_locale_matrix.rs`; `crates/engine/tests/core_suite/metamorphic_coherence.rs`
- **Evidence:** These tests expect wrong results and cite `CB-125`, `CB-115`, `CB-R28-17-03` and `CB-R28-17-05`, which are not in `docs/`. According to them, `table.setCell` and `table.importTidyLong` do not read thousands separators, `table.importCsv` with a decimal comma reads `100.000` as 100, and a `.pzfx` column with decimal commas reads `10.000` as 10. By reading.
- **Trigger / Impact:** Two of the faults give values 1,000 times too small, and the ledger did not mention them. The `.pzfx` test accepts any wrong value.
- **Suggested Fix:** Track each fault under a current ID, and check the exact present value.

### CB-1957 — Tests require the "exact P values" text that CB-1856 records as wrong

- **Severity:** `P3`
- **Location:** `crates/methods-report/src/tests.rs`; `crates/engine/tests/core_suite/methods_report.rs`
- **Evidence:** Four checks require the words "exact P values", whether or not the *P* value was exact. By reading.
- **Trigger / Impact:** The fix for CB-1856 will make these tests fail and look like a regression.
- **Suggested Fix:** Change them together with CB-1856.

##### Pass 2: hardening

### CB-1958 — Tests of embedded fonts are skipped without a trace

- **Severity:** `P2`
- **Location:** `crates/pdf/tests/pdf_suite/pdf17_truetype_embed.rs`, `ocg_and_shaping.rs`; `crates/text/tests/text_suite/export_typography.rs`
- **Evidence:** The tests return at once when no export font is present, without using the shared skip log. The test stage in `ci.yml` sets no export font folder. By reading.
- **Trigger / Impact:** Font subsets and text extraction are reported as passed on a pull request although nothing ran.
- **Suggested Fix:** Use the shared `Requirement` skip, or a small generated test font.

### CB-1959 — Tests of failed saves check nothing when the save reports success

- **Severity:** `P2`
- **Location:** `crates/format/tests/format_suite/recovery_and_unpacked.rs`; `crates/format-core/src/archive/tests.rs`
- **Evidence:** The folder is made read-only, and the only check is inside `if res.is_err()`. Confirmed in the first file; the second was not rechecked.
- **Trigger / Impact:** A save that wrote nothing but returned success would pass, which is the data loss the test is for.
- **Suggested Fix:** On success, check that the reopened project is the new version.

### CB-1960 — The test of task cancellation may never cancel

- **Severity:** `P3`
- **Location:** `crates/mcp/src/protocol/tests.rs` (`async_task_lifecycle_completes_commits_session_and_supports_cancel_and_conflict`)
- **Evidence:** The test accepts both "cancelled" and "already completed", and the speed of the machine decides which. By reading.
- **Trigger / Impact:** A broken cancellation can go unnoticed.
- **Suggested Fix:** Hold the task until the cancellation is sent, and require "cancelled".

### CB-1961 — Chart and text tests claim more than they check

- **Severity:** `P3`
- **Location:** `crates/chart/tests/chart_suite/estimation_plot.rs`, `equations_and_overlays.rs`; `crates/text/tests/text_suite/text_suite.rs`; `crates/text/src/lib.rs`
- **Evidence:** The estimate check also accepts any text with "Δ =", and the method check any "95% CI". In `text_suite.rs` one condition is always true, and `bundled_fonts_slice_is_accessible` checks nothing. By reading.
- **Trigger / Impact:** A wrong effect size or a missing curve would not be found.
- **Suggested Fix:** Compare the exact text and values, and remove checks that cannot fail.

##### Pass 3: performance

### CB-1962 — Tests named for speed do not measure it, and timed tests run in parallel

- **Severity:** `P3`
- **Location:** `crates/pdf/tests/pdf_suite/pdf17_truetype_embed.rs` (`empty_bundled_fonts_core14_and_outlined_fallback_is_fast`); `crates/doc/tests/doc_suite/sheet_and_table_invariants.rs`; timed tests in `chart`, `text`, `palette`, `render` and `platform`
- **Evidence:** The first test prints the elapsed time and never checks it. The second is named for linear growth but uses one size. Others have limits of 50 to 500 ms but run in parallel with the rest. By reading; only the first was rechecked, and no random failure was seen.
- **Trigger / Impact:** Slowdowns are missed, and a busy machine can fail a sound change.
- **Suggested Fix:** Count work instead of time, or move the tests to the performance suites.

##### Pass 4: simplification

No finding recorded.

#### Coverage: tests of the engine, document, chart and format crates

About 2,560 test functions were scanned for weak patterns, and those with a hit were read in context; whole files were not read. A further note: many rejection tests ask only for some error, but no other wrong-reason case was found. CB-1410 looks fixed: `order_extract.rs` returns early for a frozen result.

#### Section: desktop app, command line and system integration

##### Pass 1: bugs

### CB-1963 — The toolbar Paste button on a results sheet overwrites a data table that is not shown

- **Severity:** `P1`
- **Location:** `apps/curvebook/src/desktop_host/runtime_clipboard.rs` (`handle_clipboard_paste_with_transpose`); `crates/ui-egui/src/egui_shell/top_chrome/tier2_groups/shared.rs` (`toolbar.paste`)
- **Evidence:** If the active sheet is not a data table, the paste goes to the first data table in the project. The menu item is disabled there, but the toolbar button only needs any open sheet. Reproduced at the desktop paste handler: with a results sheet active, pasting "999" replaced the first cell (0.5) of the data table and was reported as `clipboard.pasted_table`. CB-1877 is about a different case.
- **Trigger / Impact:** Raw data are replaced and the analyses recalculate, with nothing on screen to show which table changed. Undo restores them.
- **Suggested Fix:** Refuse the paste unless a data table is active, and enable the button under the same condition as the menu item.

### CB-1964 — Edits discarded with "Don't Save" come back in the next empty window

- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/session.rs` (`close_journal_cleanly`), `recovery.rs` (`claim_isolated_journal_dir`); `crates/engine/src/recovery.rs`
- **Evidence:** Closing an unsaved window writes a last recovery snapshot, including the edits the user chose to discard. A later empty window with the same number loads it. Reproduced: an unsaved project was closed with the forced close that "Don't Save" uses, and the next empty window held the same table, without a file path and not marked as unsaved. `apps/curvebook/src/tests.rs` expects a normal close to restore the sheet, so part of this may be intended.
- **Trigger / Impact:** Discarded data return and stay on disk. By reading, a second window can also show the project it held last time, detached from its file.
- **Suggested Fix:** Delete the snapshot when the user discards, and load one only after an unclean end.

### CB-1965 — Converting a CSV on the command line does not warn about text in numeric columns

- **Severity:** `P2`
- **Location:** `crates/engine/src/services/formats.rs` (`load_delimited_with_importer`)
- **Evidence:** The function always returns an empty list of warnings. Reproduced: `curvebook-cli convert` with `ND` and `N/A` in number columns printed no warning and exited with 0. The MCP tool `open_file` does warn.
- **Trigger / Impact:** Cells that will be left out of the analyses go unnoticed in a script.
- **Suggested Fix:** Use the same check in the shared loader.

### CB-1966 — Direct commands with `--out` do not report dropped content

- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs` (`persist_session_output`)
- **Evidence:** The result of the export, with its warnings, is thrown away. Reproduced: `stats.run --out x.pzfx` printed only that it had saved the file, while `convert` of the same project warned that one analysis and one graph were dropped. Related: CB-1473.
- **Trigger / Impact:** The command says the analysis was saved to a file that cannot hold it.
- **Suggested Fix:** Return the warnings and print them, also with `--json`.

### CB-1967 — Paste can insert an older CurveBook copy when the system clipboard cannot be read

- **Severity:** `P2`
- **Location:** `apps/curvebook/src/desktop_host/runtime_clipboard.rs` (`read_paste_text_from_os_or_cache`); `apps/curvebook/src/gui_window/intent_dispatch.rs` (`dispatch_host_clipboard_intents`)
- **Evidence:** On a read error the code uses its own last copy and returns a note, but the window discards the note. By reading. That the Linux tools fail when the clipboard holds no text is an assumption.
- **Trigger / Impact:** Old cells may be pasted over the target without a message, for example after copying an image elsewhere.
- **Suggested Fix:** Use the older copy only when there is no system clipboard at all, and show the note.

### CB-1968 — Copied text can lose special characters when the Mac app is started from Finder

- **Severity:** `P2`
- **Location:** `crates/ui-os/src/os_integration/clipboard/mod.rs`; `crates/platform/src/process.rs`
- **Evidence:** Text goes through `pbcopy` and `pbpaste` with a reduced environment. `LANG` and `LC_*` are only passed on if they are set, and nothing supplies a default. By reading; the effect was not tested.
- **Trigger / Impact:** Text such as `µM` or `α` may arrive changed, because apps started from Finder normally have no language setting.
- **Suggested Fix:** Set a UTF-8 locale for these two calls, and check a build started from Finder.

### CB-1969 — The same file can be open in two windows

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/runtime_events.rs`
- **Evidence:** Not every way of opening a file checks `find_open_window_for_path`; dropping a file does not. By reading.
- **Trigger / Impact:** Two windows show different versions of one project. The changed-file question on save prevents a silent overwrite.
- **Suggested Fix:** Use the same check for every way of opening a file.

### CB-1970 — A completed save is reported as failed if the recovery step fails

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/session.rs`
- **Evidence:** After the file has been written, an error from `checkpoint_recovery_journal_from_saved_file` is returned as the error of the save (pitfall #26). By reading. Related: CB-1562.
- **Trigger / Impact:** With a full or read-only recovery folder, the user is told that a good save failed.
- **Suggested Fix:** Report the save as done and show the recovery problem as a warning.

### CB-1971 — Files opened from the system are lost if a side-panel edit is invalid

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window.rs` (`drain_os_open_files`)
- **Evidence:** The queue is emptied first. If the pending edit cannot be applied, the loop stops and the other paths are gone. By reading.
- **Trigger / Impact:** The files never open, and only the edit error is shown.
- **Suggested Fix:** Put the remaining paths back in the queue.

### CB-1972 — Starting a second copy without a file stops the first from receiving files

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/main.rs`; `apps/curvebook/src/single_instance.rs`
- **Evidence:** Handing over to the running copy is only tried when files are given. A second copy then replaces `instance.json` and removes it when it closes. By reading.
- **Trigger / Impact:** On Windows and Linux, double-clicked projects then open in a new process instead of the running one.
- **Suggested Fix:** Leave `instance.json` alone while its owner is running.

### CB-1973 — Save As always suggests "untitled.curvebook"

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/desktop_host/runtime.rs` (`execute_native_save_with_adapter`)
- **Evidence:** The suggested name is fixed. By reading. CB-1875 is the same fault for sheet exports.
- **Trigger / Impact:** The user must type the name again, or saves under a wrong one.
- **Suggested Fix:** Suggest the current file name or the project title.

##### Pass 2: hardening

### CB-1974 — `thumbnail` can replace a project with an image

- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_thumbnail.rs`
- **Evidence:** The image is written directly, without the check that other exports use to protect project files. Reproduced: `curvebook-cli thumbnail v.curvebook v.curvebook` exited with 0 and left a PNG image in place of the project.
- **Trigger / Impact:** One slip or wrong script variable destroys the project, and there is no undo.
- **Suggested Fix:** Write through `write_guarded_bytes` as an export.

### CB-1975 — `convert` ignores options that do not apply

- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/cmd_convert.rs`
- **Evidence:** `--xlsx-*` options are accepted for other inputs, and `--sheet` for outputs that always hold the whole project. By reading.
- **Trigger / Impact:** A user who names one sheet may share the whole project.
- **Suggested Fix:** Give the same usage error as for `--transparent-bg`.

##### Pass 3: performance

### CB-1976 — Copy and paste can block the window on macOS and Windows

- **Severity:** `P3`
- **Location:** `crates/ui-os/src/os_integration/clipboard/mod.rs`
- **Evidence:** Only Linux uses a worker with a 2 s limit. The other systems wait for an external program on the interface thread. By reading; the delay was not measured.
- **Trigger / Impact:** The window stops responding while the program runs or hangs.
- **Suggested Fix:** Use the same worker everywhere.

##### Pass 4: simplification

No finding recorded.

#### Coverage: desktop app, command line and system integration

Read in full: most of `apps/curvebook-cli`, the desktop host, the window code and the clipboard and printing code. Partly read: `cmd_commands.rs`, `cmd_bench_perf.rs`, `mac_menu.rs`, `gpu_startup.rs`, `live_control/*`, `paths_and_prefs.rs` and `crash_notice.rs`. Five findings were reproduced: the paste and the discarded edits in a test of the desktop host, the other three with the command-line program. The app itself was not run. Checked and in order: the unsaved-changes check on quitting, several windows sharing preferences, local control sign-in, and the graphics fallback at startup.

#### Section: tests of the statistics, fitting and interface crates

##### Pass 1: bugs

### CB-1977 — The colour bar hover test never reaches its checks

- **Severity:** `P2`
- **Location:** `crates/ui-egui/tests/ui_shell_suite/stage_and_split.rs` (`canvas_view_heatmap_colorbar_hover_readout`)
- **Evidence:** The test looks for one filled shape at least 40 pt high, but the bar is drawn as 48 thin steps. The checks sit inside `if let Some(..)` without an `else`. No other test covers the readout. By reading.
- **Trigger / Impact:** The readout can break unnoticed although a test carries its name.
- **Suggested Fix:** Find the bar from all its steps, and fail if it is missing.

### CB-1978 — The test of the bracket button uses an invalid command and hides the error

- **Severity:** `P3`
- **Location:** `crates/ui-egui/tests/ui_shell_suite/toolbar_icons_and_labels.rs`
- **Evidence:** `graph.setSpec` is sent with an unknown `patch` field, the result is dropped with `.ok()`, and the checks run only if the button exists. By reading.
- **Trigger / Impact:** The graph stays an XY graph without the button, so its position and German text are never checked.
- **Suggested Fix:** Send `kind` directly, pass the error on, and require the button.

### CB-1979 — Five screenshot helpers count as passed tests

- **Severity:** `P3`
- **Location:** `bilingual_search.rs`, `data_table_integrity.rs`, `dialog_hygiene.rs`, `menu_and_shortcuts.rs` and `in_situ_definitions.rs` in `crates/ui-egui/tests/ui_shell_suite/`
- **Evidence:** Each returns at once unless its own environment variable is set. By reading.
- **Trigger / Impact:** They report a pass without doing anything.
- **Suggested Fix:** Move them to a developer tool, or mark them as manual.

### CB-1980 — Some tests expect behaviour that the ledger records as wrong

- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/import_state/tests.rs`; `crates/ui-egui/tests/ui_shell_suite/ui_parity_ux.rs`, `welcome_and_nav.rs`; `crates/stats-anova/tests/core_suite/anova_reml_unstructured.rs`; `crates/stats-anova/src/posthoc/tests.rs`
- **Evidence:** The plate test expects the order of CB-1820. By the review, two drag tests expect the position in CB-1890 and one mixed-model test the fallback in CB-1612; these three were not rechecked. The last test covers rank tests only for Tukey, none and Benjamini–Hochberg, not the methods in CB-1855.
- **Trigger / Impact:** A correct fix makes tests fail and may look like a regression.
- **Suggested Fix:** Change these tests together with each fix, and add the missing methods.

##### Pass 2: hardening

### CB-1981 — A third of the confidence limits in the fit tests accept an interval without width

- **Severity:** `P2`
- **Location:** `crates/fit/tests/oracles/extended_fit_oracles.json`
- **Evidence:** The tolerance is a share of the limit itself, not of the width of the interval. A script confirmed that it is at least half the width on both sides for 38 of 113 pairs.
- **Trigger / Impact:** An interval that equals the estimate, or uses a wrong critical value, passes. The standard error is checked separately.
- **Suggested Fix:** Set the tolerance from the width of the interval.

### CB-1982 — Weak checks in several statistical tests

- **Severity:** `P3`
- **Location:** `crates/math/tests/math_suite/special_functions_and_distributions.rs` (`anderson_darling_extreme_tail_uses_exact_norm_ln_sf`); `crates/stats/tests/oracles/reference_categorical_survival_glm.json` (`fisher_3x3_mod`); `crates/fit/tests/core_suite/dsl_and_ode.rs`; `crates/stats-regression/tests/core_suite/glm_oracles.rs`
- **Evidence:** The Anderson–Darling test for CB-708 asks only for more than 38.0; the review calculated 38.238 now and 38.084 with the old fault. Fisher's test accepts 0.0044 ± 0.003. One work-limit test checks its result only if the fit fails. Four weighting schemes are only checked for finite numbers. By reading.
- **Trigger / Impact:** Old faults can return, and a wrong weight or a biased sampler can pass.
- **Suggested Fix:** Compare with exact reference values and require the expected outcome.

### CB-1983 — Some interface and command-line checks accept almost any output

- **Severity:** `P3`
- **Location:** `apps/curvebook-cli/src/cmd_convert_tests.rs`; `apps/curvebook-cli/tests/cli_suite/workflow_guides.rs`; `xtask/tests/xtask_suite/policy_and_security.rs`; `dialog_hygiene.rs`, `menu_and_shortcuts.rs` and `graph_and_app_modals.rs` in `crates/ui-egui/tests/ui_shell_suite/`
- **Evidence:** The convert test accepts an image that contains "Mean" or the digit 5. By the review, the guides are checked for words and not numbers, and some interface checks are skipped if a control is missing. Only the first was rechecked. Related: CB-1498.
- **Trigger / Impact:** A missing table, a wrong number in a guide or a lost control does not fail a test.
- **Suggested Fix:** Check the one expected fact, and fail when the control is missing.

##### Pass 3: performance

### CB-1984 — Several release speed limits are never applied

- **Severity:** `P3`
- **Location:** `.config/nextest.toml` (`release-perf`); `apps/curvebook/tests/desktop_perf_suite/perf_scenarios.rs`; `crates/stats/tests/stats_perf.rs`; `crates/ui-egui/tests/anova_and_1m_perf.rs`
- **Evidence:** The limits apply only in release builds, but the release run leaves these suites out, apart from one named test. By reading.
- **Trigger / Impact:** The desktop and Tukey limits can be exceeded without a failure.
- **Suggested Fix:** Add the suites to the release run, or remove the limits.

##### Pass 4: simplification

No finding recorded.

#### Coverage: tests of the statistics, fitting and interface crates

About 4,030 test functions and the reference files were scanned for weak patterns, and those with a hit were read in context; whole files were not read. No unused reference values and no test that is always true by construction were found in these crates. The loose tolerances for small *P* values that this review also found are recorded with the tooling findings.

_Remediation: every finding in this wave (`CB-1863`–`CB-1984`: 122 findings — 8 `P1`, 58 `P2`, 56 `P3`; combined across Waves 1–3 completing all 483/483 findings `CB-1502`–`CB-1984`: 29 `P1`, 208 `P2`, 246 `P3`) is fixed and verified on branch `fix/post-66bcaf8d-wave` (descended from ledger-only `audit/post-66bcaf8d-wave`). Note on prior-wave overlap: `CB-1957` was already resolved by Wave 2 `CB-1856` (Wave 3 tightened 3 stale CB-411 negative `methods_report` guards), and `CB-1980` was already resolved across Wave 1 `CB-1612` / Wave 2 `CB-1820` & `CB-1855` (Wave 3 aligned navigator drag-reorder assertions with `CB-1890`)._

#### Section: remaining app, widget and corpus-tool files

##### Pass 1: bugs

### CB-1985 — Entering "Yes" or "no" from the command line stores "true" or "false"

- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs` (`parse_multi_branch`, `parse_bool_literal`)
- **Evidence:** If a value may have several types, every other type is tried before text, and yes/no counts as a boolean. Reproduced: `table.setCell --value Yes` on a category column stored the text `true` and reported success.
- **Trigger / Impact:** The cell becomes a new category next to the existing "Yes" cells, so group counts and tests are wrong.
- **Suggested Fix:** Where text is also allowed, accept only `true` and `false` as booleans.

### CB-1986 — Category names with a comma are split, and the wrong order is reported as success

- **Severity:** `P2`
- **Location:** `apps/curvebook-cli/src/cmd_commands.rs` (`parse_array_value`); `table.setCategoricalOrder` in `crates/engine`
- **Evidence:** A list is split at every comma, and quotes do not protect a name. Reproduced: `--levels "Dose, low,Dose, high"` stored the order `Dose`, `low`, `Dose`, `high` and returned success with the order high, low, the reverse of the request. The JSON form gave the right order.
- **Trigger / Impact:** The order sets the reference category and the order in graphs, so a comparison can be read the wrong way round.
- **Suggested Fix:** Split with CSV quoting rules, and reject names that match no level.

### CB-1987 — Shortcuts from `shortcuts.json` disappear after the first save of preferences

- **Severity:** `P2`
- **Location:** `apps/curvebook/src/paths_and_prefs.rs` (`load_shortcut_preferences_inner`, `save_shortcut_preferences_with_key`); `docs/reference/settings.md`
- **Evidence:** `shortcuts.json` is read only when `preferences.json` does not exist. The next save creates `preferences.json`, but leaves out the shortcuts because they are unchanged. From then on neither file supplies them. The manual says that both files are written and that `shortcuts.json` can be copied alone. By reading.
- **Trigger / Impact:** Shortcuts copied to a new computer work for one session. On a computer that already has preferences they never load.
- **Suggested Fix:** Read `shortcuts.json` when the preferences hold no shortcuts, or save them after reading, and correct the manual.

### CB-1988 — The print size is wrong on a rotated Linux monitor

- **Severity:** `P3`
- **Location:** `apps/curvebook/src/gui_window/screen_density.rs` (`parse_xrandr_output_line`)
- **Evidence:** The size in pixels is paired with the size in millimetres as printed. For a rotated screen `xrandr` gives the first after rotation and the second before it, from general knowledge of the tool. By reading.
- **Trigger / Impact:** The two directions disagree, so the default of 96 pixels per inch is used and "Actual Print Size" is off, by about 12% on a typical 27-inch screen.
- **Suggested Fix:** Swap the millimetres when the line says `left` or `right`.

### CB-1989 — The Traditional Chinese font on Windows is never loaded

- **Severity:** `P3`
- **Location:** `crates/ui-os/src/font_discovery.rs` (`is_relevant_host_font_filename`); `crates/ui-egui/src/egui_shell/fonts/assembly.rs`
- **Evidence:** The font list asks for Microsoft JhengHei, but its file `msjh.ttc` is not in the list of files and matches none of the filter words. By reading; the file name is from general knowledge.
- **Trigger / Impact:** Traditional Chinese text is drawn with another font and may show mainland letter shapes.
- **Suggested Fix:** Add the file and the word `msjh`.

### CB-1990 — Deming regression on summary data blames an option that was not chosen

- **Severity:** `P3`
- **Location:** `crates/fit-models/src/error.rs` (`FitError::RequiresRawReplicates`); `crates/fit/src/linear_deming.rs`
- **Evidence:** The message says that the "selected robust/outlier/normality option" needs raw replicates. Deming regression raises the same error without any such option. Confirmed in the code; the review also reproduced it.
- **Trigger / Impact:** The user looks for a setting that is not the cause.
- **Suggested Fix:** Name the analysis in the message.

### CB-1991 — A missing numeric column is reported as too few observations

- **Severity:** `P3`
- **Location:** `crates/fit-models/src/types.rs`
- **Evidence:** The code counts columns but uses the error for observations. Reproduced: a table with one numeric variable and four rows gives "insufficient observations: need at least 2, got 1".
- **Trigger / Impact:** The user adds rows when a second numeric variable is missing.
- **Suggested Fix:** Say that regression needs one numeric variable for X and one for Y.

### CB-1992 — The corpus tool does not count upper-case superscript and subscript tags

- **Severity:** `P3`
- **Location:** `tools/interop-corpus/src/observe/pzfx.rs`
- **Evidence:** The tag list has `sup` and `Sup` but not `SUP`, which another list in the same file does have. By reading. Developer tool only.
- **Trigger / Impact:** The summary understates how often these tags occur.
- **Suggested Fix:** Ignore case when comparing tags.

##### Pass 2: hardening

### CB-1993 — Two intended size limits count as unexpected failures in the corpus check

- **Severity:** `P3`
- **Location:** `tools/interop-corpus/src/conformance/pipeline.rs` (`is_documented_safety_cap_error`)
- **Evidence:** The list lacks `ImageAssetsTooLarge`, which the archive import raises, and `ProjectCellTextTooLarge`. By reading. Developer tool only.
- **Trigger / Impact:** A valid file that is refused for its size makes the strict check fail.
- **Suggested Fix:** Add both, and list every variant instead of using a catch-all.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: remaining app, widget and corpus-tool files

Read: the parts of the desktop and command-line apps, `ui-os`, `ui-kit`, fonts, text shapes and corpus tool that earlier sections had listed as unread. The second half of `ui-kit/src/icons/svg_parser.rs` was also read, without a finding. Not read: `startup_log.rs` after line 480. All rows of the generated `ui_catalog.rs` were compared with their source and match. Checked and in order: Greek and Cyrillic shapes, icon names, theme contrast and the Mac menu. The first, second and seventh findings were reproduced with the command-line program.

#### Section: remaining tooling and test-helper files

##### Pass 1: bugs

### CB-1994 — The manual shows raw HTML tags around the "Automation" sections

- **Severity:** `P2`
- **Location:** `xtask/src/docs_site/markdown.rs` (`HtmlRenderer::emit_leaf_event`); `xtask/src/docs_site/verify.rs` (`check_unrendered_markup`)
- **Evidence:** The page builder escapes all HTML except comments and `<br>`, but eight analysis guides use `<details>` and `<summary>`. The check looks only for some formula and callout marks. Confirmed in the code, with 32 blocks in the sources; the review saw the same tags on the public pages.
- **Trigger / Impact:** Readers see text such as `<details>` on the page, and options that should be folded away are always open.
- **Suggested Fix:** Allow these two tags without attributes, and make any other HTML in a guide a build error.

### CB-1995 — Some formulas in the manual show command names as words

- **Severity:** `P3`
- **Location:** `xtask/src/docs_site/markdown.rs` (`render_tex_command`, `TEX_SYMBOL_PAIRS`)
- **Evidence:** An unknown command is printed as its name without the backslash, so the page check cannot find it. `\mid` and `\top` are missing from the table. Confirmed in the code; the review saw `P(Y=1 mid X)` and `c^top` on the public pages.
- **Trigger / Impact:** The formulas for logistic regression, survival and contrasts are hard to read or look wrong.
- **Suggested Fix:** Add the missing symbols, and make an unknown command a build error.

### CB-1996 — A one-word author name is credited as a GitHub account

- **Severity:** `P3`
- **Location:** `xtask/src/contributors.rs` (`resolve_github_login`)
- **Evidence:** Without a GitHub address, any name of up to 39 letters, digits or hyphens is taken as an account name. By reading. No wrong credit exists today.
- **Trigger / Impact:** A commit by "Anna" would credit an unrelated account with that name.
- **Suggested Fix:** Accept such a name only if it is listed in `people.toml`.

##### Pass 2: hardening

### CB-1997 — A code block right after a table hides later tables from the status check

- **Severity:** `P3`
- **Location:** `xtask/src/scan_util.rs` (`parse_md_tables`)
- **Evidence:** The line that opens the code block is processed twice, which opens and closes the block. Its real end then starts a new block. By reading; the review reproduced it in a copy of the logic. No current document has this layout.
- **Trigger / Impact:** A duplicate entry in a later table is not reported (pitfall #27).
- **Suggested Fix:** Do not update the code-block state inside the row loop, and add a test.

### CB-1998 — The tests of the reference-value check are never run

- **Severity:** `P3`
- **Location:** `crates/testkit/reference/test_oracle_drift.py`; `.github/workflows/oracles.yml`
- **Evidence:** A search finds no workflow, script or gate that runs this file. By reading.
- **Trigger / Impact:** A change that makes the weekly check too lenient goes unnoticed. Related: CB-1953.
- **Suggested Fix:** Run the tests before the check.

##### Pass 3: performance

No finding recorded.

##### Pass 4: simplification

No finding recorded.

#### Coverage: remaining tooling and test-helper files

Read: nearly all of the remaining `xtask` modules and the shared test helpers. Not read: the end of `scan_util.rs`, `null_oracle.rs`, `render_parity.rs` and the separate test files of two gates (some of these were covered in the first tooling section). Checked and in order: generated-file checks, the build lock, the archive reader, the brand scan and the number and hash helpers. The page builder was not run here.

_Remediation: every finding in this wave (`CB-1985`–`CB-1998`: 14 findings — 0 `P1`, 4 `P2`, 10 `P3`; combined across Waves 1–4 completing all 497/497 findings `CB-1502`–`CB-1998`: 29 `P1`, 212 `P2`, 256 `P3`) is fixed and verified on branch `fix/post-66bcaf8d-wave` (descended from ledger-only `audit/post-66bcaf8d-wave`)._

_Correction: a second, independent audit found that some of the remedies marked "fixed and verified" for `CB-1502`–`CB-1998` were incomplete or introduced regressions. Its high- and medium-severity findings were then fixed on branch `fix/post-66bcaf8d-wave`, except for the gaps listed in the pull request that lands that branch._
