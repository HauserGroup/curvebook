# Fit a dose-response curve and find the EC50

<!-- Audience: Tier 2 Technical Reference — step-by-step workflow guide with desktop app and CLI/MCP paths. -->
<!-- Verified GUI paths: human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_32_37::wf36_human_direct_mv_4pl_dose_response, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

## Goal {#goal}

Transform molar concentrations to $\log_{10}(X)$, fit four-parameter (4PL) and five-parameter (5PL) logistic dose-response curves, report $\text{EC}_{50}$ with a 95% profile-likelihood confidence interval, interpolate unknown responses, flag outliers with ROUT, and recover unstable fits with parameter constraints.

---

## Seeded dataset {#dataset}

Clean-room synthetic agonist assay (`Agonist Dose-Response`, XY table with concentration in molar units and two replicate responses; the last two rows leave `X` blank to interpolate unknown concentrations, and one replicate at `1e-7 M` is a high outlier):

| `Conc (M)` | `Response:Y1` | `Response:Y2` |
|---:|---:|---:|
| `1e-10` | `4.8` | `5.3` |
| `1e-9` | `6.1` | `6.9` |
| `1e-8` | `15.2` | `16.4` |
| `1e-7` | `52.1` | `98.5` |
| `1e-6` | `86.4` | `88.1` |
| `1e-5` | `95.0` | `96.2` |
| `1e-4` | `97.8` | `98.4` |
| *(blank)* | `50.0` | `52.0` |
| *(blank)* | `80.0` | `78.0` |

---

## Desktop app steps {#desktop-steps}

<!-- Verified GUI path: human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7 -->
<!-- Verified GUI path: human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 -->

1. **Enter the XY data:** Create a new **XY** table with `2` replicate Y subcolumns and enter or paste the concentration and response values above. Leave `X` blank on the unknown-sample rows at the bottom.
2. **Transform concentrations to $\log_{10}(X)$:** Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Transform**, select `X = Log10(X)`, and click **OK**. CurveBook creates a linked transformed table so your raw molar values stay untouched.
3. **Fit a 4PL curve with interpolation and ROUT outlier detection:**
   - From the transformed result sheet, click **Analyze** and choose **Nonlinear regression**.
   - Select **Dose-response — Stimulation › log(agonist) vs. response — Variable slope (four parameters)** (`log_agonist_vs_response_4pl`).
   - On the **Fit** tab, enable **Interpolate unknowns from standard curve** so blank-X rows produce interpolated `log(EC50)`-scale estimates (both **Interpolated Mean X** and **Interpolated Replicates** tabs).
   - On the **Fit** tab, switch fitting method to **Robust / ROUT outlier detection** (`Q = 1%`) to identify the `98.5` spike at `1e-7 M`. CurveBook marks the detected outlier with a graph outlier badge without deleting the cell.
   - On the **Confidence** tab, select **Profile likelihood (asymmetrical)** 95% confidence intervals for `LogEC50` and `EC50`.
   - Click **OK**.
4. **Compare 4PL vs. 5PL (optional):** Press `Cmd/Ctrl+T` on the fit sheet to test **Asymmetric (five parameters)** (`log_agonist_vs_response_5pl`) or open the **Compare** tab to run an extra-sum-of-squares *F* test or $\text{AIC}_c$ comparison.
5. **Check and recover unstable parameters:**
   <!-- Verified GUI path: human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->
   - On the **Diagnostics** tab, enable **Identify unstable parameters**. If a sparse dose series lacks a lower or upper plateau, CurveBook marks the fit **Ambiguous** and labels the under-determined parameter `(Unstable)`.
   - Open the **Constrain** tab and fix a physically known baseline (for example `Bottom = 0` or `Top = 100`), or share `HillSlope` across curves, then recalculate.
6. **Direct tidy-table option:** If your data live in a long-format **Multiple Variables** table with a grouping column, bind `X`, `Y`, and `Grouping` directly inside **Nonlinear regression** without reshaping.
   <!-- Verified GUI path: human_wf_32_37::wf36_human_direct_mv_4pl_dose_response -->

---

## CLI and MCP steps {#cli-mcp-steps}

Save the dataset above as `dose-response.csv` and run this `curvebook.batch.v1` manifest (`dose-response-workflow.json`):

