# What CurveBook can take from Tufte's *Seeing with Fresh Eyes*

> [!CAUTION]
> **DRAFT — DO NOT REFERENCE AS POLICY.**
> These are unstable working reading notes under active iteration. **Agents and contributors MUST NOT treat this file as policy, cite it as a binding rule, or implement changes from it.**

Review of Edward Tufte, *Seeing with Fresh Eyes: Meaning, Space, Data, Truth* (Graphics Press, 2020), checked against `main` at `1137e13b`. The book is mostly essays and pictures, not a rulebook, and much of it repeats his earlier books. The summaries of the book below are from memory, not from the text, so treat chapter-level details loosely. Every claim about CurveBook was checked in the code.

## Already in place

CurveBook already follows Tufte's earlier rules for chart design. Nothing in this book argues for changing them.

- **Ink for data.** Rule V10.3 bans decorative backgrounds, 3-D effects and heavy grids, citing Tufte (1983). [design-language.md §10](docs/design-language.md)
- **Range frame.** `FramePreset::OffsetRangeTufte` trims the spines to the data range. [xy/mod.rs](crates/chart/src/xy/mod.rs)
- **Position over area.** Rule V10.2 follows Cleveland & McGill (1984).
- **Raw data by default.** The default Column graph is `col.bar_replicates`, which draws the replicate points over the bars. [graph_presets.rs](crates/engine/src/cmd/graph_presets.rs)
- **ROUT outliers shown, not hidden.** XY graphs mark the points a ROUT fit removed (`emit_rout_outlier_markers`). [xy/series.rs](crates/chart/src/xy/series.rs)

## Recommendations

### 1. Direct series labels (highest value)

**The idea in the book:** text is part of the graphic. Put names next to the data they describe, so the reader doesn't have to look back and forth between the plot and a legend.

**Where CurveBook stands:** XY and survival series are labelled only through the legend (`SeriesSpec::legend_label`). There is no option to draw the label at the end of a curve.

**Proposal:** add a legend option that places each series' label just past the last point of its curve or fitted line, nudged apart when labels would collide, and falls back to the legend when they can't fit. A dose–response graph with 3–5 curves is the common case, and the gain there is large. The labels must stay movable on the canvas like other annotations, and the exported SVG and PDF must still pass the text-placement checks.

### 2. Sparklines in result tables and the data grid

**The idea in the book:** sparklines, tiny word-sized graphics set inline with numbers, let a reader see the shape of the data at the same moment as the summary.

**Where CurveBook stands:** the only small graphics in the shell are graph-type thumbnails in the gallery. No table shows the data's shape.

**Proposal, in order of value:**

1. A residual sparkline in each row of a fit results table, so a systematic lack of fit shows up before anyone reads R² or a p-value.
2. A small strip plot or histogram above each column in the data grid, so typos and stray units (a 1000-fold value) jump out while data is being entered.
3. Optional data previews in the navigator.

Sparklines carry data, so they should use the data inks and stay readable in both light and dark themes. Each one also needs an AccessKit text equivalent, such as "residuals: no trend; 1 point beyond 2 SD".

### 3. Show what was left out

**The idea in the book:** the book spends a lot of space on the honesty of evidence: cherry-picking, sales-pitch thinking, and freedom to pick among analyses. This matches pitfall #10, that the methods report must describe the method that actually ran.

**Where CurveBook stands:** ROUT outliers are marked on XY graphs. Values the user excluded by hand are kept in the cell model (`Cell::excluded_number`) and counted in the result's observation accounting, but I found no code in `crates/chart/src/xy` or `crates/chart/src/column_grouped` that draws them.

**Proposals:**

- **Draw user-excluded values** as hollow or faint markers by default on XY and Column graphs, with a switch to hide them. A reader of the figure should be able to tell that data was left out.
- **Analysis history (larger, optional).** Record analyses that were run and then deleted or replaced, and offer them as an appendix to the methods report. This is the most direct answer to the book's argument, but it touches the document format (versioning and a migration) and raises privacy questions about what is kept in a shared file. It needs a design note before any code.

### 4. Smallest effective difference in the interface (tie-breaker only)

**The idea in the book:** make every visual difference as subtle as possible while it stays clear, and cut interface chrome that pushes out content.

**Where CurveBook stands:** the GUI deliberately follows the reference layout for familiarity, and that decision stands. Use this principle only to settle choices the layout leaves open, such as separators, borders and badge weights. It is not a reason to remove familiar controls.

## Out of scope

The book gives no guidance on chart grammar, statistical defaults, or anything that needs a numerical oracle. Cleveland (1994) and Wilkinson (2005), both already cited in [graphing-and-layouts.md](docs/implementation/graphing-and-layouts.md), remain the better sources.

## Suggested order

| Item | Value | Cost | Touches |
|---|---|---|---|
| Direct series labels | High | Medium | `chart` layout, legend spec, graph format dialog |
| Draw user-excluded values | High | Low | `chart` XY and column renderers, series spec |
| Residual sparklines in fit results | Medium | Medium | results table view, AccessKit labels |
| Column sparklines in the grid | Medium | Medium | data grid, theme tokens |
| Analysis history | Medium | High | document format and migration, methods report |
| Smallest effective difference | Low | Low | design-language review checklist |
