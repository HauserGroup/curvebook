# Your first curve fit in the desktop app

<!-- Audience: Tier 1 Scientist Guide (tutorial) — one task, one dataset, one path; keep sentences short and plain; put detailed options and schemas in tables.md, analyses.md, fitting.md, graphs.md, or files.md. Tutorial rules: docs/documentation-design.md §3 "Tutorial rules (T1–T11)". -->
<!-- Verified GUI path (steps 1–7): human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save -->
<!-- Expected values: log_agonist_vs_response_4pl fit of the dataset below through the engine that the verified path checks against; with the 98.5 replicate included LogEC50 = -7.2846 (95% CI -7.5450 to -7.0371), Residual SD (Sy.x) = 9.674, R squared = 0.95410, 21 points; with it excluded LogEC50 = -7.0031 (95% CI -7.0242 to -6.9819), Residual SD (Sy.x) = 0.635, R squared = 0.99980, relative EC50 = 9.930e-8 M (95% CI 9.457e-8 to 1.043e-7 M), 20 points. -->

In this tutorial you will analyze a complete dose-response experiment from raw numbers to a manuscript figure. You will build an XY table, fit a four-parameter logistic (4PL) curve, spot and exclude a bad replicate, and export a vector PDF.

**Time:** about 15 minutes. **You need:** CurveBook installed ([Install CurveBook](get-started.md)).

By the end, your workspace will look like this:

![Full CurveBook desktop window showing the fitted 4PL curve for Agonist assay passing through all seven concentrations from −10 to −4, with the excluded 98.5 replicate shown as an open grey circle at −7, alongside the Project Navigator](../images/tutorial-step5-fitted-graph.png)

---

## The experiment {#the-experiment}

You tested an agonist at seven concentrations in triplicate. The first column holds log10 molar concentrations: −7 means 10⁻⁷ M, or 100 nM. The three Y columns hold replicate responses as a percentage of the maximum.

```text
-10	4.8	5.3	5.0
-9	6.1	6.9	6.4
-8	15.2	16.4	15.8
-7	52.1	98.5	50.7
-6	86.4	88.1	87.0
-5	95.0	96.2	95.6
-4	97.8	98.4	98.0
```

Keep this page open. You will copy these seven rows in step 2.

---

## Step 1: Create an XY table {#launch-and-welcome}

An XY table pairs one X value per row with replicate Y values beside it. That layout matches a dose-response assay.

1. Open CurveBook. The **Welcome to CurveBook** screen appears inside the desktop window.
2. In the left column, click **New Data Table**, then choose **XY**.
3. In **Sheet Title**, type `Agonist assay`.
4. Under **Y Values & Error Format**, choose **Replicates**. Leave **Replicates (k)** at 3.
5. Under **Dimensions**, click **−** next to **Data Sets** until it shows 1. You are testing one agonist, so one data set is all you need.
6. Click **Create Table**.

![Full CurveBook desktop window on the Welcome screen with New Data Table selected, XY table type, 1 data set, 3 replicates, and title Agonist assay](../images/tutorial-step1-new-table.png)

**You should see:** an empty grid with one X column and three Y subcolumns. Look at the **Project Navigator** on the left: CurveBook created both the **Agonist assay** table and a linked graph automatically.

---

## Step 2: Paste the data {#enter-data}

