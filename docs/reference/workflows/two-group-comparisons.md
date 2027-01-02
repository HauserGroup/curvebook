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

CurveBook defaults to Welch's *t*-test for unpaired comparisons so you never have to assume equal population variances or gate test choice on a preliminary variance check.

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Two-Group and One-Sample Tests**, and click **OK**.
2. CurveBook runs **Welch's t** with **Effect sizes (Cohen's d)** enabled automatically.
3. *(Optional)* Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`) to inspect the active settings or switch to **Unpaired Student t (equal variances)**.

**You should see:** (*n* = 8 per cohort) **Mean difference** (Control minus Treated) = −7.15 ng/mL (95% CI: −9.50 to −4.80), **Hedges' $g_s$** = −3.26, **Cohen's $d_s$** = −3.45 (pooled-SD standardizer), Welch *t* = −6.90 (*df* ≈ 8.83), and two-tailed *P* < 0.0001.

### 3. Test outlier sensitivity with Mann–Whitney U {#tg-outlier}

<!-- Verified GUI path (step 3): human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

A single extreme value can pull a mean-based *t*-test while leaving a rank test unchanged. Note that switching from Welch's *t*-test to Mann–Whitney *U* **changes the estimand** (from a difference in means to stochastic ordering / Hodges–Lehmann shift), and in a real study choosing a rank test *after* seeing an outlier is an exploratory sensitivity check rather than confirmatory inference.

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
- **Effect sizes:** Lead with the raw-unit mean difference and 95% confidence interval (with *n* per group), followed by bias-corrected **Hedges' $g_s$** (especially when *n* < 20) with its explicit pooled-SD subscript.
- **Exporting:** From the results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You ran Welch's *t*-test with Hedges' $g_s$ effect sizes, explored rank invariance under outliers with Mann–Whitney *U*, and plotted individual points alongside group summaries.
- Next: compare three or more treatment arms in [One-way and Welch ANOVA with multiple comparisons](one-way-anova-tukey-export.md), or review test assumptions in [Statistical analyses reference](../analyses.md).
