# Fit a dose-response curve and find the EC50

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and solver details in ../automation/batch-recipes.md or ../fitting.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_32_37::wf36_human_direct_mv_4pl_dose_response, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

## Goal {#goal}

Fit a four-parameter logistic (4PL) inhibition curve to two compounds measured in triplicate. By the end you will read each compound's log IC50 (or EC50) with profile-likelihood 95% confidence intervals, guard against outliers with ROUT, test whether an asymmetric 5PL model fits better, and rescue ambiguous fits with constraints.

**Time:** about 10 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Dose-Response 4PL Inhibition**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed 4PL fit and graph right away.

---

## Example dataset {#dataset}

This walkthrough uses the built-in **Inhibitor Dose-Response** XY table. Nine log10 molar concentrations are paired with triplicate normalized responses (%) for **Compound A** and **Compound B**:

| Log[Inhibitor] (M) | Compound A (Y1) | Compound A (Y2) | Compound A (Y3) | Compound B (Y1) | Compound B (Y2) | Compound B (Y3) |
|---:|---:|---:|---:|---:|---:|---:|
| −10.0 | 98.4 | 101.2 | 97.6 | 99.1 | 101.8 | 98.7 |
| −9.5 | 95.8 | 98.1 | 96.2 | 98.5 | 100.4 | 99.2 |
| −9.0 | 88.5 | 91.0 | 87.9 | 97.8 | 99.9 | 98.4 |
| −8.5 | 71.2 | 68.4 | 70.1 | 95.2 | 97.9 | 96.1 |
| −8.0 | 39.1 | 42.3 | 40.2 | 88.4 | 91.3 | 89.2 |
| −7.5 | 17.6 | 20.1 | 18.5 | 72.1 | 75.6 | 74.0 |
| −7.0 | 8.7 | 10.4 | 9.1 | 46.9 | 50.4 | 48.5 |
| −6.5 | 5.8 | 6.9 | 6.1 | 25.1 | 28.0 | 26.3 |
| −6.0 | 4.9 | 5.8 | 5.3 | 13.9 | 15.8 | 14.6 |

![CurveBook desktop window showing the two-compound triplicate Inhibitor Dose-Response table and Project Navigator](../../images/workflows/wf-dose-response-4pl-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the starter table {#dr-enter}

<!-- Verified GUI path (step 1): human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_01_06::r10_39_analyze_short_list_search_and_raw_dose_response_workflow -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Dose-Response 4PL Inhibition**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** the **Inhibitor Dose-Response** XY table open in the workspace with nine log concentrations and triplicate columns for **Compound A** and **Compound B**.

Working with your own raw molar concentrations (such as `1e-10` to `1e-4`)? Convert X before fitting: click **Analyze**, choose **Transform Math (Log / Exp / Scale / Lineweaver–Burk)**, and select **log10(X)** in **Analyze › Change Analysis Parameters…**.

### 2. Fit the 4PL curves with confidence bands and ROUT {#dr-fit}

<!-- Verified GUI path (step 2): human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_01_06::r10_39_analyze_log_dose_response_workflow -->

1. Click **Analyze** on the toolbar and choose **Nonlinear Regression (Curve Fit)**.
2. Under **Concentration column scale**, choose **Log-transformed** and click **OK**.
3. On the **Model** tab, select **log(inhibitor) vs. response, variable Hill slope (four parameters)** (use the agonist model for upward curves).
4. On the **Output** tab, tick **Plot 95% confidence bands**. Tick **Interpolate unknowns from standard curve** if your table contains rows with blank X values.
5. On the **Weight** tab, choose **ROUT Outlier Detection + Refit** (default Q = 1%) to protect the fit from stray plate-reader spikes.
6. Click **Run Analysis**.

**You should see:** a results sheet showing **LogIC50** ≈ −8.20 for **Compound A** (IC50 ≈ 6.3 nM) and **LogIC50** ≈ −7.10 for **Compound B** (IC50 ≈ 79 nM). Open the linked graph in the **Project Navigator** to see both 4PL curves with 95% confidence ribbons.

![CurveBook desktop window showing fitted 4PL inhibition curves for Compound A and Compound B with 95% confidence ribbons and Project Navigator](../../images/workflows/wf-dose-response-4pl-figure.png)

### 3. Test whether an asymmetric 5PL model fits better {#dr-compare}

<!-- Verified GUI path (step 3): human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 -->

Adding an asymmetry parameter always lowers residuals slightly, so test formally whether the extra parameter is justified.

1. Open the results sheet and choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
2. On the **Compare** tab, choose **Extra sum-of-squares F test (nested models)** and pick the five-parameter asymmetric alternative.
3. Click **OK**.

**You should see:** a model-comparison tab reporting the *F* ratio, *P* value, and preferred model.

### 4. Detect and rescue ambiguous parameters {#dr-unstable}

<!-- Verified GUI path (step 4): human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

Partial curves that never reach a clean lower or upper plateau often produce wide, unstable parameter estimates.

1. Open **Analyze › Change Analysis Parameters…** and tick **Identify unstable / ambiguous parameters** on the **Output** tab. Click **OK**.
2. If the status banner reads **Ambiguous** or flags a parameter as **(Unstable)**, reopen the dialog and open the **Constrain** tab.
3. Fix a known baseline as a **Constant** (such as **Bottom** at 0), or set **HillSlope** to **Shared global** across compounds. Click **OK**.

**You should see:** the fit converge cleanly with finite profile-likelihood 95% confidence intervals.

### 5. Fit directly from a tidy table (optional) {#dr-tidy}

<!-- Verified GUI path (step 5): human_wf_32_37::wf36_human_direct_mv_4pl_dose_response -->

If your assay arrives in long format (one row per well with a compound column), use a **Multiple Variables** table. Bind **X**, **Y**, and the grouping column on the **Data** tab without reshaping your plate data.

---

## Reading the results & exporting {#reading-results}

- **Best-fit parameters:** Report **Bottom**, **Top**, **LogIC50** (or **LogEC50**), **HillSlope**, and derived **IC50** / **EC50**. CurveBook computes asymmetrical profile-likelihood 95% CIs by default because nonlinear parameters are rarely symmetric.
- **Goodness of fit:** Check *R*², adjusted *R*², residual standard deviation, residual normality, and the replicates test for lack of fit.
- **Outliers and unknowns:** ROUT (`Q = 1%`) removes flagged spikes from the final fit while keeping them visible on the graph. Rows with blank X values appear on **Interpolated Mean X** and **Interpolated Replicates** (**Interpolated Unknowns** without replicates), with warnings if a value extrapolates outside the fitted range.
- **Exporting results and figures {#exporting}:** From the results sheet, choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…** to save **PDF (Vector)**, **SVG (Vector)**, or **PNG (Raster)**.
- **Automate this workflow {#cli-mcp-steps}:** Run this fit headlessly with the [dose-response batch recipe](../automation/batch-recipes.md#dose-response). In an MCP-connected AI assistant, invoke the built-in `dose_response_curve_fit` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_import_export::desktop_workflow_xlsx_import_live_4pl_fit_and_export_figure -->

---

## What you learned & where next {#next}

- You fitted two-compound 4PL curves with profile-likelihood 95% confidence intervals, protected against outliers with ROUT, compared 4PL against 5PL, and rescued ambiguous fits using constraints.
- Next: pair this dose-response curve with an efficacy bar chart in [Make a publication figure](make-a-publication-figure.md), or read solver details in [Curve fitting reference](../fitting.md).
