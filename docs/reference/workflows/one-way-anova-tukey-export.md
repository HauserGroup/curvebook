# One-way and Welch ANOVA with multiple comparisons, and exporting the results

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and statistical formulas in ../automation/batch-recipes.md or ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

## Goal {#goal}

Compare four treatment arms in a cytokine dose screen. You will start with CurveBook's default Welch's ANOVA and Games–Howell comparisons, see how to select ordinary one-way ANOVA with Tukey HSD (or Dunnett or Kruskal–Wallis) when your study design calls for it, and annotate the graph with live comparison brackets or Compact Letter Display (CLD) letters.

**Time:** about 10 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **One-Way ANOVA & Tukey Brackets**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed results and bracketed graph right away.

---

## Example dataset {#dataset}

This walkthrough uses the built-in **Cytokine Dose Screen** Column table (cytokine release in pg/mL, *n* = 6 replicates per arm). *(Design note: for an ordered dose series like this, a dose–response curve fit or regression—or a dose-versus-Vehicle contrast such as Holm–Welch or Dunnett—often answers the scientific question more directly than all-pairwise comparisons. Here we treat the four arms as groups to demonstrate one-way ANOVA and multiple comparisons.)*

| Vehicle | Low (1 µM) | Mid (10 µM) | High (50 µM) |
|---:|---:|---:|---:|
| 102.4 | 88.2 | 62.5 | 34.8 |
| 98.1 | 92.5 | 58.9 | 38.2 |
| 105.6 | 85.4 | 66.1 | 31.5 |
| 95.3 | 90.1 | 61.4 | 36.4 |
| 100.8 | 87.6 | 64.2 | 33.9 |
| 97.8 | 91.2 | 59.8 | 37.1 |

