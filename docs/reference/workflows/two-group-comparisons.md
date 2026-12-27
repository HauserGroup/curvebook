# Compare two groups with Welch's t-test, paired tests, and Mann–Whitney

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put test formulas and wire parameters in ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates, human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph, human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

## Goal {#goal}

Compare two independent groups with unequal variances using Welch's *t*-test and standardized effect sizes. Along the way you will test outlier sensitivity with Mann–Whitney *U* and see how to switch to a paired test for matched subjects.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Two-Group Welch t-Test**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed results and graph right away.

---

## Example dataset {#dataset}

Synthetic biomarker measurements (ng/mL, *n* = 8 per cohort; notice the wider spread in **Treated**):

| Control | Treated |
|---:|---:|
| 12.4 | 18.6 |
| 14.1 | 21.4 |
| 11.8 | 16.9 |
| 13.5 | 23.8 |
| 12.9 | 19.2 |
| 15.0 | 24.5 |
| 13.2 | 17.8 |
| 12.7 | 20.6 |

![Two-group Control and Treated biomarker table with eight replicates per cohort](../../images/workflows/wf-two-group-comparison-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the two-group starter table {#tg-enter}

<!-- Verified GUI path (step 1): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Two-Group Welch t-Test**.
2. Choose **Starter Data Only** and click **Open Starter Data**. (Or create a two-column **Column** table and paste the values above.)

**You should see:** the **Biomarker Two-Group Assay** table with **Control** and **Treated** columns.

### 2. Run an unpaired Welch's t-test with effect sizes {#tg-welch}

<!-- Verified GUI path (step 2): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

Because **Treated** has visibly wider spread than **Control**, Welch's *t*-test avoids assuming equal population variances.

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Two-Group and One-Sample Tests**, and click **OK**.
2. CurveBook runs **Welch's t** with **Effect sizes (Cohen's d)** enabled by default.
3. *(Optional)* Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`) to confirm **Welch's t** and **Effect sizes (Cohen's d)** are selected, or switch to **Unpaired Student t (equal variances)**.

**You should see:** Welch *t* = −6.90, two-tailed *P* < 0.0001, mean difference −7.15 ng/mL, Cohen's *d* = −3.45, and Hedges' *g* = −3.26.

### 3. Check outlier sensitivity with Mann–Whitney U {#tg-outlier}

<!-- Verified GUI path (step 3): human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

1. Return to **Biomarker Two-Group Assay** and change the largest **Treated** value (24.5) to `60.0`. Notice the Welch *t*-test *P* value shifts immediately.
2. Open the results sheet, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`), switch to **Mann–Whitney U**, and click **OK**.
3. Change `60.0` to `90.0` and notice the Mann–Whitney *P* value stays unchanged because rank tests depend only on ordering. Press `Cmd/Ctrl+Z` to restore `24.5`.

### 4. Inspect the column comparison graph {#tg-graph}

<!-- Verified GUI path (step 4): human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph -->

1. Select the linked graph in the Navigator. New column graphs default to **Scatter Dot Plot + Crossbar** with 95% CI error bars so every observation is visible.
2. If your journal requests bars, choose **Bar with Individual Points** from the graph-type gallery so individual points stay visible alongside the summary.
3. For matched subject pairs, switch the analysis to **Paired Student t** and the graph type to **Before-After**.

![Column bar-with-points graph comparing Control and Treated biomarker levels](../../images/workflows/wf-two-group-comparison-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Welch vs. Student's *t*:** Welch's *t*-test adjusts degrees of freedom for unequal variances and is a safer default for two independent groups.
- **Effect sizes:** Report Hedges' *g* alongside the mean difference and 95% confidence interval, especially for small sample sizes.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from the results sheet, and **File › Export › Figure…** from the graph.

---

## What you learned & where next {#next}

- You ran Welch's *t*-test with Hedges' *g* effect sizes, tested rank invariance with Mann–Whitney *U*, and plotted individual replicates alongside group summaries.
- Next: compare three or more arms in [One-way ANOVA with Tukey](one-way-anova-tukey-export.md), or review test assumptions in [Statistical analyses reference](../analyses.md).
