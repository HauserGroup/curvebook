# 2026-12-28 · table-edits

**Now:** step 4 of 6, searching without fixing · updated 12:22 · deadline 13:07 (extended by the user)
**So far:** guard proven (7 of 7 known bugs) · 26 found, 5 fixed, 21 open
**Decisions for you:** 1. F5 · 2. F6 · 3. trend test and blank levels (see Findings)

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

## Findings

### F1: Passing-Bablok compares another column after a column is inserted in an XY table
P1, `crates/engine/src/cmd/table/convert/remap_analysis.rs`. XY tables number the X column 0 and the Y columns from 1, but the edit renumbered them as if the first Y column were 0. Smallest case: XY table with Y columns Alfa and Bravo, `x_column` 0 and `y_column` 2, `table.insertColumn` at 0. The regression reads the new column instead of X, and fails until that column has data. State: fixed.

### F2: A blank column stops repeated-measures ANOVA, Friedman and XY ANCOVA with a message that names nothing
P3, "input dataset contains no valid observations". State: fixed. Repeated-measures ANOVA and Friedman now skip a blank column when all columns are analysed, as ordinary one-way ANOVA is documented to do. ANCOVA counts its groups by position, so it still fails, but names the blank group.

### F3: ROC analysis of the first two columns moves to other columns when one is inserted before them
P1, same file. Smallest case: columns Alfa and Bravo, ROC without a selection, `table.insertColumn` at 0, then fill the new column. State: fixed; the original columns are stored when they move.

### F5: Bland-Altman of X against the first Y column fails when a column is inserted before that Y column
P3, "requested column index 1 does not exist". The setting can only mean "X against the first Y column". State: open, strict expected failure. It no longer breaks when a column is inserted elsewhere.

### F6: Three-way ANOVA fails with "invalid parameter `three_way_column_count` = 5" after a column is inserted
P3. The analysis needs exactly four columns, but the message does not say so. State: open, strict expected failure.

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
P3. The contrasts disappear, and only the checklist says why. Found by the reviewer, reproduced. State: open; see the decisions.

### F14: An excluded control column is reported by number only
P3. One-way ANOVA, repeated-measures ANOVA and Friedman fail with "invalid parameter `control_column` = 1". The failure is right, but the message does not name the column. A group with a single value gives "invalid parameter `group_n` = 1", which names nothing either. Found by the reviewer, reproduced. State: open.

### F15: A bracket stored on a graph of a variables table points at other groups when a column is inserted
P3, `crates/engine/src/cmd/table/convert/remap_graph.rs`. The bracket stores level numbers, which the edit renumbers as columns: "Middle and Vehicle" becomes "Upper and Vehicle". First recorded as P1, corrected at 12:00: such a graph never draws the bracket ("target group not plotted"), so no wrong figure results today. State: open.

### F16: Analyses of a transposed copy compare other groups after the rows are sorted
P1. The rows of the source are the columns of the copy, and the edit does not renumber them. Smallest case: one-way ANOVA on a `transpose` result with Topaz as control; `table.sortRows` by row title makes Mica the control. Inserting a row at the top does the same. The command only warns that settings "could not be automatically remapped", and does not say which analysis changed. State: open, not in the guard.

### F17: Group names that contain " | " break the numbering of curve fits by two group columns
P1, rare. With levels "A | B" and "A" in one column and "B | C" and "C" in the other, reordering the levels changes the control of the fit. Kaplan-Meier and two-way ANOVA on the same table are right. Suspected by the reviewer, proven here. State: open, not in the guard.

### F18: A fitted equation shown on a graph switches to another group's curve
P1, `remap_graph.rs`. For a curve fit by group, the equation stores the curve number, which the edit renumbers as a column, and level reorders do not move it. Smallest case: equation of Lower (`data_set_index` 1), drawn as "Y = -0.0043 X + 15.19". After `table.insertColumn` at 0 the graph draws Middle's "Y = -0.0102 X + 13.03"; after a level reorder, Vehicle's. State: open, not in the guard.

