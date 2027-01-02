# Convert `.prism` and `.pzfx` files to CSV {#convert-pzfx-files-to-csv}

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put full CLI flags and format schemas in ../automation/cli.md or ../files.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

## Goal {#goal}

Extract data tables from an existing `.pzfx` or `.prism` file without uploading anything to the cloud. By the end you will inspect the imported tables, review any import warnings, export one or all tables to CSV or TSV (including European semicolon/decimal-comma files), and optionally save the workbook as a `.curvebook` project.

**Time:** about 5 minutes. **You need:** CurveBook installed. Everything runs offline on your machine.

---

## Example dataset {#dataset}

This walkthrough uses a synthetic `.pzfx` file (`experiment.pzfx`) containing two tables:

1. **Dose response** (XY table, two replicate Y subcolumns, one excluded value marked `*`):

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
2. If your open project has unsaved edits, pick **Add to current project** or **Open as new project**.

**You should see:** every data table listed under **Data Tables** in the **Project Navigator**. If any unsupported block was skipped, **Import Warnings** opens automatically.

### 2. Review import warnings {#pzfx-warnings}

<!-- Verified GUI path (step 2): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit -->

Unsupported items, such as proprietary graph styling blocks, are skipped cleanly while your numerical tables import intact. Review the summary and click **Close**. Reopen it anytime from the **Warnings** pill in the status bar or **File › Import › Import Warnings**.

### 3. Verify the imported tables {#pzfx-check}

<!-- Verified GUI path (step 3): human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit -->

Click **Dose response** and **Groups** in the **Project Navigator**. **You should see:** column titles, replicate subcolumns, and excluded values (struck through in place) preserved accurately.

### 4. Export one table to CSV or TSV {#pzfx-export-one}

<!-- Verified GUI path (step 4): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

1. Open the table and choose **File › Export › Data Table (CSV)…**.
2. Pick your **Delimiter** and **Decimal separator**. For decimal-comma spreadsheets, select **Semicolon (;)** with **Comma (,)**.
3. Choose a destination and save. Ending the filename in `.tsv` writes tab-separated output automatically.

**You should see:** a clean CSV or TSV file where any excluded number retains its trailing `*`.

### 5. Export every table at once {#pzfx-export-all}

<!-- Verified GUI path (step 5): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

Choose **File › Export › All Data Tables (CSV)…** and select a folder. **You should see:** one CSV file per data table written into that folder.

---

## Reading the results & exporting {#reading-results}

- **Replicate subcolumns:** XY and Grouped subcolumns export side by side as `Response:Y1`, `Response:Y2`, and so on.
- **Excluded values:** Excluded cells keep a trailing `*` (such as `55.0*`), so downstream R or Python scripts never include them by mistake.
- **Live recompute vs. snapshots:** Verified `.prism` analyses recompute live in CurveBook; other saved views import as read-only snapshots so historical numbers are never silently altered.
- **Legacy binary files:** Older binary `.pzf` files are refused with a clear message rather than producing garbled tables.
- **Quick command-line conversion {#cli-mcp-steps}:** Inspect and convert files headlessly from a terminal:

```sh
curvebook-cli info experiment.pzfx
curvebook-cli convert experiment.pzfx groups.tsv --sheet "Groups"
curvebook-cli convert experiment.pzfx experiment.curvebook
curvebook-cli table.exportCsv --in experiment.curvebook --sheet-id groups --path groups-eu.csv --delimiter ";" --decimal-separator ","
```

For full CLI flags, see the [CLI reference](../automation/cli.md). In an MCP-connected AI assistant, use `open_file` and `export_file`, or run the built-in `import_and_audit_legacy_file` prompt.

- **Export options at a glance {#exporting}:**

| Target | Desktop menu | What is written |
|---|---|---|
| Single CSV or TSV | **File › Export › Data Table (CSV)…** | Selected table (use `.tsv` for tabs) |
| All tables | **File › Export › All Data Tables (CSV)…** | One CSV per data table |
| CurveBook project | **File › Save As…** | Full project with analyses and graphs |
| Data-only `.pzfx` | **File › Export › .pzfx file…** | Data tables and info sheets only |

<!-- Verified GUI path (exporting): human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

> [!NOTE]
> `.pzfx` export saves data tables and info sheets only. Analyses, graphs, and page layouts stay in your `.curvebook` project.

---

## What you learned & where next {#next}

- You imported `.pzfx` and `.prism` files offline, inspected import warnings, and exported clean CSV or TSV tables with exclusions intact.
- Next: learn about `.curvebook` archives and templates in [Files, import and export](../files.md), or run an analysis in [One-way and Welch ANOVA with multiple comparisons](one-way-anova-tukey-export.md).
