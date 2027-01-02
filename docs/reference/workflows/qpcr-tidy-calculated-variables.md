# Tidy qPCR ΔΔCt analysis with Calculated Variables

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put formula syntax and function catalogs in ../tables.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards, human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary, human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

## Goal {#goal}

Compute ΔCt and relative gene expression (2^−ΔΔCt) directly inside a tidy **Multiple Variables** table using **Calculated Variables**. By the end you will run a direct Welch's *t*-test on `dCt` (the additive log2 scale) without reshaping your table, back-transform the estimate and 95% CI to fold change, and plot relative fold change with live recalculation.

**Time:** about 8 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Tidy qPCR ddCt & Formulas**. Pick **Starter Data Only** to write the formulas yourself, or **Finished Example** to inspect the live calculated columns, Welch *t*-test, and graph right away.

---

## Example dataset {#dataset}

Synthetic tidy qPCR cohort (*n* = 4 biological replicates per group; mean Control ΔCt = 6.125):

| Sample | Group | Ct_Target | Ct_Ref |
|---|---|---:|---:|
| S1 | Control | 25.1 | 19.0 |
| S2 | Control | 25.4 | 19.2 |
| S3 | Control | 24.9 | 18.8 |
| S4 | Control | 25.2 | 19.1 |
| S5 | Treated | 23.1 | 19.1 |
| S6 | Treated | 22.8 | 18.9 |
| S7 | Treated | 23.4 | 19.2 |
| S8 | Treated | 22.9 | 19.0 |

![CurveBook desktop window showing the tidy Multiple Variables qPCR table with Sample, Group, Ct_Target, Ct_Ref, calculated columns, and Project Navigator](../../images/workflows/wf-qpcr-tidy-calculated-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the tidy qPCR starter table {#qpcr-open}

<!-- Verified GUI path (step 1): human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Tidy qPCR ddCt & Formulas**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** **qPCR Expression Cohort** with variable roles shown in the column headers: Sample (**Label**), Group (**Categorical**), and Ct_Target and Ct_Ref (**Continuous**).

### 2. Add Calculated Variable columns for dCt and FoldChange {#qpcr-formulas}

<!-- Verified GUI path (step 2): human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards -->

1. Insert a new column named `dCt` and type `[Ct_Target] - [Ct_Ref]` in the formula bar. This is the additive log2 scale used for formal inference.
2. Insert a second display-only column named `FoldChange` and type `2 ^ (6.125 - [dCt])` in the formula bar, where `6.125` is the sample **Control** mean ΔCt. *(Note: because `6.125` is a fixed constant, `FoldChange` is strictly for display—do not run a t-test on `FoldChange`, and remember to update the reference constant if you edit a Control Ct value.)*

**You should see:** read-only calculated cells populate automatically (**Control** `dCt` near 6.13, `FoldChange` near 1.0; **Treated** `dCt` near 4.00, `FoldChange` near 4.2–4.8). If you mistype a column name or introduce a circular reference, CurveBook flags the error without corrupting the table.

### 3. Run a direct Welch's t-test on dCt without reshaping {#qpcr-welch}

<!-- Verified GUI path (step 3): human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Two-Group and One-Sample Tests**, and click **OK**.
2. Select **Welch's t-test**, bind **Grouping** to Group and **Response (Y)** to `dCt`, tick **Compute effect sizes**, and click **OK**.

**You should see:** (*n* = 4 biological replicates per group) mean ΔΔCt (**Treated minus Control**) = −2.125 cycles (95% CI: −2.339 to −1.911), which back-transforms to a relative fold change of **4.36** (asymmetric 95% CI: 3.76 to 5.06), Hedges' $g_s$ ≈ −17.42 (Cohen's $d_s$ ≈ −20.03), Welch *t* ≈ −28.33 (*df* ≈ 3.74), and two-tailed *P* < 0.0001. Because *n* = 4 per group (*n* ≤ 5), variance and uncertainty are imprecisely estimated even when the observed shift is large.

### 4. Edit a raw Ct cell and watch the whole chain update {#qpcr-live}

<!-- Verified GUI path (step 4): human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

1. Change S5's Ct_Target from 23.1 to `24.6`.
2. **You should see:** `dCt`, `FoldChange`, the Welch *t*-test, and the linked fold-change graph recalculate together.
3. Press `Cmd/Ctrl+Z` to restore `23.1`.

![CurveBook desktop window showing the categorical summary graph of qPCR relative fold change by group and Project Navigator](../../images/workflows/wf-qpcr-tidy-calculated-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Live formula chain:** Calculated columns stay linked to your raw Ct readings, so any typo correction propagates automatically to `dCt`, the Welch *t*-test, and the linked graph. (If you edit a **Control** Ct value, update the fixed `6.125` reference mean in the display-only `FoldChange` column so the visual reference stays aligned.)
- **Inference on ΔCt, display on log2 fold change:** Always run formal inference on `dCt` (the additive log2 scale), which preserves **Control**'s own variance and yields a valid ΔΔCt difference and 95% CI that back-transforms cleanly to an asymmetric fold-change 95% CI. Do not test directly on back-transformed, control-normalized `FoldChange`, which distorts variance and symmetry.
- **Plotting ratios:** Plot `FoldChange` on a **log2 Y-axis** with original fold-change tick labels (and if bars are used, anchor them at `1` rather than `0`), and name the normalization reference (mean Control ΔCt = 6.125) in your figure caption.
- **Exporting:** From the results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You chained **Calculated Variables** inside a tidy **Multiple Variables** table and ran a direct Welch's *t*-test and summary graph without manual reshaping.
- Next: explore more formula functions and transforms in [Data tables, formulas and transforms](../tables.md).
