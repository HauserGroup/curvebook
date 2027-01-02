# Files, persistence, crash recovery and interchange formats

<!-- Audience: Tier 2 Technical Reference (reference) — exhaustive container schemas, recovery limits, and interchange details belong here; link to Tier 1 guides (../open-pzfx-files.html or get-started.md) for scientist walkthroughs. -->

This technical reference specifies CurveBook's native project containers, schema versioning, write-ahead crash recovery, and rules for importing and exporting other formats. For a plain-language guide to opening `.pzfx` and `.prism` files, see [Open `.pzfx` and `.prism` files](../open-pzfx-files.html). For setup, see [Install CurveBook](get-started.md).

For binary `.prism` and XML `.pzfx` internals, see the [Empirical `.prism` and `.pzfx` format specification](../pzfx-format-specification.html). For automation commands and flags, see [CLI automation](automation/cli.md) and the [CLI and MCP command registry](registry/commands.html).

---

## Which format should I choose? {#choose-format}

| Format | Data tables | Analyses & results | Graphs & layouts | Checkpoints | Best use case |
|---|---|---|---|---|---|
| `.curvebook` | Full | Full | Full | Yes | Everyday projects and single-file sharing. |
| `.curvebook.d/` | Full | Full | Full | Yes | Git version control and clean line-by-line diffs. |
| `.cbtemplate` | Structure & formulas | Pipeline specs | Styling & layout | No | Reusable lab workflows without raw measurements. |
| `.pzfx` | Data & Info only | Not exported | Not exported | No | Legacy XML data interchange. |
| `.prism` | Data & Info only | Not exported | Not exported | No | Modern archive data interchange. |

---

## Native project containers and templates {#native-formats}

### `.curvebook` deterministic ZIP archive {#curvebook-zip}

A `.curvebook` file is a standard ZIP archive written with deterministic entry ordering and timestamps and validated with CRC-32 checksums:

| Entry path | Contents | Integrity and limits |
|---|---|---|
| `manifest.json` | Format tag, schema version, sheet index, and asset descriptors. | Schema-validated with `document_crc32`. |
| `document.json` | Canonical project JSON (2-space indented, falling back to compact JSON for large projects), without inline image bytes. | Checked for finite numbers, size limits, and an acyclic DAG. |
| `sheets/<id>.csv` | RFC-4180 CSV snapshot of each data table (`*` marks excluded cells). | Per-sheet CRC-32 verified against `manifest.json`. |
| `assets/<asset_id>.<ext>` | Content-addressed embedded images (PNG, JPEG, or TIFF). | Up to 32 MiB and 67,108,864 pixels; CRC-32 and SHA-256 verified. |

Archive structure and safety limits:

- **Manifest metadata:** `manifest.json` records the archive format tag, schema version, project kind and title, document CRC-32, and per-sheet and per-asset descriptors.
- **Hard size and path caps:** Saving, reopening, and importing projects enforce caps of 128 MiB compressed size, 4,096 ZIP entries, and 256 MiB per-entry and total uncompressed bytes. Pretty-printed 2-space `document.json` is written up to 64 MiB per entry or 128 MiB total, switching to compact JSON above that threshold. Generic ZIP imports cap reads at 64 MiB per entry and 128 MiB cumulative bytes. Strict path checks reject `..` traversal, absolute paths, and symlink escapes.
- **Atomic writes:** Every save writes a temporary file, syncs it to disk, and renames it into place atomically.

### `.curvebook.d/` unpacked project directory {#unpacked-dir}

CurveBook can also read and write a project as an unpacked `.curvebook.d/` directory (**File › Open Unpacked Folder…**), which produces clean line-by-line Git diffs:

- The directory mirrors the `.curvebook` layout exactly on disk (`manifest.json`, `document.json`, `sheets/<id>.csv`, and `assets/<asset_id>.<ext>`).
- Non-archive files such as `.git/`, READMEs, or notes are preserved; stale sheet CSVs and unused image assets from earlier manifests are pruned.
- Opening applies canonical path checks, symlink boundary checks, archive size limits, and CRC-32 validation.

### `.cbtemplate` reusable templates {#cbtemplate}

Saving a template (**File › Save Template…**) writes a `.cbtemplate` archive with project-specific measurements removed—raw table observations, exclusion notes, plate well origins, external linked file references, navigator origin badges, cached result numbers, and imported result snapshots—while pruning any overlays or layout items that referred to dropped imported results.

A template keeps:

- Table archetypes, column headers, subcolumn modes, and `=` Calculated Variable formulas.
- Info sheet constants referenced by hooks.
- Complete analysis pipelines, parameter rules and sharing, graph styling, axis settings, live equations, and page layout geometry.
- Referenced embedded images (unreferenced images are dropped).

Choosing **File › New Project from Template…** creates a new, independent project ready for incoming data.

