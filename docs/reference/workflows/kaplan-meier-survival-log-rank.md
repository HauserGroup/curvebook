# Kaplan–Meier survival with log-rank and number at risk

<!-- Audience: Tier 2 Technical Reference — step-by-step workflow guide with desktop app and CLI/MCP paths. -->
<!-- Verified GUI paths: human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise, human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

## Goal {#goal}

Build a three-arm Kaplan–Meier survival analysis, read median survival times, omnibus log-rank and Gehan–Breslow–Wilcoxon tests, Holm–Šídák pairwise comparisons, and two-arm hazard ratios, attach an X-axis-coupled number-at-risk table, and export the results and figure.

---

## Seeded dataset {#dataset}

Clean-room synthetic preclinical survival cohort (`Survival Cohort`, Survival table: `Time` in days, event status `1` = event, `0` = right-censored; leave other arm columns blank on each subject's row):

| `Days` | `Control` | `Drug A` | `Combination` |
|---:|---:|---:|---:|
| `12` | `1` | | |
| `18` | `1` | | |
| `22` | `1` | | |
| `25` | `0` | | |
| `28` | `1` | | |
| `35` | `1` | | |
| `24` | | `1` | |
| `34` | | `1` | |
| `42` | | `0` | |
| `48` | | `1` | |
| `56` | | `1` | |
| `64` | | `0` | |
| `40` | | | `0` |
| `55` | | | `1` |
| `68` | | | `0` |
| `75` | | | `1` |
| `84` | | | `0` |
| `90` | | | `0` |

---

## Desktop app steps {#desktop-steps}

<!-- Verified GUI path: human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4 -->
<!-- Verified GUI path: human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

1. **Create a Survival table:** On **Welcome to CurveBook**, click **New Data Table**, choose **Survival**, and enter or paste the `Days` column and the three arm columns (`Control`, `Drug A`, `Combination`). Use `1` for events and `0` for censored observations.
2. **Run Kaplan–Meier survival analysis:** Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Survival analysis (Kaplan–Meier)**, confirm `1` = death/event and `0` = censored, and enable **Pairwise comparisons** (Holm–Šídák) for three or more arms. Click **OK**.
3. **Inspect the survival graph and add Number at Risk:**
   - Open the linked Kaplan–Meier graph in the **Navigator**.
   - Open the **Graph Inspector** (`Cmd/Ctrl+Shift+I`), enable **Number at Risk** (with censored counts in parentheses), **95% CI error bands**, and the **50% median survival reference line**.
   - Change the X-axis major tick interval (for example every `20` days) and notice that the number-at-risk table re-bins automatically to match the axis ticks.
4. **Switch display modes or compare two arms for a Hazard Ratio:**
   <!-- Verified GUI path: human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->
   - In the **Graph Inspector**, toggle between **% Survival** and **% Cumulative Event** (or **Staircase** vs. **Point-to-Point**).
   - Hazard ratios are defined for two-arm comparisons. To compute the two-arm Mantel–Haenszel and log-rank hazard ratios with 95% CI between `Control` and `Drug A` without deleting `Combination`, select the `Combination` column and press `Cmd/Ctrl+E` to exclude it temporarily (or select only two arms in **Analyze › Change Data Analyzed…**).

---

## CLI and MCP steps {#cli-mcp-steps}

Save the dataset above as `survival-cohort.csv` and run this `curvebook.batch.v1` manifest (`survival-workflow.json`):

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
        "sheet_id": "km-three-arm",
        "source_sheet_id": "data-1",
        "kind": "survival",
        "multiplicity": "holm_sidak",
        "title": "Kaplan-Meier (3 Arms)"
      }
    },
    {
      "cmd": "stats.run",
      "params": {
        "sheet_id": "km-two-arm-hr",
        "source_sheet_id": "data-1",
        "kind": "survival",
        "selected_data_sets": [0, 1],
        "title": "Kaplan-Meier (Control vs Drug A HR)"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-km",
        "data_sheet_id": "data-1",
        "kind": "kaplan_meier",
        "title": "Survival by Treatment Arm"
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
        "sheet_id": "km-three-arm",
        "path": "km-three-arm.csv"
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "km-two-arm-hr",
        "path": "km-two-arm-hr.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "km-three-arm",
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

Execute the workflow:

```sh
curvebook-cli batch survival-workflow.json --workdir . --json
```

In an MCP client, run the same steps via `command_run` and inspect survival medians, log-rank $\chi^2$, pairwise *P* values, and hazard ratios through `result://km-three-arm` and `result://km-two-arm-hr`.

---

## Reading the results {#reading-results}

- **Median survival:** Reported per arm with 95% confidence interval. When an arm's survival curve never drops to or below 50% (such as `Combination` in this cohort), median survival is reported as **Undefined** rather than extrapolated.
- **Omnibus tests:** The **Log-rank (Mantel–Cox)** test weights all time points equally; the **Gehan–Breslow–Wilcoxon** test places more weight on early events.
- **Pairwise tests:** With three or more arms, read the Holm–Šídák multiplicity-adjusted pairwise *P* values before claiming differences between specific pairs.
- **Hazard ratio (two arms):** Check both Mantel–Haenszel and log-rank hazard ratios with their 95% confidence intervals.
- **Key caveats:**
  - Kaplan–Meier assumes **non-informative censoring** (censored subjects have the same future event risk as those still under observation).
  - A single hazard ratio summarizes the whole curve only when hazards are approximately **proportional** over time. If survival curves cross, inspect the curves and consider Cox regression with time-varying covariates.
  - Greenwood standard errors become wide in the right tail when very few subjects remain at risk—always show the **Number at Risk** table beneath the plot.
- For full estimator formulas, CI transformations, and Cox proportional hazards regression, see [Statistical analyses reference](../analyses.md).

---

## Exporting {#exporting}

- **Survival tables and test statistics:** **File › Export › CSV Results…** (`analysis.exportCsv`) and **File › Export › JSON Results…** (`analysis.exportJson`).
- **Methods text:** **File › Export › Save Methods Report…** (`result.generateReport`).
- **Kaplan–Meier figure with number-at-risk table:** **File › Export › Export Figure** (`export.svg`, `export.pdf`, `export.png`).
