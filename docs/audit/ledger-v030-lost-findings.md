# CurveBook Audit Ledger: findings left on the paused v0.3.0 branch

**Status: remediated.** Every finding below that was still present, and the `CB-1421` leftover, is fixed in the pull request that adds this file. The entries describe the code before those fixes. Severity scale and passes follow [ledger.md](ledger.md).

- **Scope:** `CB-1416`–`CB-1428` and the 26 unverified `T02` candidates from `audit/v0.3.0-pass1-wave`, rechecked on 2026-12-25 against `main` at `1ddf3b12d`. Line numbers refer to that commit.
- **Result:** 31 of 39 are still present (8 recorded findings, 23 candidates) and 8 are fixed.
- **Evidence:** "Reproduced" means a temporary program outside the repository ran the current code and showed the fault. "By reading" means the code path was traced but not run. The test suite was not run for this recheck.
- **IDs:** Recorded findings keep their numbers, and their full write-ups stay on the paused branch. Candidates continue from `CB-2005`.
- **Not covered:** The one unverified `T06` candidate, and the areas `T07`–`T18` that the paused wave never started or recorded.

## Fixed on main

| ID | Basis |
|---|---|
| `CB-1417` | By reading: `kmeans_consensus.rs:1399` uses `coord_floor`. |
| `CB-1418` | By reading: `engine/src/services/formats.rs:734` calls `inspect_delimited_import_warnings`. |
| `CB-1421` | Run: Fisher LSD, Bonferroni and Tukey now give different P values and matching labels. Fixed as `CB-1610`. See the leftover below. |
| `CB-1426` | Run: Kruskal–Wallis and Friedman with Fisher LSD are now labelled "Unadjusted P". |
| `CB-1428` | By reading: fixed as `CB-1723`. |
| `U01-01` | By reading: fixed as `CB-1793`. |
| `U06-03` | By reading: `dispersion.rs:172` passes `x_subcol_mode`. |
| `U09-03` | By reading: fixed as `CB-1972`. |

**Leftover from `CB-1421` (reproduced, `P3`):** with Tukey, the grouped repeated-measures path compares the other groups only with the first one, but the methods text says the test ran "across all pairs".

## Recorded findings that were still present

| ID | Severity | Basis | Current location and result |
|---|---|---|---|
| `CB-1423` | `P2`, propose `P1` | Reproduced | `stats-anova/src/posthoc/mod.rs:1051`, `:1068`, `:1077`; `factorial_families.rs:648`. On groups with very unequal spread, Games–Howell gave exactly the Tukey P values, and Tamhane T2 exactly the Šidák ones. Tables and methods text still name Games–Howell and T2. |
| `CB-1424` | `P2`, propose `P1` | Reproduced | `doc/src/cell.rs:296-309`; `engine/src/cmd/table/multivariate.rs` (`table.setVariableRole`). The text `1.500` becomes 1.5 and `2,5` stays text. The command accepts no separators, so a user with comma decimals who means 1500 gets 1.5. |
| `CB-1422` | `P2` | Reproduced | `stats-anova/src/sheet/one_way/rm.rs:439-463`; `tabs.rs:295-329`. The sheet has three comparisons; the methods text says "none computed". |
| `CB-1425` | `P2` | Reproduced | `doc/src/archetypes/mod.rs:252-262`; `archetypes/multivariate.rs:166-185`. After `Ctrl` is replaced by `5`, the typed values `5`, `6`, `7` stay text. Values sent as JSON numbers do recover, but the grid sends text (`ui-egui/.../data_grid/shared/formatting.rs:258`). |
| `CB-1427` | `P2` | Reproduced | `stats-survival/src/survival/sheet/km_sheet.rs:673`, `:844-851`. One footnote says Tukey–Kramer, the next says Bonferroni. The pooled family size with several status columns is by reading. |
| `CB-1416` | `P3` | By reading | `chart-core/src/scales/ticks.rs:1133`; `symlog_ticks.rs:73`, `:110`. |
| `CB-1419` | `P3` | Reproduced | `format-pzfx/src/import/summary_format.rs:1000`, `:1035-1039`. |
| `CB-1420` | `P3` | Reproduced | `summary_format.rs:840-855`, `:992-995`. |

## Candidates that were still present

### CB-2006 — Bold and italic buttons show the wrong state at a style boundary (`U01-03`)
- **Severity:** `P2`
- **Location:** `crates/tools/src/text_edit.rs:431`, `:446`
- **Evidence:** Reproduced. The button state comes from the text after the caret, but typed text takes the style before it.
- **Trigger / Impact:** Put the caret between bold and plain text. Bold shows as off, typing gives bold, and pressing Bold to stop it leaves the text bold.
- **Suggested Fix:** Use `insertion_style` for a caret without a selection.

