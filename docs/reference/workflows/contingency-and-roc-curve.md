# Contingency tables (Fisher's exact, odds ratio) and ROC curves

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)". -->
<!-- Verified GUI paths: human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square, human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

## Goal {#goal}

Evaluate a clinical 2×2 responder table with Fisher's exact test and exact Baptista–Pike odds ratios, then evaluate a continuous diagnostic biomarker using a Receiver Operating Characteristic (ROC) curve with DeLong confidence intervals and Youden's *J* cutoff.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Contingency 2x2 & ROC Curve**. Choose **Starter Data Only** to run both analyses yourself, or **Finished Example** to inspect both result sheets and the ROC curve immediately.

---

## Example datasets {#dataset}

**Table 1 (`Clinical Responder Counts`, 2×2 Contingency table, *N* = 80):**

| `Arm` | `Responder` | `Non-Responder` |
|---|---:|---:|
| `Active` | `28` | `12` |
| `Placebo` | `11` | `29` |

**Table 2 (`Diagnostic Biomarker Scores`, Column table, *n* = 10 per group):**

| `Controls` | `Patients` |
|---:|---:|
| `1.2` | `3.8` |
| `1.8` | `4.6` |
| `2.1` | `5.2` |
| `2.5` | `5.9` |
| `2.9` | `6.4` |
| `3.1` | `7.1` |
| `3.6` | `7.8` |
| `4.0` | `8.3` |
| `4.4` | `9.0` |
| `5.1` | `9.6` |

![Clinical Responder Counts 2x2 contingency table for Active versus Placebo](../../images/workflows/wf-contingency-and-roc-table.png)

---

## Desktop app steps {#desktop-steps}

### 1. Run Fisher's exact test and effect sizes on the 2×2 table {#cont-fisher}

<!-- Verified GUI path: human_wf_19_24::wf19_human_contingency_2x2_fisher_r5_r6_and_rxc_chi_square -->

1. On **Welcome to CurveBook**, open **Contingency 2x2 & ROC Curve** in **Starter Data Only** mode.
2. With `Clinical Responder Counts` active, click **Analyze** (`Cmd/Ctrl+Shift+A`), select **Contingency Table Analysis**, and click **OK**.
3. Choose **Fisher's exact test**, tick **Odds ratio, relative risk, and risk difference** (Baptista–Pike OR, Koopman RR, Newcombe–Wilson RD) and **Sensitivity & Specificity**, and click **OK**.

**You should see:** Fisher's exact *P* ≈ 0.0003, Odds Ratio ≈ 6.15, Relative Risk ≈ 2.55, Risk Difference ≈ 0.425, and Cramér's *V* ≈ 0.425.

### 2. Run ROC curve analysis on the biomarker table {#cont-roc}

<!-- Verified GUI path: human_wf_19_24::wf20_human_roc_curve_and_cochran_armitage_trend -->

1. Select `Diagnostic Biomarker Scores` in the Navigator.
2. Click **Analyze**, select **ROC Curve**, choose **DeLong** for the AUC confidence interval, and click **OK**.

**You should see:** `Area under ROC curve (AUC)` = 0.960 (`SE` ≈ 0.038, *P* < 0.0001 vs. 0.5) and optimal Youden *J* cutoff = 4.6 (`Max Youden J` = 0.80).

### 3. Check live ROC updates on a borderline patient score {#cont-live}

1. Edit the first `Patients` score from `3.8` to `2.0` (overlapping further with `Controls`) and watch the ROC curve and AUC drop immediately. Press `Cmd/Ctrl+Z` to restore `3.8`.

![Diagnostic ROC Curve showing sensitivity versus 100% minus specificity with AUC 0.96](../../images/workflows/wf-contingency-and-roc-figure.png)

---

## What you learned & where next {#next}

- You analyzed a 2×2 clinical responder table with Fisher's exact test and exact confidence intervals, and evaluated diagnostic discrimination with a DeLong ROC curve.
- Next: analyze time-to-event clinical endpoints in [Kaplan–Meier survival with log-rank and number at risk](kaplan-meier-survival-log-rank.md).
