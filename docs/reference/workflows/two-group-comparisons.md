# Compare two groups with Welch's t-test, paired tests, and Mann–Whitney

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put test formulas and wire parameters in ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates, human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph, human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

## Goal {#goal}

Compare two independent cohorts with unequal spread using Welch's *t*-test and standardized effect sizes. You will then test how a single outlier affects Welch's *t*-test versus the nonparametric Mann–Whitney *U* test, and see how to switch to a paired design for matched subjects.

**Time:** about 8 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Two-Group Welch t-Test**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed results and graph right away.

---

## Example dataset {#dataset}

Synthetic biomarker measurements (ng/mL, *n* = 8 per cohort). Notice the wider spread in **Treated** compared with **Control**:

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

![CurveBook desktop window showing the Control and Treated biomarker table with eight replicates per cohort and Project Navigator](../../images/workflows/wf-two-group-comparison-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the two-group starter table {#tg-enter}

<!-- Verified GUI path (step 1): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Two-Group Welch t-Test**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** the **Biomarker Two-Group Assay** table with eight values in **Control** and eight in **Treated**.

### 2. Run Welch's t-test with effect sizes {#tg-welch}

<!-- Verified GUI path (step 2): human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

Because **Treated** has wider variance than **Control**, Welch's *t*-test avoids assuming equal population variances. CurveBook selects it by default.

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Two-Group and One-Sample Tests**, and click **OK**.
2. CurveBook runs **Welch's t** with **Effect sizes (Cohen's d)** enabled automatically.
3. *(Optional)* Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`) to inspect the active settings or switch to **Unpaired Student t (equal variances)**.

**You should see:** Welch *t* = −6.90, two-tailed *P* < 0.0001, mean difference −7.15 ng/mL, Cohen's *d* = −3.45, and Hedges' *g* = −3.26.

### 3. Test outlier sensitivity with Mann–Whitney U {#tg-outlier}

<!-- Verified GUI path (step 3): human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

A single extreme value can pull a mean-based *t*-test while leaving a rank test unchanged.

1. Open **Biomarker Two-Group Assay** and change the largest **Treated** value (24.5) to `60.0`. Notice the Welch *t*-test *P* value shifts immediately.
2. Open the results sheet, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`), select **Mann–Whitney U**, and click **OK**.
3. Change `60.0` to `90.0` in the table. **You should see:** the Mann–Whitney *P* value stays identical because rank order did not change.
4. Press `Cmd/Ctrl+Z` to restore `24.5`.

### 4. Inspect the comparison graph {#tg-graph}

<!-- Verified GUI path (step 4): human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph -->

1. Click the linked graph in the **Project Navigator**. New column graphs default to **Scatter Dot Plot + Crossbar** with 95% CI error bars so every observation stays visible.
2. If a journal requests bars, pick **Bar with Individual Points** from the graph-type gallery so individual measurements remain visible alongside the summary.
3. For matched before-and-after subjects, switch the analysis to **Paired Student t** and the graph type to **Before-After**.

**You should see:** both cohorts plotted with individual points and 95% confidence intervals.

![CurveBook desktop window showing the Control versus Treated biomarker graph and Project Navigator](../../images/workflows/wf-two-group-comparison-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Welch vs. Student's *t*:** Welch's *t*-test adjusts degrees of freedom for unequal variances and performs reliably even when variances happen to match.
- **Effect sizes:** Report Hedges' *g* alongside the mean difference and 95% confidence interval, especially when sample sizes are small.
- **Exporting:** From the results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You ran Welch's *t*-test with Hedges' *g* effect sizes, verified rank invariance under outliers with Mann–Whitney *U*, and plotted individual points alongside group summaries.
- Next: compare three or more treatment arms in [One-way ANOVA with Tukey](one-way-anova-tukey-export.md), or review test assumptions in [Statistical analyses reference](../analyses.md).