### CB-2007 — Figures from v0.2.0 start using raster layers for dense scatter plots (`U04-07`)
- **Severity:** `P2`
- **Location:** `crates/format-core/src/archive/migration.rs:137`; `crates/chart-core/src/raster_layer.rs:98-107`
- **Evidence:** Reproduced. A schema 13 graph with 6,000 points has no threshold after migration and gets one raster layer. The setting does not exist in v0.2.0.
- **Trigger / Impact:** An old figure exports its points as an image instead of vectors, without notice.
- **Suggested Fix:** Set the threshold to 0 when migrating graphs that lack it. v0.3.0 shipped without this, so files it already upgraded cannot be told apart from new ones; decide how to treat them.

### CB-2008 — The methods report leaves out an earlier normalisation to the control (`U05-02`)
- **Severity:** `P2`
- **Location:** `crates/methods-report/src/lib.rs:501-589`; compare `crates/engine/src/dag/recalc.rs:396-440`
- **Evidence:** Reproduced. The report stops at the first normalising step; the checklist continues upstream.
- **Trigger / Impact:** Divide by the control mean, rescale by fixed values, then run a one-sample t test. The report says only "each value was divided by 100", while the checklist warns about the control.
- **Suggested Fix:** Describe every normalising step, using one helper for both.

### CB-2009 — A tall shared legend loses entries without a warning (`U06-02`)
- **Severity:** `P2` (written up as `P3`)
- **Location:** `crates/chart/src/multivariate_layout/protrusions.rs:640`, `:791`
- **Evidence:** Reproduced. On an aligned page grid with 18 series, the default right-hand legend drew 8 entries. The same legend placed freely drew all 18. No warning mentioned the missing entries.
- **Trigger / Impact:** An exported figure can lack the names of some series.
- **Suggested Fix:** Let the legend set the row height or use more columns, and warn if entries still do not fit.

### CB-2010 — On-screen panel letters can differ from the letters in the figure (`U11-01`)
- **Severity:** `P2`
- **Location:** `crates/ui-egui/src/egui_shell/canvas_view/a11y_spatial.rs:110-157`, `:466-489`; compare `crates/chart/src/multivariate_layout/layout_vocab.rs:33`
- **Evidence:** By reading. The figure groups overlapping panels into one row and keeps the stored order for legacy layouts; the on-screen version does neither.
- **Trigger / Impact:** With staggered panels, the hover label and screen reader can say "A" for the panel printed as "B".
- **Suggested Fix:** Take the letters from the chart crate.

### CB-2011 — A graphics environment variable also turns on new-window mode (`U09-04`)
- **Severity:** `P2`
- **Location:** `apps/curvebook/src/cli.rs:247-249`; test at `:335-374`
- **Evidence:** By reading. `CURVEBOOK_PRESENT_MODE` or `CURVEBOOK_FRAME_LATENCY` sets `new_instance`. A unit test expects this, so it may be intended.
- **Trigger / Impact:** Setting one to fix tearing also changes how files open and whether a crashed session is offered for recovery.
- **Suggested Fix:** Decide whether this is intended. If not, use a separate flag.

### CB-2012 — The documented adaptive P value format cannot be chosen (`U01-06`)
- **Severity:** `P3`
- **Location:** `docs/interface-design.md:138`; `PValueFormat` in `crates/math/src/pvalue.rs`
- **Evidence:** By reading. The guide offers "Cole 2015 adaptive decimals"; no such option exists, and only tests call the helper.
- **Suggested Fix:** Add the option, or remove the text and the helper.

### CB-2013 — The letter caption on survival graphs names the wrong test (`U02-04`)
- **Severity:** `P3`
- **Location:** `crates/stats/src/cld.rs:735-748`
- **Evidence:** Reproduced. The caption says "pairwise Gehan–Breslow–Wilcoxon (Tukey's HSD)". By reading, the pairwise P values are always log-rank, here with Bonferroni.
- **Suggested Fix:** Fix together with `CB-1427`, from the procedure that ran.

