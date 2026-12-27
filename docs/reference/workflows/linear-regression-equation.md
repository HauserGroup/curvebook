# Simple linear regression with confidence bands and a live equation

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put regression formulas and method-comparison options in ../analyses/xy-regression.md or ../fitting.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9, human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

## Goal {#goal}

Fit an ordinary least-squares (OLS) calibration line to duplicate protein standards, shade the 95% confidence band, and place a live best-fit equation annotation on the graph that updates automatically when data change.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Linear Regression & Live Equation**. Pick **Starter Data Only** to fit the line yourself, or **Finished Example** to inspect the completed line, confidence ribbon, and live equation right away.

---

## Example dataset {#dataset}

Synthetic BCA protein calibration standards (duplicate absorbance readings at 562 nm):

| Protein Concentration (ug/mL) | Absorbance:Y1 | Absorbance:Y2 |
|---:|---:|---:|
| 0 | 0.048 | 0.052 |
| 125 | 0.141 | 0.149 |
| 250 | 0.238 | 0.246 |
| 500 | 0.425 | 0.439 |
| 750 | 0.618 | 0.630 |
| 1000 | 0.805 | 0.821 |
| 1500 | 1.184 | 1.202 |

![BSA Protein Standard Curve XY table with seven concentrations in duplicate](../../images/workflows/wf-linear-regression-equation-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the calibration curve starter table {#lin-open}

<!-- Verified GUI path (step 1): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9 -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Linear Regression & Live Equation**.
2. Choose **Starter Data Only** and click **Open Starter Data**.
3. Confirm seven concentration rows (0 to 1500) with duplicate absorbance columns.

### 2. Fit Simple Linear Regression {#lin-fit}

<!-- Verified GUI path (step 2): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9 -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Simple Linear Regression**, and click **OK**.
2. Keep **Ordinary least squares (OLS)** and tick **Plot 95% confidence bands**, then click **OK**.

**You should see:** **Slope** ≈ 0.00076, **Y-intercept** ≈ 0.0507, and *R*² ≈ 0.9997.

### 3. Insert a live best-fit equation annotation {#lin-eq}

<!-- Verified GUI path (step 3): human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

1. Open the linked **BSA Calibration Curve** graph.
2. Choose **Insert › Insert Object › Insert Fitted Model Equation…**.
3. Pick the **Simple Linear Regression** results sheet, choose **Substituted (Best-Fit Values)**, and click **OK**.

**You should see:** the formatted linear equation overlaid cleanly on the graph alongside the fitted line and 95% confidence ribbon.

### 4. Exclude a bad standard and watch the equation update {#lin-exclude}

<!-- Verified GUI path (step 4): human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

1. Return to **BSA Protein Standard Curve**, click 1.202 in the 1500 row, and press `Cmd/Ctrl+E` to exclude it.
2. Switch back to the graph and confirm the slope, intercept, and live equation box refresh automatically.
3. Press `Cmd/Ctrl+Z` to re-include the point.

![BSA Calibration Curve XY graph with fitted OLS line, 95% confidence ribbon, and live equation box](../../images/workflows/wf-linear-regression-equation-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Best-fit line:** Check **Slope**, **Y-intercept**, their 95% confidence intervals, and *R*².
- **Diagnostics:** Inspect the residual plot and runs test to confirm linearity across the full standard range.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from the results sheet, and **File › Export › Figure…** from the graph.

---

## What you learned & where next {#next}

- You fitted an OLS linear calibration curve with 95% confidence bands, placed a live best-fit equation annotation, and verified reactive updates on point exclusion.
- Next: fit sigmoidal curves in [Fit a dose-response curve and find the EC50](dose-response-curve-ec50.md), or explore Deming and Passing–Bablok method comparison in [Curve fitting reference](../fitting.md).