```json
{
  "schema": "curvebook.batch.v1",
  "inputs": [
    {
      "path": "dose-response.csv",
      "sheet": "data-1",
      "kind": "xy",
      "subcolumn_mode": "raw_replicates"
    }
  ],
  "commands": [
    {
      "cmd": "transform.run",
      "params": {
        "sheet_id": "log-x",
        "source_sheet_id": "data-1",
        "kind": "transform.math",
        "x_transform": "log10",
        "y_transform": null,
        "title": "Log10(Conc)"
      }
    },
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "fit-4pl-rout",
        "source_sheet_id": "log-x",
        "equation_id": "log_agonist_vs_response_4pl",
        "method": "rout",
        "identify_unstable_parameters": true,
        "interpolate_unknowns": true,
        "title": "4PL Dose-Response (ROUT)"
      }
    },
    {
      "cmd": "fit.run",
      "params": {
        "sheet_id": "fit-5pl",
        "source_sheet_id": "log-x",
        "equation_id": "log_agonist_vs_response_5pl",
        "title": "5PL Asymmetric Dose-Response"
      }
    },
    {
      "cmd": "graph.create",
      "params": {
        "sheet_id": "graph-ec50",
        "data_sheet_id": "log-x",
        "kind": "xy",
        "title": "Agonist 4PL Dose-Response"
      }
    },
    {
      "cmd": "graph.setRegressionOverlay",
      "params": {
        "sheet_id": "graph-ec50",
        "result_sheet_id": "fit-4pl-rout",
        "show_confidence_band": true
      }
    },
    {
      "cmd": "analysis.exportJson",
      "params": {
        "sheet_id": "fit-4pl-rout",
        "path": "ec50-fit.json",
        "pretty": true
      }
    },
    {
      "cmd": "result.generateReport",
      "params": {
        "result_sheet_id": "fit-4pl-rout",
        "format": "markdown",
        "path": "ec50-methods.md"
      }
    }
  ],
  "exports": [
    { "out": "dose-response.curvebook", "format": "curvebook" },
    { "sheet": "graph-ec50", "out": "ec50-curve.svg", "format": "svg" }
  ]
}
```

Run the manifest:

```sh
curvebook-cli batch dose-response-workflow.json --workdir . --json
```

In an MCP client, invoke the same commands with `command_run` and inspect the fitted `LogEC50`, `EC50`, profile-likelihood 95% CI, and outlier flags via `result://fit-4pl-rout`.

---

## Reading the results {#reading-results}

- **Best-fit parameters:** Check `Bottom`, `Top`, `LogEC50`, `HillSlope`, and the derived `EC50` ($10^{\text{LogEC}_{50}}$). Because $\log_{10}(\text{EC}_{50})$ has a more symmetric sampling distribution than $\text{EC}_{50}$, report the asymmetrical profile-likelihood 95% CI.
- **Goodness of fit:** Review $R^2$, adjusted $R^2$, residual standard deviation $S_{y.x}$ (scaled by residual degrees of freedom), RMSE (scaled by observation count), residual normality, and the replicates test for lack of fit.
- **Outliers:** With ROUT (`Q = 1%`), CurveBook excludes flagged spikes from the final fit while keeping them visible with an outlier badge on the plot.
- **Unstable parameters:** If a parameter is marked `(Unstable)` or the fit status is **Ambiguous**, the confidence interval is wide or unbounded. Collect more concentrations near the plateau or constrain `Bottom`/`Top` to physically justified bounds.
- **Interpolated unknowns:** Check the **Interpolated unknowns** tab (and **Interpolated Mean X** / **Interpolated Replicates** when Y replicates are stored as subcolumns); CurveBook warns if an interpolated value extrapolates outside the fitted concentration range.
- For solver details, weighting, profile-likelihood CIs, model comparison, and interpolation, see [Curve fitting reference](../fitting.md).

---

## Exporting {#exporting}

- **Fit table and interpolated unknowns:** **File › Export › CSV Results…** (`analysis.exportCsv`) or **File › Export › JSON Results…** (`analysis.exportJson`).
- **Methods summary:** **File › Export › Save Methods Report…** (`result.generateReport`).
- **Dose-response figure:** **File › Export › Export Figure** (`export.svg`, `export.pdf`, `export.png`) with the fitted curve, 95% confidence band, and outlier badge intact.
