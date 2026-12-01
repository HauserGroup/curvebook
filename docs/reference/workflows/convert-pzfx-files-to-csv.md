# Convert `.prism` and `.pzfx` files to CSV {#convert-pzfx-files-to-csv}

<!-- Audience: Tier 2 Technical Reference — step-by-step workflow guide with desktop app and CLI/MCP paths. -->
<!-- Verified GUI paths: human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

## Goal {#goal}

Inspect the tables inside an existing `.pzfx` or `.prism` file, export one or all tables to `.csv` or `.tsv` (including semicolon-delimited decimal-comma files), and convert the full workbook into a `.curvebook` project offline.

---

## Seeded dataset {#dataset}

This guide uses a clean-room synthetic `.pzfx` file (`experiment.pzfx`) with two tables:

1. **Dose response** (XY table, two replicate Y subcolumns, one excluded cell marked with `*`):

| `log dose` | `Response:Y1` | `Response:Y2` |
|---:|---:|---:|
| `-9` | `2.1` | `3.0` |
| `-8` | `10.5` | `55.0*` |
| `-7` | `48.0` | `51.5` |
| `-6` | `91.2` | `89.9` |

2. **Groups** (Column table, two groups):

| `Control` | `Treated` |
|---:|---:|
| `1.2` | `2.3` |
| `1.4` | `2.6` |
| `1.1` | `2.0` |

A clean-room `.prism` archive (`study.prism`) contains the same **Groups** table plus an analysis view snapshot.

---

## Desktop app steps {#desktop-steps}

<!-- Verified GUI path: human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit -->

1. **Open the file:** Choose **File › Open…** (or drag `experiment.pzfx` or `study.prism` onto the CurveBook window).
   - If you already have an open project with unsaved work, CurveBook asks whether to replace the project or merge the imported sheets into it.
2. **Review any import notices:** If the file contains unsupported vendor graphs or binary blocks, CurveBook imports the data tables cleanly and flags the skipped items in **Import Warnings** (reopen from the status bar or **File › Import › Import Warnings…**).
3. **Inspect the tables:** Click **Dose response** and **Groups** in the **Navigator** to verify column headers, replicate subcolumns, and excluded values (shown with strikethrough and preserved in the grid).
4. **Save as a native project:** Choose **File › Save As…** and save as `experiment.curvebook` so all tables, info sheets, and future analyses stay in one reproducible archive.
5. **Export one table to CSV or TSV:**
   <!-- Verified GUI path: human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->
   - Select the table you want to export and choose **File › Export › CSV Table…**.
   - Choose comma (`,`) with decimal point (`.`), semicolon (`;`) with decimal comma (`,`), or tab-separated `.tsv` output.
6. **Export every data table at once:** Choose **File › Export › Export All Data Tables…** and pick a destination folder to write one `.csv` file per table.

---

## CLI and MCP steps {#cli-mcp-steps}

### Inspect sheets and warnings

```sh
curvebook-cli info experiment.pzfx
curvebook-cli info study.prism
```

`info` lists every data table, info sheet, imported analysis, and warning without modifying the input file.

### Export the first table, a named sheet, or TSV

```sh
# Export the first table (Dose response) to CSV
curvebook-cli convert experiment.pzfx experiment.csv

# Export a specific table by title or sheet ID
curvebook-cli convert experiment.pzfx groups.csv --sheet "Groups"

# Export tab-separated values (.tsv inferred from extension, or pass --format tsv)
curvebook-cli convert experiment.pzfx groups.tsv --sheet "Groups"

# Convert a .prism archive table to CSV
curvebook-cli convert study.prism study-groups.csv
```

### Export with semicolon delimiter and decimal commas

Convert to a `.curvebook` project once, then call `table.exportCsv` with explicit delimiter and decimal-separator options:

```sh
curvebook-cli convert experiment.pzfx experiment.curvebook
curvebook-cli table.exportCsv \
  --in experiment.curvebook \
  --sheet-id groups \
  --path groups-eu.csv \
  --delimiter ";" \
  --decimal-separator ","
```

### Convert to a `.curvebook` project (and data-only `.pzfx`)

```sh
curvebook-cli convert experiment.pzfx experiment.curvebook
curvebook-cli convert study.prism study.curvebook
curvebook-cli convert experiment.curvebook export.pzfx
```

### Equivalent MCP tool calls

In an MCP client connected to `curvebook-cli mcp --workdir <dir>`, run `command_run` with:

1. `table.importPzfx` (`{"path": "experiment.pzfx"}`) or `project.open` (`{"path": "study.prism"}`)
2. `table.exportCsv` (`{"sheet_id": "groups", "path": "groups-eu.csv", "delimiter": ";", "decimal_separator": ","}`)
3. `project.save` (`{"path": "experiment.curvebook"}`)

---

## Reading the results {#reading-results}

- **Replicate subcolumns:** XY and Grouped replicate subcolumns export side by side as `Response:Y1`, `Response:Y2`, and so on.
- **Excluded values:** Cells marked excluded in `.pzfx` or `.prism` files keep a trailing `*` in CSV/TSV export (for example `55*`), so downstream scripts never silently treat excluded measurements as active observations.
- **Live recompute vs. read-only snapshots:** Verified `.prism` analyses recompute live; other saved analysis views import as read-only snapshots so numbers are never silently altered.
- **Legacy binary files:** Older binary `.pzf` files (and `.pzfx` files starting with a `PCFF` binary header) are refused with a clear error message rather than producing garbled tables.
- For full format boundaries, CSV quoting rules, and schema details, see [Files, import and export](../files.md).

---

## Exporting {#exporting}

| Target | Desktop menu | CLI command | What is written |
|---|---|---|---|
| Single CSV | **File › Export › CSV Table…** | `curvebook-cli convert in.pzfx out.csv --sheet "Groups"` | Selected table (`,` / `.` by default) |
| Single TSV | **File › Export › CSV Table…** (`.tsv`) | `curvebook-cli convert in.pzfx out.tsv --sheet "Groups"` | Tab-separated table |
| Decimal-comma CSV | **File › Export › CSV Table…** (`;` / `,`) | `curvebook-cli table.exportCsv --in proj.curvebook --sheet-id groups --path out.csv --delimiter ";" --decimal-separator ","` | Semicolon-delimited table with `,` decimals |
| All tables | **File › Export › Export All Data Tables…** | Loop `convert --sheet <id>` per table from `info --json` | One CSV per data sheet |
| CurveBook project | **File › Save As…** | `curvebook-cli convert in.pzfx out.curvebook` | Full native archive |
| Data-only `.pzfx` | **File › Export › .pzfx file…** | `curvebook-cli convert out.curvebook export.pzfx` | Data tables and info sheets only |

<!-- Verified GUI path: human_wf_import_export::s7_human_file_export_pzfx_preflight_modal_roundtrip_and_skip_prompt -->

> [!NOTE]
> `.pzfx` export saves your data tables and info sheets only. Analyses, graphs and layouts stay in your `.curvebook` project.
