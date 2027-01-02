# Nested t-test and avoiding pseudoreplication

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put mixed-effects REML equations and wire parameters in ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–3): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

## Goal {#goal}

Analyze a hierarchical study with biological subjects (animals) and repeated technical reads per subject. Using a **Nested** table and a mixed-effects **Nested t-Test** keeps technical replicates from falsely inflating your degrees of freedom.

**Time:** about 8 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Nested t-Test (Subjects vs. Reads)**. Pick **Starter Data Only** to run the nested analysis yourself, or **Finished Example** to inspect the REML variance components and nested graph right away.

---

## Example dataset {#dataset}

Synthetic hierarchical study with two treatment groups, three biological subjects (subcolumns) per group, and four technical reads (rows) per subject:

| Read | Control:S1 | Control:S2 | Control:S3 | Treated:S1 | Treated:S2 | Treated:S3 |
|---|---:|---:|---:|---:|---:|---:|
| 1 | 10.4 | 12.1 | 11.2 | 15.2 | 17.0 | 16.1 |
| 2 | 10.8 | 12.4 | 11.0 | 15.5 | 16.8 | 16.4 |
| 3 | 10.1 | 11.9 | 11.5 | 14.9 | 17.3 | 15.9 |
| 4 | 10.6 | 12.2 | 11.3 | 15.4 | 17.1 | 16.2 |

![CurveBook desktop window showing the Nested Animal Replicates table with three biological subject subcolumns and four technical read rows per group](../../images/workflows/wf-nested-t-test-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the nested starter table {#nested-open}

<!-- Verified GUI path (step 1): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Nested t-Test (Subjects vs. Reads)**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** **Nested Animal Replicates** with three biological subject subcolumns under **Control** and three under **Treated**, each holding four stacked technical reads.

### 2. Run the Nested t-Test (REML) {#nested-run}

<!-- Verified GUI path (step 2): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Nested t-Test / Nested One-Way ANOVA**, and click **OK**.
2. Keep **Kenward–Roger** denominator degrees of freedom and click **OK**.

**You should see:** (*n* = 3 biological subjects per group; 4 technical reads per subject) **Mean difference** (Control minus Treated) ≈ −4.86 units (95% CI: −6.83 to −2.89), **Group denominator df** = 4.0 (six biological subjects minus two groups, not 22 technical reads), **Nested t** ≈ −6.84, *P* ≈ 0.0024, **Subcluster variance** ≈ 0.74, **Residual variance** ≈ 0.055, and **ICC (subcluster)** ≈ 0.931.

### 3. See why biological replication drives power {#nested-snag}

<!-- Verified GUI path (step 3): human_wf_59_65::wf62_human_five_design_nested_paired_and_rm_anova_trial_comparison -->

Try changing a single technical read versus shifting a whole biological subject.

1. In **Control:S1**, change row 1 from 10.4 to `10.9`. **You should see:** the group *P* value barely moves because within-subject noise is tiny compared with subject-to-subject spread.
2. Now shift all four reads of **Control:S2** upward by 2.0. **You should see:** between-subject variance grows and *P* rises noticeably.
3. Press `Cmd/Ctrl+Z` to restore the original values.

![CurveBook desktop window showing the nested plot of individual subjects and technical replicates within Control and Treated and Project Navigator](../../images/workflows/wf-nested-t-test-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Variance partitioning:** An intraclass correlation (ICC) near 0.93 shows that almost all variability sits between biological subjects rather than across technical reads. If a variance component hits zero on another dataset, CurveBook flags the singular fit so you can decide whether to simplify the model.
- **No pseudoreplication & small-sample precision:** Kenward–Roger denominator degrees of freedom tie inference to the six independent animals, not the 24 pooled reads. Because *n* = 3 independent biological units per group (*n* ≤ 5), variance and uncertainty remain imprecisely estimated, and new descriptive graphs omit default error bars at *n* ≤ 3.
- **Exporting:** From the results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You structured hierarchical data in a **Nested** table, partitioned biological versus technical variance via REML (ICC ≈ 0.93), and kept inference anchored to biological subjects.
- Next: test two-factor designs in [Two-way ANOVA and interaction plots](two-way-anova-interaction.md), or read [Statistical analyses reference](../analyses.md).
