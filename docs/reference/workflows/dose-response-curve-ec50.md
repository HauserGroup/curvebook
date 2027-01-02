# Fit a dose-response curve and find the EC50

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and solver details in ../automation/batch-recipes.md or ../fitting.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_32_37::wf36_human_direct_mv_4pl_dose_response, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

## Goal {#goal}

Fit a four-parameter logistic (4PL) inhibition curve to two compounds measured in triplicate. By the end you will read each compound's relative log IC50 (or EC50) with profile-likelihood 95% confidence intervals, compare 4PL against an asymmetric 5PL model, diagnose ambiguous fits, and learn when to inspect candidate outliers with ROUT.

**Time:** about 10 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Dose-Response 4PL Inhibition**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed 4PL fit and graph right away.

---

## Example dataset {#dataset}

This walkthrough uses the built-in **Inhibitor Dose-Response** XY table. Nine log10 molar concentrations are paired with triplicate normalized responses (%) for **Compound A** and **Compound B** (*n* = 3 replicates per concentration, 27 observations per compound; normalized to vehicle control = 100% for this example—for your own assays, fitting raw responses and normalizing from the fitted model for display is preferred over pre-normalizing raw data):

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

Working with your own raw molar concentrations (such as `0` and `1e-10` to `1e-4`)? Keep your raw concentrations and select the unlogged concentration scale in **Nonlinear Regression (Curve Fit)** so that a zero-dose vehicle control stays at exact `0` during estimation and displays on a broken log axis. Never replace `0` with an arbitrary small constant such as `1e-12`, which distorts the fit.

### 2. Fit the 4PL curves with confidence bands {#dr-fit}

<!-- Verified GUI path (step 2): human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_01_06::r10_39_analyze_log_dose_response_workflow -->

1. Click **Analyze** on the toolbar and choose **Nonlinear Regression (Curve Fit)**.
2. Under **Concentration column scale**, choose **Log-transformed** and click **OK**.
3. On the **Model** tab, select **log(inhibitor) vs. response, variable Hill slope (four parameters)** (use the agonist model for upward curves).
4. On the **Output** tab, tick **Plot 95% confidence bands** (which show uncertainty in the mean curve; choose **95% prediction bands** instead if you want the expected range of individual future measurements). Tick **Interpolate unknowns from standard curve** if your table contains rows with blank X values.
5. Keep ordinary least-squares fitting on the **Weight** tab (do not turn on ROUT outlier removal by default on clean data; see **Outliers and unknowns** below for when and how to inspect candidate outliers).
6. Click **Run Analysis**.

**You should see:** a results sheet (*n* = 27 observations per compound across 9 concentrations) showing relative **LogIC50** ≈ −8.20 with its profile-likelihood 95% CI and back-transformed asymmetric **IC50** ≈ 6.3 nM (with 95% CI) for **Compound A**, relative **LogIC50** ≈ −7.10 (**IC50** ≈ 79 nM, with profile-likelihood 95% CI) for **Compound B**, and the residual standard deviation ($s_{y\cdot x}$) alongside *R*². Open the linked graph in the **Project Navigator** to see both 4PL curves with 95% confidence ribbons.

![CurveBook desktop window showing fitted 4PL inhibition curves for Compound A and Compound B with 95% confidence ribbons and Project Navigator](../../images/workflows/wf-dose-response-4pl-figure.png)

### 3. Test whether an asymmetric 5PL model fits better {#dr-compare}

<!-- Verified GUI path (step 3): human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50 -->

Adding an asymmetry parameter always lowers residuals slightly, so test formally whether the extra parameter is justified. Extra sum-of-squares *F* and AICc comparisons **must** use identical data, *Y* scale, and weights—never compare models under pure robust fits or with different outlier sets removed.

1. Open the results sheet and choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
2. On the **Compare** tab, choose **Extra sum-of-squares F test (nested models)** and pick the five-parameter asymmetric alternative.
3. Click **OK**.

**You should see:** a model-comparison tab reporting the *F* ratio, degrees of freedom, numeric *P* value, and both nested models' residual sums of squares on the exact same observations.