![CurveBook desktop window showing the four-arm Cytokine Dose Screen column table and Project Navigator](../../images/workflows/wf-one-way-anova-tukey-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the starter table {#anova-create}

<!-- Verified GUI path (step 1): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **One-Way ANOVA & Tukey Brackets**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** the **Cytokine Dose Screen** Column table with four filled treatment columns in the workspace.

### 2. Run the default Welch's one-way ANOVA {#anova-run}

<!-- Verified GUI path (step 2): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets -->

CurveBook defaults to Welch's ANOVA and Games–Howell comparisons so you do not have to assume equal population variances or gate your test choice on a preliminary variance check.

1. Click **Analyze** on the toolbar (`Cmd/Ctrl+Shift+A`).
2. Type `anova` in the search box, choose **One-Way ANOVA and Nonparametric Alternatives**, and click **OK**.

**You should see:** (*n* = 6 per arm across 4 arms) a **Multiple comparisons (Games-Howell)** tab covering all six pairs with mean differences and 95% simultaneous CIs (for example, **Vehicle minus Low** = 10.83 pg/mL, 95% simultaneous CI: 5.07 to 16.59, adjusted *P* = 0.0011; **Vehicle minus High** = 64.68 pg/mL, 95% simultaneous CI: 59.00 to 70.37, adjusted *P* < 0.0001; all other pairs adjusted *P* < 0.0001), alongside omnibus Welch's ANOVA (*W* = 581.18, *df* = 3 and 11.02, *P* < 0.0001).

### 3. Select ordinary ANOVA with Tukey HSD (when equal variances are assumed beforehand) {#anova-tukey}

<!-- Verified GUI path (step 3): human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->

Ordinary one-way ANOVA with Tukey HSD is available one choice away when equal population variances are assumed *a priori* from domain knowledge (rather than chosen after inspecting sample spreads).

1. With the results sheet open, choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
2. On **Experimental Design**, click **Ordinary**. CurveBook switches **Multiple Comparisons** to **Tukey HSD** automatically.
3. Click **OK**.

**You should see:** (*n* = 6 per arm) a **Multiple comparisons** tab with pairwise mean differences, 95% simultaneous CIs, and Tukey-adjusted *P* values for all six pairs (for example, **Vehicle minus Low** = 10.83 pg/mL, 95% simultaneous CI: 6.15 to 15.52, adjusted *P* < 0.0001; **Vehicle minus High** = 64.68 pg/mL, 95% simultaneous CI: 60.00 to 69.37, adjusted *P* < 0.0001), alongside ordinary one-way ANOVA (*F*(3, 20) = 599.94, *P* < 0.0001; η² = 0.989, ω² = 0.987).

### 4. Review diagnostics and switch tests if needed {#anova-switch}

<!-- Verified GUI path (step 4): human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons -->

The assumption banner at the top of the results sheet checks normality and variance equality without silently changing your test. Open **Analyze › Change Analysis Parameters…** whenever your study design calls for another method:

- **Compare every dose against Vehicle only:** on **Multiple Comparisons**, choose **Dunnett** (under **Ordinary**) or **Holm–Bonferroni** with a control group (under **Welch**).
- **Avoid assuming equal variances:** on **Experimental Design**, keep **Welch** (paired with **Games–Howell**).
- **Skewed or ordinal data:** on **Experimental Design**, clear **Assume Gaussian (Parametric)** to run Kruskal–Wallis (paired with **Dunn** automatically).

Click **OK**. **You should see:** the results sheet recalculate immediately with the selected method.

### 5. Add live significance brackets or CLD letters {#anova-brackets}

<!-- Verified GUI path (step 5): human_wf_07_12::wf11_human_kruskal_wallis_and_dunns_multiple_comparisons, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba -->

1. Open the linked column graph from the **Project Navigator** (or choose **Insert › New Graph…** if you started from **Starter Data Only**).
2. Choose **Insert › Pairwise Comparisons…**.
3. Click **Auto-Add Comparisons**.
4. Under **Display Mode**, pick **Brackets Only**, **CLD Only**, or **Brackets + CLD**. Under **Labels**, keep **Numeric p/q** (recommended so readers see exact adjusted *P* values); **Stars** are opt-in and should always be accompanied by the test name, multiplicity adjustment, and α in the figure caption. Every comparison in the family stays in the results table—if you place only a subset of brackets on the figure, state how many of the family's comparisons are shown (for example, "3 of 6 comparisons shown") and your selection rule in the caption.

**You should see:** comparison brackets or compact letters (A, B, …) placed cleanly above the groups (individual points and intervals). Edit any cell in the data table and the annotations update automatically.

![CurveBook desktop window showing the Cytokine Dose Screen column graph with pairwise comparison brackets and Project Navigator](../../images/workflows/wf-one-way-anova-tukey-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Multiple Comparisons tab:** Lead with each pair's raw-unit mean difference (pg/mL), 95% simultaneous confidence interval, *n* per arm, and multiplicity-adjusted numeric *P* value across the full family of six pairs.
- **Omnibus ANOVA tab:** Check *W* (or *F*), degrees of freedom, numeric *P* value, and variance-explained effect sizes labelled with explicit subscripts ($\eta^2$, partial $\eta^2_p$, or generalized $\eta^2_G$, and $\omega^2$).
- **Diagnostics banner:** Reports assumption diagnostics (such as the Brown–Forsythe variance check and normality checks) and their potential impact on the selected model—for example, whether unequal variances could affect ordinary ANOVA's intervals or *P* values. Treat this strictly as a diagnostic report rather than a rule for switching tests after seeing the data.
- **CLD letters:** Means sharing at least one letter are not significantly different under the selected test (for example, Games–Howell or Tukey HSD) at family-wise α = 0.05; always name the test and α in your figure caption, and do not read a shared letter as proof of equality.
- **Exporting results and figures {#exporting}:** From the results sheet, choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…** to export **SVG (Vector)** or **PDF (Vector)**.
- **Automate this workflow {#cli-mcp-steps}:** Run all four ANOVA variants and export bracketed figures with the [one-way ANOVA batch recipe](../automation/batch-recipes.md#one-way-anova). In an MCP-connected AI assistant, invoke the built-in `anova_multiple_comparisons` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_19_24::wf24_human_significance_brackets_stars_and_axes -->

---

## What you learned & where next {#next}

- You ran Welch's and ordinary one-way ANOVA, checked variance and normality diagnostics, and attached live significance brackets and CLD letters.
- Next: analyze two-factor designs in [Two-way ANOVA and interaction plots](two-way-anova-interaction.md), or review test assumptions in [Statistical analyses reference](../analyses.md).
