# Two-way ANOVA and interaction plots on grouped data

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)". -->
<!-- Verified GUI paths: human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard, human_wf_19_24::wf23_human_stacked_superimposed_pcr_r10_and_chaining -->

## Goal {#goal}

Analyze a two-factor time-course experiment (`Time` × `Genotype`) in triplicate. By the end you will test both main effects and their interaction, run Šídák multiple comparisons, and format a grouped bar plot.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Two-Way ANOVA Interaction**. Choose **Starter Data Only** to start from the grouped data table, or **Finished Example** to inspect the completed ANOVA and grouped plot immediately.

---

## Example dataset {#dataset}

Synthetic expression assay (`AU`, *n* = 3 replicates per cell) crossing three time points (`0 h`, `6 h`, `24 h`) with two genotypes (`Wild-Type`, `Mutant`):

| `Time` | `Wild-Type:Y1` | `Wild-Type:Y2` | `Wild-Type:Y3` | `Mutant:Y1` | `Mutant:Y2` | `Mutant:Y3` |
|---|---:|---:|---:|---:|---:|---:|
| `0 h` | `10.2` | `11.1` | `9.8` | `10.5` | `9.9` | `10.8` |
| `6 h` | `24.5` | `26.2` | `25.1` | `15.4` | `16.8` | `14.9` |
| `24 h` | `48.3` | `51.0` | `49.4` | `19.2` | `21.0` | `20.1` |

![Grouped Time-Course Genotype Assay table with three replicates per cell](../../images/workflows/wf-two-way-anova-interaction-table.png)

---

## Desktop app steps {#desktop-steps}

### 1. Open the grouped starter table {#twoway-open}

<!-- Verified GUI path: human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard -->

1. On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Two-Way ANOVA Interaction**, choose **Starter Data Only**, and click **Open Starter Data**.
2. Confirm that `0 h`, `6 h`, and `24 h` appear as row titles and each genotype column has three replicate subcolumns.

### 2. Run Two-Way ANOVA with Šídák post-hoc comparisons {#twoway-run}

<!-- Verified GUI path: human_wf_07_12::wf12_human_two_way_anova_interaction_and_grouped_guard -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Two-Way ANOVA**, and click **OK**.
2. Confirm both factors are unpaired (between-subjects), select **Šídák** for multiple comparisons, and click **OK**.

**You should see:** strong main effects for `Row Factor` (Time: *F* ≈ 1082.6, *P* < 0.0001) and `Column Factor` (Genotype: *F* ≈ 909.0, *P* < 0.0001), plus a significant `Row Factor × Column Factor` interaction (*F* ≈ 405.9, *P* < 0.0001, `MS residual` ≈ 0.84). Because the interaction is significant, interpret genotype differences at each time point separately rather than relying on marginal averages alone.

### 3. Check live recalculation on a replicate edit {#twoway-edit}

1. Switch to `Time-Course Genotype Assay` and edit `Mutant:Y1` at `24 h` from `19.2` to `35.0`.
2. Return to the Two-Way ANOVA results sheet and confirm that the residual mean square rises and the interaction *F* ratio updates immediately. Press `Cmd/Ctrl+Z` to restore `19.2`.

### 4. Inspect the grouped plot {#twoway-graph}

<!-- Verified GUI path: human_wf_19_24::wf23_human_stacked_superimposed_pcr_r10_and_chaining -->

1. Open the linked grouped graph from the Navigator.
2. In the **Graph Inspector**, inspect **Interleaved Bars** with SD error bars so the diverging time-course response between `Wild-Type` and `Mutant` is clear at a glance.

![Interleaved grouped bar chart showing Wild-Type and Mutant expression across 0 h, 6 h, and 24 h](../../images/workflows/wf-two-way-anova-interaction-figure.png)

---

## What you learned & where next {#next}

- You structured a two-factor replicated experiment in a **Grouped** table, tested main effects and interaction with Two-Way ANOVA, and verified live recomputation on cell edits.
- Next: analyze hierarchical replicates in [Nested t-test and avoiding pseudoreplication](nested-t-test-pseudoreplication.md) or combine panels in [Make a publication figure](make-a-publication-figure.md).
