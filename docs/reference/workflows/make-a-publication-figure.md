# Make a publication figure

<!-- Audience: Tier 2 Technical Reference — step-by-step workflow guide with desktop app and CLI/MCP paths. -->
<!-- Verified GUI paths: human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_25_31::wf25_human_violin_boxplot_bars_and_error_bars, human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->

## Goal {#goal}

Combine the one-way ANOVA graph from [One-way ANOVA with Tukey](one-way-anova-tukey-export.md) (Panel A) and the 4PL dose-response graph from [Fit a dose-response curve and find the EC50](dose-response-curve-ec50.md) (Panel B) into a single double-column publication figure with appropriate error bars, a colorblind-safe palette, aligned plot origins, preflight checks, and journal-sized SVG, PDF, and 300 DPI PNG exports.

---

## Seeded dataset {#dataset}

This guide reuses the two clean-room synthetic datasets from the previous guides inside one project:

- **Panel A (`Cytokine Assay`, Column table):** `Vehicle`, `Low Dose`, and `High Dose` (`n = 6` replicates per group) with Tukey significance brackets and Piepho CLD letters.
- **Panel B (`Agonist Dose-Response`, XY table):** $\log_{10}(\text{Conc})$ vs. duplicate responses with a 4PL curve fit and 95% confidence band.

---

## Desktop app steps {#desktop-steps}

<!-- Verified GUI path: human_wf_25_31::wf25_human_violin_boxplot_bars_and_error_bars -->

1. **Choose the right graph type and error bars for Panel A:**
   - Open the ANOVA graph and click **Change › Graph Type…** to compare **Bar with Replicates**, **Box-and-Whisker**, **Violin**, and **Aligned Dot Plot**.
   - With `n = 6` per group, show individual replicate points over the summary bar or median. Open the **Graph Inspector** (`Cmd/Ctrl+Shift+I`) and choose **SD** (to show data spread) or **95% CI** (to show precision of the mean); avoid bare dynamite bars without points.
2. **Apply a colorblind-safe palette and preview CVD / grayscale:**
   <!-- Verified GUI path: human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->
   - In the **Graph Inspector**, select **Okabe–Ito** (categorical groups) or **Paul Tol Bright**.
   - Check distinguishability using **View › Color Vision Preview** (Deuteranopia, Protanopia, Tritanopia, and Grayscale). The preview is non-mutating: it never alters your saved colors.
   - To copy typography, frame style, and palette from Panel A to another graph without overwriting its data, select the target graph and choose **Graph › Apply Style From**.
3. **Compose a two-panel layout at journal column width:**
   <!-- Verified GUI path: human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style -->
   - Choose **Insert › New Layout…** (or open **Layouts** in the **Navigator**).
   - Pick a journal width preset: **Double Column (180 mm)** for a side-by-side two-panel figure (or **Single Column (88 mm)** / **1.5 Column (130 mm)** for narrower figures).
   - Place the ANOVA graph in slot **A** and the 4PL dose-response graph in slot **B**. CurveBook adds live panel badges (`A`, `B`) automatically.
   - Choose **Graph › Layout › Align Plot Origins** so both panels share a clean horizontal baseline.
4. **Run preflight and export at final print size:**
   - Run **Analyze › Preflight Check** to verify minimum font sizes, hairline stroke widths, and margin clipping before submission.
   - Open **File › Export › Export Figure** (`toolbar.export_figure`) and export vector **SVG** (for vector editors), **PDF 1.7** (for manuscript submission and LaTeX), or **PNG / TIFF at 300–600 DPI**.

---

## CLI and MCP steps {#cli-mcp-steps}

