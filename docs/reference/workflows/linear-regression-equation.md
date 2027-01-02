# Simple linear regression with confidence bands and a live equation

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put regression formulas and method-comparison options in ../analyses/xy-regression.md or ../fitting.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9, human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

## Goal {#goal}

Fit an ordinary least-squares (OLS) calibration line to duplicate protein standards, draw the 95% confidence ribbon, and place a live equation box on the graph that updates automatically whenever you edit or exclude a standard.

**Time:** about 8 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Linear Regression & Live Equation**. Pick **Starter Data Only** to fit the line yourself, or **Finished Example** to inspect the completed line, confidence ribbon, and live equation right away.

---

## Example dataset {#dataset}

Synthetic BCA protein calibration standards (duplicate absorbance readings at 562 nm):

| Protein Concentration (µg/mL) | Absorbance:Y1 | Absorbance:Y2 |
|---:|---:|---:|
| 0 | 0.048 | 0.052 |
| 125 | 0.141 | 0.149 |
| 250 | 0.238 | 0.246 |
| 500 | 0.425 | 0.439 |
| 750 | 0.618 | 0.630 |
| 1000 | 0.805 | 0.821 |
| 1500 | 1.184 | 1.202 |

![CurveBook desktop window showing the BSA Protein Standard Curve XY table with seven concentrations in duplicate and Project Navigator](../../images/workflows/wf-linear-regression-equation-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the calibration curve starter table {#lin-open}

<!-- Verified GUI path (step 1): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9 -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Linear Regression & Live Equation**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** **BSA Protein Standard Curve** with seven concentration rows (0 to 1500 µg/mL) and duplicate absorbance columns.

### 2. Fit Linear Regression {#lin-fit}

<!-- Verified GUI path (step 2): human_wf_13_18::wf16_human_linear_deming_pb_ancova_and_r8_r9 -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Linear Regression**, and click **OK**.
2. Keep **Ordinary least squares (OLS)**, tick **Plot 95% confidence bands** (which show uncertainty in the mean calibration line; use **95% prediction bands** instead if you want to show where individual new assay readings are expected to fall), and click **OK**.

**You should see:** (*n* = 14 readings across 7 duplicate concentrations) **Slope** ≈ 0.000762 AU/(µg/mL) (95% CI: 0.000754 to 0.000770), **Y-intercept** ≈ 0.0507 AU (95% CI: 0.0446 to 0.0568), residual standard deviation $s_{y\cdot x}$ ≈ 0.0067 AU, and *R*² ≈ 0.9997.

### 3. Insert a live best-fit equation box {#lin-eq}

<!-- Verified GUI path (step 3): human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

Unlike a manually typed text box, a fitted model equation stays linked to your results sheet so it can never drift out of sync with your data.

1. Open the linked **BSA Calibration Curve** graph in the **Project Navigator**.
2. Choose **Insert › Insert Object › Insert Fitted Model Equation…**.
3. Pick your **Linear Regression** results sheet, choose **Substituted (Best-Fit Values)**, and click **OK**.

**You should see:** the formatted equation box placed cleanly above the fitted line and 95% confidence ribbon.

### 4. Exclude a standard and watch the equation update {#lin-exclude}

<!-- Verified GUI path (step 4): human_wf_44_50::wf49_human_live_tex_model_equation_annotations -->

1. Return to **BSA Protein Standard Curve**, click 1.202 in the 1500 µg/mL row, and press `Cmd/Ctrl+E` to exclude it (in real experiments, exclude a point only for a documented experimental error and record the reason in your notes and methods report).
2. Switch back to **BSA Calibration Curve**. **You should see:** the slope, intercept, line, and equation box refresh automatically.
3. Press `Cmd/Ctrl+Z` to include the standard again.

![CurveBook desktop window showing the BSA Calibration Curve graph with fitted OLS line, 95% confidence ribbon, live equation box, and Project Navigator](../../images/workflows/wf-linear-regression-equation-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Best-fit line:** Report **Slope**, **Y-intercept**, their 95% confidence intervals, *n*, residual standard deviation ($s_{y\cdot x}$), and *R*². Name whether the graph displays **95% confidence bands** (uncertainty of the mean line) or **95% prediction bands** (range of individual future observations).
- **Linearity checks:** Review the residual plot and runs test to check for systematic departures from linearity across the full concentration range.
- **Exporting:** From the results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You fitted an OLS calibration line with 95% confidence bands, inserted a live best-fit equation annotation, and confirmed automatic updates when excluding a replicate.
- Next: fit sigmoidal curves in [Fit a dose-response curve and find the EC50](dose-response-curve-ec50.md), or read about Deming and Passing–Bablok method comparison in [Curve fitting reference](../fitting.md).
