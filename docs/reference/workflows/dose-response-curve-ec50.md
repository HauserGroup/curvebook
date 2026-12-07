# Fit a dose-response curve and find the EC50

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app and CLI/MCP paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)" (T4, T7, T10 apply to how-to guides). -->
<!-- Verified GUI paths: human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_32_37::wf36_human_direct_mv_4pl_dose_response, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

## Goal {#goal}

Fit a dose-response standard curve to duplicate data. By the end you will have a four-parameter logistic (4PL) fit on log concentration with its $\text{EC}_{50}$, interpolated unknowns, ROUT outlier flags, a 4PL-versus-5PL comparison, and a way to rescue unstable fits with constraints.

**You need:** CurveBook installed and the basics from the [Your first curve fit](../desktop-gui.md), which walks through a simpler version of this fit.

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Dose-Response 4PL Inhibition**. Choose **Starter Data Only** to start from the populated two-compound inhibition table (`Compound A` $\log\text{IC}_{50} \approx -8.20$, `Compound B` $\log\text{IC}_{50} \approx -7.10$), or **Finished Example** to inspect and live-edit the completed 4PL fit and graph immediately.

![Two-compound triplicate dose-response table ready for 4PL inhibition fitting](../../images/workflows/wf-dose-response-4pl-table.png)

![Fitted 4PL inhibition curves for Compound A and Compound B with 95% confidence ribbons](../../images/workflows/wf-dose-response-4pl-figure.png)

---

## Example dataset {#dataset}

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

### 1. Enter the XY data {#dr-enter}

<!-- Verified GUI path: human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 (one data set with replicates), human_wf_01_06::r10_39_analyze_short_list_search_and_raw_dose_response_workflow -->

1. On **Welcome to CurveBook**, click **New Data Table**, then **XY**.
2. Next to **Data Sets**, click **−** until it shows 1. Choose **Replicates** and set **Replicates (k)** to 2.
3. Click **Create Table**, click the first X cell, and paste the dataset above. Leave X blank on the two unknown-sample rows at the bottom.

**You should see:** seven standards with two replicates each, and two rows with responses but no X.

### 2. Convert concentrations to log10 {#dr-log}

<!-- Verified GUI path: human_wf_01_06::wf02_human_normalize_to_result_sheet_chaining_and_log_x (Transform Math, log10(X)) -->

The 4PL model used below expects log concentration.

1. Click **Analyze**, choose **Transform Math (Log / Exp / Scale / Lineweaver–Burk)**, and click **OK**.
2. Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Alt+P`), select **log10(X)** for X, leave Y unchanged, and click **OK**.

**You should see:** a linked transformed table with X from −10 to −4. Your molar values stay untouched in the original table.

### 3. Fit the 4PL curve with interpolation and ROUT {#dr-fit}

<!-- Verified GUI path: human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7 (fit, interpolation, bands), human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 (ROUT), human_wf_01_06::r10_39_analyze_log_dose_response_workflow (Concentration column scale) -->

1. With the transformed table open, click **Analyze** and choose **Nonlinear Regression (Curve Fit)**.
2. Under **Concentration column scale**, choose **Log-transformed**, then click **OK**. The **Parameters: Nonlinear Curve Fitting** dialog opens with **log(agonist) vs. response, variable Hill slope (four parameters)** selected on the **Model** tab.
3. On the **Output** tab, tick **Interpolate unknowns from standard curve** and **Plot 95% confidence bands**.
4. On the **Weight** tab, choose **ROUT Outlier Detection + Refit**. ROUT uses Q = 1%.
5. Click **Run Analysis**.

**You should see:** a results sheet with **Bottom**, **Top**, **LogEC50**, and **HillSlope** on **Best-fit values & confidence intervals**, $\text{EC}_{50}$ on **Derived values & confidence intervals**, the 98.5 spike at 10⁻⁷ M on **Outliers**, and interpolated X for the two unknowns.

On the **Output** tab, **Profile-likelihood asymmetrical CIs (recommended)** is selected by default and computes asymmetric $\text{EC}_{50}$ intervals from the retained inliers after ROUT outlier elimination (only pure Robust Cauchy regression omits parametric intervals).
<!-- Verified GUI path: human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason (fit.ci.profile) -->

### 4. Compare 4PL with 5PL {#dr-compare}

<!-- Verified GUI path: human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 (extra sum-of-squares F test) -->

1. On the fit's results sheet, choose **Analyze › Change Analysis Parameters…**.
2. On the **Compare** tab, choose **Extra sum-of-squares F test (nested models)** and pick **Asymmetric (five parameters) log(agonist) vs. response** as the alternative model.
3. Click **OK**.

**You should see:** a comparison telling you whether the extra asymmetry parameter is justified by the data.

### 5. Find and fix unstable parameters {#dr-unstable}

<!-- Verified GUI path: human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

1. Open **Analyze › Change Analysis Parameters…** and tick **Identify unstable / ambiguous parameters** on the **Output** tab. Click **OK**.
2. If the fit status reads **Ambiguous** or a parameter is marked **(Unstable)**, reopen the dialog and go to the **Constrain** tab.
3. Set a parameter you know from the experiment to **Constant** (for example **Bottom** at 0), or set **HillSlope** to **Shared global** across curves. Click **OK**.

**You should see:** the fit converge with finite confidence intervals.

### Alternative: fit straight from a tidy table {#dr-tidy}

<!-- Verified GUI path: human_wf_32_37::wf36_human_direct_mv_4pl_dose_response -->

If your data are in long format (one row per well with a group column), create a **Multiple Variables** table instead. In the fit dialog's **Data** tab, bind **X**, **Y**, and the grouping column directly; no reshaping is needed.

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

<!-- Verified GUI path: human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv (result exports, shown on an ANOVA result), human_wf_import_export::desktop_workflow_xlsx_import_live_4pl_fit_and_export_figure (4PL figure export) -->

- **Fit table and interpolated unknowns:** open the results sheet and choose **File › Export › Results (CSV)…** or **File › Export › Results (JSON)…**.
- **Methods summary:** **File › Export › Methods Report…**.
- **Figure:** open the linked graph (CurveBook draws the fitted curve and its confidence band automatically; switch or clear overlays on the **Data** tab of the Format Inspector), choose **File › Export › Figure…**, pick **PDF (Vector)**, **SVG (Vector)**, or **PNG (Raster)**, and click **Export**.
