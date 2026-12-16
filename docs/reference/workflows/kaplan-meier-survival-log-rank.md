# Kaplan–Meier survival with log-rank and number at risk

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and estimator formulas in ../automation/batch-recipes.md or ../analyses/survival.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise, human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

## Goal {#goal}

Compare time-to-event survival between a control cohort and a treated cohort. By the end you will have Kaplan–Meier curves with a number-at-risk table, median survival per arm, Mantel–Cox log-rank and Gehan–Breslow–Wilcoxon tests, and a two-arm hazard ratio ready to export.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Kaplan-Meier Survival**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed step curves and number-at-risk table right away.

---

## Example dataset {#dataset}

This guide uses the built-in **Cohort Survival Follow-Up** Survival table. Each row is one subject: elapsed time in days, with `1` for an event and `0` for right-censored follow-up under that subject's arm:

| Time (Days) | Control | Treatment |
|---:|---:|---:|
| 6 | 1 | |
| 9 | 1 | |
| 12 | 1 | |
| 15 | 0 | |
| 17 | 1 | |
| 18 | | 1 |
| 20 | 1 | |
| 22 | 1 | |
| 24 | | 0 |
| 26 | 1 | |
| 28 | | 1 |
| 30 | 0 | |
| 33 | | 0 |
| 34 | 1 | |
| 38 | | 1 |
| 39 | 1 | |
| 42 | | 0 |
| 45 | 1 | |
| 48 | | 1 |
| 52 | | 0 |
| 56 | | 0 |
| 60 | | 1 |
| 65 | | 0 |
| 70 | | 0 |

![Two-cohort survival follow-up table with elapsed days and event/censored indicators](../../images/workflows/wf-kaplan-meier-survival-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the starter survival table {#km-create}

<!-- Verified GUI path (step 1): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Kaplan-Meier Survival**.
2. Choose **Starter Data Only** and click **Open Starter Data**. (Or create a **Survival** table and paste the 24 rows above.)

**You should see:** the **Cohort Survival Follow-Up** table with **Control** and **Treatment** columns.

### 2. Run the Kaplan–Meier analysis {#km-run}

<!-- Verified GUI path (step 2): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

1. Click **Analyze** on the toolbar, choose **Kaplan–Meier Survival Analysis**, and click **OK**.
2. Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
3. On the **Survival Tests** tab, tick **Gehan-Breslow-Wilcoxon test** if you want extra weight on early events. Click **OK**.

**You should see:** median survival of 22 days for **Control** and 60 days for **Treatment**, Mantel–Cox log-rank *P* = 0.0008, a **Hazard ratio** tab, and a number-at-risk table.

If your own study has three or more arms, tick **Log-rank test for trend** on **Survival Tests** and choose **Holm–Šídák** on **Pairwise Log-Rank**.

### 3. Tune the survival graph and 50% reference line {#km-graph}

<!-- Verified GUI path (step 3): human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

The number-at-risk table appears under a survival graph by default.

1. Open the survival graph from the Navigator (or choose **Insert › New Graph…** if you started from **Starter Data Only**) and click **Format** on the toolbar.
2. On the **Axes** tab, select **X** and set **Major Tick Interval** to `20`.
3. To mark median survival, select **Y**, open **Advanced**, and add an extra tick at `0.5` with a gridline and a label such as `Median 50%`.

**You should see:** a survival plot with clean 20-day ticks, a 50% reference line, and the aligned number-at-risk table underneath.

![Kaplan-Meier step curves for Control and Treatment with X-axis-coupled number-at-risk table](../../images/workflows/wf-kaplan-meier-survival-figure.png)

### 4. Change how the curves are drawn {#km-display}

<!-- Verified GUI path (step 4): human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

1. With the graph showing, click **More…** in the graph-type gallery (or choose **Change › Change Graph Type…**).
2. Under **Survival Y**, choose **% Survival** or **% Event**. Under **Curve**, choose **Staircase** or **Point-to-point**. Under **Error**, choose **None**, **SEM**, or **95% CI**.
3. Click **OK**.

**You should see:** the curves redrawn in the new style without changing the statistical results.

### 5. Inspect live recalculation and hazard ratios {#km-hazard-ratio}

<!-- Verified GUI path (step 5): human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

Because this cohort has two arms, CurveBook computes both Mantel–Haenszel and log-rank hazard ratios automatically.

1. In **Cohort Survival Follow-Up**, change the first **Control** status from `1` to `0` (censored) and watch the log-rank *P* value and curves update live. Press `Cmd/Ctrl+Z` to restore `1`.
2. In studies with three or more arms, select an extra arm's cells and press `Cmd/Ctrl+E` to exclude them temporarily and inspect a two-arm **Hazard ratio** tab.

---

## Reading the results & exporting {#reading-results}

- **Median survival:** Reported per arm with a 95% CI. If a curve never drops to 50%, CurveBook reports **Undefined** rather than extrapolating.
- **Curve comparison tests:** **Log-rank (Mantel–Cox)** weights all time points equally; **Gehan–Breslow–Wilcoxon** weights early events more heavily.
- **Key caveats:** Kaplan–Meier assumes non-informative censoring. A single hazard ratio summarizes the whole follow-up only when hazards stay roughly proportional. Always keep the **Number at Risk** table visible when few subjects remain in the right tail.
- **Exporting results and figures {#exporting}:** Open the results sheet and choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. Open the graph and choose **File › Export › Figure…** to save as **PDF (Vector)**, **SVG (Vector)**, or **PNG (Raster)**.
- **Automate this workflow {#cli-mcp-steps}:** To run Kaplan–Meier survival and export tables and figures in a script, see the [Kaplan–Meier batch recipe](../automation/batch-recipes.md#kaplan-meier). In an AI assistant connected via MCP, use the built-in `survival_kaplan_meier` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->

---

## What you learned & where next {#next}

- You estimated Kaplan–Meier survival curves with an aligned number-at-risk table, compared cohorts with log-rank and Gehan–Breslow–Wilcoxon tests, and inspected two-arm hazard ratios.
- Next: analyze clinical responder tables and ROC curves in [Contingency tables and ROC curves](contingency-and-roc-curve.md), or read Cox regression details in [Survival & competing-risks analyses](../analyses/survival.md).
