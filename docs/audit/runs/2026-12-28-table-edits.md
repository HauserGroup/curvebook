# 2026-12-28 · table-edits

**Now:** step 4 of 6, searching without fixing · updated 11:51 · deadline 13:07 (extended by the user)
**So far:** guard proven (7 of 7 known bugs) · 7 found, 5 fixed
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

## Final report
