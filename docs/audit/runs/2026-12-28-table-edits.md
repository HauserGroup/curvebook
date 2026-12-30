# 2026-12-28 · table-edits

**Now:** Maintainer decisions follow-up complete (2026-12-29) on `bugfix/run-2026-12-29-table-edits-decisions`
**So far:** guard proven (7 of 7 known bugs) · 47 found, 46 fixed (32 in Scope B follow-up + 6 maintainer-decision fixes F5/F6/F13/F23/F24/F25 + Cochran–Armitage trend blank-column handling; F32 confirmed range-based with warning), 1 open (F14)
**Decisions for you:** none (all 9 decisions resolved 2026-12-29: F5, F6, Cochran–Armitage trend test, F13, RM ANOVA/Friedman blank-column skip, F23, F24, F25, and F32)

## Log
- 11:07 Started, 1 hour. `main` (`86dfa7eb3`) is green. No earlier runs are open.
- 11:08 Branched from `docs/improve-goal`, not `main`, because `GOAL.md` and `classes.md` are not on `main` yet.
- 11:14 Guard written: one table per type with about 45 analyses and graphs. After each layout edit, every named comparison, number and series must be the same.
- 11:24 On `2b4a344b1` the guard catches CB-1640, CB-1641, CB-1642 and CB-1643 (4 tests fail, 20 results; 22 s).
- 11:28 On `a15b25938` it catches CB-2106, CB-2107 and CB-2118 (5 tests fail). It also hits a crash there (`posthoc/mod.rs:169`, index out of bounds) that today's code does not have.
- 11:29 F1 and F2 found in today's code.
- 11:32 F3 found after small tables were added to the guard. A changed trend *P* value (Cochran-Armitage) after a blank column is deliberate, so it became a question and not a finding (number F4 is not used).
- 11:33 F1 and F3 fixed. F5 found.
- 11:35 F2 fixed. The blind searcher returned after 6 minutes with three violations: F3, which was already fixed, and F7 and F8, which the guard missed.
- 11:39 F7 fixed and added to the guard.
- 11:42 F8 fixed and added to the guard. Reviewer started.
- 11:47 The reviewer found no fault caused by the fixes, but six cases they do not cover.
- 11:49 The user added one hour (new deadline 13:07) and asked for findings only, no more fixes. Two fixes that had just been started were set aside, not committed.
- 11:50 Quick CI restarted on `16a7df3c3`, because files had been edited while it ran.
- 11:52 Probes run in a separate worktree at `16a7df3c3`. They reproduce all six of the reviewer's cases (F9 to F14) and show F15 to F17. Undo restored every result after every edit, and highlighted points stayed on their values on seven table types.
- 11:56 Quick CI passed on `16a7df3c3`: 1,617 tests, all passed, 352 s. This includes the whole guard, so F8 is confirmed.
- 12:00 More probes: F18 to F24 found. F15 lowered from P1 to P3, because the bracket is never drawn. Not faults after a closer look: Kaplan-Meier and Mantel-Haenszel ratios that become 1/ratio when two levels swap, and changed "of <column>" labels that came from the probe itself.
- 12:10 The guard run with 150 random sequences of 8 edits per table, not 12 of 4 (about 2,000 sequences, 8 minutes), found no new fault. Its one failure came from the test itself: a copied blank column later received one value, and a group of one cannot be compared.
- 12:10 Saving, merging, templates and duplicating keep every group. Applying a pipeline does not always: F25. The finished guard is running again on the two old commits.
- 12:14 The finished guard on the old commits: 9 of 11 tests fail on `2b4a344b1` and 9 of 11 on `a15b25938`. It still catches 7 of 7 known bugs.
- 12:16 F26 and F27 found on pivoted copies. Bubble graphs, calculated columns, PCA, GLM, excluded outliers and histograms stay on the right columns.
- 12:19 At the user's request, two agents search at the same time until 12:47: one the engine and drawing code, one the interface, reports and exports.
- 12:20 The same probes on `main` (`86dfa7eb3`) and on the fixed code: 88 wrong results become 64. None is new, so no open finding comes from the fixes.
- 12:22 Checked the entry above one by one, and its wording is corrected: the probes report 88 *differences* on `main` and 64 on the fixed code, some of them harmless, such as inverted ratios. All 64 also occur on `main`; 62 are identical, and two are the curve fit of F9, which now goes wrong in another way.
- 12:36 Both agents finished before 12:35. After removing duplicates, their reports give 21 new findings, F28 to F48. The engine findings F28 to F39 were reproduced with separate probes, with the same output on `main`. For the others, the click tests were run again or the printed output and the code were checked, as each entry says.
- 12:38 Draft pull request completed; the extra worktrees and build folders of this run are removed. No code has changed since quick CI passed, so it was not repeated. Ended.

