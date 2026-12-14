# Using the desktop application

<!-- Audience: Tier 2 Technical Reference (reference) — complete desktop workspace, navigator, menu, dialog, accessibility, and capability-to-GUI map; keep desktop-gui.md concise for first-time scientists. -->
<!-- Verified human-path tests (gui-workflows §6.2): human_wf_01_06, human_wf_07_12, human_wf_13_18, human_wf_19_24, human_wf_25_31, human_wf_32_37, human_wf_38_43, human_wf_44_50, human_wf_51_58, human_wf_59_65, and human_wf_import_export. -->

This guide explains every part of the CurveBook desktop workspace, how to manage sheets and projects, how menus, dialogs, and accessibility features work, and where to reach each scientific capability in the interface. If you are new to CurveBook, start with the [Your first curve fit](desktop-gui.md). For installation and download verification, see [Install CurveBook](get-started.md).

---

## Workspace layout {#workspace-layout}

<!-- Verified human-path tests: human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason, human_wf_01_06::wf03_human_column_brushing_format_and_undo_redo, human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards, human_wf_51_58::wf57_human_layout_embedded_image_crop_rotate_and_non_exported_grid -->

CurveBook organizes each open project into one window with collapsible panes whose visibility and widths are saved across launches:

| Region | Default state | How to toggle or reach | What it shows |
|---|---|---|---|
| **Menu bar** | Always visible | Top of screen (macOS) or top of window (Windows, Linux, or `--in-window-menus`) | Top-level menus: **File**, **Edit**, **View**, **Insert**, **Analyze**, **Change**, **Arrange**, **Family**, **Window**, and **Help**. |
| **Toolbar** | Always visible | Below the menu bar | Context-sensitive actions for the active sheet; narrower windows fold lower-priority items into the overflow `⋯` menu while keeping the primary action visible. |
| **Project Navigator** | Open on left | **View › Project Navigator** (`Cmd/Ctrl+B`) | Five sheet folders (**Data**, **Info**, **Results**, **Graphs**, **Layouts**), sheet icons, and origin badges for merged projects. |
| **Main viewport** | Always visible | Center of window (`F6` to focus) | Active data table grid, tabbed result viewer, interactive graph canvas, multi-panel page layout canvas, or **Sheet Gallery**. |
| **Formula Bar** | Shown on Multiple Variables tables | Click a variable header or choose **Insert › Calculated Variable** | Inline editor for live `=` Calculated Variables formulas. |
| **Right Format Inspector** | Open on demand | **View › Inspector** (`Cmd/Ctrl+Shift+I`) or **Format** toolbar button | Live controls for graph series, axes, legends, annotations, and canvas settings; result interpretation; or **Page Layout Composer**. |
| **Family Strip** | Collapsed by default | **Family › Show Family Pane** (`Cmd/Ctrl+Shift+L`) | Upstream and downstream linked sheets connected to the active sheet. |
| **Status & Quick Statistics bar** | Always visible | Bottom edge of window | Live count, exclusions, mean, SD, SEM, median, and sum for selected numeric cells, plus an **Import Warnings** link when an import reports non-fatal notes. |

To return pane visibility and widths to their defaults (Navigator open, Family collapsed), choose **Window › Reset Workspace** (or pick a layout from **Window › Workspace Presets**).

### Selection quick statistics {#quick-statistics}

When you select a single cell or a rectangular range in any data table, the bottom status bar computes live summary statistics over the active finite numeric values without modifying the source table: `selected_cells`, `n`, `excluded`, `sum`, `mean`, `median`, `min`, `max`, plus sample `sd` ($n - 1$ denominator) and `sem` ($\text{SD}/\sqrt{n}$), which are omitted when $n < 2$. Excluded, blank, text, and non-finite cells are left out of `n` and all moments.

### Split Data + Graph Workspace {#split-workspace}