### `.cbplate` microplate layouts {#cbplate}

Reusable role layouts for 96-well (8×12) and 384-well (16×24) microplates save as UTF-8 JSON files with the single extension `.cbplate` (format version 1), separate from `.cbtemplate` project archives and `.json` result exports. Legacy unversioned plate JSON upgrades in memory from v0 to v1; files with a newer format version are refused on open and never overwritten on save. Every write is atomic.

### Complete-workspace sharing vs. linked data {#sharing}

A `.curvebook` archive bundles all data tables, exclusion notes, plate well origins, Info constants, results, graphs, and page layouts into one self-contained file. Projects with import links to external files on disk keep provenance metadata for those sources. Under CLI or MCP `--workdir` containment, external links outside the allowed workspace root are rejected.

---

## Schema versioning and forward-overwrite refusal {#schema-versioning}

| Format or record | Current version | Migration and compatibility |
|---|---:|---|
| Project and template (`document.json`, `manifest.json`) | 20 | Upgrades schemas 0–20 automatically; rejects versions > 20. |
| Plate map layout (`.cbplate`) | 1 | Upgrades legacy v0 to v1 in memory; rejects versions > 1. |
| User preferences (`preferences.json`) | 1 | Preserves unknown extension keys; refuses to overwrite versions > 1. |
| Recovery WAL (`ops.journal` / `curvebook.lock`) | 2 / 1 | Validates per-line CRC-32; upgrades v1 journals to v2 in memory. |

Recent project schema additions:

- **v20:** Canonicalizes six legacy duplicate specification fields ahead of 1.0 (AUC replicate mode, correlation method, repeated-measures ANOVA sphericity correction, survival status codes, nonlinear model-comparison settings, and removing an unused grouped-table stacking flag) so projects from v0–v19 migrate forward automatically to a single canonical representation.
- **v19:** Adds explicit user-authored dynamic file/sheet tokens `{{file:save_date}}` (expanding only when a save or export date is supplied, staying literal when unsaved) and `{{file:sheet_name}}` (resolving to the title of the currently rendered graph, layout, or exported sheet; projects from v0–v18 open unchanged).
- **v18:** Adds optional reusable study-role and quantity declarations (`study_design`) on data sheets, copied into new analyses only without rewriting existing analyses (projects from v0–v17 open unchanged).
- **v17:** Adds the Curvebook and Curvebook bright palettes (projects from v0–v16 open unchanged, and their graphs keep the palette they were saved with).
- **v16:** Adds the `ConcentrationToLogM` mathematical transform preset converting molar concentrations (`M`, `mM`, `µM`, `nM`, `pM`) directly to `log10[M]` alongside `ConcentrationToNegativeLogM` (`pX = -log10[M]`) (projects from v0–v15 open with additive defaults).
- **v15:** Adds live external `.xlsx` workbook links (targeting Excel structured Tables, single-area defined names, or worksheet A1 ranges with fail-closed uncached-formula protection), relative-path fallback for cross-machine folder portability, linked-region refresh audit metadata, dynamic `{{file:...}}` template hooks, and automatic stripping of external file links when saving `.cbtemplate` templates (projects from v0–v14 open with additive defaults).
- **v14:** Adds Raincloud plot type, bi-symmetric `symlog10` and `asinh` axis scales, asymmetric autolimit margins, plot aspect-ratio lock modes, semantic palette-slot binding, pattern fills, continuous colormap binning/clip caps/diverging centre/`NaN` swatches, selective dense-scatter rasterization thresholds, protrusion-based multi-panel grid layouts with gutters and shared/reversed page legends, figure marker shape cycles, linear-regression `ReplicateFitMode`, frozen result sheets, and explicit series/overlay style-override inheritance (projects from v0–v13 open with additive defaults).
- **v13:** Supports Welch-first statistical defaults for new analyses and additive study/provenance metadata while preserving legacy `UnpairedT` and `OrdinaryAnova` selections on reopened v0–v12 projects.
- **v12:** Adds shared figure styling under the unified publication profile (pre-v12 projects migrate forward preserving their historical canvas size, title visibility, and error-bar display settings).
- **v11:** Adds opt-in significance stars and exact numeric bracket labels.
- **v10:** Adds statistical method options, diagnostic plot specifications, Extract & Rearrange role bindings, and live-link import filters/reshape settings.
- **Load hygiene:** On load, any dangling active-sheet or family-anchor reference is cleared with a warning.

Before CurveBook overwrites an existing `.curvebook`, `.cbtemplate`, `.curvebook.d/`, or `.cbplate` target, it checks the on-disk schema version. If the file was written by a newer schema version than the running release supports, CurveBook refuses the write and leaves the newer file byte-for-byte untouched.

---

## WAL crash recovery {#crash-recovery}

