# Unreleased Release Notes (Staging)

<!-- Staging file for the next CurveBook GitHub Release. Add user-facing bullets as breaking changes, highlights, improvements, or fixes land, following the writing rules in releasing.md. When publishing a release, roll these notes into the GitHub Release body (replacing `<version>` and deleting any empty sections except Known issues) and clear the rolled-in bullets here. -->

## Action needed

- **Project files now use schema v17** — The new Curvebook palettes, one-sample multiplicity correction, two-way ANOVA single-factor post-hoc targeting, and per-subject AUC settings need a newer project format. Every earlier `.curvebook` file still opens, but CurveBook `0.4.0` and older refuse to open v17 files. Update shared lab installations before sharing project files. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Project files saved by `0.4.0` use schema v16** — Live links to Excel workbooks, table formatting kept from `.prism` files and `.pzfx` files, file-name placeholders, the log₁₀[M] transform, stable group references, and the small-group error-bar setting are saved in a newer project format. CurveBook `0.4.0` opens every earlier `.curvebook` file, but CurveBook `0.3.0` and older refuse to open v16 files, so they cannot drop these settings without warning. Update shared lab installations, or keep a backup copy before sharing project files with people on `0.3.0`. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Control tokens you choose yourself must be at least 16 bytes long** — If you set `CURVEBOOK_CONTROL_TOKEN` or use `--control-token-file` with a shorter token, replace it with a longer random one in both the app and the client. Tokens that CurveBook generates are not affected. See [Control and batch](https://curvebook.org/manual/latest/automation/control-and-batch.html).
- **Some new analyses and graphs start with other settings** — The same steps can now give other *P* values, graphs, or samples than in `0.3.0`. Analyses and graphs that are already saved keep their settings. To repeat earlier work exactly, set the old choice yourself:
  - **Multiple row *t* tests** use Welch's test instead of assuming equal SDs. See [Analyses](https://curvebook.org/manual/latest/analyses.html).
  - **Factorial repeated-measures ANOVA** applies the Greenhouse–Geisser correction. Choose **Assume sphericity (unadjusted df)** for uncorrected results. See [Grouped analyses](https://curvebook.org/manual/latest/analyses/grouped.html).
  - **Matched columns** are compared with repeated-measures ANOVA by the quick ANOVA button, the Analyze dialog, and `stats.run` without `kind`. A test you name still runs, with a warning if it ignores the matching. See [Column analyses](https://curvebook.org/manual/latest/analyses/column.html).
  - **One-way ANOVA** reports effect sizes. See [Column analyses](https://curvebook.org/manual/latest/analyses/column.html).
  - **New graphs of groups** show every point with the mean and its 95% confidence interval. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
  - **Random allocation and random row samples** draw a new seed each time instead of a fixed one. Scripts that must repeat need an explicit `seed`.
  - **The power wizard** starts without an effect size, so you must enter the effect that matters to you.
- **A lone `1,000` in a `.pzfx` file is read as 1, with a warning** — If nothing else in the file shows which decimal mark it uses, a comma followed by three digits is now a decimal comma. Check the import warnings, and correct the affected cells if the commas separate thousands. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Scripts must say how many replicates a table has** — `subcolumn_mode` set to `raw_replicates` without `replicates` used to turn every replicate column into its own data set. It is now refused. Add `"replicates": 3` (or your own number); batch manifests accept it on each input. See [Control and batch](https://curvebook.org/manual/latest/automation/control-and-batch.html).
- **Selected columns now decide what is analysed** — Bland–Altman, Passing–Bablok, multiple regression, Cox, ANCOVA, multifactor ANOVA and Cochran–Mantel–Haenszel analyses used to ignore `selected_data_sets` when it named other columns than the default ones. They now use those columns in the order given, and refuse a selection that does not fit. Check scripts that pass it. See [Control and batch](https://curvebook.org/manual/latest/automation/control-and-batch.html).
- **`transform.run` changes only what you name** — With `kind: "math"` and only an X transform, Y was also converted to log₁₀. Add `"y_transform": "log10"` if your script relied on that. See [Transforms](https://curvebook.org/manual/latest/analyses/transforms.html).

## Highlights

- **New default colors.** New graphs use the Curvebook palette, with dark outlines that keep light colors visible on white paper. Curvebook bright is a vivid set for slides and posters. Saved graphs keep their colors, and Okabe-Ito is still in the palette menu. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
- **Live links to Excel workbooks.** Link a data table to a named table, a named range, or a cell range in an `.xlsx` file, and refresh it when the workbook changes. CurveBook warns you about formula cells that have no saved value. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Your own equations, saved for reuse.** Save, copy, and delete your own equations while setting up a nonlinear fit, and add constraints that relate one parameter to another. See [Curve fitting](https://curvebook.org/manual/latest/fitting.html).
- **Faster figure layout.** Nudge objects with the arrow keys, duplicate them with `Alt`+drag, copy a graph's style and paste it onto another graph, and space layout panels evenly. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
- **Redesigned keyboard shortcut settings.** Search, filter, and change shortcuts in one list. See [Settings](https://curvebook.org/manual/latest/settings.html).
- **Three-way and repeated-measures ANOVA in the dialogs.** Set up a three-way design, choose which factors are repeated, and choose the sphericity correction, including Huynh–Feldt. See [Grouped analyses](https://curvebook.org/manual/latest/analyses/grouped.html).
- **Unsaved work offered again after a forced exit.** If a separate CurveBook window is forced to close with unsaved changes, the next start lists that work so you can restore or discard it.

## Improvements

- **Concentrations to log₁₀[M] in one step.** A new transform converts M, mM, µM, nM, or pM to the log molar values that dose-response fits expect. See [Transforms](https://curvebook.org/manual/latest/analyses/transforms.html).
- **Reuse analyses and styles from other files.** Apply an analysis pipeline or a graph style from a recent project or another `.curvebook` file. See [Graphs and export](https://curvebook.org/manual/latest/graphs.html).
- **Check a finished study's design.** The power tools can report how often a significant result would have the wrong sign, and by how much it would exaggerate an effect you assume, with a graph.
- **More intervals for scripts.** Linear regression can draw Working–Hotelling simultaneous bands (`working_hotelling_bands`), and 2×2 tables can give exact Clopper–Pearson intervals for sensitivity and specificity (`diagnostic_ci_method`).
- **Scripts see which multiple-comparisons method ran.** The reply to `stats.run` now includes `executed_multiplicity_method`, and a warning when it differs from the method you asked for, such as Games–Howell instead of Tukey under Welch's ANOVA. See [Batch recipes](https://curvebook.org/manual/latest/automation/batch-recipes.html).
- **Clearer MCP tool names.** The core tools have new names. The old names still work.
- **More analysis options in the dialogs.** Survival, factorial ANOVA, principal component, and clustering dialogs now offer settings that previously needed a script. See [Analyses](https://curvebook.org/manual/latest/analyses.html).
- **More detail kept from `.prism` files and `.pzfx` files.** Imports keep analysis notes, layouts, number formats, underlined and coloured text, and info-sheet alerts. See [Files, import and export](https://curvebook.org/manual/latest/files.html).
- **Paste onto graphs from the menu.** **Edit › Paste** places a copied picture or result table on the open graph or layout instead of in the data table. See [Using the app](https://curvebook.org/manual/latest/using-the-app.html).

## Fixes

Corrected results, by analysis. Recalculate a saved analysis to get the corrected values:

- **Linear and multiple regression.** A response that never varies no longer gives *R*² = 1 and *P* = 0. Prediction intervals for new rows now use the weights of a weighted fit; before, they were too narrow.
- **Count and logistic regression.** Logistic, Poisson, and negative binomial regression reach the right answer when one X value lies far from the rest. Poisson regression handles a group with only zero counts, and models without an intercept are no longer wrongly reported as separated.
- **Curve fitting.** Fixing or bounding a parameter no longer changes another one whose name differs only in upper or lower case, such as `K` and `k`. Constants read from column titles take their units into account. Intervals for interpolated unknowns are no longer too narrow when you fit row means, and setting a start value no longer stops a parameter from being shared.
- **Comparisons with a control.** In curve comparisons and Dunnett's test, the control you pick is the control that is used. In ANCOVA, factorial ANOVA, and Kaplan–Meier analyses, control groups and chosen pairs stay on the same groups when you sort, add, exclude, or rename data.
- **Repeated-measures ANOVA.** Factorial designs fit exactly the terms in `formula`; before, the full model was fitted. AR(1) covariance is refused when two factors are repeated, because the result depended on column order. When unstructured covariance cannot be fitted, the results name the fallback that ran and use fewer degrees of freedom.
- **Responses that never vary.** ANOVA and ANCOVA give F = 0 and P = 1, and leave R² and effect sizes blank with the reason. ANCOVA could give P = 0. Simple linear regression also leaves R² blank instead of giving 1.
- **Factorial comparisons.** Comparisons no longer fail when one factor has only one level with data.
- **ANOVA explanations.** Ratio-paired row tests are described as paired tests. The methods text says where effect sizes beside Welch's ANOVA come from, and no longer claims effect sizes for mixed-effects (REML) fits.
- **MANOVA and clustering.** A variable that never varies no longer gives a significant result. *k*-means keeps the best of several random starts, so some groupings change.
- **Survival.** Two Cox models are compared with a *P* value only when one contains the other.
- **Method comparison and 2×2 tables.** Passing–Bablok no longer reports bias when its interval is unbounded, and Baptista–Pike odds-ratio intervals are no longer too short in rare tables.
- **Monte Carlo and bootstrap.** Resampling keeps the rows of a principal component analysis together, skips blank rows, and refuses fractions or percentages where counts are needed.
- **Transforms.** Transformed confidence limits always contain the estimate, or are left out with a warning. The delta method leaves an error bar blank, with a warning, where it cannot give one.
- **Labels.** Unadjusted *P* values after Kruskal–Wallis or Friedman tests are no longer called adjusted.
- **Parameter summaries.** Doses read from column titles, such as `10 nM` and `1 µM`, are converted to one unit before they are tabulated or plotted.
- **Survival power.** Sample size and detectable effect for the log-rank test always use the hazard ratio shown. Plans saved with a number of events, or with standard deviations, keep them when you edit them. Detectable effects for two proportions can be calculated.

Other fixes:

- **Example scripts.** The published recipes for one-way ANOVA, dose-response, and the two-panel figure now run the tests that their guides describe and draw every curve. The MCP prompt for ordinary ANOVA no longer runs Welch's ANOVA, and the MCP dose-response prompts draw every curve. See [Batch recipes](https://curvebook.org/manual/latest/automation/batch-recipes.html).
- **Random seeds.** If the computer cannot supply a random seed, the randomization and sampling dialogs say so instead of using seed 1.
- **Keyboard and dialogs.** Moving through the Command Palette with `Tab` no longer skips items, and typing in the shortcut search box no longer changes a shortcut.
- **Saving while you type.** `Cmd/Ctrl+S` and the other file shortcuts work while a cell is being edited. **Exclude Cells** no longer changes a table that is not shown, and **Manage Variables** no longer rewrites titles you did not touch.
- **Recovered work.** If CurveBook is closed without asking, for example at logout, the next start shows the work as unsaved. On macOS and Linux, other accounts can no longer read recovery files.
- **Folder projects.** A project saved while an old sheet file is locked is reported as saved, with a warning that names the file.
- **Excel superscripts.** A cell such as 10³ is imported as formatted text with a warning, not as 103.
- **`.pzfx` files.** In a file with decimal commas, `1.234` is read as 1234, not 1.234. An unclear reading gives a warning that names the column. An error column titled "+Error" is read as the upper error, and date columns with values such as `9.10` warn that they were read as numbers.
- **`.prism` files.** Replicates or errors in X no longer end up in the Y columns, an error value is no longer taken from the next data set, and text such as `NA` is kept. Values that cannot be imported or exported are reported, including end dates in survival tables, and a %CV is no longer exported as an SD.
- **Page Layout.** Confirming the dialog no longer removes a shared legend, the spacing grid, or row and column labels. Exports larger than CurveBook can draw are limited, with a note. Text callouts in the grid are drawn in their cell, and **Equalize Scaling** letters panels as they stand on the page.
- **Group graphs.** A 95% confidence interval you ask for is drawn even with three values per group. Turning a graph moves axis titles and scales with their axes. Points that a log axis cannot show are reported.
- **Transform titles.** A converted X column is titled after the new quantity, and very small constants are no longer lost when you confirm a saved transform.

## Known issues

- **FreeBSD scope:** The FreeBSD `x86_64` archive provides `curvebook-cli` and the MCP server without the desktop GUI. Workaround: none yet (Tier 2 CLI-only target). See [Troubleshooting](https://curvebook.org/manual/latest/troubleshooting.html#known-issues).
