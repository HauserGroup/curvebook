# Kaplan–Meier survival with log-rank and number at risk

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put batch JSON manifests, CLI flags, and estimator formulas in ../automation/batch-recipes.md or ../analyses/survival.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–5): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise, human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

## Goal {#goal}

Compare time-to-event survival between a control cohort and a treated cohort. By the end you will plot Kaplan–Meier step curves with an aligned number-at-risk table, compute median survival, run Mantel–Cox log-rank and Gehan–Breslow–Wilcoxon tests, and inspect two-arm hazard ratios.

**Time:** about 10 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Kaplan-Meier Survival**. Pick **Starter Data Only** to run the steps yourself, or **Finished Example** to inspect the completed step curves and number-at-risk table right away.

---

## Example dataset {#dataset}

This walkthrough uses the built-in **Cohort Survival Follow-Up** Survival table. Each row is one subject: elapsed days in column X, with `1` for an event and `0` for right-censored follow-up in that subject's arm:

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

![CurveBook desktop window showing the two-cohort Cohort Survival Follow-Up table and Project Navigator](../../images/workflows/wf-kaplan-meier-survival-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Open the starter survival table {#km-create}

<!-- Verified GUI path (step 1): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Kaplan-Meier Survival**.
2. Select **Starter Data Only** and click **Open Starter Data**.

**You should see:** **Cohort Survival Follow-Up** with 24 rows across **Time (Days)**, **Control**, and **Treatment**.

### 2. Run the Kaplan–Meier analysis {#km-run}

<!-- Verified GUI path (step 2): human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

1. Click **Analyze** on the toolbar, choose **Kaplan–Meier Survival Analysis**, and click **OK**.
2. Choose **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`).
3. On **Survival Tests**, tick **Gehan-Breslow-Wilcoxon test** if early separation matters most, then click **OK**.

**You should see:** median survival of 22 days for **Control** and 60 days for **Treatment**, Mantel–Cox log-rank *P* = 0.0008, a **Hazard ratio** tab, and a number-at-risk table.

Comparing three or more arms? Tick **Log-rank test for trend** on **Survival Tests** and choose **Holm–Šídák** on **Pairwise Log-Rank**.

### 3. Tune the survival graph and 50% reference line {#km-graph}

<!-- Verified GUI path (step 3): human_wf_44_50::wf47_human_kaplan_meier_number_at_risk_and_pairwise -->

CurveBook displays the aligned number-at-risk table beneath survival graphs by default.

1. Open the survival graph from the **Project Navigator** (or choose **Insert › New Graph…** if you started from **Starter Data Only**) and click **Format** on the toolbar.
2. On the **Axes** tab, select **X** and set **Major Tick Interval** to `20`.
3. Select **Y**, open **Advanced**, and add an extra tick at `0.5` with a gridline and label `Median 50%`.

**You should see:** step survival curves with 20-day ticks, a 50% median reference line, and the aligned number-at-risk table underneath.

![CurveBook desktop window showing Kaplan–Meier step curves for Control and Treatment with an aligned number-at-risk table and Project Navigator](../../images/workflows/wf-kaplan-meier-survival-figure.png)

### 4. Switch curve and error-band styles {#km-display}

<!-- Verified GUI path (step 4): human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

1. With the graph open, click **More…** in the graph-type gallery (or choose **Change › Change Graph Type…**).
2. Under **Survival Y**, pick **% Survival** or **% Event**. Under **Curve**, pick **Staircase** or **Point-to-point**. Under **Error**, pick **None**, **SEM**, or **95% CI**.
3. Click **OK**.

**You should see:** the graph redrawn in the chosen style while all statistical results stay identical.

### 5. Watch live recalculation on a censoring change {#km-hazard-ratio}

<!-- Verified GUI path (step 5): human_wf_51_58::wf53_human_kaplan_meier_display_modes_and_column_exclude_hr -->

For two-arm studies, CurveBook computes both Mantel–Haenszel and log-rank hazard ratios automatically.

1. In **Cohort Survival Follow-Up**, change the first **Control** entry from `1` to `0` (censored). **You should see:** the step curve and log-rank *P* value update immediately. Press `Cmd/Ctrl+Z` to restore `1`.
2. In multi-arm studies, select an extra arm's cells and press `Cmd/Ctrl+E` to exclude them temporarily when inspecting a two-arm **Hazard ratio** tab.

---

## Reading the results & exporting {#reading-results}

- **Median survival:** Reported per arm with a 95% CI. If a curve stays above 50%, CurveBook reports **Undefined** rather than extrapolating.
- **Comparison tests:** **Log-rank (Mantel–Cox)** weights all follow-up times equally; **Gehan–Breslow–Wilcoxon** gives more weight to early events.
- **Key caveats:** Kaplan–Meier assumes non-informative censoring, and a single hazard ratio summarizes follow-up only under roughly proportional hazards. Keep **Number at Risk** visible so readers can see sample size in the right tail.
- **Exporting results and figures {#exporting}:** From the results sheet, choose **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, or **File › Export › Methods Report…**. From the graph, choose **File › Export › Figure…** to save **PDF (Vector)**, **SVG (Vector)**, or **PNG (Raster)**.
- **Automate this workflow {#cli-mcp-steps}:** Run this analysis headlessly with the [Kaplan–Meier batch recipe](../automation/batch-recipes.md#kaplan-meier). In an MCP-connected AI assistant, invoke the built-in `survival_kaplan_meier` prompt.

<!-- Verified GUI path (exporting): human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes -->

---

## What you learned & where next {#next}

- You generated Kaplan–Meier curves with an aligned number-at-risk table, compared arms with log-rank and Gehan–Breslow–Wilcoxon tests, and verified live recalculation on censoring edits.
- Next: analyze clinical responder tables and ROC curves in [Contingency tables and ROC curves](contingency-and-roc-curve.md), or read Cox regression details in [Survival & competing-risks analyses](../analyses/survival.md).