CurveBook does not save your project file automatically. The recovery journal only lets you restore unsaved work after a crash, so keep saving with **File › Save**.

Desktop GUI sessions maintain a write-ahead crash recovery journal in the platform recovery directory (or `<portable>/curvebook-data/recovery/`). Setting `CURVEBOOK_NO_PREFS=1` disables the journal. The journal uses these files:

| Recovery file | Purpose | Limits and integrity |
|---|---|---|
| `curvebook.lock` | Lock lease preventing concurrent processes from corrupting the journal. | Reclaims expired leases and leases held by dead local PIDs; isolates parallel sessions. |
| `snapshot.curvebook` | Periodic baseline archive written on open and at structural checkpoints. | Same CRC-32 checks and archive caps as a `.curvebook` file. |
| `ops.journal` | Append-only NDJSON log of document-changing commands. | Capped at 32 MiB total, 16 MiB per line, and 65,536 records. |
| `kept_work.json` | Marks a snapshot left by an exit that did not ask about unsaved changes, with the project title and source file path. | Removed when you save, restore, or discard the work. |

If a crash truncates the end of `ops.journal` or a CRC-32 check fails, replay stops cleanly at the last valid record and reports recovery diagnostics.

If CurveBook is closed without asking about unsaved changes (for example **Quit** in the macOS Dock menu, or logging out), the next launch shows the work of the first window as unsaved and lists the rest under **Recovered Unsaved Work**. The files stay in the recovery directory until you save or discard the work. On macOS and Linux, other accounts cannot read the recovery directory unless they already have permission to write to it.

---

## Supported interchange formats and CSV parsing rules {#interchange-and-csv}

### Supported imports

