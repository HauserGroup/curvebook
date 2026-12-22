# Your first curve fit in the desktop app

<!-- Audience: Tier 1 Scientist Guide (tutorial) — one task, one dataset, one path; keep sentences short and plain; put detailed options and schemas in tables.md, analyses.md, fitting.md, graphs.md, or files.md. Tutorial rules: docs/documentation-design.md §3 "Tutorial rules (T1–T11)". -->
<!-- Verified GUI path (steps 1–7): human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save -->
<!-- Expected values: log_agonist_vs_response_4pl fit of the dataset below through the engine that the verified path checks against; with the 98.5 replicate included LogEC50 = -7.2846, R squared = 0.95410, 21 points; with it excluded LogEC50 = -7.0031, R squared = 0.99980, EC50 = 9.930e-8 M, 20 points. -->

In this tutorial you will analyze one small experiment from start to finish. You will enter dose-response data, fit a curve, and read off the EC50. Along the way you will spot a bad data point and fix it. At the end you will export a figure ready for a manuscript.

It takes about 15 minutes. You only need CurveBook installed ([Install CurveBook](get-started.md)).

By the end, you will have made this figure:

![The fitted 4PL curve for Agonist assay passes smoothly through all seven concentrations from −10 to −4, with the excluded 98.5 replicate shown as an open grey circle above the curve at −7](../images/tutorial-step5-fitted-graph.png)

---

## The experiment {#the-experiment}

You tested an agonist at seven concentrations, each in triplicate. The first column is the concentration as a log value: −7 means 10⁻⁷ M, or 100 nM. The next three columns are the responses, as a percentage of the maximum.

```text
-10	4.8	5.3	5.0
-9	6.1	6.9	6.4
-8	15.2	16.4	15.8
-7	52.1	98.5	50.7
-6	86.4	88.1	87.0
-5	95.0	96.2	95.6
-4	97.8	98.4	98.0
```

Keep this page open. You will copy these numbers in step 2.

---

## Step 1: Create a table for the data {#launch-and-welcome}

An XY table holds one X value per row and several Y values beside it. That fits a dose-response experiment.

1. Open CurveBook. The **Welcome to CurveBook** screen appears.
2. Click **New Data Table**, then click **XY**.
3. Next to **Data Sets**, click **−** until it shows 1. You have one agonist, so you need one data set.
4. Under **Y Values & Error Format**, choose **Replicates**. Leave **Replicates (k)** at 3.
5. In **Sheet Title**, type a name such as `Agonist assay`.
6. Click **Create Table**.

![New Data Table screen with XY, 1 data set, 3 replicates, and title Agonist assay](../images/tutorial-step1-new-table.png)

You should now see an empty grid with one X column and three Y columns. CurveBook also made a linked graph for this table. You will use it in step 5.

---

## Step 2: Paste the data {#enter-data}

