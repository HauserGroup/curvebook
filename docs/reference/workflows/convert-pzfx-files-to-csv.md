# Convert `.prism` and `.pzfx` files to CSV {#convert-pzfx-files-to-csv}

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put full CLI flags and format schemas in ../automation/cli.md or ../files.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

## Goal {#goal}

Extract the data tables from an existing `.pzfx` or `.prism` file. By the end you will inspect what the file contains, export one table or every table to CSV or TSV (including semicolon-delimited, decimal-comma files), and optionally save the workbook as a CurveBook project.

**You need:** CurveBook installed. No other software is required, and nothing leaves your computer.

---

## Example dataset {#dataset}

This guide uses a synthetic `.pzfx` file (`experiment.pzfx`) with two tables:

1. **Dose response** (XY table, two replicate Y subcolumns, one excluded cell marked with `*`):

| log dose | Response:Y1 | Response:Y2 |
|---:|---:|---:|
| −9 | 2.1 | 3.0 |
| −8 | 10.5 | 55.0* |
| −7 | 48.0 | 51.5 |
| −6 | 91.2 | 89.9 |

2. **Groups** (Column table, two groups):

| Control | Treated |
|---:|---:|
| 1.2 | 2.3 |
| 1.4 | 2.6 |
| 1.1 | 2.0 |

A matching `.prism` archive (`study.prism`) holds the same **Groups** table plus a saved analysis snapshot.

---

## Steps in the desktop app {#desktop-steps}

### 1. Import the file {#pzfx-import}

<!-- Verified GUI path (step 1): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_import_replace_or_merge_on_dirty_project -->

1. Choose **File › Import › Import .pzfx files…** (or **Import .prism files**) and pick your file.
2. If your current project has unsaved work, choose **Add to current project** or **Open as new project**.

**You should see:** each data table listed in the Navigator. If any unsupported block was skipped, **Import Warnings** opens automatically.

### 2. Review import warnings {#pzfx-warnings}

<!-- Verified GUI path (step 2): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit -->

Unsupported items, such as proprietary graph blocks, are skipped while your data tables import cleanly. Read the list and click **Close**. You can reopen it anytime from the **Warnings** pill in the status bar or **File › Import › Import Warnings**.

### 3. Check the imported tables {#pzfx-check}

<!-- Verified GUI path (step 3): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit -->

Click **Dose response** and **Groups** in the Navigator. Check column titles and replicate subcolumns. Excluded cells keep their place in the grid and appear struck through.

### 4. Export one table {#pzfx-export-one}

<!-- Verified GUI path (step 4): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

1. Open the table and choose **File › Export › Data Table (CSV)…**.
2. Set **Delimiter** and **Decimal separator**. For decimal-comma spreadsheets, choose **Semicolon (;)** with **Comma (,)**.
3. Pick a destination and save. Ending the filename with `.tsv` switches to tab-separated output automatically.

**You should see:** a clean CSV or TSV file where any excluded value carries a trailing `*`.

### 5. Export every table at once {#pzfx-export-all}

<!-- Verified GUI path (step 5): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

Choose **File › Export › All Data Tables (CSV)…** and pick a folder. **You should see:** one CSV file per data table in that folder.

---

## Reading the results & exporting {#reading-results}

- **Replicate subcolumns:** XY and Grouped replicate subcolumns export side by side as `Response:Y1`, `Response:Y2`, and so on.
- **Excluded values:** Excluded cells keep a trailing `*` in CSV and TSV output (for example `55.0*`), so downstream scripts never silently include them.
- **Live recompute vs. snapshots:** Verified `.prism` analyses recompute live; other saved analysis views import as read-only snapshots so numbers are never silently altered.
- **Legacy binary files:** Older binary `.pzf` files are refused with a clear error message rather than producing garbled tables.
- **Quick command-line conversion {#cli-mcp-steps}:** You can inspect and convert files without opening the desktop app:

```sh
curvebook-cli info experiment.pzfx
curvebook-cli convert experiment.pzfx groups.tsv --sheet "Groups"
curvebook-cli convert experiment.pzfx experiment.curvebook
curvebook-cli table.exportCsv --in experiment.curvebook --sheet-id groups --path groups-eu.csv --delimiter ";" --decimal-separator ","
```

For semicolon/decimal-comma options and batch flags, see the [CLI reference](../automation/cli.md). In an AI assistant connected via MCP, use `open_file` and `export_file`, or run the built-in `import_and_audit_legacy_file` prompt.

- **Export options at a glance {#exporting}:**

| Target | Desktop menu | What is written |
|---|---|---|
| Single CSV or TSV | **File › Export › Data Table (CSV)…** | Selected table (use `.tsv` for tabs) |
| All tables | **File › Export › All Data Tables (CSV)…** | One CSV per data table |
| CurveBook project | **File › Save As…** | Full project with analyses and graphs |
| Data-only `.pzfx` | **File › Export › .pzfx file…** | Data tables and info sheets only |

<!-- Verified GUI path (exporting): human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

> [!NOTE]
> `.pzfx` export saves data tables and info sheets only. Analyses, graphs, and layouts stay in your `.curvebook` project.

---

## What you learned & where next {#next}

- You imported `.pzfx` and `.prism` files locally, reviewed import warnings, and exported clean CSV or TSV tables with exclusions preserved.
- Next: learn about `.curvebook` archives and templates in [Files, import and export](../files.md), or run an analysis in [One-way ANOVA with Tukey](one-way-anova-tukey-export.md).
