# 2026-12-28 · table-edits

**Now:** step 4 of 6, searching without fixing · updated 11:55 · deadline 13:07 (extended by the user)
**So far:** guard proven (7 of 7 known bugs) · 16 found, 5 fixed, 11 open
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
P3. One-way ANOVA, repeated-measures ANOVA and Friedman fail with "invalid parameter `control_column` = 1". The failure is right, but the message does not name the column. Found by the reviewer, reproduced. State: open.

### F15: Significance brackets on a graph of a variables table move to other groups when a column is inserted
P1, `crates/engine/src/cmd/table/convert/remap_graph.rs`. The bracket stores level numbers, which the edit renumbers as columns. Smallest case: column graph of a variables table, bracket "Middle and Vehicle" from ANCOVA or Kaplan-Meier, `table.insertColumn` at 1: the bracket now spans "Upper and Vehicle". Inserting at 0, or any bracket from a two-way ANOVA or a t test, leaves a bracket that matches no comparison. State: open, not in the guard.

### F16: Analyses of a transposed copy compare other groups after the rows are sorted
P1. The rows of the source are the columns of the copy, and the edit does not renumber them. Smallest case: one-way ANOVA on a `transpose` result with Topaz as control; `table.sortRows` by row title makes Mica the control. Inserting a row at the top does the same. The command only warns that settings "could not be automatically remapped", and does not say which analysis changed. State: open, not in the guard.

### F17: Group names that contain " | " break the numbering of curve fits by two group columns
P1, rare. With levels "A | B" and "A" in one column and "B | C" and "C" in the other, reordering the levels changes the control of the fit. Kaplan-Meier and two-way ANOVA on the same table are right. Suspected by the reviewer, proven here. State: open, not in the guard.

## Final report
