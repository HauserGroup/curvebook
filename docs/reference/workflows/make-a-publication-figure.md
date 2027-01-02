# Make a publication figure

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, layout presets, and export options in ../automation/batch-recipes.md or ../graphs.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_25_31::wf25_human_violin_boxplot_bars_and_error_bars, human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->

## Goal {#goal}

Combine two finished graphs into one manuscript-ready two-panel figure. By the end you will pick a clear graph type and error bars, apply a colorblind-safe palette across both panels, align panels A and B on a shared page layout, run preflight checks, and export at print quality.

**Time:** about 10 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Multi-Panel Publication Figure**. Pick **Starter Data Only** to load both source tables, or **Finished Example** to inspect the completed two-panel layout right away.

---

## Example datasets {#dataset}

The built-in project pairs two linked experiments in one file:

- **Panel A (Inhibitor Dose-Response, XY table):** Nine log10 concentrations for **Compound A** and **Compound B** in triplicate (the same table used in [Fit a dose-response curve and find the EC50](dose-response-curve-ec50.md)), plotted with 4PL curves and 95% confidence ribbons.
- **Panel B (Endpoint Efficacy Summary, Column table):** Residual activity (%) at 100 nM (*n* = 6 per group, normalized to mean Vehicle = 100%—disclose whether normalization was used only for display or entered the statistical test), analyzed with one-way ANOVA (CurveBook defaults to **Welch's ANOVA** with **Games–Howell**; ordinary one-way ANOVA with **Tukey HSD** assumes equal population variances beforehand):

| Vehicle | Compound A | Compound B |
|---:|---:|---:|
| 99.2 | 18.4 | 48.2 |
| 101.5 | 21.2 | 51.6 |
| 97.8 | 19.6 | 46.9 |
| 100.4 | 17.9 | 50.1 |
| 98.6 | 20.5 | 49.4 |
| 102.1 | 19.1 | 47.8 |

![CurveBook desktop window showing the source dose-response table and Project Navigator with both tables for the two-panel figure](../../images/workflows/wf-publication-figure-layout-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Choose the graph type and error bars for Panel B {#fig-type}

<!-- Verified GUI path (step 1): human_wf_25_31::wf25_human_violin_boxplot_bars_and_error_bars, human_wf_59_65::r29_13_human_graph_type_and_palette_galleries -->

1. Open **Endpoint Efficacy at 100 nM** from the **Project Navigator** (in **Finished Example**, or after running one-way ANOVA on **Endpoint Efficacy Summary**).
2. Click a thumbnail in the graph-type gallery on the toolbar, or choose **Change › Change Graph Type…** (**More…**).
3. With six replicates per group, keep **Scatter Dot Plot + Crossbar** (the data-first default) — or, if a journal requests another summary layout, switch to **Bar with Individual Points** or **Box and Whiskers (Tukey / Min-Max)** so every observation stays visible (reserve **Violin Plot** for larger groups where individual points become too dense to count).
4. Keep **95% CI** error bars to show precision of the mean, or switch to **SD** to show biological spread. Click **OK**.

**You should see:** the efficacy graph redrawn with all individual points clearly visible.

### 2. Apply a colorblind-safe palette and match both panels {#fig-palette}

<!-- Verified GUI path (step 2): human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes, human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_59_65::r29_13_human_graph_type_and_palette_galleries -->

1. Click **Palette** on the toolbar (or open the **Format Inspector** on the **Data** tab) and choose **Curvebook** (the default for new graphs), **Curvebook bright**, or **Okabe-Ito**.
2. Check readability with **View › Color Vision Preview** (**Deuteranopia**, **Protanopia**, **Tritanopia**, and **Grayscale Print**). Switch back to **Normal Vision** when done; previews never alter saved colors.
3. Open **Dose-Response 4PL Inhibition**, choose **Change › Apply Style From…**, pick the efficacy graph, and click **OK**.

**You should see:** both panels share one palette and remain legible in grayscale and color-vision previews.

### 3. Compose the two-panel page layout {#fig-layout}

<!-- Verified GUI path (step 3): human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style -->

1. Choose **Insert › New Page Layout**.
2. In the layout inspector under **Add Graph Panel**, click **Dose-Response 4PL Inhibition** (Panel A) and then **Endpoint Efficacy at 100 nM** (Panel B).
3. Set panel badges to **A, B**.
4. Click **Align Plot Origins**.

**You should see:** a double-column page layout with panels A and B aligned on a shared X-axis baseline.

![CurveBook desktop window showing the two-panel page layout combining the fitted 4PL curve in Panel A and the bracketed efficacy graph in Panel B, with Project Navigator](../../images/workflows/wf-publication-figure-layout-figure.png)

### 4. Run preflight checks and export {#fig-export}

<!-- Verified GUI path (step 4): human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->

1. Choose **File › Export › Check Before Export** and resolve any warnings about clipped labels, sub-5 pt text, or overly thin hairlines.
2. Choose **File › Export › Figure…**.
3. Pick **PDF (Vector)** for journal submission or LaTeX, **SVG (Vector)** for vector editing, or **PNG (Raster)** / **TIFF (Deflate)** at 300–600 DPI for Word or slides. Click **Export**.

**You should see:** a print-sized figure file ready for your manuscript.

---

## Reading the results & exporting {#reading-results}

- **Figure caption & disclosure checklist:** Before submitting your exported figure, verify that the figure and its caption include:
  - **Sample size and unit:** State the independent sample size *n* per group and the experimental unit (for example, "*n* = 6 independent wells per group").
  - **Interval definitions:** Name the exact interval type and level for every panel (for example, "Panel A: 95% confidence band for the 4PL fit; Panel B: mean and 95% CI"). Never use bare `±` without stating SD, SEM, or CI.
  - **Statistical annotations:** For Panel B comparison brackets, report numeric *P* values, the test name, and the multiplicity adjustment (and α if using stars or compact letters). If you annotate only a subset of the family's comparisons on the figure, state how many are shown (for example, "2 of 3 comparisons shown") and the selection rule in the caption while keeping the full family in the results table.
  - **Omissions and normalization:** Note any excluded or missing observations (with counts and reasons) and identify the normalization reference (for example, mean Vehicle = 100%) and whether it affected the analysis or only the display.
  - **Accessible description:** Pair the figure with concise plain-language alt text stating what each panel compares, the scales, and the main numerical results.
- **Error-bar choice:** Report **SD** for biological variability, **95% CI** for precision of the mean, and **median with IQR** for skewed distributions.
- **Accessible color:** Pair Curvebook, Okabe–Ito, or Paul Tol palettes with distinct marker shapes or dashes so every series stays distinct in grayscale print.
- **Export formats {#exporting}:**

| Format | Best for |
|---|---|
| **PDF (Vector)** | Direct journal upload and LaTeX manuscripts |
| **SVG (Vector)** | Further editing in Inkscape or Illustrator |
| **PNG / TIFF (300–600 DPI)** | Word, PowerPoint, and journals requesting raster artwork |
| **EMF** | Native vector paste on Windows |

- **Automate this workflow {#cli-mcp-steps}:** Assemble and export this layout headlessly with the [publication-figure batch recipe](../automation/batch-recipes.md#publication-figure). In an MCP-connected AI assistant, invoke the built-in `publication_figure_checklist` prompt.

---

## What you learned & where next {#next}

- You styled two graphs with a colorblind-safe palette, aligned them on a shared two-panel page layout, ran preflight checks, and exported print-ready artwork.
- Next: see journal column widths, font options, and export limits in [Graphs and page layouts](../graphs.md#page-layouts).
