# One-way ANOVA with Tukey, and exporting the results

<!-- Audience: Tier 2 Technical Reference — step-by-step workflow guide with desktop app and CLI/MCP paths. -->
<!-- Verified GUI paths: human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

## Goal {#goal}

Compare three treatment groups in a Column table with ordinary one-way ANOVA, inspect normality and equal-variance diagnostics, compare Tukey, Dunnett, Welch, and Kruskal–Wallis options, add significance brackets and Compact Letter Display (CLD) to the linked graph, and export tables, JSON, a methods paragraph, and publication figures.

---

## Seeded dataset {#dataset}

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

<!-- Verified GUI path: human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

1. **Create the Column table:** On **Welcome to CurveBook**, click **New Data Table**, choose **Column**, and enter or paste the `Vehicle`, `Low Dose`, and `High Dose` columns above.
2. **Run one-way ANOVA with Tukey:** Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **One-way ANOVA**, keep **Ordinary (equal variances)**, open the **Multiple Comparisons** tab, choose **Compare every mean with every other mean**, and select **Tukey**. Click **OK**.
3. **Check diagnostics:** Inspect the assumption banner at the top of the result sheet. It reports residual normality (Shapiro–Wilk and D'Agostino–Pearson) and variance homogeneity (Brown–Forsythe and Bartlett) without automatically switching your test.
4. **Switch test or post-hoc method when needed:**
   - Press `Cmd/Ctrl+T` (**Change › Analysis Parameters…**) on the result sheet to switch between **Tukey** (all pairs) and **Dunnett** (each group vs. `Vehicle`).
   - If group variances are unequal, press `Cmd/Ctrl+T` and switch to **Brown–Forsythe and Welch ANOVA** (with Games–Howell or Dunnett T3 post-hoc tests).
   <!-- Verified GUI path: human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons -->
   - If residuals are strongly skewed or ordinal, run **Kruskal–Wallis** with **Dunn's** multiple comparisons.
5. **Add significance brackets and Compact Letter Display (CLD):**
   <!-- Verified GUI path: human_wf_19_24::wf24_human_significance_brackets_stars_and_axes -->
   <!-- Verified GUI path: human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->
   - Open the linked Column graph in the **Navigator**.
   - Choose **Graph › Pairwise Comparisons…** (or click the **Pairwise** toolbar button), link the ANOVA result sheet, and turn on significance brackets (stars or numeric adjusted *P* values) and/or **Compact Letter Display (CLD)** (Piepho grouping letters `a`, `b`, `c`).
   - Edit any value in the source table to confirm the ANOVA table, brackets, and CLD letters update live.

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

<!-- Verified GUI path: human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

- **CSV results:** **File › Export › CSV Results…** exports the active tab or all tabs as tidy CSV/TSV (`analysis.exportCsv`).
- **JSON results:** **File › Export › JSON Results…** writes the full tables, scalars, and assumption checks (`analysis.exportJson`).
- **Methods paragraph:** **File › Export › Save Methods Report…** writes `.md`, `.txt`, or `.tex` (`result.generateReport`), or copy it directly with **Analyze › Copy Methods & Statistical Reporting**.
- **Publication figures:** **File › Export › Export Figure** exports vector SVG and PDF (`export.svg`, `export.pdf`) with crisp brackets and CLD letters.
