# Contingency tables (Fisher's exact, odds ratio) and ROC curves

<!-- Audience: Tier 1 Scientist Guide (how-to) — keep sentences short and plain; put exact interval formulas and wire parameters in ../analyses/contingency.md or ../analyses/column.md. Writing rules: docs/documentation-design.md (T4, T7, T10). -->
<!-- Verified GUI paths (steps 1–3): human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square, human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

## Goal {#goal}

Evaluate a 2×2 clinical responder table using Fisher's exact test and exact Baptista–Pike odds ratios. Then score a continuous diagnostic biomarker with a Receiver Operating Characteristic (ROC) curve, DeLong confidence intervals, and an exploratory Youden's *J* cutoff.

**Time:** about 8 minutes. **You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the built-in project:** On **Welcome to CurveBook**, click **Open Example** and choose **Contingency 2x2 & ROC Curve**. Pick **Starter Data Only** to run both analyses yourself, or **Finished Example** to inspect both results sheets and the ROC curve right away.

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

![CurveBook desktop window showing the Clinical Responder Counts 2×2 contingency table and Project Navigator](../../images/workflows/wf-contingency-and-roc-table.png)

---

## Steps in the desktop app {#desktop-steps}

### 1. Run Fisher's exact test and effect sizes {#cont-fisher}

<!-- Verified GUI path (step 1): human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square -->

1. On **Welcome to CurveBook**, click **Open Example** and choose **Contingency 2x2 & ROC Curve** in **Starter Data Only** mode.
2. With **Clinical Responder Counts** open, click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Contingency Table (Chi-Square / Fisher's Exact)**, and click **OK**.
3. Choose **Fisher's exact test**, tick **Odds ratio, relative risk, and risk difference** and **Sensitivity & Specificity**, and click **OK**.

**You should see:** (*N* = 80; *n* = 40 per arm) **Risk Difference** ≈ 0.425 (Newcombe–Wilson 95% CI: 0.207 to 0.590), **Odds Ratio** ≈ 6.15 (with exact Baptista–Pike 95% CI), **Relative Risk** ≈ 2.55 (with Koopman 95% CI), Cramér's *V* ≈ 0.425, and Fisher's exact *P* ≈ 0.0003.

### 2. Run ROC curve analysis with DeLong CI {#cont-roc}

<!-- Verified GUI path (step 2): human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

1. In the **Project Navigator**, select **Diagnostic Biomarker Scores** under **Data Tables**.
2. Click **Analyze**, select **ROC Curve (DeLong CI)**, confirm **DeLong** is chosen for the AUC confidence interval, and click **OK**.

**You should see:** (*n* = 10 per group) **Area under ROC curve (AUC)** = 0.960 (DeLong 95% CI: 0.886 to 1.000; SE ≈ 0.038; *P* < 0.0001 vs. 0.5) and exploratory (data-driven) maximum Youden's *J* cutoff = 4.6 (Max Youden *J* = 0.80).

### 3. Watch live ROC updates on a borderline score {#cont-live}

<!-- Verified GUI path (step 3): human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

1. In **Diagnostic Biomarker Scores**, change the first **Patients** score from 3.8 to `2.0` so it overlaps further with **Controls**.
2. **You should see:** the ROC curve and AUC drop immediately.
3. Press `Cmd/Ctrl+Z` to restore `3.8`.

![CurveBook desktop window showing the Diagnostic ROC Curve with AUC 0.96 and Project Navigator](../../images/workflows/wf-contingency-and-roc-figure.png)

---

## Reading the results & exporting {#reading-results}

- **2×2 intervals:** CurveBook reports an exact Baptista–Pike interval for the odds ratio, and score intervals for the relative risk (Koopman) and risk difference (Newcombe–Wilson). All three are more accurate than Wald intervals on small counts.
- **ROC discrimination & cutoffs:** AUC = 0.5 matches chance and 1.0 indicates perfect separation. Maximum Youden's *J* picks the cutoff maximizing sensitivity + specificity − 1 from the observed sample, so it is an **exploratory (data-driven)** threshold: in-sample sensitivity and specificity at a data-chosen cutoff are optimistically biased and require validation in an independent cohort. For confirmatory diagnostic inference, evaluate a pre-specified threshold instead.
- **Exporting:** From either results sheet, choose **File › Export › Results (CSV)…** or **File › Export › Methods Report…**. From the ROC graph, choose **File › Export › Figure…**.

---

## What you learned & where next {#next}

- You evaluated a 2×2 responder table with Fisher's exact test and small-sample confidence intervals, and quantified biomarker discrimination with a DeLong ROC curve.
- Next: analyze time-to-event clinical endpoints in [Kaplan–Meier survival with log-rank and number at risk](kaplan-meier-survival-log-rank.md).