1. Copy the seven rows in [The experiment](#the-experiment).
2. In CurveBook, click the first cell in the X column (row 1).
3. Press `Cmd/Ctrl+V`.

**You should see:** seven filled rows from −10 to −4 across X and Y1–Y3. If every number landed in one column, copy the block again from the first `-10` to the final `98.0` and paste again.

---

## Step 3: Fit a 4PL dose-response curve {#analysis-and-split-graph}

1. Click **Analyze** on the toolbar. The **Analyze Data** dialog opens over your table.
2. Choose **Nonlinear Regression (Curve Fit)**.
3. Under **Concentration column scale**, choose **Log-transformed**. Your X column already holds log10 values, so this selects the log(agonist) 4PL model automatically.
4. Click **OK**. The **Parameters: Nonlinear Curve Fitting** dialog opens with the four-parameter variable-slope model already selected.
5. Click **Run Analysis**.

![Full CurveBook desktop window with the Analyze Data dialog open over the Agonist assay table, selecting Nonlinear Regression (Curve Fit) and Log-transformed concentration scale](../images/tutorial-step3-analyze.png)

**You should see:** a new results sheet under **Results** in the **Project Navigator** on the left. CurveBook also attaches the fitted curve and its 95% confidence band to your linked graph.

Check the key numbers on the results sheet ($n = 21$ points):

- On **Best-Fit Values & Confidence Intervals**, **LogEC50** is about −7.28 (95% CI: −7.55 to −7.04).
- On **Goodness of Fit**, residual SD ($s_{y\cdot x}$) is about 9.67% and *R*² is about 0.954.

---

## Step 4: Exclude the documented bad replicate {#data-and-exclusions}

<!-- Verified GUI path: human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates (Cmd+E on one cell), human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason (4PL fit updates after a data edit) -->

A residual SD of 9.67% is wide for this assay, and the graph shows one point far above the curve at −7. Your lab notebook confirms a pipetting double-dispense in that well (row 4, Y2, reading 98.5 versus 52.1 and 50.7).

Instead of deleting the number, exclude it with a recorded reason. Excluded values stay visible for audit trails, but linked analyses ignore them.

1. In the **Project Navigator**, click **Agonist assay** under **Data Tables**.
2. Click the cell containing 98.5 (row 4, Y2).
3. Choose **Edit › Exclusions › Exclude with Reason…** (`Cmd/Ctrl+Shift+E`), enter `Pipetting double-dispense`, and click **OK**. (Press `Cmd/Ctrl+E` to toggle exclusion without a note.)

![Full CurveBook desktop window with the Project Navigator on the left and the Agonist assay table showing the 98.5 replicate struck through](../images/tutorial-step4-exclude-outlier.png)

**You should see:** 98.5 shown struck through in italics. Pressing `Cmd/Ctrl+E` includes it back at any time.

Now click your results sheet in the **Project Navigator**. CurveBook recalculated the fit automatically ($n = 20$ active points):

- **LogEC50** is now about −7.00 (95% CI: −7.02 to −6.98).
- Residual SD ($s_{y\cdot x}$) dropped to 0.64%, and *R*² rose to 0.9998.
- On **Derived Values & Confidence Intervals**, the relative **EC50** (midpoint between fitted asymptotes) is about 9.9 × 10⁻⁸ M (95% CI: 9.5 × 10⁻⁸ to 1.04 × 10⁻⁷ M, or 95 to 104 nM).

Comparing estimates and CIs before and after exclusion lets readers judge sensitivity. See [Cell exclusions](concepts.md#cell-exclusions).

---

## Step 5: Inspect the linked graph {#show-the-curve}

<!-- Verified GUI path: human_wf_01_06::fit_auto_attaches_overlay_to_linked_xy_graph_atomic_undo_and_main_data_tab -->

1. In the **Project Navigator**, click **Agonist assay** under **Graphs**.

![Full CurveBook desktop window with the Project Navigator and linked graph showing the fitted 4PL curve, 95% confidence band, and excluded 98.5 replicate as an open grey circle at −7](../images/tutorial-step5-fitted-graph.png)

**You should see:** a smooth 4PL curve and 95% confidence band passing through all seven concentrations. Notice the excluded 98.5 replicate drawn as an open grey circle at −7, so readers can still see it without letting it pull the curve.

---

## Step 6: Export a publication PDF {#saving-and-exporting}

<!-- Verified GUI path: human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save (File > Export > Figure, PDF) -->

1. With the graph open, choose **File › Export › Figure…**.
2. Under **Format**, choose **PDF (Vector)**. Vector graphics stay crisp at any print magnification.
3. Click **Export** and choose where to save the file.

![Full CurveBook desktop window with the Export Figure dialog open over the fitted graph and PDF (Vector) selected](../images/tutorial-step6-export-pdf.png)

**You should see:** a saved `.pdf` file you can open in any PDF viewer or drop straight into a manuscript.

---

## Step 7: Save your project {#save-project}

<!-- Verified GUI path: human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save (File > Save) -->

1. Choose **File › Save** (`Cmd/Ctrl+S`).
2. Pick a folder, name the file `agonist-assay.curvebook`, and click **Save**.

**You should see:** your data table, excluded point, 4PL results, and graph stored together in one `.curvebook` file. Future saves update this file directly.

---

## What you learned {#what-you-learned}

- **XY tables** organize concentration-response experiments with replicate Y subcolumns.
- **Linked analyses** recalculate automatically whenever you edit or exclude data.
- **Exclusions (`Cmd/Ctrl+E`)** keep suspect points visible for transparency while leaving them out of fits.
- **Vector PDF export** produces sharp, manuscript-ready figures directly from your linked graph.
- **One `.curvebook` file** keeps raw data, results, and graphs together so your analysis stays reproducible.

---

## Where next {#where-next}

- **Compare two compounds and detect outliers automatically:** [Fit a dose-response curve and find the EC50](workflows/dose-response-curve-ec50.md).
- **Combine curves and group comparison plots into one figure:** [Make a publication figure](workflows/make-a-publication-figure.md).
- **Learn project files, templates, and `.pzfx`/`.prism` import:** [Files and sharing](files.md).
- **Explore menus and shortcuts:** [Using the desktop application](using-the-app.md) and the [Keyboard shortcuts registry](registry/shortcuts.html).
- **Browse all statistical tests and models:** [Analyses](analyses.md) and [Curve fitting](fitting.md).
