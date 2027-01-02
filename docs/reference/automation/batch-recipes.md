# Batch workflow recipes (`curvebook.batch.v1`)

<!-- Audience: Tier 2 Technical Reference (reference) — complete curvebook.batch.v1 JSON manifests and CLI/MCP automation recipes relocated from Tier 1 scientist workflow guides. -->

This page collects complete `curvebook.batch.v1` JSON manifests for the worked examples in the manual. Run any manifest with `curvebook-cli batch <manifest.json> --workdir . --json` without opening the desktop window.

For the full manifest schema, command list, and error codes, see [Control protocol, batch format and errors](control-and-batch.md#batch-manifest) and the [CLI reference](cli.md). For guided AI-assistant workflows, see the built-in MCP prompts in the [MCP server reference](mcp.md#prompts).

---

## One-way ANOVA with Tukey, brackets, and CLD {#one-way-anova}

Companion guide: [One-way ANOVA with Tukey, and exporting the results](../workflows/one-way-anova-tukey-export.md). Built-in MCP prompt: `anova_multiple_comparisons`.

Save the four-arm `Cytokine Dose Screen` table as `cytokine.csv` and run `anova-workflow.json`:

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
        "sheet_id": "anova-welch",
        "source_sheet_id": "data-1",
        "kind": "one_way_anova",
        "title": "Welch One-Way ANOVA (Games-Howell)"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "anova-tukey",
        "source_sheet_id": "data-1",
        "kind": "ordinary_one_way_anova",
        "multiplicity": "tukey",
        "title": "Ordinary One-Way ANOVA (Tukey, assuming equal variances)"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "anova-dunnett",
        "source_sheet_id": "data-1",
        "kind": "ordinary_one_way_anova",
        "multiplicity": "dunnett",
        "title": "Ordinary One-Way ANOVA (Dunnett vs Vehicle, assuming equal variances)"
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
        "title": "Cytokine Dose Screen"
      }
    },
    {
      "cmd": "graph.addComparisonBrackets",
      "params": {
        "sheet_id": "graph-anova",
        "result_sheet_id": "anova-welch",
        "significant_only": false
      }
    },
    {
      "cmd": "graph.setCompactLetterDisplay",
      "params": {
        "sheet_id": "graph-anova",
        "result_sheet_id": "anova-welch",
        "enabled": true,
        "pairwise_display_mode": "brackets_and_cld"
      }
    },
    {
      "cmd": "analysis.exportCsv",
      "params": {
        "sheet_id": "anova-welch",
        "path": "anova-welch-results.csv"
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "anova-welch",
        "path": "anova-welch-results.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "anova-welch",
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

```sh
curvebook-cli batch anova-workflow.json --workdir . --json
```

`one_way_anova` runs Welch's ANOVA with Games–Howell all-pairs follow-ups by default. For equal-variance ANOVA with Tukey or Dunnett comparisons, use `ordinary_one_way_anova` as shown in the secondary steps above (assuming equal variances). The reply names the test in `method` and the comparisons that ran in `executed_multiplicity_method`, and warns when they differ from the requested `multiplicity`.

Setting `"significant_only": false` annotates all comparisons in the family with numeric *P* values. If you filter brackets to a subset, state how many comparisons out of the full family are shown on the figure (for example, *"3 of 6 comparisons shown"*) and state the selection rule in the caption. When compact letter displays are enabled, state in the figure caption that means sharing at least one letter are not significantly different under the named test and $\alpha$ (sharing a letter does not prove equivalence).

---

## Dose-response 4PL/5PL curve fit with ROUT and interpolation {#dose-response}

Companion guide: [Fit a dose-response curve and find the EC50](../workflows/dose-response-curve-ec50.md). Built-in MCP prompt: `dose_response_curve_fit`.

Save the `Inhibitor Dose-Response` table (with log10 concentrations in the X column, or raw molar concentrations if you add a `transform.math` step with `"x_transform": "log10"`) as `dose-response.csv` and run `dose-response-workflow.json`:

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "dose-response.csv",
      "sheet": "data-1",
      "kind": "xy",
      "subcolumn_mode": "raw_replicates",
      "replicates": 3
    }
  ],
  "commands": [
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "fit-4pl-ols",
        "source_sheet_id": "data-1",
        "equation_id": "log_inhibitor_vs_response_4pl",
        "identify_unstable_parameters": true,
        "interpolate_unknowns": true,
        "title": "4PL Dose-Response (All-Data OLS)"
      }
    },
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "fit-4pl-rout",
        "source_sheet_id": "data-1",
        "equation_id": "log_inhibitor_vs_response_4pl",
        "method": "rout",
        "identify_unstable_parameters": true,
        "interpolate_unknowns": true,
        "title": "4PL Dose-Response (ROUT Sensitivity)"
      }
    },
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "fit-5pl",
        "source_sheet_id": "data-1",
        "equation_id": "log_agonist_vs_response_5pl",
        "title": "5PL Asymmetric Dose-Response"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-ic50",
        "data_sheet_id": "data-1",
        "kind": "xy",
        "title": "Dose-Response 4PL Inhibition"
      }
    },
    {
      "cmd": "graph.setRegressionOverlay",
      "params": {
        "sheet_id": "graph-ic50",
        "result_sheet_id": "fit-4pl-ols",
        "all_series": true,
        "show_confidence_band": true
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "fit-4pl-ols",
        "path": "ic50-fit.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "fit-4pl-ols",
        "format": "markdown",
        "path": "ic50-methods.md"
      }
    }
  ],
  "exports": [
    { "out": "dose-response.curvebook", "format": "curvebook" },
    { "sheet": "graph-ic50", "out": "ic50-curve.svg", "format": "svg" }
  ]
}
```

```sh
curvebook-cli batch dose-response-workflow.json --workdir . --json
```

Set `replicates` to the number of replicate columns per compound. Columns are grouped in order, so `3` reads six Y columns as two compounds in triplicate.

ROUT (`"method": "rout"`) flags *candidate* outliers (~1–3% false-flag rate on clean Gaussian datasets at $Q = 1\%$); always keep the all-data OLS fit alongside the ROUT sensitivity fit so you can compare the shift in estimate and confidence interval.

For agonist curves, substitute `"log_agonist_vs_response_4pl"` for the 4PL `equation_id` (`"log_agonist_vs_response_5pl"` handles both rising and falling 5PL curves via the sign of `HillSlope`).

---

## Kaplan–Meier survival with log-rank and number at risk {#kaplan-meier}

Companion guide: [Kaplan–Meier survival with log-rank and number at risk](../workflows/kaplan-meier-survival-log-rank.md). Built-in MCP prompt: `survival_kaplan_meier`.

Save the `Cohort Survival Follow-Up` table as `survival-cohort.csv` and run `survival-workflow.json`:

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "survival-cohort.csv",
      "sheet": "data-1",
      "kind": "survival"
    }
  ],
  "commands": [
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "km-survival",
        "source_sheet_id": "data-1",
        "kind": "survival",
        "multiplicity": "holm_sidak",
        "title": "Kaplan-Meier Survival Analysis"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-km",
        "data_sheet_id": "data-1",
        "kind": "kaplan_meier",
        "title": "Kaplan-Meier Survival"
      }
    },
    {
      "cmd": "graph.setSpec",
      "params": {
        "sheet_id": "graph-km",
        "survival_number_at_risk": true
      }
    },
    {
      "cmd": "analysis.exportCsv",
      "params": {
        "sheet_id": "km-survival",
        "path": "km-survival.csv"
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "km-survival",
        "path": "km-survival.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "km-survival",
        "format": "markdown",
        "path": "km-methods.md"
      }
    }
  ],
  "exports": [
    { "out": "survival-study.curvebook", "format": "curvebook" },
    { "sheet": "graph-km", "out": "km-survival.svg", "format": "svg" },
    { "sheet": "graph-km", "out": "km-survival.pdf", "format": "pdf" }
  ]
}
```

