# Contingency tables (Fisher's exact, odds ratio) and ROC curves

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put exact interval formulas and wire parameters in ../analyses/contingency.md or ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–3): human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square, human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

## Goal {#goal}

Evaluate a clinical 2×2 responder table with Fisher's exact test and exact Baptista–Pike odds ratios. Then evaluate a continuous diagnostic biomarker using a Receiver Operating Characteristic (ROC) curve with DeLong confidence intervals and Youden's *J* cutoff.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Contingency 2x2 & ROC Curve**. Pick **Starter Data Only** to run both analyses yourself, or **Finished Example** to inspect both result sheets and the ROC curve right away.

---

## Example datasets {#dataset}

**Table 1 (Clinical Responder Counts, 2×2 Contingency table, *N* = 80):**

| Arm | Responder | Non-Responder |
|---|---:|---:|
| Active | 28 | 12 |
| Placebo | 11 | 29 |

**Table 2 (Diagnostic Biomarker Scores, Column table, *n* = 10 per group):**

| Controls | Patients |
|---:|---:|
| 1.2 | 3.8 |
| 1.8 | 4.6 |
| 2.1 | 5.2 |
| 2.5 | 5.9 |
| 2.9 | 6.4 |
| 3.1 | 7.1 |
| 3.6 | 7.8 |
| 4.0 | 8.3 |
| 4.4 | 9.0 |
| 5.1 | 9.6 |

![Clinical Responder Counts 2x2 contingency table for Active versus Placebo](../../images/workflows/wf-contingency-and-roc-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Run Fisher's exact test and effect sizes on the 2×2 table {#cont-fisher}

<!-- Verified GUI path (step 1): human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square -->

1. On **Welcome to CurveBook**, click **Sample Data**, then **Open Example**, and choose **Contingency 2x2 & ROC Curve** in **Starter Data Only** mode.
2. With **Clinical Responder Counts** active, click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Contingency Table Analysis**, and click **OK**.
3. Choose **Fisher's exact test**, tick **Odds ratio, relative risk, and risk difference** and **Sensitivity & Specificity**, and click **OK**.

**You should see:** Fisher's exact *P* ≈ 0.0003, Odds Ratio ≈ 6.15, Relative Risk ≈ 2.55, Risk Difference ≈ 0.425, and Cramér's *V* ≈ 0.425.

### 2. Run ROC curve analysis on the biomarker table {#cont-roc}

<!-- Verified GUI path (step 2): human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

1. Select **Diagnostic Biomarker Scores** in the Navigator.
2. Click **Analyze**, select **ROC Curve**, choose **DeLong** for the AUC confidence interval, and click **OK**.

**You should see:** **Area under ROC curve (AUC)** = 0.960 (SE ≈ 0.038, *P* < 0.0001 vs. 0.5) and optimal Youden *J* cutoff = 4.6 (Max Youden *J* = 0.80).

### 3. Check live ROC updates on a borderline patient score {#cont-live}

<!-- Verified GUI path (step 3): human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

1. Edit the first **Patients** score from 3.8 to `2.0` (overlapping further with **Controls**).
2. Watch the ROC curve and AUC drop immediately.
3. Press `Cmd/Ctrl+Z` to restore `3.8`.

![Diagnostic ROC Curve showing sensitivity versus 100% minus specificity with AUC 0.96](../../images/workflows/wf-contingency-and-roc-figure.png)

---

## Reading the results & exporting {#reading-results}

- **Contingency intervals:** CurveBook reports exact Baptista–Pike odds ratios, Koopman relative risks, and Newcombe–Wilson risk differences for 2×2 tables.
- **ROC discrimination:** An AUC of 0.5 indicates chance performance and 1.0 indicates perfect separation; Youden's *J* identifies the threshold maximizing sensitivity plus specificity minus 1.
- **Exporting:** Choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…** from either results sheet, and **File › Export › Figure…** from the ROC graph.

---

## What you learned & where next {#next}

- You analyzed a 2×2 clinical responder table with Fisher's exact test and exact confidence intervals, and evaluated diagnostic discrimination with a DeLong ROC curve.
- Next: analyze time-to-event clinical endpoints in [Kaplan–Meier survival with log-rank and number at risk](kaplan-meier-survival-log-rank.md).
