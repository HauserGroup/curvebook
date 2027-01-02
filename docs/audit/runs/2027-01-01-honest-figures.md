# 2027-01-01 · honest-figures

**Now:** finished. The maintainer answered all seven decisions on 2027-01-02, and the five that needed code are built in a second pull request
**So far:** guard proven (18 of 18 known bugs) · 38 found, 38 fixed
**Decisions for you:** none open. The answers are at the end of this file

Scope: surfaces, commands, schemas and UI added or changed in `v0.5.0..HEAD` first.

## Log
- 18:06 Started (`Fri Jan  1 18:06:06 CET 2027`). Deadline 22:06 (4 hours).
- 18:07 `origin/main` is `00356144e`. CI on `main` is red ([run 53167924060](https://github.com/HauserGroup/curvebook/actions/runs/53167924060)): rustdoc links to private items in `curvebook-math`. Unrelated, not touched.
- 18:07 No open `bugfix/run-*` pull requests. Created the run worktree and proof worktrees at `2b4a344b1` and `ce0a6c415`.
- 18:31 First full guard runs on today's code.
- 18:39 Guard mistakes removed: 12 of 16 tests pass on today's code.
- 18:41 Proof run on both old commits: 14 of 18 known bugs caught.
- 18:42 Added cases for the missed bugs: 10 of 16 tests pass on today's code. The proof has not been repeated with them.
- 18:43 The user asked to commit and push everything as it is, with a handoff.
- 18:45 The user stopped the run. Removed the two proof worktrees and this run's build folders.
- 18:46 Taken over by a new session with a new limit of 4 hours from the maintainer. Deadline 22:46.
- 18:47 Merged `origin/main` (`72f1a6f2e`) into the branch: 5 newer commits, no conflicts. New proof worktrees at both old commits.
- 18:49 The repaired guard builds on all three commits. Overlap check (CB-1539) fixed: it accepts both issue codes.
- 18:50 Four tests on each old commit had died on the option `grouped.aligned_dot`, which those commits lack. That proves nothing, so the proof copies use `grouped.interleaved` instead.
- 18:52 Proof complete: 18 of 18 known bugs caught. The figure "mv groups with line" had never drawn a line; it now does and catches CB-1541.
- 18:54 Sorted the open items. Guard mistakes: the centre of a triangle symbol, and a marker that shares its key with its own line (intended by `merge`). Real: F7 and F8.
- 19:04 Fixed F1 to F8. The guard now also compares the typed numbers with the warnings, which showed F9 (a violin cut off without a warning); fixed too. Guard: 16 of 16 tests pass. Suites of `chart`, `chart-core`, `text` and `engine`: all pass.
- 19:15 Put 24 more graph kinds and variants through the crop check (146 cases): area fill, XY bars, right axis, fitted curves, stacked, contingency, nested and all diagnostic plots with axes. Found and fixed F10 to F14. Suites of `chart`, `chart-core`, `text` and `engine`: all pass.
- 19:21 Added six more axis scales to the crop check (756 cases, no fault) and a check of violin widths. Found and fixed F15: a cropped violin was drawn up to three times too wide.
- 19:41 A new check reads all text in 116 figures of every kind, and in figures with long names, small pages and short axes: on the page, not over other text, enough contrast. Found and fixed F16 to F21. The worst (F16): with default settings, three long group names were cut off or covered by the legend. Suites of `chart`, `chart-core`, `text` and `engine`: all pass.
- 19:45 The guard is registered in `core_suite/main.rs`, and all 23 tests pass. Proof repeated with the extended guard: 18 of 18 known bugs caught. Removed the temporary runner. Merged `origin/main` (`aff264d12`, CI green).
- 20:07 The blind searcher found a violation in its first 9 minutes, and 10 in all (F25 to F34, plus dark paper, which is a decision). The guard had a gap: it looked for lost points and means, not for cut bars, error bars and curves. Closed with a new rule over all families (`cut_data.rs`).
- 20:07 My own search added F22 to F24: graph families that the guard had not covered with incomplete rows, many rows or negative values. Suites pass: engine 849, chart 392 + 45, chart-core 232, text 145. First `cargo xtask ci quick` stopped because `shellcheck` and `actionlint` are not installed here; it runs again with both in a temporary folder.
- 20:16 The reviewer found four faults that this branch had introduced, all reproduced and fixed: (1) a grouped figure lost its legend when rows and columns have the same names, so nothing explained the colours; (2) numbers on wide Log2 and Ln axes got 8 or 9 decimals; (3) messages about stacked bars gave the height of the stack as the value of the group; (4) broken plurals. Thinning could also drop the "0" on an axis. Four new guard tests fail without these fixes. Two older faults became F35 and F36.
- 20:28 Two more faults from the review are reproduced: names run off the page in contingency and estimation plots (F37, fixed) and the names of very many groups overlap (F38, left for a decision). The first fix for F37 cut off axis titles, which was visible only in the drawn figures, and broke four older tests. The second one keeps every word, and no older test was changed. Suites pass: engine 855, chart 392 + 45, chart-core 232, text 145.
- 20:29 Proof repeated with the final guard (38 tests, about 7 s): all tests that catch the 18 known bugs still fail on the old commits. The class entry is written, with the state `partial`, because names of very many rows or groups still overlap. `cargo xtask ci quick` is running on `eab49eaa9`.
- 20:30 Ran the final guard on untouched `main` (`aff264d12`): 25 of 38 tests fail there, and all 38 pass on this branch.
- 20:39 `cargo xtask ci quick` passes on `eab49eaa9` in 641 s: policy, clippy, and 8745 + 208 tests, 0 failures, 12 skipped by their own settings. Merging `origin/main` (`e3d8eb90c`, one commit to the build tools) and handing over.
- 20:43 Draft pull request opened: https://github.com/HauserGroup/curvebook/pull/876. On the merged code `cargo xtask ci policy`, the guard and 191 `xtask` tests pass. Removed the proof and review worktrees and the build folders of this run. Run ended.

## Handoff (18:43 to 18:45, kept as written)

Outdated: everything listed here was done after 18:46, see the log.

**State.** Work in progress: no production code is changed, and no pull request is open. The guard is in `crates/engine/tests/core_suite/honest_figures/`. It is not registered in `core_suite/main.rs`, because it still fails. `crates/engine/tests/hf_scratch/main.rs` is a temporary runner:

```bash
cargo test --offline --locked -p curvebook-engine --test hf_scratch -- --skip dump
```

On today's code this gives 10 passed and 6 failed in about 12 s.

**Proof** (18:41 version of the guard; `grouped.aligned_dot` replaced by `grouped.interleaved`, which the old commits have):

| Commit | Caught | Not caught |
|---|---|---|
| `2b4a344b1` | CB-1540, 1710, 1711, 1712, 1716, 1717, 1733, 1734, 1744, 1746, 1851 | CB-1539, 1541, 1743 |
| `ce0a6c415` | CB-2009, 2019, 2020 | CB-2022 |

- CB-1539: the page overlap test looks for the code `inlay_overlap`, but a legend over data gives `inlay_overlaps_data`. This is also why the test fails today.
- CB-1541, 1743, 2022: cases were added after the proof run (window 0-10 and 60-100, data set "wide spread", marker-and-line series). Not yet run on the old commits.

**Candidate findings on today's code** (seen in guard output; no separate smallest case yet, so no `F` numbers):
1. Bars whose value is off the axis leave a sliver of up to 0.5 pt at the axis edge (column, grouped, multiple variables, horizontal). Start in `render_bar_item_oriented`.
2. A violin whose values are all off the axis draws a median line at the axis edge. Start in `render_violin_obs`, branch `profile.len() < 2`.
3. Before-after points outside the axis are left out without a warning.
4. A histogram curve leaves out bins outside the X axis without a warning.
5. A survival curve loses the visible part of a drop that starts above the percent axis.
6. `ScientificE` tick labels on 1000000 to 1000002 name the wrong value: 1000000.5 reads `1.000000e6`.

**Not sorted yet** (bug or guard mistake):
- Lost lines with "wide spread" data on broken axes (column, multiple variables).
- One raincloud symbol drawn in an axis gap.
- Three shared legend pairs. For red circle and red square the page draws both series as circles, so the legend matches the page, but the chosen square is gone.

**Next:**
1. Fix the overlap code, sort the three items above and repeat the proof.
2. Cover the surfaces added since v0.5.0. None has its own case yet: forest, residual and estimation plots, captions, nested data, point overlays.
3. Number, fix and test the findings, then do steps 5 and 6.
4. Before a pull request: delete `hf_scratch/` and `debug_scene` in `axis_window.rs`, put the limit of 400 printed items in `mod.rs` back to 40, make `axis_window` private, register the module in `core_suite/main.rs`.

**Not run:** `cargo fmt`, clippy, `cargo xtask ci quick`, the existing test suites.

**Left on this machine:** only the run worktree `.cb-worktrees/run-2027-01-01-honest-figures`. To repeat the proof, make new worktrees at the two commits and copy the guard and `hf_scratch/` into them.

## Proof

| Commit | Caught | Not caught |
|---|---|---|
| `2b4a344b1` | CB-1539, 1540, 1541, 1710, 1711, 1712, 1716, 1717, 1733, 1734, 1743, 1744, 1746, 1851 | none |
| `ce0a6c415` | CB-2009, 2019, 2020, 2022 | none |

The four that were missed before:
- CB-1539: `[PAGE_HIDES_OVERLAP]` 6 cases, "the graph reports that its legend covers data, the page does not".
- CB-1541: `[INVENTED_LINE]` mv groups with line on -100 to -20, "54 samples of line drawn where the wide axis has none".
- CB-1743: `[LOST_LINE]` mv groups, "wide spread", on 0-20, 35-60, 75-100: the error bar of a visible mean (12.8) lacks its part near 38.3.
- CB-2022: `[LEGEND_UNDRAWN_STYLE]` 10 cases, "the legend shows a dashed line that the plot does not draw".

## Findings

### F1: a bar whose value is off the axis still leaves a thin line at the axis edge
P3, fixed. Column, grouped and multiple-variables bars, both orientations. Smallest case: a column mean of 30 on an axis from -100 to -20 draws a 0.5 pt bar at -20.

Fixed: `SegmentedAxis::bar_spans` leaves out a segment that the bar only touches at its baseline. Also used for XY and contingency bars.

### F2: a violin whose values are all off the axis draws its median line at the axis edge
P2, fixed. Smallest case: values 25 to 35 on an axis from -100 to -20 draw a median line at -20.

Fixed: nothing is drawn, and a warning names the median.

### F3: before-after points outside the axis disappear without a warning
P2, fixed. Smallest case: pairs around -60 and 30 on an axis from -100 to -20.

Fixed: one warning per group counts the hidden points.

### F4: a histogram curve leaves out bins outside the X axis without a warning
P3, fixed. Smallest case: `hist.curve` with data from 4 to 88 on an X axis from 10 to 60.

Fixed for all three histogram styles. Bars that are cut off at the top of the count axis now give a warning too; before, only the curve and the outline did.

### F5: a survival curve loses the visible part of a drop that starts above the percent axis
P3, fixed. Smallest case: a drop from 40 % to 20 % on a percent axis from 0 to 30 is not drawn between 30 and 20.

Fixed: each plateau and each drop is cut to the axis separately. Standard-error bars that are partly off the axis now keep their visible part.

### F6: scientific tick labels name the wrong value
P2, fixed. Smallest case: `ScientificE` on an axis from 1000000 to 1000002 labels 1000000.5 as `1.000000e6`.

Fixed: labels use six decimals as before, and more only when six would move a label by more than 1 % of the tick distance.

### F7: a group's mean line and error bar disappear without a warning
P2, fixed. Smallest case: values 1, 1, 1, 1, 60 (mean 12.8) on an axis broken from 10 to 40. All points are visible, so nothing tells the reader that the mean is missing.

Fixed: a warning names the group, its summary value and what is missing.

Since 2027-01-02 (decision 2) the visible part of the error bar is drawn, and the warning says which part is missing. A mean at or below zero on a log axis still has no error bar.

### F8: on a page, two series with the same name lose their different looks
P3, fixed. Smallest case: a graph with circles and squares, both labelled "Control". Alone it shows both symbols; on a page both series are circles.

Fixed: the look is kept per name and occurrence, and a symbol that the user chose is never replaced.

### F9: a violin is cut off at the axis without a warning
P2, fixed. Smallest case: a violin without points, values 4 to 98, on an axis from 10 to 60. The same warning as for hidden points now counts the values that are off the axis.

### F10: diagnostic plots drop points outside the axis without a warning
P2, fixed. Residual, homoscedasticity, QQ, actual-against-predicted, residual-against-row, Bland-Altman, volcano, PCA, gap-statistic and estimation plots, and the estimates of a forest plot. Smallest case: a Bland-Altman plot with a Y axis narrower than its differences.

Fixed: one shared warning counts the hidden marks. Bland-Altman also names a limit-of-agreement line that is off the axis.

### F11: a ROC curve is wrong when the axis is cropped or broken
P2, fixed. Points off the axis were skipped and the rest joined. So the curve, its area and the chance line lost their visible ends, and a line was drawn across an axis gap. Smallest case: a ROC curve on an X axis from 0.2 to 0.8.

Fixed: curve, area and chance line are cut at the axis edge, as in XY graphs. The gap-statistic, calibration and residual-against-row lines had the same fault and the same fix.

### F12: an XY bar that is taller than the axis disappears whole
P3, fixed. Column and grouped bars are cut off at the top instead. Smallest case: XY bars of 3 to 42 on a Y axis from 0 to 25.

Fixed: XY bars are cut off too. The warning was there before and stays.

### F13: an estimation plot with two panels ignores the axis limits without saying so
P3, fixed. Plots with three or more groups, standardized effects or horizontal orientation always show all values on automatic linear axes. Smallest case: three groups and a Y axis from 10 to 40 gives the same figure as no limits.

Fixed: a warning says that the limits, scale or breaks are ignored.

Since 2027-01-02 (decision 1) the panel with the values follows the limits, the scale and the breaks of its axis. The panel with the differences stays automatic. Limits of the group axis are still ignored, with a warning, and so are all limits in figures of the old style.

### F14: lines with one end off the axis disappear whole
P3, fixed. In estimation plots the lines that join pairs and the confidence intervals; in PCA plots the loading arrows. Smallest case: a pair of 12 and 31 on an axis from 20 to 40.

Fixed: the visible part is drawn. An arrow whose tip or origin is off the axis is drawn without its head, and a warning counts such arrows.

### F15: a cropped violin is drawn too wide
P2, fixed. In violin and raincloud plots. Smallest case: a violin whose widest part lies off a typed axis range. The part that is left was stretched to the full width: 46 % of its place instead of 14 %.

Fixed: the visible part keeps the width it has in the whole violin.

### F16: long group names are cut off or covered by the legend
P2, fixed. On a page of the usual size (252 × 180 pt) with default settings. Smallest case: three groups called "Treatment arm 1 high dose" and so on. Four causes: the room for slanted names was worked out for 45° when they were then drawn at 60°; it was limited to 52 % of the page; in a horizontal plot it was limited to 42 % and worked out for a smaller text size; a legend below the plot was put on top of the names when the page was too short.

Fixed: the names get the room they need, down to a plot of 40 pt. When there is still no room for both, a legend that only repeats the names on the axis is left out, with the warning `legend_omitted_repeats_axis`. Figures saved with the old style profile are unchanged.

### F17: numbers on a short axis are printed over each other
P3, fixed. Smallest case: values from 1 to 9 on an axis of 40 pt. F3.5 in `docs/figure-design.md` says that such labels are thinned.

Fixed: every second label (or third, and so on) is shown; all tick marks stay. An interval that the user typed is not thinned.

### F18: labels in a PCA plot are printed over each other
P3, fixed. Smallest case: 16 observations. The labels now go through the same routine as those of volcano plots, which was written for both.

### F19: the lower title of an estimation plot runs off the page
P3, fixed. Three or more paired groups at the usual page size: "Paired mean difference (vs. A)" ran off the page and into the title above it. It now takes two lines and, if needed, a smaller size.

### F20: the check before export does not see text on top of other text
P3, fixed. `graph.preflightCheck` promises "overlap readiness", but only looked at tables and legends over data. It now reports `text_overlap`.

### F21: the "k* = 3" label of a gap statistic plot is too faint on tinted paper
P3, fixed. Contrast 2.96 to 1 on the slate paper. The label now gets a darker shade of its colour, as labels at the end of lines already do.

### F22: rows with a blank cell vanish from six plots without a message
P2, fixed. Volcano, Bland-Altman, forest, PCA, dendrogram and gap statistic plots that are drawn straight from a table. Smallest case: 8 rows, one blank cell, the figure shows 7 points and no warning. Now "1 row(s) left out of the figure because a value is missing or excluded". Result sheets already said so.

### F23: the names of a heatmap's rows and columns are printed over each other
P3, fixed on 2027-01-02. In the first version, column names that do not fit side by side became slanted or vertical, but row names (from about 25 rows on a standard page) and very many column names still overlapped. Leaving out some of the names fixes it, but two older tests expect every name (`delta_heatmap_truncation_never_silently_reclusters_user_clustering`, `delta_correlation_heatmap_keeps_symmetric_axes_and_square_cap`).

Decision 3: crowded names get smaller type, down to 5 pt, and slanted column names turn upright. When that is not enough, every second or third name and so on is drawn, and a warning counts the missing ones. The two older tests keep all their assertions and draw their heatmaps on a page with room for every name.

### F24: a pie from a column table drops negative values without a message
P3, fixed. 40, 30, -10, 30 gave three slices that add up to 100 %. A parts-of-whole table with a negative value draws nothing and now says why.

### F25: contingency bars are cut by the axis without a message
P2, fixed. Found by the blind searcher. A count of 200 on an axis to 100 looked like a bar of 100.

### F26: survival curves are cropped without a message
P2, fixed. Found by the blind searcher. Steps and censored times outside the limits or in a break are now counted per curve.

### F27: error bars are cut by the axis without a message
P2, fixed. Found by the blind searcher. All families that draw error bars (XY, column, grouped, multiple variables).

### F28: cropped ROC curves, forest intervals and dendrograms give no message
P3, fixed. ROC and dendrogram found by the blind searcher, forest intervals by the new guard rule.

### F29: the times above the numbers at risk overlap on a broken axis
P3, fixed. Found by the blind searcher.

### F30: numbers on the two sides of an axis break overlap
P3, fixed. Found by the blind searcher. "100" and "1000" read as one number. One of the two is now left out, and every part of the axis keeps at least one number.

### F31: a repeating legend squeezes the names of horizontal groups together
P3, fixed. Found by the blind searcher. Same fault as F16, other orientation and a legend below.

### F32: long names of the rows or columns of a page overlap
P3, fixed. Found by the blind searcher. The type now gets smaller, down to 5 pt.

### F33: names in the table of numbers at risk are too faint
P3, fixed. Found by the blind searcher. The fourth group of the default palette had a contrast of 1.7 to 1. The names now get a darker shade of their colour.

### F34: a forest plot of a "Hazard ratio" column marks 0 as "no effect"
P2, fixed on 2027-01-02. Found by the blind searcher. The pooled estimate is also calculated on the scale of differences. The first version only said so in a warning.

Decision 4: a new forest plot uses the ratio scale when the column is named after a ratio and all values are above zero. Saved forest plots keep their scale and the warning.

### F35: a box plot whose median is in an axis break does not say which group
P3, fixed. Found by the reviewer. Values 5, 10, 30, 60, 70 with a break from 20 to 40: the median line is missing, and the message only said "clipped quantile/bound". It now names the group and the value. Same for rain clouds and for tables that hold a centre with limits.

### F36: the numbers under a gap statistic plot overlap
P3, fixed. Found by the reviewer. With 15 cluster counts on a small page the plot forced a number at every count.

### F37: group names of 20 letters run off the page in contingency and estimation plots
P2, fixed. Found by the reviewer. Smallest case: two groups called "Untreated control mice" and "High dose treated mice" at the standard page size. The left name was cut off at the edge of the page, and in a two-group estimation plot both names were printed over the line "Δ = 0.5 (...)". The room for names was estimated for a much wider plot. Axis titles that are too long now get smaller type or a second line.

### F38: the names of very many groups overlap
P3, fixed on 2027-01-02. 24 columns at the standard page size printed their names over each other.

Decision 3: a group plot never leaves out a name. The names stand upright, in type down to 5 pt when they are crowded. With far more groups than the page can hold they still overlap, and the check before export says so.

### Reported by the reviewer and left
- The warning about hidden points in a before-after graph also counts points whose line is still partly visible.
- A histogram with 40 bins on a very small page prints its numbers over each other. The check before export says so.

## Final report

```text
IMPROVEMENT RUN 2027-01-01 · class honest-figures
Started / deadline / ended: 18:06, stopped 18:45; taken over 18:46 / 22:46 / 20:46
Result: Cropped figures are now drawn correctly and say what they leave out, and group names and axis numbers stay readable, except in figures with very many names.
Guard: core_suite::honest_figures · 38 tests, 4194 cases per run · 7 s
Proof on old code: 18 of 18 known bugs caught · missed: none. On untouched main, 25 of the 38 tests fail; on the branch all pass.
Found today: 38 (15 P2, 23 P3) · fixed 35 · left 3 (F23, F34, F38)
Blind search: a real fault within its first 9 minutes, and F25 to F34 in all: cut-off data and overlapping text that the guard did not look for. The guard now does. All are fixed except F34. It also raised black text on dark paper, see decision 5.
Checks: cargo xtask ci quick passed (policy, clippy, 8745 + 208 tests, 0 failures). After merging one newer main commit: policy, the guard, and 191 xtask tests passed. Not run: the desktop app by hand, the full cargo xtask ci (GitHub skips it for drafts, and runs it once the pull request is marked ready).
Pull request: https://github.com/HauserGroup/curvebook/pull/876 (draft)
Decisions for you:
 1. Should a two-panel estimation plot follow typed axis limits? Today it only warns. (F13)
 2. Should the visible part of an error bar be drawn when its mean is off the axis? Today it is left out, with a warning. (F7)
 3. May a figure leave out names when there is no room for all? Today they overlap, and the check before export says so. (F23, F38)
 4. Should a forest plot use the ratio scale by itself when the column is called "Hazard ratio"? Today it only warns. (F34)
 5. Should the check before export warn about black text on dark paper?
 6. Saved old-style figures with typed limits or axis breaks can now look different, because they are cropped correctly. OK?
 7. An export with strict turned on now stops when text overlaps. OK?
Not done: F23, F34 and F38 wait for decisions 3 and 4. Axis titles typed longer than the page are only reported. Two small points from the reviewer are listed in the run file. Random combinations of settings are not tested.
Next class: fresh-recalc
```

## Decisions of the maintainer, 2027-01-02
1. A two-panel estimation plot follows typed limits in the panel with the values (F13). Built.
2. The visible part of an error bar is drawn when its mean is off the axis, and the warning stays (F7). Built.
3. Heatmaps may leave out names when there is no room, with a warning that counts them. Group plots may not, and turn their names upright instead (F23, F38). Built.
4. A new forest plot of a column called "Hazard ratio" uses the ratio scale by itself (F34). Built.
5. The check before export warns about text that is lost on a dark background. Built.
6. Figures in the old style are corrected too when they have typed limits or breaks. Accepted as it is.
7. A strict export stops when text overlaps. Accepted as it is.

The guard has a new file, `estimation_panels.rs`, and no expected failure any more. Nine of its tests fail on the code before these changes.