### 4. Diagnose ambiguous parameters and use constraints carefully {#dr-unstable}

<!-- Verified GUI path (step 4): human_wf_51_58::wf52_human_4pl_identifiability_recovery_extrapolation_and_qq_drillback -->

Partial curves that lack data beyond their lower or upper bend points often have unidentifiable plateaus and relative EC50/IC50 values.

1. Open **Analyze › Change Analysis Parameters…** and tick **Identify unstable / ambiguous parameters** on the **Output** tab. Click **OK**.
2. If the status banner reads **Ambiguous** or flags a parameter as **(Unstable)**, treat that as a genuine finding that the current concentration range does not define the plateau—do not force finite confidence intervals post hoc just to clear the flag.
3. Only when external assay knowledge justifies fixing a parameter beforehand (for example, a known zero-signal baseline at **Bottom** = 0, or a shared **HillSlope** across compounds from the same mechanism), open the **Constrain** tab, set the constraint, and click **OK**. CurveBook records fixed constants separately from unconstrained estimates.

**You should see:** any unidentifiable parameters flagged clearly, and—when a justified external constraint is applied—updated estimates with finite profile-likelihood 95% confidence intervals and the constraint documented in the results and methods report.

### 5. Fit directly from a tidy table (optional) {#dr-tidy}

<!-- Verified GUI path (step 5): human_wf_32_37::wf36_human_direct_mv_4pl_dose_response -->

If your assay arrives in long format (one row per well with a compound column), use a **Multiple Variables** table. Bind **X**, **Y**, and the grouping column on the **Data** tab without reshaping your plate data.

---

## Reading the results & exporting {#reading-results}

- **Best-fit parameters:** Report **Bottom**, **Top**, **LogIC50** (or **LogEC50**), **HillSlope**, and derived **IC50** / **EC50** with their asymmetrical profile-likelihood 95% CIs and *n*. Note that 4PL **IC50** / **EC50** is a **relative** midpoint between the fitted **Bottom** and **Top** asymptotes (distinct from an absolute 50% response, which is only meaningful with a stable 100% control). In an asymmetric 5PL model, **EC50** / **IC50** is also distinct from the location parameter *c*. When working with raw assay readouts, fit the unnormalized data and normalize from the fitted model for display rather than pre-normalizing raw measurements.
- **Goodness of fit:** Do not judge nonlinear fit quality by *R*² alone; pair it with residual standard deviation ($s_{y\cdot x}$), residual plots, the runs test, parameter correlations, residual normality, and the replicates test for lack of fit.
- **Outliers and unknowns:** If you suspect a plate-reader spike, **ROUT** (`Q = 1%`) on the **Weight** tab flags *candidate* outliers rather than confirmed errors—even clean Gaussian datasets produce false flags in roughly 1–3% of runs at `Q = 1%`. Always inspect flagged points in your lab records and compare the refit against the all-data fit. Rows with blank X values appear on **Interpolated Mean X** and **Interpolated Replicates** (**Interpolated Unknowns** without replicates), with warnings if a value extrapolates outside the fitted range.
- **Exporting results and figures {#exporting}:** From the results sheet, choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…** to save **PDF (Vector)**, **SVG (Vector)**, or **PNG (Raster)**.
- **Automate this workflow {#cli-mcp-steps}:** Run this fit headlessly with the [dose-response batch recipe](../automation/batch-recipes.md#dose-response). In an MCP-connected AI assistant, invoke the built-in `dose_response_curve_fit` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_import_export::desktop_workflow_xlsx_import_live_4pl_fit_and_export_figure -->

---

## What you learned & where next {#next}

- You fitted two-compound 4PL curves with profile-likelihood 95% confidence intervals, compared 4PL against 5PL on identical data, diagnosed ambiguous parameters, and learned how to inspect candidate outliers responsibly with ROUT.
- Next: pair this dose-response curve with an efficacy dot-and-interval plot in [Make a publication figure](make-a-publication-figure.md), or read solver details in [Curve fitting reference](../fitting.md).