Choose **Window › Split Comparison** (`Cmd/Ctrl+\`) to view a data table or result sheet side by side with a linked graph. Edits and cell exclusions (`Cmd/Ctrl+E`) recompute curves, error bars, and bands live. Clicking a plotted point highlights its source cell in the grid, and selecting a cell highlights the matching point on the graph.

![CurveBook light theme split workspace showing Project Navigator, XY data table, live 4PL nonlinear dose-response curve fit with confidence bands, inline graph-type gallery, and collapsed Inspector rail](../images/workspace-split-fit.png)

---

## Navigator, sheets, and project lifecycle {#navigator-and-sheets}

<!-- Verified human-path tests: human_wf_01_06::wf04_human_import_reshape_and_convert_archetype, human_wf_01_06::wf06_human_prune_descriptive_survival_imputation_reactive, human_wf_51_58::wf55_human_grouped_transpose_batch_graphs_and_gallery_apply_style, human_wf_import_export::s10_6_human_file_merge_project_oracle_badges_and_live_edit, human_wf_import_export::desktop_workflow_view_gallery_open_thumbnail_and_bulk_style -->

Every project holds five sheet kinds in the **Project Navigator** (see [Concepts and recalculation](concepts.md) for how reactive recalculation connects them):

- **Data:** Typed scientific tables (XY, Column, Grouped, Contingency, Survival, Parts of Whole, Multiple Variables, and Nested). Toggle row labels with **View › Row Titles**.
- **Info:** Structured experimental constants and freeform notes. Info constants can be hooked into analyses, fits, and annotations.
- **Results:** Read-only tabbed outputs from statistical tests, curve fits, and data transforms, with direct **View source data** and **View graph** links.
- **Graphs:** Publication figures linked to data or result sheets, updating automatically when upstream data or exclusions change.
- **Layouts:** Multi-panel pages combining graphs, embedded result tables, images, and text annotations on physical millimeter or inch coordinates.

### Managing sheets and linked families {#sheet-lifecycle}

- **Create sheets:** Use **Insert › New Data Table…**, **Insert › New Graph…** (including one graph per dataset with a shared Y-axis title), or **Insert › New Page Layout**.
- **Duplicate, clone, or repeat pipelines:** Choose **Insert › Duplicate Sheet** for a single sheet, **Insert › Duplicate Family** to copy a sheet with its linked dependents, **Insert › Clone Analysis Pipeline…** to clone a pipeline into a new table for upcoming data, or **Analyze › Apply Pipeline From…** (the wizard-hat button under **Analysis** in the toolbar) to apply an existing table's live analyses and styled graphs onto one or more already-populated tables.
- **Extract results as data:** Choose **Insert › Extract Result Tab** to turn the active result tab into a standalone data table for further analysis.
- **Freeze, unfreeze, or delete:** Use **Edit › Freeze Sheet** (which switches to Unfreeze Sheet when the active table is frozen) and **Edit › Delete Sheet** (all undoable with `Cmd/Ctrl+Z`).
- **Floating notes:** Add callout notes to a sheet with **Insert › Insert Object › Floating Note**.
- **Sheet Gallery and batch actions:** Open **View › Gallery** to inspect thumbnails across folders. Click any thumbnail to open it, `Shift`-click / `Cmd/Ctrl`-click several graphs and choose **Apply Style From…** to style them together, or select populated data tables and choose **Apply Pipeline…** to repeat an existing table's analyses and graphs across them.
- **Merge projects:** Choose **File › Merge Project…** to combine another `.curvebook` project into the active file. CurveBook renumbers conflicting sheet IDs automatically and marks merged sheets with origin badges in the Navigator.
- **Templates and checkpoints:** Save reusable workflows as `.cbtemplate` files with **File › Save Template…** and instantiate them with **File › New Project from Template…** (or from **Welcome › Reuse an Analysis**). Record named project snapshots with **File › Checkpoints › Create Checkpoint** and inspect them under **File › Checkpoints › List Checkpoints**.

---

## Menus, dialogs, and Command Palette {#menus-and-dialogs}

<!-- Verified human-path tests: human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason, human_wf_13_18::wf15_human_full_four_stage_power_wizard_and_hover, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes, human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

### Top-level menus {#top-level-menus}

| Menu | Key actions |
|---|---|
| **File** | New Project, Open, Open Unpacked Folder (`.curvebook.d/`), Merge Project, Save, Save As, **Import** (Import Data, Import `.pzfx files`, Import `.prism files`, Plate Map Editor, Import Warnings), **Export** (Figure, Data Table (CSV), All Data Tables (CSV), Results (CSV), Results (JSON), `.pzfx file`, `.prism file`, Methods Report, Check Before Export), **Checkpoints**, Save Template, New Project from Template, Print, Close Window. |
| **Edit** | Undo, Redo, Cut, Copy (`Cmd/Ctrl+C`, including slide-ready vector + 300 DPI bitmap figures), Paste, **Paste Special** (Paste Transpose, Paste Link, Paste Result Table, Paste Image), Find in Sheet (`Cmd/Ctrl+F`), **Sort Rows** (Sort Rows Ascending, Sort Rows Descending, Sort by Row Titles), **Exclusions** (Exclude Cells (`Cmd/Ctrl+E`), Exclude with Reason (`Cmd/Ctrl+Shift+E`), Exclusion Audit Report), Freeze Sheet / Unfreeze Sheet, Delete Sheet. |
| **View** | Command Palette (`Cmd/Ctrl+K`), Project Navigator (`Cmd/Ctrl+B`), Inspector (`Cmd/Ctrl+Shift+I`), Gallery, Canvas Rulers, Canvas Grid, Row Titles, **Zoom** (Zoom In, Zoom Out, Zoom to Fit Sheet), Theme, Color Vision Preview, Set UI Locale. |
| **Insert** | New Data Table, New Analysis, New Graph, New Page Layout, Duplicate Sheet, Duplicate Family, Clone Analysis Pipeline, Extract Result Tab, Calculated Variable, Simulate Distributions, **Insert Object** (Add Graph Annotation, Insert Fitted Model Equation, Insert Image on Graph, Insert Image on Layout, Floating Note), Pairwise Comparisons. |
| **Analyze** | Analyze (`Cmd/Ctrl+Shift+A`), Change Analysis Parameters (`Cmd/Ctrl+Alt+P`), Change Data Analyzed, Apply Pipeline From, Recalculate All, Power and Sample Size, Inspect Diagnostics, Copy Methods Report, Append Cluster Column. |
| **Change** | Convert Table Type, Randomize Groups, Sample Rows, Change Graph Type (`Cmd/Ctrl+Alt+G`), Format Graph (`Cmd/Ctrl+Shift+I`), Format Axes, Bubble Plot Channels, Format Selected Points, Apply Style From, Canvas Preset, Format Embedded Table, Format Image. |
| **Arrange** | Page Layout Composer, Equalize Scaling, Align Plot Origins. |
| **Family** | Show Family Pane (`Cmd/Ctrl+Shift+L`), Select Family in Navigator, Go to Source Data, Go to Downstream. |
| **Window** | Split Comparison (Split Workspace (`Cmd/Ctrl+\`), Data + Graph, Data + Results, 2-Up), Workspace Presets (Default, Data Prep, Modeling, Publication, Compact), Reset Workspace, Cycle Pane (`F6`). |
| **Help** | Cite CurveBook, Send Feedback (opens the GitHub issue chooser in your browser). |

On macOS, **About CurveBook**, **Settings** (`Cmd+,`), and **Quit** (`Cmd+Q`) appear in the system **CurveBook** application menu. On Windows and Linux (or with `--in-window-menus`), they appear under **Help › About CurveBook**, **Edit › Settings…**, and **File › Quit**.

### Command Palette and keyboard shortcuts {#command-palette-and-shortcuts}

Press `Cmd/Ctrl+K` at any time to open the **Command Palette**. Type part of a menu label, shortcut, or command ID to filter and run available desktop and workspace commands without leaving the keyboard. Commands that require explicit structured arguments (such as individual cell edits or sheet renames) are available through the [CLI and MCP command registry](registry/commands.html).

For the complete, auto-generated list of default keyboard shortcuts and desktop UI commands, see the [Keyboard shortcuts and UI commands registry](registry/shortcuts.html). To customize bindings or inspect conflict scopes, see [Keyboard shortcut customization](settings.md#keyboard-shortcuts).

---

## Accessibility and visual checks {#accessibility}

<!-- Verified human-path tests: human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes, human_wf_01_06::wf03_human_column_brushing_format_and_undo_redo -->

CurveBook is designed for keyboard-first operation, screen-reader inspection, high-contrast legibility, and color-vision accessibility:

- **Screen-reader support (AccessKit):** Every workspace pane, dialog, and control exposes a native AccessKit accessibility tree with semantic roles (buttons, tabs, radio buttons, checkboxes, tree items, spin buttons, disclosure triangles, menu items, and tooltips), expanded and selected states, and full accessible labels—even when long localized text is ellipsized visually. Screen readers and assistive tools can focus and activate controls directly through AccessKit actions.
- **Full keyboard navigation:**
  - Press `F6` (or `Shift+F6` in reverse) to cycle keyboard focus between the **Project Navigator**, main sheet or canvas, **Family Strip**, and **Format Inspector**.
  - Use `Cmd/Ctrl+K` to run any menu or toolbar action by name, and `Cmd/Ctrl+F` to search cells or results inside the active sheet (`Enter` / `Shift+Enter` jumps between matches).
  - Navigate data grids with arrow keys, `Tab` / `Shift+Tab`, `Enter` to commit edits, and `Escape` to cancel.
  - Hold `Shift` while resizing an embedded image to unlock its aspect ratio, or while rotating it to snap to 15° increments.
- **Light, Dark, and High Contrast themes:** Switch themes from **View › Theme** or **Settings** (`Cmd/Ctrl+,`). The **High Contrast** theme applies WCAG AAA contrast across toolbars, tables, dialogs, and focus rings.
- **Color-vision deficiency and grayscale preview:** Before exporting a figure, open **View › Color Vision Preview** and test your graph under **Deuteranopia**, **Protanopia**, **Tritanopia**, or **Grayscale**. This filter previews on screen only and never alters exported figure colors. See [Color palettes and CVD checks](graphs.md#palettes-and-cvd) for CVD-safe Okabe–Ito and perceptually uniform palettes.

![CurveBook High Contrast AAA theme specimen showing accessible buttons, fields, tabs, toggles, tabular preview, and dialog card](../images/specimen-high-contrast.png)

---

## Reaching every scientific capability in the desktop GUI {#capability-map}

<!-- Verified human-path tests: human_wf_01_06::wf02_human_normalize_to_result_sheet_chaining_and_log_x, human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_38_43::wf38_human_kmeans_clustering_silhouette_elbow_and_scatter, human_wf_38_43::wf40_human_multiple_linear_regression_type_iii_and_vif, human_wf_44_50::wf49_human_live_tex_model_equation_annotations, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_59_65::wf59_human_layout_equalize_scaling_transparent_overlay_and_inset, human_wf_import_export::desktop_workflow_xlsx_import_live_4pl_fit_and_export_figure -->

Use the table below to find where each capability documented in the scientific reference lives in the desktop application:

| Capability area | How to reach it in the desktop GUI | Reference guide |
|---|---|---|
| **Data tables & subcolumns** | **Welcome › New Data Table**, **Insert › New Data Table…**, or **Change › Convert Table Type…** to reshape non-destructively between table types. | [Data tables, formulas and transforms](tables.md#table-archetypes) |
| **Calculated Variables (`=` formulas)** | On a Multiple Variables table, click a variable header or choose **Insert › Calculated Variable**; rename, merge, reorder, or pin reference levels with **Manage Variables…**. | [Calculated Variables](tables.md#calculated-variables) |
| **Data transforms & normalization** | **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`) → **Transform Math (Log / Exp / Scale / Lineweaver–Burk)**, **Normalize (0% - 100%)**, **Remove Baseline and Column Math**, **Transpose Rows and Columns**, **Prune Rows**, **Select and Transform**, **Row Statistics (Replicate Summaries)**, or **Fraction of Total**; check **Create a new graph of the results** to plot immediately. | [Data transforms & simulations](analyses/transforms.md) and [Table transforms](tables.md#transforms-and-reshaping) |
| **Sorting, randomizing & sampling** | **Edit › Sort Rows** (Ascending, Descending, by Row Titles), **Change › Randomize Groups…**, **Change › Sample Rows…**, and **Insert › Simulate Distributions…**. | [Data tables, formulas and transforms](tables.md) |
| **Statistical hypothesis tests** | **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`) matched to your table type (descriptive stats, normality, outliers, t-tests, one-/two-/three-way & RM ANOVA, nested tests, Kruskal–Wallis, Friedman, contingency, survival, ROC, GLM, Cox PH, PCA, clustering). Reopen settings with **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Alt+P`). | [Statistical analyses reference](analyses.md) |
| **Assumption diagnostics & methods text** | Inspect the inline diagnostics banner and **Interpret** panel on any Result sheet, jump to diagnostic tabs via **Analyze › Inspect Diagnostics**, or copy/save text with **Analyze › Copy Methods Report** and **File › Export › Methods Report…**. | [Statistical analyses reference](analyses.md) |
| **Power & sample size planning** | **Analyze › Power and Sample Size…** (4-stage wizard with live power curves and sensitivity tables). | [Statistical analyses reference](analyses.md) and [Power test families](registry/tables.html#power-families) |
| **Nonlinear & linear curve fitting** | **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`) → **Nonlinear Regression (Curve Fit)** (all nonlinear models, including dose–response, enzyme kinetics, and exponentials), **Linear Regression**, **Passing–Bablok Regression**, **Simple Logistic Regression**, or **Fit Spline / LOWESS Curve**. Configure weighting, robust/ROUT outlier detection, parameter constraints, shared globals, X range, and unknown interpolation in the fit dialog (**Parameters: Nonlinear Curve Fitting** for nonlinear fits), and reopen it later with **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Alt+P`); place live TeX equations with **Insert › Insert Object › Insert Fitted Model Equation…**. | [Curve fitting reference](fitting.md) and [Equations registry](registry/equations.html) |
| **Graphs, styling & overlays** | **Insert › New Graph…**, the graph-type gallery and **Palette** on the graph toolbar, **Change › Change Graph Type…** (`Cmd/Ctrl+Alt+G`), **Change › Format Graph** (`Cmd/Ctrl+Shift+I`), **Change › Format Selected Points…**, **Insert › Pairwise Comparisons…**, **Change › Bubble Plot Channels**, and **Change › Apply Style From…**. Copy result slices and right-click a graph → **Paste Table** to embed live tables. | [Graphs and page layouts](graphs.md) and [Graphs registry](registry/graphs.html) |
| **Multi-panel page layouts** | **Insert › New Page Layout** or **Arrange › Page Layout Composer**; choose page width presets (**Change › Canvas Preset**), align axes (**Arrange › Align Plot Origins**), match scales (**Arrange › Equalize Scaling…**), add images (**Insert › Insert Object › Insert Image on Layout…**), and audit print readiness (**File › Export › Check Before Export**). | [Page layouts](graphs.md#page-layouts) |
| **Importing files & plate maps** | **File › Open…**, **File › Import › Import Data…** (`Cmd/Ctrl+Alt+I` for `.xlsx`, `.csv`, `.tsv`), **File › Import › Import .pzfx files…**, **File › Import › Import .prism files…**, **File › Import › Plate Map Editor…**, or drag files directly onto the window. Review notes in **File › Import › Import Warnings**. | [Files, import and export](files.md) |
| **Exporting figures, data & results** | **File › Export › Figure…** (SVG, PDF, EMF, PNG, TIFF), **Edit › Copy** (`Cmd/Ctrl+C`) for slide-ready figure bundles, **File › Print…** (`Cmd/Ctrl+P`), **File › Export › Data Table (CSV)…**, **File › Export › All Data Tables (CSV)…**, **File › Export › Results (CSV)…**, **File › Export › Results (JSON)…**, **File › Export › .pzfx file…**, and **File › Export › .prism file…**. | [Files, import and export](files.md) and [Export capabilities](graphs.md#export-capabilities) |
| **Productivity & audit tools** | **Quick Statistics** bar at the bottom of the grid, **Command Palette** (`Cmd/Ctrl+K`), **Insert › Clone Analysis Pipeline…**, **Edit › Exclusions › Exclude with Reason…** (`Cmd/Ctrl+Shift+E`), and **Edit › Exclusions › Exclusion Audit Report**. | [Selection quick statistics](#quick-statistics) and [Cell exclusions](concepts.md#cell-exclusions) |

![CurveBook light theme split workspace showing multi-tab One-Way ANOVA multiple comparisons, Brown-Forsythe assumption warning banner, and linked Column graph with Compact Letter Display and significance brackets](../images/workspace-anova-results.png)

![CurveBook dark theme multi-panel Page Layout workspace with physical millimeter rulers, significance brackets, embedded summary table, and collapsed Inspector rail](../images/workspace-layout-dark.png)
