# Two-way ANOVA and interaction plots on grouped data

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put ANOVA equations and wire parameters in ../analyses/grouped.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–4): human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard, human_wf_19_24::wf23_human_stacked_superimposed_pcr_r10_and_chaining -->

## Goal {#goal}

Analyze a two-factor time-course experiment (Time × Genotype) in triplicate. By the end you will test both main effects and their interaction, run Šídák multiple comparisons, and format a grouped comparison plot.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Two-Way ANOVA Interaction**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed ANOVA and grouped plot right away.

---

## Example dataset {#dataset}

Synthetic expression assay (AU, *n* = 3 replicates per cell) crossing three time points (0 h, 6 h, 24 h) with two genotypes (**Wild-Type** and **Mutant**):

| Time | Wild-Type:Y1 | Wild-Type:Y2 | Wild-Type:Y3 | Mutant:Y1 | Mutant:Y2 | Mutant:Y3 |
|---|---:|---:|---:|---:|---:|---:|
| 0 h | 10.2 | 11.1 | 9.8 | 10.5 | 9.9 | 10.8 |
| 6 h | 24.5 | 26.2 | 25.1 | 15.4 | 16.8 | 14.9 |
| 24 h | 48.3 | 51.0 | 49.4 | 19.2 | 21.0 | 20.1 |

![Grouped Time-Course Genotype Assay table with three replicates per cell](../../images/workflows/wf-two-way-anova-interaction-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the grouped starter table {#twoway-open}

<!-- Verified GUI path (step 1): human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Two-Way ANOVA Interaction**.
2. Choose **Starter Data Only** and click **Open Starter Data**.
3. Confirm that 0 h, 6 h, and 24 h appear as row titles and each genotype column has three replicate subcolumns.

### 2. Run Two-Way ANOVA with Šídák post-hoc comparisons {#twoway-run}

<!-- Verified GUI path (step 2): human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Two-Way ANOVA**, and click **OK**.
2. Confirm both factors are unpaired (between-subjects), select **Šídák** for multiple comparisons, and click **OK**.

**You should see:** strong main effects for **Row Factor** (Time: *F* ≈ 1082.6, *P* < 0.0001) and **Column Factor** (Genotype: *F* ≈ 909.0, *P* < 0.0001), plus a significant interaction (*F* ≈ 405.9, *P* < 0.0001, residual mean square ≈ 0.84).

### 3. Check live recalculation on a replicate edit {#twoway-edit}

<!-- Verified GUI path (step 3): human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard -->

1. Switch to **Time-Course Genotype Assay** and edit **Mutant:Y1** at 24 h from 19.2 to `35.0`.
2. Return to the Two-Way ANOVA results sheet. The residual mean square rises and the interaction *F* ratio updates right away.
3. Press `Cmd/Ctrl+Z` to restore `19.2`.

### 4. Format the grouped plot {#twoway-graph}

<!-- Verified GUI path (step 4): human_wf_19_24::wf23_human_stacked_superimposed_pcr_r10_and_chaining -->

1. Open the linked grouped graph from the Navigator. New grouped graphs default to interleaved individual points with mean crossbars (omitting default 95% CI error bars at *n* = 3).
2. Open the **Format Inspector** (or **Change › Change Graph Type…**) to switch to **Grouped Interleaved Bars** with SD error bars if you prefer a bar view of the diverging time-course response between **Wild-Type** and **Mutant**.

![Interleaved grouped bar chart showing Wild-Type and Mutant expression across 0 h, 6 h, and 24 h](../../images/workflows/wf-two-way-anova-interaction-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Interpret the interaction first:** Because the Time × Genotype interaction is significant, compare genotypes at each time point separately rather than relying on marginal averages alone.
- **Multiple comparisons:** Read the Šídák-adjusted *P* values and 95% confidence intervals on the **Multiple Comparisons** tab.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from the results sheet, and **File › Export › Figure…** from the graph.

---

## What you learned & where next {#next}

- You structured a two-factor replicated experiment in a **Grouped** table, tested main effects and interaction with Two-Way ANOVA, and verified live recomputation on cell edits.
- Next: analyze hierarchical replicates in [Nested t-test and avoiding pseudoreplication](nested-t-test-pseudoreplication.md), or combine panels in [Make a publication figure](make-a-publication-figure.md).