- **Native formats:** `.curvebook` project archives, `.curvebook.d/` unpacked directories, and `.cbtemplate` templates.
- **Delimited text:** `.csv` and `.tsv` files, plus pasted delimited text (**File › Import › Import Data…**).
- **`.xlsx` workbooks:** Worksheet tables with bounded OOXML parsing (see [Tabular import options](tables.md#tabular-import-options)).
- **`.pzfx` files** (**File › Import › Import .pzfx files…**):
  - Imports all eight table archetypes (including large-table and XSLT-wrapped files), preserving replicate and summary subcolumn modes, rich text, Symbol-font Unicode mappings, row/column/subcolumn titles, display decimals, exclusion masks, floating notes, and Info sheets.
  - Legacy binary `.pzf` files—including `PCFF`-prefixed binary files that carry a `.pzfx` extension—are not supported and fail with a clear error before XML decoding. Re-save them as XML `.pzfx` or `.prism` files first (see the [empirical `.prism` and `.pzfx` specification](../pzfx-format-specification.html)).
- **`.prism` files** (**File › Import › Import .prism files…**; data-only export via **File › Export › .prism file…**):
  - Imports all eight table archetypes and Info sheets, covering generated X sequences, replicate, summary, and offset modes, subcolumn titles, display decimals, exclusions, and rich text.
  - **Live recompute of verified analyses:** Analyses matching CurveBook's verified designs (without untranslated options) import as live computed result sheets and recalculate automatically on open:
    - Two-tailed unpaired, paired, and Welch *t*-tests.
    - Ordinary one-way ANOVA with no post-test, Tukey, or Dunnett multiple comparisons.
    - Ordinary two-way ANOVA with interaction and no post-test.
    - Descriptive statistics, area under the curve, and outlier detection on single-subcolumn or pooled replicate tables.
  - **Read-only snapshots for other designs:** Other designs and analyses with untranslated options (such as one-tailed tests, additive two-way ANOVA without interaction, or row-averaged multi-subcolumn outlier detection) import as clearly labeled read-only snapshots (**Imported** or **Imported stale**, never **Up to date**). Imported snapshots never feed scalar hooks or downstream analyses, and methods reports list them separately under *"Imported results (not computed by CurveBook)"*.
  - **Transient verification, disagreement warnings and fallback:** On open, CurveBook compares each live recomputed analysis against the file's stored results in memory only (cached `.prism` values are never persisted in `.curvebook` files). If a recomputed value differs beyond tolerance, CurveBook records a warning naming the analysis, quantity, and both values, and CurveBook's live result stands. If live recomputation fails on degenerate inputs, CurveBook falls back automatically to the cached snapshot with a warning.
  - **Rebuilt graphs and previews:** For `.prism` graph sheets with resolvable source datasets, CurveBook rebuilds editable archetype-default graphs, imports floating notes as text annotations, and labels each rebuilt graph *"rebuilt from data, original styling not imported"*. CurveBook also extracts available raster preview PNGs with bounded ZIP validation and never decodes proprietary binary styling blobs (see the [empirical `.prism` and `.pzfx` specification](../pzfx-format-specification.html)).

### Project merging, origin badges and import warnings

- **Import warnings:** Non-fatal `.pzfx`, `.prism`, or `.xlsx` import notes (skipped archive parts, proprietary binary graph entries, unsupported elements, recomputed-vs-stored disagreements, and snapshot fallbacks) appear in the **Import Warnings** panel, reachable from the status bar or **File › Import › Import Warnings**.
- **Project merging:** **File › Merge Project…** (or dragging a file onto an occupied workspace) copies sheets from another `.curvebook`, `.curvebook.d/`, `.cbtemplate`, `.pzfx`, `.prism`, or `.xlsx` file into the current project as a one-time copy with no live links between files.
- **ID remapping and origin badges:** Conflicting sheet IDs are remapped automatically across all references while leaving the open project's file path, active selection, and checkpoints intact. Merged sheets carry a Navigator origin badge recording only the source filename and format (never the full directory path), which you can clear at any time.
- **Replace-or-merge prompt:** Opening or importing a `.prism`, `.pzfx`, or `.xlsx` file into an occupied or unsaved project prompts you to choose **Add to current project** or **Open as new project**.

### Supported exports

- **Native formats:** `.curvebook`, `.curvebook.d/`, and `.cbtemplate`.
- **`.pzfx` data-only export** (**File › Export › .pzfx file…**): `.pzfx` export saves your data tables and info sheets only. Analyses, graphs and layouts stay in your `.curvebook` project. Writes an atomic copy without changing the open project path or unsaved state, and shows a preflight summary of any dropped items. Written to match the `.pzfx` structure of real files; not tested in other applications, which may reject files for non-structural reasons such as checksums or version gates.
- **`.prism` data-only export** (**File › Export › .prism file…**): Writes an atomic copy containing all eight table archetypes, replicate and summary modes, generated sequence/time-span X columns, exclusions, linked Info sheets, and data-sheet floating notes. Analyses, graphs, and layouts stay in `.curvebook` and are listed in the preflight summary; editable `.prism` graphs and layouts rely on proprietary binary blobs (see the [empirical `.prism` and `.pzfx` specification](../pzfx-format-specification.html)).
- **CSV and JSON exports:** Export one table with **File › Export › Data Table (CSV)…**, all tables at once (one file per table) with **File › Export › All Data Tables (CSV)…**, results as single-tab or tidy CSV with **File › Export › Results (CSV)…**, or structured JSON with **File › Export › Results (JSON)…** (including result provenance).
- **Publication figures:** Export SVG, PDF 1.7, `.emf`, PNG, TIFF, or JPEG via **File › Export › Figure…** (see [Graphs and export capabilities](graphs.md#export-capabilities)).
- **PowerPoint presentations (`.pptx`):** Export selected graphs and layouts as 16:9 widescreen or 4:3 standard slides via **File › Export › PowerPoint (.pptx)…** or the Navigator multi-selection menu. By default each slide embeds an editable SVG alongside a 300 DPI PNG fallback, with optional `.emf` or PNG-only modes and slide titles. Use PNG mode (or standalone PDF / outlined SVG) when exact cross-platform font parity is required ([Export typography and cross-platform parity](graphs.md#export-typography)).
- **Word documents (`.docx`):** Export selected figures, native Word result tables, and an optional methods paragraph or full report via **File › Export › Word (.docx)…**. Failed result sheets are refused with an error, and imported or stale result warnings appear in the export summary. Use PNG mode for exact cross-platform font parity ([Export typography and cross-platform parity](graphs.md#export-typography)).
- **Methods reports:** **File › Export › Methods Report…** writes an analytical summary as plain text (`.txt`), Markdown (`.md`), or LaTeX (`.tex`), chosen by file extension. Imported `.prism` snapshots appear in a separate section, *"Imported results (not computed by CurveBook)"*.

### CSV and TSV parsing and formatting rules {#csv-rules}

- **Size limits:** Up to 64 MiB per CSV or TSV file and 10,000,000 dense imported cells.
- **RFC-4180 quotes and BOM:** Strips a leading UTF-8 BOM, honors standard `""` quote escaping, and preserves newlines inside quoted fields.
- **Delimiter auto-detection:** Inspects the first 10 non-empty lines to choose between tab (`.tsv`), semicolon (`;` with `,` decimals), and comma (`,` with `.` decimals).
- **Exclusions and missing values:** By default, numbers prefixed with `*` (such as `*4.52`) import as excluded values. Empty cells and `NA`, `NaN`, `null`, or a lone `.` import as empty cells.
- **Default export delimiters:** Result CSV export writes all tabs in tidy format by default (or a single tab if specified). Both table and result CSV exports match the active locale's decimal separator (`,` delimiter with `.` decimals, or `;` delimiter with `,` decimals); saving with `.tsv` selects tab delimiters automatically.