### F19: A graph shows the *P* value of another pair when its result is frozen and a column is inserted
P1, `remap_graph.rs`. The bracket follows its columns, but the frozen result keeps the old numbers, and the *P* value is looked up by number. Smallest case: column table, frozen one-way ANOVA with Bravo as control, bracket Bravo-Delta (*P* = 0.3590). After `table.insertColumn` at 2 the graph draws "P = 0.0001" over Bravo-Delta, which is the value for Bravo-Echo. With a frozen Tukey result, a bracket with *P* < 0.0001 shows 0.3930. The only warning is that the result is outdated. Inserting at 0 can also remove the bracket. Grouped tables are right. State: open, not in the guard.

### F20: A Monte Carlo result follows another column when one is inserted
P1, `remap_analysis.rs`. `tracked_scalars[].data_set_index` is never renumbered. Smallest case: XY table, regression on a random sample, tracked value "Bravo slope" with the rule "greater than 2". After `table.insertColumn` at 0 it measures Alfa, still under the name "Bravo slope", and the hit rate goes from 100% to 0%. Inserting at 1 makes it fail instead. Suspected by the blind searcher, proven here. State: open, not in the guard.

### F21: Unfreezing a transformed copy before the analyses built on it makes them compare other columns
P1, `convert/mod.rs`. Smallest case: freeze a log copy and the t test on it (Bravo-Delta), insert a column at 0, unfreeze the copy, then the t test: it compares Alfa with Carla, without a warning. Unfreezing in the other order, or freezing only one of them, is right. State: open, not in the guard.

### F22: Unfreezing a transformed copy after the rows were sorted changes the control row
P1, `convert/mod.rs`. Smallest case: two-way ANOVA on a log copy of a grouped table with Topaz as control. Freeze the copy, sort the table by row title, unfreeze the copy: Mica is the control, without a warning. The code says that rows "have no identity to match, so they are only reported", but it reports only formatted points on graphs. State: open, not in the guard.

### F23: MANOVA and stratified tables without chosen columns take in a new column
P2, `spec_build.rs` (`persist_default_mv_columns` stores the default columns for other analyses, not for these). MANOVA of three numeric columns includes a fourth as soon as it is filled (Pillai's trace 1.129 becomes 1.148) and fails for as long as a blank column exists anywhere. A Mantel-Haenszel test uses a new text column filled in first place as its exposure: *P* goes from 1.00 to 0.27. Competing risks fails while the first column is blank, but recovers. State: open; it was listed as a known gap.

### F24: Converting a table can change what an analysis compares
P1, `convert/`. Table conversion is not named in the rule of this class, so this may belong to another one. XY to variables table: a regression of Bravo and Delta on X becomes a regression of Delta on Bravo (slope 0.81 instead of 1.66 and 1.35). Column to XY: an ANOVA on a selection of columns gets Echo as control instead of Bravo. Neither result is marked as failed. State: open.

### F25: "Apply Pipeline From" matches columns by position, except on variables tables
P2, `crates/engine/src/cmd/table/convert/col_plan.rs`, `between_same_kind_sheets`. A code comment says this is intended. If the target has one more column at the front, a control named Bravo becomes Alfa, a t test of Bravo and Delta becomes Alfa and Carla, and nothing says so. Variables tables are matched by title and come out right. State: open; see the decisions.

### F26: Chosen cell pairs on a pivoted copy move when the row levels are reordered
P1. Smallest case: `select_and_transform` to a grouped table (Site by Dose), two-way ANOVA on it with `preselected_pairs` [[0, 5], [2, 7]]. Reordering the levels of Site replaces "North:Vehicle and South:Lower" by "North:Lower and South:Vehicle", without a warning. Reordering Dose, the columns, is right. State: open, not in the guard.

### F27: Merging two groups makes analyses of a pivoted copy compare other groups
P1. Smallest case: `select_and_transform` to a column table by Dose, t test of Vehicle and Middle. `table.recodeLevels` of Lower to Middle makes it compare Vehicle with Upper, and a bracket on the copy's graph moves in the same way, without a warning. Merging changes the groups themselves, so the rule of this class does not name it, but Middle still exists. State: open, not in the guard.

## Final report