With `cytokine.csv` and `dose-response.csv` in the working directory, run this `curvebook.batch.v1` manifest (`publication-figure.json`):

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "cytokine.csv",
      "sheet": "data-anova",
      "kind": "column"
    },
    {
      "path": "dose-response.csv",
      "sheet": "data-dose",
      "kind": "xy",
      "subcolumn_mode": "raw_replicates"
    }
  ],
  "commands": [
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "res-anova",
        "source_sheet_id": "data-anova",
        "kind": "one_way_anova",
        "multiplicity": "tukey"
      }
    },
    {
      "cmd": "transform.run",
      "params": {
        "sheet_id": "res-log-x",
        "source_sheet_id": "data-dose",
        "kind": "transform.math",
        "x_transform": "log10",
        "y_transform": null
      }
    },
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "res-4pl",
        "source_sheet_id": "res-log-x",
        "equation_id": "log_agonist_vs_response_4pl",
        "method": "rout"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-panel-a",
        "data_sheet_id": "data-anova",
        "kind": "column",
        "title": "Cytokine response"
      }
    },
    {
      "cmd": "graph.addComparisonBrackets",
      "params": {
        "sheet_id": "graph-panel-a",
        "result_sheet_id": "res-anova",
        "significant_only": true
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-panel-b",
        "data_sheet_id": "res-log-x",
        "kind": "xy",
        "title": "Agonist 4PL fit"
      }
    },
    {
      "cmd": "graph.setRegressionOverlay",
      "params": {
        "sheet_id": "graph-panel-b",
        "result_sheet_id": "res-4pl",
        "show_confidence_band": true
      }
    },
    {
      "cmd": "layout.create",
      "params": {
        "sheet_id": "layout-fig1",
        "title": "Figure 1",
        "preset": "double_column",
        "align_plot_origins": true
      }
    },
    {
      "cmd": "layout.addPanel",
      "params": {
        "sheet_id": "layout-fig1",
        "kind": "graph",
        "graph_sheet_id": "graph-panel-a",
        "bounds_pt": [18, 24, 232, 190]
      }
    },
    {
      "cmd": "layout.addPanel",
      "params": {
        "sheet_id": "layout-fig1",
        "kind": "graph",
        "graph_sheet_id": "graph-panel-b",
        "bounds_pt": [262, 24, 232, 190]
      }
    },
    {
      "cmd": "layout.alignOrigins",
      "params": {
        "sheet_id": "layout-fig1",
        "align": true
      }
    },
    {
      "cmd": "graph.preflightCheck",
      "params": {
        "sheet_id": "layout-fig1"
      }
    }
  ],
  "exports": [
    { "out": "figure-1.curvebook", "format": "curvebook" },
    { "sheet": "layout-fig1", "out": "figure-1.svg", "format": "svg" },
    { "sheet": "layout-fig1", "out": "figure-1.pdf", "format": "pdf" },
    { "sheet": "layout-fig1", "out": "figure-1.png", "format": "png", "dpi": 300 }
  ]
}
```

Run the manifest:

```sh
curvebook-cli batch publication-figure.json --workdir . --json
```

In an MCP client, call the same commands via `command_run` and inspect preflight diagnostics returned by `graph.preflightCheck` before exporting.

---

## Reading the results {#reading-results}

- **Error-bar choice:** Use **SD** to describe biological variation, **95% CI** to show uncertainty in the mean, and **median with IQR** (box or violin plot) for skewed distributions.
- **Color accessibility:** Categorical groups use Okabe–Ito or Paul Tol palettes; pair color with distinct marker shapes or line dashes so panels remain readable in grayscale print.
- **Preflight check:** `graph.preflightCheck` reports clipped labels, sub-5 pt typography, and thin hairlines so you can adjust panel sizes before exporting.
- For all graph families, palettes, page layouts, and export limits, see [Graphs and page layouts](../graphs.md#page-layouts) and [Export capabilities](../graphs.md#export-capabilities).

---

## Exporting {#exporting}

| Format | Recommended use | CLI / Export option |
|---|---|---|
| **SVG** | Vector editing, web, Inkscape / Illustrator | `format: "svg"` (optional transparent background) |
| **PDF 1.7** | Direct journal upload, LaTeX (`\includegraphics`) | `format: "pdf"` (`--pdf-version 1.7`, optional `--ttf-font`) |
| **PNG / TIFF** | Word, PowerPoint, journals requiring raster artwork | `format: "png"` or `"tiff"`, `dpi: 300` or `600` |
| **EMF** | Native vector paste on Windows | `format: "emf"` |
