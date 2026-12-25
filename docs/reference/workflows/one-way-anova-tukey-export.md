# One-way ANOVA with Tukey, and exporting the results

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and statistical formulas in ../automation/batch-recipes.md or ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

## Goal {#goal}

Compare four treatment arms in a cytokine dose screen. You will start with CurveBook's default Welch's ANOVA and Games–Howell comparisons, switch to ordinary one-way ANOVA with Tukey HSD (or Dunnett or Kruskal–Wallis), and export a graph with significance brackets or Compact Letter Display (CLD) letters.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **One-Way ANOVA & Tukey Brackets**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed Tukey results and bracketed graph right away.

---

## Example dataset {#dataset}

This guide uses the built-in **Cytokine Dose Screen** Column table (cytokine release in pg/mL, *n* = 6 replicates per arm):

| Vehicle | Low (1 uM) | Mid (10 uM) | High (50 uM) |
|---:|---:|---:|---:|
| 102.4 | 88.2 | 62.5 | 34.8 |
| 98.1 | 92.5 | 58.9 | 38.2 |
| 105.6 | 85.4 | 66.1 | 31.5 |
| 95.3 | 90.1 | 61.4 | 36.4 |
| 100.8 | 87.6 | 64.2 | 33.9 |
| 97.8 | 91.2 | 59.8 | 37.1 |

![Four-arm Cytokine Dose Screen column table with six replicates per arm](../../images/workflows/wf-one-way-anova-tukey-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the starter table {#anova-create}

<!-- Verified GUI path (step 1): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **One-Way ANOVA & Tukey Brackets**.
2. Choose **Starter Data Only** and click **Open Starter Data**. (Or create a four-column **Column** table and paste the values above.)

**You should see:** the **Cytokine Dose Screen** table with four filled columns.

### 2. Run the default one-way ANOVA {#anova-run}

<!-- Verified GUI path (step 2): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

1. Click **Analyze** on the toolbar (`Cmd/Ctrl+Shift+A`).
2. Type `anova` in the search box, choose **One-Way ANOVA and Nonparametric Alternatives**, and click **OK**.

**You should see:** Welch's ANOVA (*W* = 581.18, *df* = 3 and 11.02, *P* < 0.0001) and a **Multiple comparisons (Games-Howell)** tab covering all six pairs (Vehicle vs. Low *P* = 0.0011; all other pairs *P* < 0.0001).

### 3. Switch to ordinary ANOVA with Tukey comparisons {#anova-tukey}

<!-- Verified GUI path (step 3): human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->

1. With the results sheet open, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
2. On **Experimental Design**, click **Ordinary** (for equal variances). CurveBook switches **Multiple Comparisons** to **Tukey HSD** automatically.
3. Click **OK**. (Enable **Effect sizes** on **Options** as well if you want *R*², η², and ω².)

**You should see:** ordinary one-way ANOVA (*F* = 599.94, *P* < 0.0001; *R*² = 0.989 with effect sizes) and a **Multiple comparisons** tab with mean differences, 95% confidence intervals, and Tukey-adjusted *P* values for every pair (all six pairs *P* < 0.0001).

### 4. Check assumptions and switch tests if needed {#anova-switch}

<!-- Verified GUI path (step 4): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons -->

Read the assumption banner at the top of the results sheet. It checks normality and equal variances but never switches tests for you. Open **Analyze › Change Analysis Parameters…** and choose the option that fits your data:

- **Compare each dose with Vehicle only:** on **Multiple Comparisons**, choose **Dunnett** (under **Ordinary**) or **Holm–Bonferroni** with a control group (under **Welch**).
- **Avoid assuming equal group variances:** on **Experimental Design**, click **Welch** (the default, paired with **Games–Howell**).
- **Data are skewed or ordinal:** on **Experimental Design**, clear **Assume Gaussian (Parametric)** to run Kruskal–Wallis (paired with **Dunn** automatically).

Click **OK**. **You should see:** the results sheet recalculate immediately with the chosen method.

### 5. Add significance brackets or CLD letters {#anova-brackets}

<!-- Verified GUI path (step 5): human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->

1. Open the linked column graph from the Navigator (or choose **Insert › New Graph…** if you started from **Starter Data Only**).
2. Choose **Insert › Pairwise Comparisons…**.
3. Click **Auto-Add Comparisons**.
4. Under **Display Mode**, choose **Brackets Only**, **CLD Only**, or **Brackets + CLD**. Under **Labels**, choose **Stars** or **Numeric p/q**.

**You should see:** brackets or compact letters (A, B, …) above the group summaries. Edit any table value and they update automatically.

![Bar-with-points graph of Cytokine Dose Screen with significant Tukey comparison brackets](../../images/workflows/wf-one-way-anova-tukey-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Omnibus ANOVA tab:** Check the *F* statistic, degrees of freedom, *P* value, and effect sizes (*R*², η², ω²).
- **Multiple Comparisons tab:** Read each pair's mean difference, 95% confidence interval, and multiplicity-adjusted *P* value.
- **Diagnostics banner:** Brown–Forsythe tests variance equality using medians. When variances differ, compare the Welch ANOVA result alongside the ordinary ANOVA.
- **CLD letters:** Groups that do not share a letter differ at the chosen family-wise significance level (default 0.05).
- **Exporting results and figures {#exporting}:** Open the results sheet and choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. Open the graph and choose **File › Export › Figure…** to export **SVG (Vector)** or **PDF (Vector)**.
- **Automate this workflow {#cli-mcp-steps}:** To run all four ANOVA variants and export brackets in a script, see the [one-way ANOVA batch recipe](../automation/batch-recipes.md#one-way-anova). In an AI assistant connected via MCP, use the built-in `anova_multiple_comparisons` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes -->

---

## What you learned & where next {#next}

- You ran one-way ANOVA with Tukey comparisons, checked variance and normality diagnostics, and added live significance brackets and CLD letters.
- Next: analyze two-factor designs in [Two-way ANOVA and interaction plots](two-way-anova-interaction.md), or review test assumptions in [Statistical analyses reference](../analyses.md).
