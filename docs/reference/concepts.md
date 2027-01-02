# Concepts and document structure

<!-- Audience: Tier 2 Technical Reference (explanation) — exhaustive project schemas, limits, and reactive lifecycle rules belong here; link to Tier 1 guides (desktop-gui.md or get-started.md) for scientist walkthroughs. -->

This page explains how a CurveBook project is structured, how its dependency graph keeps results reproducible, and why exclusions, checkpoints, formatting, and saved settings behave the way they do. For a hands-on start, try [Your first curve fit](desktop-gui.md) or [Install CurveBook](get-started.md).

A CurveBook project holds an entire statistical and graphing study: identical inputs and recorded seeds produce identical results on the same platform within a release (and agree within documented numerical tolerances across platforms; random allocation and row sampling draw and record a fresh seed unless you supply one). Its five workspace sections connect through a directed acyclic graph (DAG) of dependencies that determines what recalculates after any edit. Non-destructive exclusions, bounded undo/redo, and explicit schema versions protect your study at every step.

---

## Projects, identifiers and document limits {#projects-identifiers-and-limits}

A project contains a title, workspace metadata, optional checkpoints, and an ordered set of typed sheets. Every sheet carries a stable internal identifier so downstream analyses and graphs stay linked even when you rename a sheet's title.

CurveBook enforces explicit size limits during editing and archive validation: up to 500 sheets, 1,000,000 rows, 1,024 columns, and 512 replicate subcolumns per table, with budgets of 30,000,000 cells per table and 50,000,000 cells per project so desktop sessions and exports remain fast and bounded. Exact container formats and archive caps live in [Files, import and export](files.md).

---

## Sheet sections and sheet families {#sheet-sections-and-families}

The **Project Navigator** groups sheets into five sections:

