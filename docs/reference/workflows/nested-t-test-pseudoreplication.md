# Nested t-test and avoiding pseudoreplication

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put mixed-effects REML equations and wire parameters in ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–3): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

## Goal {#goal}

Analyze a hierarchical experiment with biological subjects (animals) and repeated technical measurements per subject. Using a **Nested** table and a mixed-effects **Nested t-Test** keeps technical replicates from artificially inflating degrees of freedom.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Nested t-Test (Subjects vs. Reads)**. Pick **Starter Data Only** to run the nested analysis yourself, or **Finished Example** to inspect the REML variance components and nested graph right away.

---

## Example dataset {#dataset}

Synthetic hierarchical study: 2 treatment groups × 3 biological subjects (subcolumns) × 4 technical reads (stacked rows):

| Read | Control:S1 | Control:S2 | Control:S3 | Treated:S1 | Treated:S2 | Treated:S3 |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 10.4 | 12.1 | 11.2 | 15.2 | 17.0 | 16.1 |
| 2 | 10.8 | 12.4 | 11.0 | 15.5 | 16.8 | 16.4 |
| 3 | 10.1 | 11.9 | 11.5 | 14.9 | 17.3 | 15.9 |
| 4 | 10.6 | 12.2 | 11.3 | 15.4 | 17.1 | 16.2 |

![Nested Animal Replicates table with three biological subject subcolumns and four technical read rows per group](../../images/workflows/wf-nested-t-test-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the nested starter table {#nested-open}

<!-- Verified GUI path (step 1): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Nested t-Test (Subjects vs. Reads)**.
2. Choose **Starter Data Only** and click **Open Starter Data**.
3. Notice how each subcolumn represents one independent biological subject and each row holds technical reads from that subject.

### 2. Run the Nested t-Test (REML) {#nested-run}

<!-- Verified GUI path (step 2): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Nested t-Test**, and click **OK**.
2. Keep **Kenward–Roger** denominator degrees of freedom and click **OK**.

**You should see:** **Group denominator df** = 4.0 (from the 6 biological subjects minus 2 groups, not 22 technical reads), **Nested t** ≈ −6.84, *P* ≈ 0.0024, **Mean difference** ≈ −4.86, **Subcluster variance** ≈ 0.74, **Residual variance** ≈ 0.055, and **ICC (subcluster)** ≈ 0.931.

### 3. See why subject-level replication matters {#nested-snag}

<!-- Verified GUI path (step 3): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

1. Edit one technical read inside **Control:S1** (change 10.4 to `10.9`). Notice the group *P* value barely moves because within-subject variance is small compared with between-subject variance.
2. Now shift all four reads of **Control:S2** upward by 2.0 and watch between-subject variance increase and *P* rise substantially.
3. Press `Cmd/Ctrl+Z` to restore the original values.

![Nested subject and technical replicate plot showing individual subjects within Control and Treated](../../images/workflows/wf-nested-t-test-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Variance partitioning:** High intraclass correlation (ICC ≈ 0.93) confirms that most variability sits between biological subjects rather than across technical reads.
- **Avoiding pseudoreplication:** Kenward–Roger degrees of freedom keep inference anchored to the number of biological subjects.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from the results sheet, and **File › Export › Figure…** from the graph.

---

## What you learned & where next {#next}

- You organized hierarchical data in a **Nested** table, partitioned biological versus technical variance via REML (ICC = 0.93), and avoided pseudoreplication by keeping denominator *df* at the biological subject level.
- Next: compare factorial designs in [Two-way ANOVA and interaction plots](two-way-anova-interaction.md), or read [Statistical analyses reference](../analyses.md).
