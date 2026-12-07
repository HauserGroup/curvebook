# One-way ANOVA with Tukey, and exporting the results

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app and CLI/MCP paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)" (T4, T7, T10 apply to how-to guides). -->
<!-- Verified GUI paths: human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

## Goal {#goal}

Compare three treatment groups. By the end you will have an ordinary one-way ANOVA with Tukey comparisons, know how to switch to Dunnett, Welch, or Kruskal–Wallis when the data call for it, and have a graph with significance brackets or Compact Letter Display (CLD) letters, ready to export.

**You need:** CurveBook installed and the basics from the [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **One-Way ANOVA & Tukey Brackets**. Choose **Starter Data Only** to start from the four-arm `Cytokine Dose Screen` table (`n = 6` per arm; ordinary ANOVA *F* = 599.94, *P* < 0.0001, *R*² = 0.989), or **Finished Example** to inspect the completed Tukey HSD results and bracketed bar graph.

![Four-arm Cytokine Dose Screen column table with six replicates per arm](../../images/workflows/wf-one-way-anova-tukey-table.png)

![Bar-with-points graph of Cytokine Dose Screen with significant Tukey comparison brackets](../../images/workflows/wf-one-way-anova-tukey-figure.png)

---

## Example dataset {#dataset}

Clean-room synthetic cytokine measurements (`pg/mL`, `n = 6` replicates per group) in a Column table (`Cytokine Assay`):

| `Vehicle` | `Low Dose` | `High Dose` |
|---:|---:|---:|
| `10.2` | `14.8` | `24.1` |
| `11.1` | `15.5` | `25.8` |
| `9.8` | `14.2` | `23.4` |
| `10.6` | `16.0` | `26.2` |
| `10.4` | `15.1` | `24.9` |
| `10.9` | `15.4` | `25.0` |

---

## Desktop app steps {#desktop-steps}

### 1. Create the column table {#anova-create}

<!-- Verified GUI path: human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

1. On **Welcome to CurveBook**, click **New Data Table**, then **Column**, then **Create Table**.
2. Name the columns `Vehicle`, `Low Dose`, and `High Dose`.
3. Paste the dataset above into the grid.

**You should see:** three filled columns, plus a linked column graph in the Navigator under **Graphs**.

### 2. Run the one-way ANOVA {#anova-run}

1. Click **Analyze** on the toolbar (`Cmd/Ctrl+Shift+A`).
2. Type `anova` in the search box, choose **One-Way ANOVA and Nonparametric Alternatives**, and click **OK**.

**You should see:** a results sheet with an ordinary one-way ANOVA. No post-hoc test is applied yet.

### 3. Add Tukey comparisons {#anova-tukey}

<!-- Verified GUI path: human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->

1. With the results sheet open, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Alt+P`).
2. On the **Multiple Comparisons** tab, choose **Tukey HSD**.
3. Click **OK**.

**You should see:** a multiple-comparisons table with the mean difference, 95% confidence interval, and adjusted *P* value for every pair.

### 4. Check assumptions, and switch test if needed {#anova-switch}

<!-- Verified GUI path: human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets (Dunnett, Welch), human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons (Kruskal–Wallis with Dunn) -->

Read the assumption banner at the top of the results sheet. It reports normality and equal-variance checks but never switches the test for you. Open **Analyze › Change Analysis Parameters…** again and pick the case that fits:

- **Compare each dose with Vehicle only:** on **Multiple Comparisons**, choose **Dunnett**.
- **Group variances look unequal:** on **Experimental Design**, click **Welch**.
- **Data are skewed or ordinal:** on **Experimental Design**, clear **Assume Gaussian (Parametric)**. Then, on **Multiple Comparisons**, choose **Dunn**.

Click **OK**. **You should see:** the results sheet recalculated with the new method.

### 5. Add significance brackets or CLD letters {#anova-brackets}

<!-- Verified GUI path: human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons (Graph menu), human_wf_19_24::wf24_human_significance_brackets_stars_and_axes (Auto-Add), human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba (CLD Only, live update) -->

1. Open the column graph from the Navigator.
2. Choose **Insert › Pairwise Comparisons…**.
3. Click **Auto-Add Comparisons**.
4. Under **Display Mode**, choose **Brackets Only**, **CLD Only**, or **Brackets + CLD**. Under **Labels**, choose **Stars** or **Numeric p/q**.

**You should see:** brackets or letters (A, B, …) above the bars. Change a value in the table and they update by themselves.

---

## CLI and MCP steps {#cli-mcp-steps}

Save the dataset as `cytokine.csv` and run this `curvebook.batch.v1` manifest (`anova-workflow.json`):

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "cytokine.csv",
      "sheet": "data-1",
      "kind": "column"
    }
  ],
  "commands": [
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "anova-tukey",
        "source_sheet_id": "data-1",
        "kind": "one_way_anova",
        "multiplicity": "tukey",
        "title": "One-way ANOVA (Tukey)"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "anova-dunnett",
        "source_sheet_id": "data-1",
        "kind": "one_way_anova",
        "multiplicity": "dunnett",
        "title": "One-way ANOVA (Dunnett vs Vehicle)"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "anova-welch",
        "source_sheet_id": "data-1",
        "kind": "welch_anova",
        "title": "Welch ANOVA"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "kruskal-dunn",
        "source_sheet_id": "data-1",
        "kind": "kruskal_wallis",
        "multiplicity": "dunn",
        "title": "Kruskal-Wallis (Dunn)"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-anova",
        "data_sheet_id": "data-1",
        "kind": "column",
        "title": "Cytokine response by dose"
      }
    },
    {
      "cmd": "graph.addComparisonBrackets",
      "params": {
        "sheet_id": "graph-anova",
        "result_sheet_id": "anova-tukey",
        "significant_only": true
      }
    },
    {
      "cmd": "graph.setCompactLetterDisplay",
      "params": {
        "sheet_id": "graph-anova",
        "result_sheet_id": "anova-tukey",
        "enabled": true,
        "pairwise_display_mode": "brackets_and_cld"
      }
    },
    {
      "cmd": "analysis.exportCsv",
      "params": {
        "sheet_id": "anova-tukey",
        "path": "anova-tukey-results.csv"
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "anova-tukey",
        "path": "anova-tukey-results.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "anova-tukey",
        "format": "markdown",
        "path": "anova-methods.md"
      }
    }
  ],
  "exports": [
    { "out": "anova-study.curvebook", "format": "curvebook" },
    { "sheet": "graph-anova", "out": "anova-figure.svg", "format": "svg" },
    { "sheet": "graph-anova", "out": "anova-figure.pdf", "format": "pdf" }
  ]
}
```

Execute the workflow from the terminal:

```sh
curvebook-cli batch anova-workflow.json --workdir . --json
```

In an MCP client, send the same command sequence through `command_run` (or `table.importCsv` followed by `stats.run`, `graph.create`, `graph.addComparisonBrackets`, `graph.setCompactLetterDisplay`, `analysis.exportCsv`, `analysis.exportJson`, `result.generateReport`, and `export.svg` / `export.pdf`).

---

## Reading the results {#reading-results}

- **Omnibus ANOVA tab:** Check the *F* statistic, numerator and denominator degrees of freedom, *P* value, and effect sizes ($R^2$, $\eta^2$, $\omega^2$).
- **Multiple Comparisons tab:** Read each pair's mean difference, family-wise 95% confidence interval, multiplicity-adjusted *P* value, and significance summary.
- **Diagnostics banner:** Brown–Forsythe tests variance equality using medians (more robust to non-normality than Bartlett's test). If variance equality is doubtful, compare the Welch ANOVA *W* statistic and *P* value alongside the ordinary ANOVA.
- **CLD letters:** Groups that do not share a letter differ at the chosen family-wise $\alpha$ (default `0.05`).
- For formulas, degrees-of-freedom rules, and literature references, see [Statistical analyses reference](../analyses.md) and [Graphs and page layouts](../graphs.md).

---

## Exporting {#exporting}

<!-- Verified GUI path: human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv (CSV Results), human_wf_19_24::wf24_human_significance_brackets_stars_and_axes (Export Figure, SVG) -->

- **Results tables:** open the results sheet and choose **File › Export › Results (CSV)…**. Pick one tab or all tabs, the delimiter, and the decimal separator.
- **Full results as JSON:** **File › Export › Results (JSON)…**.
- **Methods paragraph:** **File › Export › Methods Report…** (`.md`, `.txt`, or `.tex`).
- **Figure:** open the graph, choose **File › Export › Figure…**, pick **SVG (Vector)** or **PDF (Vector)**, and click **Export**.