| Section | Role in the workspace |
|---|---|
| **Data** | Typed grids for the [eight Table Types](tables.md#table-archetypes), with exclusions and calculated formulas. |
| **Info** | Free-form study notes and typed key/value constants for the experiment. |
| **Results** | Statistical, transform, simulation, or curve-fitting results, each with one or more tabs. |
| **Graphs** | Publication figures that draw on data tables and add analysis overlays. |
| **Layouts** | Physical pages that combine panels: graphs, live tables, images, and badges. |

How each sheet kind behaves:

- **Data tables** store row titles, non-destructive exclusion masks, and audit notes explaining why cells were excluded, alongside `=` Calculated Variables and linked data regions.
- **Info sheets** hold text, numeric, or boolean constants that formulas, analyses, and graph annotations can link to (hook constants), including standard keys such as `ExperimentDate`, `Experimenter`, `Protocol`, `ProjectCode`, `NotebookId`, `LotNumber`, `Instrument`, and `Notes`.
- **Results sheets** compute from a data table or another analyzable results sheet, providing assumption diagnostics, linkable scalar outputs (hook scalars), curve overlays, and optional floating notes.
- **Graphs** draw on one or more data tables and layer on fitted curves, comparison brackets, compact letter displays, and live TeX equations.
- **Page layouts** combine up to 64 panels on one physical page using standard paper sizes or journal column-width presets.

### Linked sheets {#sheet-families}

Every sheet remembers the data table it derives from. Paired Info sheets, results sheets, derived transform tables, graphs, and page layouts connected to that sheet appear together in the **Linked sheets** pane.

You can inspect upstream sources and downstream sheets in the **Linked sheets** pane, duplicate a sheet together with its dependents (**Insert › Duplicate with Linked Sheets**), or clone a pipeline onto a fresh table (**Insert › Clone Analysis Pipeline…**). For automation commands, see the [CLI and MCP command registry](registry/commands.html).

---

## Dependency graph and recalculation {#reactive-dag}

CurveBook tracks dependencies between sheets as a strict directed acyclic graph (DAG):

```text
Info sheet (hook constants) ──┐
Data table (raw observations) ├──► Formulas (= Calculated Variables)
                              ├──► Linked data regions (paste / transform links)
                              ├──► Results sheet (transform / stats / fit) ──► Hook scalars
                              └──► Graph (series + fit overlays + CLD/TeX) ──► Page layout
```

- **Cycle detection:** Circular formulas, loops between linked regions, and circular constant or scalar hooks are rejected before any edit is applied, keeping recalculation guaranteed to terminate.
- **Deterministic recalculation:** Editing a cell, toggling an exclusion, changing an Info constant, or updating analysis parameters marks every downstream dependent as pending. Recalculation then updates sheets in a fixed topological order so results never depend on timing.
- **Freezing sheets:** Freezing a sheet (**Edit › Freeze Sheet**) protects a data table from accidental edits or locks a results sheet at its current snapshot even when upstream data change, until you unfreeze it.
- **Result status:** Every results sheet displays one of five states:
  - **Dirty:** Upstream inputs or analysis parameters changed and recalculation is pending.
  - **Up to date:** Tabs, scalars, pairwise comparisons, fitted curves, and diagnostics match the current inputs.
  - **Imported:** A read-only snapshot imported from an external file (such as `.prism` files) whose upstream table has not been edited since import. Imported snapshots never feed scalar hooks or downstream analyses.
  - **Imported stale:** A read-only imported snapshot whose upstream table was edited or removed after import; cached tabs stay visible as a stale reference.
  - **Failed:** Recalculation could not succeed with the current inputs (for example, all rows excluded or a singular model). While failed, linked scalars return no value so invalid results never propagate downstream; restoring valid inputs returns the sheet to **Up to date** automatically.

---

## Non-destructive cell exclusions and audit notes {#cell-exclusions}

Every numeric or text cell stores its exclusion flag separately from its value. Excluding a cell (`Cmd/Ctrl+E`) has four effects:

1. **The raw value is kept.** The number stays intact in memory, in `.curvebook` archives, and in `.curvebook.d/` CSV snapshots (written with a trailing `*`, such as `12.4*`, when asterisk exclusions are enabled).
2. **Calculations skip the value.** Descriptive summaries, statistical tests, curve fits, transforms, plotted points, error bars, and status-bar [Quick Statistics](using-the-app.md#quick-statistics) all omit the excluded observation.
3. **Formulas treat it as missing.** Excluded cells propagate as missing values in [`=` Calculated Variables](tables.md#calculated-variables).
4. **Optional audit trail.** Using **Edit › Exclusions › Exclude with Reason…** (`Cmd/Ctrl+Shift+E`) and **Edit › Exclusions › Exclusion Audit Report** records structured reason tags, notes, and UTC timestamps for excluded cells without affecting numerical calculations.

---

## Session undo/redo and named checkpoints {#undo-and-checkpoints}

### Limited session undo/redo {#undo-redo}

Every document edit runs as one atomic step that you can undo (`Cmd/Ctrl+Z`) and redo (`Cmd/Ctrl+Shift+Z`). To keep memory usage predictable on large tables, the undo stack enforces three bounds simultaneously:

| Limit | Value | Purpose |
|---|---:|---|
| Undo steps | 64 | Maximum steps retained per open session |
| Retained cells | 25,000,000 | Total table cells across retained snapshots |
| Snapshot memory | 16 MiB | Memory budget for full serialized snapshots |

Undo/redo history lives only in the active session and is not written to `.curvebook` files. Protection against unexpected exits between saves is handled separately by the [crash recovery journal](files.md#crash-recovery).

### Named in-file checkpoints {#named-checkpoints}

Named checkpoints (**File › Checkpoints › Create Checkpoint…**) store milestone snapshots inside the project archive so they persist across sessions. Each project supports up to 32 created checkpoints (and opens existing archives with up to 64).

Every checkpoint records a name, optional note, UTC timestamp, and validated project snapshot. Restoring a checkpoint enforces archive size limits and records a single undoable step in the current session.

---

## Number formatting and *P*-value conventions {#number-and-pvalue-formatting}

- **Data and tick formatting:** Tables and graphs keep stored IEEE-754 double-precision numbers separate from display formatting. Locale settings control decimal separators (`.` or `,`) and thousands grouping, and axis ticks support decimal, power-of-ten superscript, scientific E, antilog, engineering SI, or categorical formats—none of which round stored values.
- ***P*-value display:** CurveBook reports numeric *P* values without significance asterisks or bold highlighting by default. Each analysis offers four display formats:
  - **Four decimals** (default): smallest displayed value `< 0.0001`.
  - **APA:** `.123` style; smallest displayed value `< .001`.
  - **NEJM:** `0.123` style; smallest displayed value `< 0.001`.
  - **Custom:** 1 to 15 decimal places with an optional scientific-notation cutoff.
- **Opt-in significance stars:** Off by default. Enabling **Show significance stars (* / ns)** in **Analyze › Change Analysis Parameters…** appends `*`/`ns` annotations to *P*-value cells (scaled to the analysis $\alpha$) and adds the nominal $\alpha$ and star legend to generated methods reports. For guidance on reading effect sizes, confidence intervals, numeric *P* values, and hover S-values, see [Interpreting P values, confidence intervals, and S-values](interpreting-results.md).
- **Full-precision math:** Display formatting never rounds numbers used in computation; multiplicity procedures and hypothesis decisions always use full IEEE-754 probabilities.

---

## Saved analysis settings {#persisted-analysis-settings}

Every results sheet stores the complete specification that produced it:

- Source table reference, analysis kind, and all method-specific options (test selection, tails, pairing, degrees of freedom, multiplicity, weighting, fit method, parameter rules, or power targets).
- Selected datasets (all compatible columns by default).
- Confidence level (95% by default).
- *P*-value display format and opt-in significance-star setting.

These specifications persist inside `.curvebook` archives, `.curvebook.d/` directories, and `.cbtemplate` templates, so reopening, updating parameters, or retargeting an analysis onto new data reproduces every choice exactly. See [Files, import and export](files.md), the [CLI and MCP command registry](registry/commands.html), [Automation: MCP](automation/mcp.md), and [Automation: CLI](automation/cli.md) for scriptable automation schemas.