```sh
curvebook-cli batch survival-workflow.json --workdir . --json
```

When a survival table has three or more arms and you want a two-arm hazard ratio, add a second `stats.run` step with `"selected_data_sets": [0, 1]`.

---

## Multi-panel publication figure layout {#publication-figure}

Companion guide: [Make a publication figure](../workflows/make-a-publication-figure.md). Built-in MCP prompt: `publication_figure_checklist`.

With `dose-response.csv` (`Inhibitor Dose-Response`) and `endpoint-efficacy.csv` (`Endpoint Efficacy Summary`) in your working folder, run `publication-figure.json`:

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "dose-response.csv",
      "sheet": "data-dose",
      "kind": "xy",
      "subcolumn_mode": "raw_replicates",
      "replicates": 3
    },
    {
      "path": "endpoint-efficacy.csv",
      "sheet": "data-efficacy",
      "kind": "column"
    }
  ],
  "commands": [
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "res-4pl",
        "source_sheet_id": "data-dose",
        "equation_id": "log_inhibitor_vs_response_4pl",
        "identify_unstable_parameters": true
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "res-anova",
        "source_sheet_id": "data-efficacy",
        "kind": "one_way_anova"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-panel-a",
        "data_sheet_id": "data-dose",
        "kind": "xy",
        "title": "Dose-Response 4PL Inhibition"
      }
    },
    {
      "cmd": "graph.setRegressionOverlay",
      "params": {
        "sheet_id": "graph-panel-a",
        "result_sheet_id": "res-4pl",
        "all_series": true,
        "show_confidence_band": true
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-panel-b",
        "data_sheet_id": "data-efficacy",
        "kind": "column",
        "title": "Endpoint Efficacy at 100 nM"
      }
    },
    {
      "cmd": "graph.addComparisonBrackets",
      "params": {
        "sheet_id": "graph-panel-b",
        "result_sheet_id": "res-anova",
        "significant_only": false
      }
    },
    {
      "cmd": "layout.create",
      "params": {
        "sheet_id": "layout-fig1",
        "title": "Figure 1 — Dose-Response & Efficacy",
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
        "bounds_pt": [261, 24, 232, 190]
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

```sh
curvebook-cli batch publication-figure.json --workdir . --json
```