### CB-2014 — Equation errors point at the wrong column (`U03-01`)
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/dsl/parser.rs:554`, `:568`
- **Evidence:** Reproduced. For `Y = Bottom + (Top - Bottom` the error says column 11; the bracket is at column 14.
- **Suggested Fix:** Add `col_offset` to the reported column and span.

### CB-2015 — "Did you mean" changes between runs (`U03-02`)
- **Severity:** `P3`
- **Location:** `crates/fit-models/src/dsl/compile.rs:445-458`, `:501`
- **Evidence:** Reproduced. With `K1` and `K2` defined, `K3` in `[Transforms]` suggested `K1` in 26 of 40 compiles and `K2` in 14.
- **Suggested Fix:** Break ties by name or order of declaration.

### CB-2016 — One-way ANOVA is not listed for Grouped tables (`U04-03`)
- **Severity:** `P3`
- **Location:** `crates/ui-state/src/dialogs_canvas/analysis_catalog.rs:68-77`, `:479`
- **Evidence:** By reading. The descriptor is now correct, but the catalog tests the default method, Welch, which Grouped tables do not allow. Repeated measures is allowed.
- **Trigger / Impact:** The run-blocked comparison is missing from the Analyze list.
- **Suggested Fix:** Test Grouped tables with the repeated-measures method.

### CB-2017 — New curve fits still report assumptions as passed (`U04-06`)
- **Severity:** `P3`
- **Location:** `crates/fit/src/result/{checklist,linear,nonlinear}.rs`
- **Evidence:** By reading. New results still use `ChecklistStatus::Pass`, which is meant only for old files.
- **Suggested Fix:** Use `Info`, with wording that does not confirm the assumption.

### CB-2018 — Changing palette and point styles together keeps the old colours (`U05-05`)
- **Severity:** `P3`
- **Location:** `crates/engine/src/cmd/graph/runners/mod.rs:599-608`
- **Evidence:** Reproduced. `graph.setSpec` with only `palette` recolours the series; adding `point_overrides` changes the palette name but not the colours.
- **Suggested Fix:** Recolour in a separate `if`.

### CB-2019 — A shared legend can show the wrong info sheet value (`U06-04`)
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/scales/legend_merge.rs:199-203`; `crates/chart/src/multivariate_layout/layout_vocab.rs:124-129`
- **Evidence:** By reading. Labels are merged before `{{info:…}}` is filled in, and then filled from the first info sheet.
- **Trigger / Impact:** Two panels for different compounds that use the same placeholder can share one entry with one name.
- **Suggested Fix:** Fill in each panel's labels before merging. Consider `P2`, since the legend can be wrong.

### CB-2020 — Panel letters ignore the grid position (`U06-05`)
- **Severity:** `P3`
- **Location:** `crates/chart/src/multivariate_layout/layout_sheet.rs:244`; `protrusions.rs:518-519`, `:626`
- **Evidence:** Reproduced. With two panels swapped in the grid, the left one is lettered B and the right one A.
- **Suggested Fix:** Order the letters by the resolved grid cells.

### CB-2021 — The nested graph caption names only one type of error bar (`U07-02`)
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/nested.rs:297`, `:355-357`
- **Evidence:** By reading. The first group with error bars sets the text for all groups.
- **Suggested Fix:** Name each type in use.

### CB-2022 — The legend shows dashed lines that the plot does not draw (`U07-04`)
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/mod.rs:1451-1456`, `:1484-1488`
- **Evidence:** By reading. Applies to column and grouped graphs with marker-and-line series in the monochrome palette.
- **Suggested Fix:** Drop the dash style for these entries.

### CB-2023 — SVG groups are numbered by cell, not by series (`U07-06`)
- **Severity:** `P3`
- **Location:** `crates/chart-core/src/column_grouped/mod.rs:404`, `:1279`
- **Evidence:** Reproduced. Two series over three rows give `series-1-alpha-row-1` to `series-6-beta-row-3`.
- **Suggested Fix:** Use one group per series.

### CB-2024 — Axis lines in image exports can be blurred over two pixels (`U08-01`)
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/session.rs:144-166`; `vello_backend.rs:640-652`
- **Evidence:** By reading. Lines snap to the doubled grid, not to the final pixels.
- **Suggested Fix:** Snap in final pixels, then scale.

### CB-2025 — Small text can tear when the canvas is panned (`U08-03`)
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs:1319`
- **Evidence:** By reading. `round()` treats positive and negative half pixels differently.
- **Suggested Fix:** Use `(x + 0.5).floor()`.

### CB-2026 — Hairlines can vanish from low-resolution image exports (`U08-04`)
- **Severity:** `P3`
- **Location:** `crates/render/src/rasterizer/vello_backend.rs:114`
- **Evidence:** By reading. One hard coverage threshold applies to lines and text as well as filled areas.
- **Suggested Fix:** Apply it only to filled areas. Render a sample before and after, together with `CB-2024`.

### CB-2027 — Two SVG figures on one web page share element IDs (`U08-06`)
- **Severity:** `P3`
- **Location:** `crates/svg/src/writer/mod.rs:899-902`; `ids.rs:44-57`
- **Evidence:** Reproduced. An exported SVG has plain IDs such as `background`, `ticks` and `axes`, without the figure's own prefix.
- **Suggested Fix:** Add the prefix, or move the names to a class.

### CB-2028 — The Inspector jumps while scrolling past wrapped labels (`U12-01`)
- **Severity:** `P3`
- **Location:** `crates/ui-egui/src/egui_shell/trailing_studio/helpers/dropdowns.rs:50-56`, `:63-69`; `crates/ui-egui/src/egui_shell/unit_spinners/mod.rs:663`, `:705-714`, `:754-761`
- **Evidence:** By reading. Rows get a smaller height off screen than on screen.
- **Suggested Fix:** Use the same height in both cases.
