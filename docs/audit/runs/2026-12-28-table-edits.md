# 2026-12-28 · table-edits

**Now:** step 4 of 6, fixing F1 · updated 11:29 · deadline 12:07
**So far:** guard proven (7 of 7 known bugs) · 2 found, 0 fixed
**Decisions for you:** none yet

## Log
- 11:07 Started, 1 hour. `main` (`86dfa7eb3`) is green. No earlier runs are open.
- 11:08 Branched from `docs/improve-goal`, not `main`, because `GOAL.md` and `classes.md` are not on `main` yet.
- 11:14 Guard written: one table per type with about 45 analyses and graphs. After each layout edit, every named comparison, number and series must be the same.
- 11:24 On `2b4a344b1` the guard catches CB-1640, CB-1641, CB-1642 and CB-1643 (4 tests fail, 20 results; 22 s).
- 11:28 On `a15b25938` it catches CB-2106, CB-2107 and CB-2118 (5 tests fail). It also hits a crash there (`posthoc/mod.rs:169`, index out of bounds) that today's code does not have.
- 11:29 F1 and F2 found in today's code.

## Findings

### F1: Passing-Bablok compares another column after a column is inserted in an XY table
P1, `crates/engine/src/cmd/table/convert/remap_analysis.rs`. XY tables number the X column 0 and the Y columns from 1, but the edit renumbers them as if the first Y column were 0. Smallest case: XY table with Y columns Alfa and Bravo, `x_column` 0 and `y_column` 2, `table.insertColumn` at 0. The regression reads the new column instead of X. State: open.

### F2: A blank column stops repeated-measures ANOVA, Friedman and XY ANCOVA with a message that names nothing
P3. "input dataset contains no valid observations". Ordinary one-way ANOVA, two-way ANOVA and Kaplan-Meier skip a blank column. State: open.

## Final report
