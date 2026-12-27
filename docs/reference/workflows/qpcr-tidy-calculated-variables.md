# Tidy qPCR ddCt analysis with Calculated Variables

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put formula syntax and function catalogs in ../tables.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards, human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary, human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

## Goal {#goal}

Compute relative gene expression (2^−ΔΔCt) directly inside a tidy **Multiple Variables** table using **Calculated Variables**. By the end you will run a direct Welch's *t*-test without reshaping the table and plot group fold change.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Tidy qPCR ddCt & Formulas**. Pick **Starter Data Only** to add the formulas yourself, or **Finished Example** to inspect the live calculated columns, Welch *t*-test, and graph right away.

---

## Example dataset {#dataset}

Synthetic tidy qPCR cohort (*n* = 4 biological replicates per group; mean control ΔCt = 6.125):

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

![Tidy Multiple Variables qPCR table with Sample, Group, Ct_Target, Ct_Ref, and calculated columns](../../images/workflows/wf-qpcr-tidy-calculated-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the tidy qPCR starter table {#qpcr-open}

<!-- Verified GUI path (step 1): human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Tidy qPCR ddCt & Formulas**.
2. Choose **Starter Data Only** and click **Open Starter Data**.
3. Confirm the variable roles in the column headers: Sample (**Label**), Group (**Categorical**), and Ct_Target and Ct_Ref (**Continuous**).

### 2. Add Calculated Variable columns for dCt and FoldChange {#qpcr-formulas}

<!-- Verified GUI path (step 2): human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards -->

1. Insert a new column titled `dCt` and enter `[Ct_Target] - [Ct_Ref]` in the formula bar.
2. Insert a second column titled `FoldChange` and enter `2 ^ (6.125 - [dCt])` in the formula bar.

**You should see:** read-only calculated cells fill in automatically (**Control** fold changes near 1.0; **Treated** fold changes near 4.2–4.8). If you mistype a column name or create a circular reference, CurveBook flags the formula error without corrupting the table.

### 3. Run a direct Welch's t-test without reshaping {#qpcr-welch}

<!-- Verified GUI path (step 3): human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Unpaired / Paired t-Test**, and click **OK**.
2. Select **Welch's t-test**, bind **Grouping** to Group and **Response (Y)** to FoldChange, tick **Compute effect sizes**, and click **OK**.

**You should see:** Welch *t* ≈ −16.26 and two-tailed *P* ≈ 0.0005.

### 4. Edit a raw Ct cell and watch the whole chain update {#qpcr-live}

<!-- Verified GUI path (step 4): human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

1. Edit S5's Ct_Target from 23.1 to `24.6`.
2. Watch the calculated columns, Welch *t*-test, and linked categorical summary graph recalculate together.
3. Press `Cmd/Ctrl+Z` to restore `23.1`.

![Categorical summary bar-with-replicates graph of qPCR relative fold change by group](../../images/workflows/wf-qpcr-tidy-calculated-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Formula chain:** Calculated columns stay linked to the raw Ct values, so any correction propagates straight through to statistics and plots.
- **Statistical note:** For formal qPCR inference, many labs compare ΔCt values directly before exponentiating to fold change; you can bind **Response (Y)** to either column.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from the results sheet, and **File › Export › Figure…** from the graph.

---

## What you learned & where next {#next}

- You chained formula-bar **Calculated Variables** on a tidy **Multiple Variables** table and ran a direct statistical test and summary graph with zero manual reshaping.
- Next: explore more formula functions in [Data tables, formulas and transforms](../tables.md).
