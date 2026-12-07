# Tidy qPCR ddCt analysis with Calculated Variables

<!-- Audience: Tier 2 Technical Reference (how-to) — step-by-step workflow guide with desktop app paths. Writing rules: docs/documentation-design.md "Tutorial rules (T1–T11)". -->
<!-- Verified GUI paths: human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards, human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary, human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

## Goal {#goal}

Compute relative gene expression ($2^{-\Delta\Delta C_t}$) directly inside a tidy **Multiple Variables** table using formula-bar **Calculated Variables**, run a direct Welch's *t*-test without reshaping the table, and plot group fold change.

**You need:** CurveBook installed and the basics from [Your first curve fit](../desktop-gui.md).

> **Open the matching built-in project:** On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Tidy qPCR ddCt & Formulas**. Choose **Starter Data Only** to add the formulas yourself, or **Finished Example** to inspect the live calculated columns, direct Welch *t*-test, and categorical summary graph immediately.

---

## Example dataset {#dataset}

Synthetic tidy qPCR cohort (*n* = 4 biological replicates per group; mean control $\Delta C_t = 6.125$):

| `Sample` | `Group` | `Ct_Target` | `Ct_Ref` |
|---|---|---:|---:|
| `S1` | `Control` | `25.1` | `19.0` |
| `S2` | `Control` | `25.4` | `19.2` |
| `S3` | `Control` | `24.9` | `18.8` |
| `S4` | `Control` | `25.2` | `19.1` |
| `S5` | `Treated` | `23.1` | `19.1` |
| `S6` | `Treated` | `22.8` | `18.9` |
| `S7` | `Treated` | `23.4` | `19.2` |
| `S8` | `Treated` | `22.9` | `19.0` |

![Tidy Multiple Variables qPCR table with Sample, Group, Ct_Target, Ct_Ref, and calculated columns](../../images/workflows/wf-qpcr-tidy-calculated-table.png)

---

## Desktop app steps {#desktop-steps}

### 1. Open the tidy qPCR starter table {#qpcr-open}

<!-- Verified GUI path: human_wf_32_37::wf34_human_qpcr_ddct_calculated_variables_and_welch -->

1. On **Welcome to CurveBook**, select **Sample Data** › **Open Example** › **Tidy qPCR ddCt & Formulas**, choose **Starter Data Only**, and click **Open Starter Data**.
2. Confirm the variable roles in the column headers: `Sample` (`Label`), `Group` (`Categorical`), and `Ct_Target` / `Ct_Ref` (`Continuous`).

### 2. Add Calculated Variable columns for dCt and FoldChange {#qpcr-formulas}

<!-- Verified GUI path: human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards -->

1. Insert a new column titled `dCt` and enter the formula `[Ct_Target] - [Ct_Ref]` in the formula bar.
2. Insert a second column titled `FoldChange` and enter `2 ^ (6.125 - [dCt])` in the formula bar.

**You should see:** read-only calculated cells populate automatically (`Control` fold changes near `1.0`; `Treated` fold changes near `4.2`–`4.8`). If you type a mistyped column name or circular reference, CurveBook flags the formula error without corrupting the table.

### 3. Run a direct Welch's t-test without reshaping {#qpcr-welch}

<!-- Verified GUI path: human_wf_32_37::wf32_human_direct_mv_welch_t_and_categorical_summary -->

1. Click **Analyze** (`Cmd/Ctrl+Shift+A`), choose **Unpaired / Paired t-Test**, and click **OK**.
2. Select **Welch's t-test**, bind **Grouping** to `Group` and **Response (Y)** to `FoldChange`, tick **Compute effect sizes**, and click **OK**.

**You should see:** Welch *t* ≈ −16.26 and two-tailed *P* ≈ 0.0005.

### 4. Edit a raw Ct cell and inspect the live graph {#qpcr-live}

1. Edit `S5`'s `Ct_Target` from `23.1` to `24.6` and watch `dCt`, `FoldChange`, the Welch *t*-test, and the linked categorical summary plot recalculate together. Press `Cmd/Ctrl+Z` to restore `23.1`.

![Categorical summary bar-with-replicates graph of qPCR relative fold change by group](../../images/workflows/wf-qpcr-tidy-calculated-figure.png)

---

## What you learned & where next {#next}

- You chained formula-bar **Calculated Variables** on a tidy **Multiple Variables** table and ran a direct statistical test and summary graph with zero manual reshaping.
- Next: learn more formula functions in [Data tables, formulas and transforms](../tables.md).