1. Select all the numbers in [The experiment](#the-experiment) and copy them.
2. In CurveBook, click the first cell of the X column.
3. Press `Cmd/Ctrl+V`.

You should see seven filled rows. If every number landed in one column, copy the block again. Make sure you copy the whole block, not part of a line.

---

## Step 3: Fit a dose-response curve {#analysis-and-split-graph}

1. Click **Analyze** on the toolbar.
2. Choose **Nonlinear Regression (Curve Fit)**.
3. Under **Concentration column scale**, choose **Log-transformed**. Your X values are already logs, so this tells CurveBook how to read them.
4. Click **OK**. The **Parameters: Nonlinear Curve Fitting** dialog opens. The four-parameter model with a variable Hill slope is already chosen.
5. Click **Run Analysis**.

![Analyze dialog with Nonlinear Regression (Curve Fit) and Log-transformed selected](../images/tutorial-step3-analyze.png)

CurveBook adds a results sheet under **Results** in the Navigator on the left, and draws the fitted curve and its confidence band on the linked graph automatically. Open the results sheet if it is not already showing.

Check your numbers:

- On the **Best-Fit Values & Confidence Intervals** tab, **LogEC50** is about −7.28.
- On the **Goodness of Fit** tab, **R squared** (*R*²) is about 0.954.

---

## Step 4: Spot and exclude a bad point {#data-and-exclusions}

<!-- Verified GUI path: human_wf_07_12::wf07_human_unpaired_student_and_welch_t_test_with_predicates (Cmd+E on one cell), human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason (4PL fit updates after a data edit) -->

An *R*² of 0.954 is low for a clean assay. Something in the data is off.

Look at the row where X is −7. Two replicates read about 51, but one reads 98.5. That is most likely a pipetting error.

1. In the Navigator, open your data table again.
2. Click the cell that holds 98.5.
3. Press `Cmd/Ctrl+E`.

![Agonist assay table with the 98.5 replicate struck through](../images/tutorial-step4-exclude-outlier.png)

The value now shows struck through. It stays in your table, but analyses ignore it. You can include it again at any time with the same key.

Now open the results sheet again. You did not need to rerun anything: the fit updated by itself.

- **LogEC50** is now about −7.00.
- **R squared** (*R*²) is now about 0.9998.
- On the **Derived Values & Confidence Intervals** tab, **EC50** is about 9.9 × 10⁻⁸ M, roughly 100 nM.

In a real study, record why you excluded a value. See [Cell exclusions](concepts.md#cell-exclusions).

---

## Step 5: Check the curve on the graph {#show-the-curve}

<!-- Verified GUI path: human_wf_01_06::fit_auto_attaches_overlay_to_linked_xy_graph_atomic_undo_and_main_data_tab -->

1. In the Navigator, under **Graphs**, click the graph CurveBook made in step 1.

![The fitted 4PL curve and 95% confidence band pass smoothly through all included points while the excluded 98.5 replicate appears as an open grey circle at −7](../images/tutorial-step5-fitted-graph.png)

You should see the fitted curve and its confidence band already drawn through your points.

---

## Step 6: Export the figure {#saving-and-exporting}

<!-- Verified GUI path: human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save (File > Export > Figure, PDF) -->

1. With the graph showing, choose **File › Export › Figure…**.
2. Under **Format**, choose **PDF (Vector)**. Vector files stay sharp at any size, which journals prefer.
3. Click **Export** and choose where to save the file.

![Export Figure dialog with PDF (Vector) selected](../images/tutorial-step6-export-pdf.png)

Open the PDF to check it. You now have a figure of your fitted dose-response curve.

---

## Step 7: Save your project {#save-project}

<!-- Verified GUI path: human_wf_import_export::desktop_tutorial_dose_response_exclude_export_and_file_save (File > Save) -->

1. Choose **File › Save** (`Cmd/Ctrl+S`).
2. Pick a folder, name the file `agonist-assay.curvebook`, and click **Save**.

CurveBook saves your table, excluded value, fitted results, and graph in one `.curvebook` file. Next time you choose **File › Save**, CurveBook updates that file directly without asking for a name again.

---

## What you learned {#what-you-learned}

- An XY table with replicates holds a dose-response experiment.
- **Analyze** turns a table into linked results. When the data change, the results update by themselves.
- Excluding a value keeps it in the table but leaves it out of every analysis.
- CurveBook draws the fitted curve and its confidence band on the table's linked graph automatically.
- **File › Save** keeps your data, results, and graphs together in one `.curvebook` project file.

---

## Where next {#where-next}

- **More on project files and templates:** [Files and sharing](files.md) explains templates, `.pzfx` and `.prism` files, and backup options.
- **Go deeper on dose-response:** [Fit a dose-response curve and find the EC50](workflows/dose-response-curve-ec50.md) adds outlier detection, interpolation, and model comparison.
- **Build a multi-panel figure:** [Make a publication figure](workflows/make-a-publication-figure.md).
- **Find any menu or shortcut:** [Using the desktop application](using-the-app.md) and the [Keyboard shortcuts registry](registry/shortcuts.html).
- **Choose other analyses:** [Analyses](analyses.md) and [Curve fitting](fitting.md).