After the run:
- 12:49 The user chose to fix F19, F28 and F42 and to leave the other 39 open.
- 13:33 All three fixed in `ada850d5a`. Their new cases were written first and failed on the old code: 5 of 14 guard tests, and the click test. They pass now. Quick CI: 3,212 of 3,213 tests pass (434 s). The one failure, `split_pane_paste_and_toggle_exclude_target_secondary_sheet_and_respect_freeze`, is not from this branch: the test pastes from the real macOS clipboard, so it fails whenever that holds text. The final report below describes the run as it ended and is unchanged.
- 18:12 Rebased #707 (`bugfix/run-2026-12-28-table-edits`) cleanly onto `origin/main` (`7420bf881`, dropping already-merged #706). All clippy and test suites across 10 crates passed with zero failures (including the clipboard test fixed in #713).
- 19:00 Scope B follow-up (`bugfix/table-edits-open-findings`, stacked on rebased #707): fixed 32 additional findings (F9, F10, F11, F12, F15, F16, F17, F18, F20, F21, F22, F26, F27, remaining F28 multi-response edge, F29, F30, F31, F33, F34, F35, F36, F37, F38, F39, F40, F41, F43, F44, F45, F46, F47, F48). F32 now emits a warning when sorting a table with partial-row outbound live links (preserving existing `r10_32` positional-link test semantics pending maintainer decision). Deferred 6 design-decision findings (F5, F6, F13, F23, F24, F25) and F14.
- 2026-12-29 Maintainer decisions follow-up (`bugfix/run-2026-12-29-table-edits-decisions`): resolved all 9 decisions and guarded every one in `table_edit_invariants.rs` and `table_edit_invariants_decisions.rs`:
  - **F5 (fixed):** added `BlandAltmanSpec.xy_y_column: Option<usize>` (defaulting to `0`), remapped across XY edits so X-vs-Y Bland-Altman survives column inserts/deletes with identical bias/LoA; removed F5 strict expected-failure carve-out from `table_edit_invariants.rs`.
  - **F6 (fixed):** grouped three-way ANOVA now fails with a clear plain-English message naming the 4-column requirement, actual column count, and remediation (and keeps working identically when 4 columns are explicitly selected); removed F6 strict expected-failure carve-out from `table_edit_invariants.rs`.
  - **Trend test (implemented):** Cochran–Armitage trend test skips completely blank/empty/all-excluded columns before assigning ordinal scores and emits a named note in the checklist, primary footnote, and methods report; explicit `0` counts keep their ordinal slot.
  - **F13 (fixed):** excluding the comparison control curve in a nonlinear fit keeps the fit `UpToDate` and surfaces a prominent warning naming the excluded control group across the checklist, primary tab footnotes, and methods report.
  - **RM ANOVA / Friedman blank-column skip (confirmed):** keep skipping blank columns when all columns are analysed (matching one-way ANOVA).
  - **F23 (fixed):** MANOVA, CMH, and Competing Risks persist inferred default MV columns at creation so inserting/filling new columns never silently alters results.
  - **F24 (fixed):** table archetype conversions remap unfrozen dependents accurately by named column/group or mark incompatible analyses `Failed` with a clear message (preserving the F19 frozen-snapshot invariant).
  - **F25 (fixed):** `sheet.applyPipeline` and `table.importCsv` (`replace: true`) on non-MV tables match columns by unique title first and fall back to positional matching only for unmatched slots with explicit warnings naming remapped/added titles.
  - **F32 (confirmed):** keep range-based partial-row live links on sort and emit an explicit warning when sorting a source table with partial-row outbound live links.

## Findings

### F1: Passing-Bablok compares another column after a column is inserted in an XY table
P1, `crates/engine/src/cmd/table/convert/remap_analysis.rs`. XY tables number the X column 0 and the Y columns from 1, but the edit renumbered them as if the first Y column were 0. Smallest case: XY table with Y columns Alfa and Bravo, `x_column` 0 and `y_column` 2, `table.insertColumn` at 0. The regression reads the new column instead of X, and fails until that column has data. State: fixed.

### F2: A blank column stops repeated-measures ANOVA, Friedman and XY ANCOVA with a message that names nothing
P3, "input dataset contains no valid observations". State: fixed. Repeated-measures ANOVA and Friedman now skip a blank column when all columns are analysed, as ordinary one-way ANOVA is documented to do. ANCOVA counts its groups by position, so it still fails, but names the blank group.

### F3: ROC analysis of the first two columns moves to other columns when one is inserted before them
P1, same file. Smallest case: columns Alfa and Bravo, ROC without a selection, `table.insertColumn` at 0, then fill the new column. State: fixed; the original columns are stored when they move.

### F5: Bland-Altman of X against the first Y column fails when a column is inserted before that Y column
P3, "requested column index 1 does not exist". State: fixed (2026-12-29 maintainer decision), in the guard. `BlandAltmanSpec.xy_y_column: Option<usize>` tracks the chosen Y column in XY X-vs-Y mode and remaps across column inserts/deletes while keeping identical bias/LoA.

### F6: Three-way ANOVA fails with "invalid parameter `three_way_column_count` = 5" after a column is inserted
P3. State: fixed (2026-12-29 maintainer decision), in the guard. Unselected grouped three-way ANOVA now fails with a clear plain-English message naming the 4-column requirement, actual column count, and remediation; explicitly selecting 4 columns keeps the analysis working across column inserts.

### F7: A curve fit on a variables table changes its control group
P1, `remap_analysis.rs` and `crates/doc/src/analysis/level_numbering.rs`. Smallest case: a fit with one group column and contrasts against Vehicle. Inserting a column, reordering the levels or excluding Vehicle compared against Low or High instead. Constants fixed per curve moved in the same way. State: fixed for fits with one response column; the numbers now follow the names, and an excluded control is named. Fits with several response columns still count by position.

### F8: Row t tests without a selection change columns when one is inserted before them
P1, `remap_analysis.rs`. Smallest case: grouped table Ctl and Trt, `table.insertColumn` at 0, then fill it: "New vs. Ctl". State: fixed.

### F9: A curve fit of some of the curves changes which curves it uses
P1, `remap_analysis.rs`. On a variables table with a group column, `selected_data_sets` counts curves, but the edit renumbers it as columns, and level reorders do not move it. Smallest case: `mv_group_columns` [1], `selected_data_sets` [0, 1, 2], contrasts against Vehicle. `table.insertColumn` at 1 replaces "Lower - Vehicle" by "Upper - Vehicle"; at 0 it removes every contrast. Reordering the levels has the same effect. Found by the reviewer, reproduced. State: open, not in the guard.

### F10: A curve fit with two response columns changes its control group
P1, `crates/engine/src/group_refs.rs`. Smallest case: `mv_y_columns` [0, 5], contrasts against curve 0. After reordering the levels, "Response, Vehicle" is replaced by "Response, Upper" as control. Excluding every Vehicle value makes Lower the control, without a warning. Found by the reviewer, reproduced; the exclusion case is new. State: open, not in the guard.

### F11: Row t tests on single columns change their halves when a column is added at the end
P1, `remap_analysis.rs`. Smallest case: column table with four columns, `multiple_row_t_tests` without a selection. It compares columns 1 and 2 with 3 and 4. Adding and filling a fifth column gives other groups, and the smallest *P* goes from 0.364 to 0.355, and to 0.186 after a sixth. Both sides are only called "Group A vs. Group B", so the change is not visible. Found by the reviewer, reproduced. State: open, not in the guard.

### F12: Changing the group column of a curve fit silently changes its control
P2, `analysis.updateParams`. A fit by Dose with Vehicle as control becomes a fit by Site with North as control when `mv_group_columns` is set to [4]. ANCOVA and Kaplan-Meier refuse this (reviewer's statement, not checked). Found by the reviewer, reproduced. State: open.

### F13: A curve fit whose control group is excluded still counts as up to date
P3. The contrasts disappear, and only the checklist says why. Found by the reviewer, reproduced. State: fixed (2026-12-29 maintainer decision), in the guard. The fit stays valid (`UpToDate`) for the remaining curves and surfaces a prominent warning naming the excluded control group in the checklist (`ChecklistStatus::Warn`), both primary tab footnotes, and the methods report.

### F14: An excluded control column is reported by number only
P3. One-way ANOVA, repeated-measures ANOVA and Friedman fail with "invalid parameter `control_column` = 1". The failure is right, but the message does not name the column. A group with a single value gives "invalid parameter `group_n` = 1", which names nothing either. The same holds for reference levels of GLM and Cox (`reference_levels` = 1), planned pairs (`selected_pairs` = 3), Kaplan-Meier, ROC and normalisation (seen by an agent). Found by the reviewer, reproduced. State: open.

### F15: A bracket stored on a graph of a variables table points at other groups when a column is inserted
P3, `crates/engine/src/cmd/table/convert/remap_graph.rs`. The bracket stores level numbers, which the edit renumbers as columns: "Middle and Vehicle" becomes "Upper and Vehicle". First recorded as P1, corrected at 12:00: such a graph never draws the bracket ("target group not plotted"), so no wrong figure results today. State: open.

### F16: Analyses of a transposed copy compare other groups after the rows are sorted
P1. The rows of the source are the columns of the copy, and the edit does not renumber them. Smallest case: one-way ANOVA on a `transpose` result with Topaz as control; `table.sortRows` by row title makes Mica the control. Inserting a row at the top does the same. The command only warns that settings "could not be automatically remapped", and does not say which analysis changed. State: open, not in the guard.

### F17: Group names that contain " | " break the numbering of curve fits by two group columns
P1, rare. With levels "A | B" and "A" in one column and "B | C" and "C" in the other, reordering the levels changes the control of the fit. Kaplan-Meier and two-way ANOVA on the same table are right. Suspected by the reviewer, proven here. State: open, not in the guard.

### F18: A fitted equation shown on a graph switches to another group's curve
P1, `remap_graph.rs`. For a curve fit by group, the equation stores the curve number, which the edit renumbers as a column, and level reorders do not move it. Smallest case: equation of Lower (`data_set_index` 1), drawn as "Y = -0.0043 X + 15.19". After `table.insertColumn` at 0 the graph draws Middle's "Y = -0.0102 X + 13.03"; after a level reorder, Vehicle's. State: open, not in the guard.

### F19: A graph shows the *P* value of another pair when its result is frozen and a column is inserted
P1, `remap_graph.rs`. The bracket follows its columns, but the frozen result keeps the old numbers, and the *P* value is looked up by number. Smallest case: column table, frozen one-way ANOVA with Bravo as control, bracket Bravo-Delta (*P* = 0.3590). After `table.insertColumn` at 2 the graph draws "P = 0.0001" over Bravo-Delta, which is the value for Bravo-Echo. With a frozen Tukey result, a bracket with *P* < 0.0001 shows 0.3930. The only warning is that the result is outdated. Inserting at 0 can also remove the bracket. Grouped tables are right. State: fixed after the run, in the guard. The numbers of the pairs, values and curves inside a frozen result now move with the columns; the values stay. Not covered: converting a table so that a column becomes X leaves a frozen result as it was, which an existing test requires (see F24).

### F20: A Monte Carlo result follows another column when one is inserted
P1, `remap_analysis.rs`. `tracked_scalars[].data_set_index` is never renumbered. Smallest case: XY table, regression on a random sample, tracked value "Bravo slope" with the rule "greater than 2". After `table.insertColumn` at 0 it measures Alfa, still under the name "Bravo slope", and the hit rate goes from 100% to 0%. Inserting at 1 makes it fail instead. Suspected by the blind searcher, proven here. State: open, not in the guard.

### F21: Unfreezing a transformed copy before the analyses built on it makes them compare other columns
P1, `convert/mod.rs`. Smallest case: freeze a log copy and the t test on it (Bravo-Delta), insert a column at 0, unfreeze the copy, then the t test: it compares Alfa with Carla, without a warning. Unfreezing in the other order, or freezing only one of them, is right. State: open, not in the guard.

### F22: Unfreezing a transformed copy after the rows were sorted changes the control row
P1, `convert/mod.rs`. Smallest case: two-way ANOVA on a log copy of a grouped table with Topaz as control. Freeze the copy, sort the table by row title, unfreeze the copy: Mica is the control, without a warning. The code says that rows "have no identity to match, so they are only reported", but it reports only formatted points on graphs. State: open, not in the guard.

### F23: MANOVA and stratified tables without chosen columns take in a new column
P2, `spec_build.rs` (`persist_default_mv_columns` stores the default columns for other analyses, not for these). State: fixed (2026-12-29 maintainer decision), in the guard. MANOVA, Cochran–Mantel–Haenszel, and Competing Risks now persist their inferred default MV columns at creation so inserting or filling new columns leaves results unchanged.

### F24: Converting a table can change what an analysis compares
P1, `convert/`. State: fixed (2026-12-29 maintainer decision), in the guard. Table archetype conversions now remap unfrozen dependent analyses accurately by named column/group or mark incompatible analyses `Failed` clearly (never silently switching regression variables or ANOVA control groups, while preserving the F19 frozen-snapshot invariant).

### F25: "Apply Pipeline From" matches columns by position, except on variables tables
P2, `crates/engine/src/cmd/table/convert/col_plan.rs`, `between_same_kind_sheets`. State: fixed (2026-12-29 maintainer decision), in the guard. Both `sheet.applyPipeline` and `table.importCsv` (`replace: true`) on non-MV tables now match columns by unique title first and fall back to positional matching only for unmatched slots with explicit typed warnings naming remapped/added columns.

### F26: Chosen cell pairs on a pivoted copy move when the row levels are reordered
P1. Smallest case: `select_and_transform` to a grouped table (Site by Dose), two-way ANOVA on it with `preselected_pairs` [[0, 5], [2, 7]]. Reordering the levels of Site replaces "North:Vehicle and South:Lower" by "North:Lower and South:Vehicle", without a warning. Reordering Dose, the columns, is right. State: open, not in the guard.

### F27: Merging two groups makes analyses of a pivoted copy compare other groups
P1. Smallest case: `select_and_transform` to a column table by Dose, t test of Vehicle and Middle. `table.recodeLevels` of Lower to Middle makes it compare Vehicle with Upper, and a bracket on the copy's graph moves in the same way, without a warning. Merging changes the groups themselves, so the rule of this class does not name it, but Middle still exists. State: open, not in the guard.

F28 to F48 were found by two agents that searched at the same time. Unless an entry says otherwise, each was reproduced with a separate probe and occurs in the same way on `main`. All are open and none is in the guard. "Column table" means Alfa, Bravo, Carla, Delta; "insert at 0" means a new first column.

### F28: A number quoted from a result switches to another group
P1, `remap_analysis.rs` (`hook_references_sheet` handles only column titles) and `remap_graph.rs`. This covers `{{result:…}}` in graph text, fixed fit parameters and normalisation values taken from another result. Smallest case: the text "Bravo mean {{result:ds:1:mean}}" is drawn as "Bravo mean 14.5433"; after an insert at 0 as "Bravo mean 18.1576", which is Alfa's mean. A fit of Delta with Bravo's slope (1.7380) then uses Alfa's (1.1521). A level reorder does the same to curves by group. After an insert at 1 the graph shows the raw `{{result:ds:1:mean}}`. State: fixed after the run, in the guard, for values numbered by column (also through transformed copies) and by group (curve fits with one response, competing risks, two-group tests with a chosen group column; Kaplan-Meier uses the same code but has no case for a level reorder). Still open: a level reorder with several responses in one fit, or with group names that contain " | " (F17).

### F29: Analyses of a selected copy compare other groups when a column is inserted
P1, `convert/mod.rs`, `transform_output_source_columns`. Smallest case: `select_and_transform` to a column table without a selection, one-way ANOVA with Bravo as control. Insert at 0: Alfa is the control. The command warns only that analyses "could not be automatically remapped", not that the control changed.

### F30: Analyses of an extracted result table switch column
P1, probably `convert/mod.rs`, `remap_result_and_graph_dependents`. Smallest case: extract the summary of descriptive statistics, describe its column Bravo, insert at 0 and fill the new column. The mean goes from 8.910 to 10.035, which is Alfa's.

### F31: A linked cell of a result table shows another group
P1, `structure.rs`, `shift_outbound_live_links_on_insert_column` (follows only links to the edited table itself). Smallest case: a cell linked to Bravo's mean shows 14.543; after an insert at 0 and filling it, 17.980, which is Alfa's.

### F32: Sorting a table changes which rows a linked part of it shows
P1, `sort_rows.rs`. Smallest case: a table linked to the rows Quartz and Topaz. After a sort by row title, its row "Quartz" holds Agate's values (Alfa 15.990 becomes 19.765), without a warning. State: confirmed (2026-12-29 maintainer decision) — partial-row live links stay range-based on sort and emit an explicit warning.

### F33: A linked table split by group changes the order of its groups after a sort
P1, function not traced. Smallest case: a variables table linked with `unstack_group_column` into columns A to D, one-way ANOVA with A as control. Sorting the source in descending order puts Upper in A, where Vehicle was: B against A goes from 3.254 to -2.674.

### F34: Renaming a level brings excluded rows back into a linked table
P1, `multivariate.rs`, `exec_recode_levels`. Smallest case: a link with the filter `[Dose] == "Middle"` for rows to leave out. Renaming Middle to Amber takes N from 24 to 32, without a warning.

### F35: Formulas in a copy of a copy do not follow renames
P1, `multivariate.rs` and `titles.rs` (only direct copies are updated). A filter `[Dose] != "Middle"` in the second copy lets Middle back in once it is renamed (N 24 becomes 32). After the names Age and Weight are swapped, `[Weight] * 2` uses the other column (mean 137.7 becomes 81.7).

### F36: Residual plots show the first column of the result, whichever it is
P1, probably `crates/chart/src/multivariate_layout/diagnostics`. After an insert at 0, the residual plot of a linear regression is empty; once the new column is filled, it shows that column instead of Alfa. Without any edit, a regression of Bravo alone draws the same plot as one of all columns, and by the agent's count these are Alfa's residuals. Q-Q plots do the same (seen by the agent only).

### F37: Colours and legend names on a graph of a result move to another group
P1, `convert/mod.rs`, `remap_result_and_graph_dependents`. Smallest case: a graph made from a Kaplan-Meier result, with the second curve (Bravo) renamed "MY SECOND" in the legend. After an insert at 0, Alfa's curve has that name. A graph made from the data table stays right.

### F38: A blank row changes a baseline taken from the first and last rows
P1, function not traced. Smallest case: XY table, `remove_baseline` with `OlsLinearWithX` over the first 2 and last 2 rows. A blank row inserted at the top counts as one of them: Alfa's first value goes from -0.653 to -0.080, without a warning.

### F39: A result table placed on a graph shows another comparison
P2, `remap_graph.rs`. It stores the row number. Smallest case: Tukey's test with the row "Bravo vs. Delta" on a graph (adjusted *P* 0.3693). After an insert at 0 and filling it, the graph shows "Alfa vs. Bravo" (0.0197). P2 because the label changes too.

### F40: A graph of two tables names the second table's groups after the first
P2, function not traced. The legend for the columns E1 to E4 of a second table reads Alfa, Bravo, Carla, Delta, even before any edit; an insert shifts it once more. Evidence: the agent's printed drawing; not repeated separately.

### F41: A pinned label on a volcano plot disappears when its row is renamed
P3, function not traced. The pinned label "Topaz" is not drawn after the row becomes Zinc, and nothing says so. Evidence: the agent's printed drawing; not repeated separately.

### F42: A formula typed before a column is inserted overwrites measured data
P1, `crates/ui-egui/src/egui_shell/trailing_studio/mv_formula.rs`. Steps in the app: variables table, "+ New" in the inspector, type `[Response] * 2`, then insert a column before Dose. The button "Add Calculated Column" now reads "Apply Formula", and clicking it replaces the measured column Weight by the formula. One undo brings it back. Repeated by running the agent's click test again. State: fixed after the run, with a click test in `data_table_integrity.rs`. The draft stays with its variable, and "+ New" stays new.

### F43: The Passing-Bablok dialog names the wrong columns
P1, `crates/ui-egui/src/egui_shell/stats_modals/nested_row_t.rs`. The chips count from the first Y column, the settings from X. For an analysis of X against Alfa the dialog shows "Ref X: Alfa" and "Method Y: Bravo" as chosen, even before any edit; after an insert at 0, "Ref X: New". Choosing "Ref X: Alfa" then compares New with Alfa. Repeated by running the agent's click test again.

### F44: The methods report puts column names at the wrong numbers
P2, `crates/methods-report/src/results.rs` and `describe_models.rs`. For a fit by group it says "Slope [Response]" for Vehicle's slope and, after an insert at 0, "Slope [New]". Kaplan-Meier medians are named in the same way. For Passing-Bablok it says "Bravo against Alfa" for X against Alfa. Wrong even before any edit.

### F45: Curves of a fit by group are offered under table column names
P2, `crates/ui-egui/src/egui_shell/graph_modals/insert_equation.rs`. Insert Model Equation offers Response, Dose and Age for the curves Vehicle, Lower and Middle. The footnote and the report name the control only as "dataset index 0" and "dataset 1".

### F46: The Kaplan-Meier dialog cannot be confirmed after a level reorder
P2, `crates/ui-state/src/dialogs_canvas/edit_params/state_sync.rs`, `dunnett_control_error`. It compares a group number with the number of columns. With 8 groups on 6 columns, OK is disabled with "Control column 7 is out of range for the source table." The analysis itself is right. Evidence: the agent's printed output and the code.

### F47: Nested ANOVA fails on a blank column without naming it
P3, probably `crates/stats-anova/src/nested.rs`. Same message as in F2, "input dataset contains no valid observations"; the fix of F2 did not include it. Evidence: the agent's printed output.

### F48: The dialog shows a chosen pair as a number when its group is excluded
P3, `crates/ui-egui/src/egui_shell/stats_modals/factorial_mv.rs`. "Topaz / Carla" becomes "Cell 7". Evidence: the agent's printed output.

### Seen, but not counted as faults
- Glass's Delta uses the first group's SD, so a level reorder changes its value (-0.223 becomes 0.245). The result names the group.
- An estimation plot always compares with the first filled column, so a new first column becomes the reference. The axis names it.
- Normalising to the first or last row uses another row after a sort, without a warning.

### Suspected, not proven
- The picker for numbers from results, and the controls for role, level order and recoding beside the formula, seem to use the same stored positions as F45.
- Simulation means and plotted distributions take numbers in the same way as F28. The fix of F28 covers them too, but no case tests it.

## Final report

```text
IMPROVEMENT RUN 2026-12-28 · class table-edits
Started / deadline / ended: 11:07 / 13:07 (first 12:07, extended by the user) / 12:38
Result: Editing a table's layout can still silently change what is compared: 5 faults are fixed, 42 are recorded and open.
Guard: layout_edits_keep_what_* in table_edit_invariants.rs (11 tests) · every single edit and 12 random sequences of 4 per table · 33 s
Proof on old code: 7 of 7 known bugs caught · missed: none
Found today: 47, by severity P1 30, P2 8, P3 9 · fixed 5 · left 42
Blind search: 3 violations in 6 minutes (F3, F7, F8), all fixed. Two later agents added F28 to F48.
Checks: cargo xtask ci quick: passed, 1,617 tests, 352 s, on the last code change (16a7df3c3). Not run: hosted CI, the full local CI, tests of dependent crates, R and NIST comparisons, a check of the fixes by hand in the app.
Pull request: https://github.com/HauserGroup/curvebook/pull/707 (draft, based on docs/improve-goal)
Decisions for you:
  1. Which open findings first? Suggested: F19, F28, F42.
  2. F5: may Bland-Altman compare X with a Y column that is not the first?
  3. F6: should three-way ANOVA skip a blank fifth column, or only say so clearly?
  4. Trend test: should a blank level still take up a place in the scores, as now?
  5. F13: if the control curve is excluded, should the fit fail, or only drop the contrasts, as now?
  6. Repeated-measures ANOVA and Friedman now skip blank columns, like one-way ANOVA. Keep that?
  7. F23: should MANOVA and stratified tables store their default columns?
  8. F24: does table conversion belong to this class?
  9. F25: should pipelines and imports match columns by title instead of position?
Not done: the 42 open findings; two started fixes (F9 in part, F11) were dropped when the run became findings only. F40, F41 and F46 to F48 were not reproduced separately. Page layouts were not searched, and two suspicions remain.
Next class: import-fidelity
```
