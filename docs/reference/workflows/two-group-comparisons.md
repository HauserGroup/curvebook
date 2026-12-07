# Compare two groups with Welch's t-test, paired tests, and Mann–Whitney

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)". -->
<!-- Verified GUI paths: human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates, human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph, human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

## Goal {#goal}

Compare two independent groups with unequal variances using Welch's *t*-test and standardized effect sizes, inspect how outliers affect parametric versus nonparametric tests, and switch to a paired test when observations are matched.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Two-Group Welch t-Test**. Choose **Starter Data Only** to follow the steps below from the populated table, or **Finished Example** to inspect the completed results and graph immediately.

---

## Example dataset {#dataset}

Synthetic biomarker measurements (`ng/mL`, *n* = 8 per cohort; notice the wider spread in `Treated`):

| `Control` | `Treated` |
|---:|---:|
| `12.4` | `18.6` |
| `14.1` | `21.4` |
| `11.8` | `16.9` |
| `13.5` | `23.8` |
| `12.9` | `19.2` |
| `15.0` | `24.5` |
| `13.2` | `17.8` |
| `12.7` | `20.6` |

![Two-group Control and Treated biomarker table with eight replicates per cohort](../../images/workflows/wf-two-group-comparison-table.png)

---

## Desktop app steps {#desktop-steps}

### 1. Load or enter the two-group data {#tg-enter}

<!-- Verified GUI path: human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

1. On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Two-Group Welch t-Test**, choose **Starter Data Only**, and click **Open Starter Data**.
2. Alternatively, create a two-column **Column** table and paste the values above.

**You should see:** the `Biomarker Two-Group Assay` table with `Control` and `Treated` columns.

### 2. Run an unpaired Welch's t-test with effect sizes {#tg-welch}

<!-- Verified GUI path: human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates -->

Because `Treated` shows visibly larger variance than `Control`, Welch's *t*-test avoids assuming equal population variances.

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Unpaired / Paired t-Test**, and click **OK**.
2. Choose **Unpaired**, keep **Assume Gaussian distribution**, and tick **Do not assume equal SDs (Welch's t-test)**.
3. Tick **Compute effect sizes** and click **OK**.

**You should see:** Welch *t* ≈ −6.90, two-tailed *P* ≈ 0.0001, Cohen's *d* ≈ −3.45, and Hedges' *g* ≈ −3.26.

### 3. Test outlier sensitivity with Mann–Whitney U {#tg-outlier}

<!-- Verified GUI path: human_wf_07_12::wf09_human_mann_whitney_and_wilcoxon_rank_invariance -->

1. Return to `Biomarker Two-Group Assay` and temporarily change the largest `Treated` value (`24.5`) to `60.0`. Notice the parametric Welch *t*-test *P* value shifts immediately.
2. Open the results sheet, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Alt+P`), switch to **Nonparametric (Mann–Whitney U)**, and click **OK**.
3. Notice that changing `60.0` to `90.0` leaves the Mann–Whitney *P* value unchanged because rank tests depend only on ordering. Press `Cmd/Ctrl+Z` to restore `24.5`.

### 4. Inspect the column comparison graph {#tg-graph}

<!-- Verified GUI path: human_wf_07_12::wf08_human_paired_t_test_equal_n_and_before_after_graph -->

1. Select the linked graph in the Navigator.
2. Choose **Bar with Individual Points** from the graph-type gallery so every observation is visible. If your measurements are matched subject pairs, switch the analysis to **Paired t-test** and the graph type to **Before-After**.

![Column bar-with-points graph comparing Control and Treated biomarker levels](../../images/workflows/wf-two-group-comparison-figure.png)

---

## What you learned & where next {#next}

- You ran Welch's *t*-test with Hedges' *g* effect sizes, tested rank invariance under an extreme outlier using Mann–Whitney *U*, and plotted individual replicates alongside summary bars.
- Next: compare three or more arms in [One-way ANOVA with Tukey](one-way-anova-tukey-export.md) or review test assumptions in [Statistical analyses](../analyses.md).
