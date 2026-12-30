# Using the desktop application

<!-- Audience: Tier 2 Technical Reference (reference) — complete desktop workspace, navigator, menu, dialog, accessibility, and capability-to-GUI map; keep desktop-gui.md concise for first-time scientists. -->
<!-- Verified human-path tests (gui-workflows §6.2): human_wf_01_06, human_wf_07_12, human_wf_13_18, human_wf_19_24, human_wf_25_31, human_wf_32_37, human_wf_38_43, human_wf_44_50, human_wf_51_58, human_wf_59_65, and human_wf_import_export. -->

This reference covers the CurveBook desktop workspace, sheet lifecycle, menus, keyboard navigation, accessibility features, and where to reach each scientific capability. If you are new to CurveBook, start with [Your first curve fit](desktop-gui.md). For installation and download verification, see [Install CurveBook](get-started.md).

---

## Workspace layout {#workspace-layout}

<!-- Verified human-path tests: human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason, human_wf_01_06::wf03_human_column_brushing_format_and_undo_redo, human_wf_25_31::wf30_human_calculated_variables_formula_bar_and_guards, human_wf_51_58::wf57_human_layout_embedded_image_crop_rotate_and_non_exported_grid -->

CurveBook opens each project in one window with collapsible panes whose visibility and widths persist across launches:

| Region | Default state | How to toggle or reach | Purpose |
|---|---|---|---|
| **Menu bar** | Always visible | Top of screen (macOS) or top of window (Windows and Linux) | Top-level application menus. |
| **Toolbar** | Always visible | Below the menu bar | Context-sensitive actions for the active sheet; overflow folds into `⋯`. |
| **Project Navigator** | Open on left | **View › Project Navigator** (`Cmd/Ctrl+B`) | Five sheet folders (**Data**, **Info**, **Results**, **Graphs**, **Layouts**). |
| **Main viewport** | Always visible | Center of window (`F6` to focus) | Active data table, results tabs, graph canvas, layout canvas, or **Sheet Gallery**. |
| **Formula Bar** | Shown on Multiple Variables tables | Click a variable header or choose **Insert › Calculated Variable** | Inline editor for live `=` Calculated Variables formulas. |
| **Right Format Inspector** | Open on demand | **View › Inspector** (`Cmd/Ctrl+Shift+I`) or **Format** | Live formatting for graphs, **Interpret Result** (**Assumptions** and **Methods** tabs), and **Page Layout Composer**. |
| **Linked sheets** | Open below Navigator (when window height ≥ 420 pt) | **Linked Sheets › Show Linked Sheets** (`Cmd/Ctrl+Shift+L`) | Flat **Sources** and **Used by** view of sheets linked to the pinned scope sheet. |
| **Status & Quick Statistics bar** | Always visible | Bottom edge of window | Live summary statistics for selected numeric cells and **Import Warnings** link. |

To return pane visibility and widths to their defaults (Navigator open, Linked sheets open, Inspector collapsed to rail), choose **Window › Reset Workspace**, or pick a layout from **Window › Workspace Presets**.

### Selection quick statistics {#quick-statistics}

When you select a cell or rectangular range in any data table, the bottom status bar computes live summary statistics over the active finite numeric values without modifying the table: selected cell count, active count (*n*), excluded count, sum, mean, median, minimum, and maximum, plus sample SD (*n* − 1 denominator) and SEM ($\text{SD}/\sqrt{n}$) when $n \ge 2$. Excluded, blank, text, and non-finite cells are left out of *n* and all moments.

### Linked sheets pane {#linked-sheets}

The **Linked sheets** pane sits below the **Project Navigator** (**Linked Sheets › Show Linked Sheets**, `Cmd/Ctrl+Shift+L`) and displays flat **Sources** (upstream inputs) and **Used by** (downstream analyses, graphs, and layouts) lists for one scoped sheet:

- **Pinned scope:** Clicking a row in **Linked sheets** opens that sheet in the main viewport while keeping the scope pinned to the anchor sheet so you can step through linked results and graphs without losing your place. Re-scope from the pane header or right-click any row and choose **Show links for this sheet**.
- **Steady split divider:** Drag the divider between **Project Navigator** and **Linked sheets** to resize either pane. The split height stays steady across sheet changes and persists across sessions (in short windows, CurveBook enforces 140 pt / 96 pt minimums temporarily without changing your saved split).
- **Status badges:** Rows display color tags, frozen/stale badges, origin markers, and multi-source (`2→`) indicators alongside sheet titles.
- **Context menu:** Right-clicking a row (or pressing `Shift+F10`) opens **Show links for this sheet**, **Reveal in Navigator** (expands collapsed folders or nested parents and focuses the **Project Navigator** without changing the open sheet or Linked sheets scope), and **Compare in Split View** (opens a side-by-side comparison against the active sheet; disabled with an explanation if you target the active sheet itself), followed by standard sheet actions.
- **Keyboard navigation:** Focus **Linked sheets** with `F6`, move with `Up`/`Down`, activate with `Enter` or `Space`, rename inline with `F2` (returning focus to **Linked sheets** on commit or cancel), and open the context menu with `Shift+F10`.

### Interpret Result pane {#interpret-result}

When viewing a results sheet, open the right-hand **Interpret Result** pane (**View › Inspector**, `Cmd/Ctrl+Shift+I`, or **Analyze › Inspect Diagnostics**) to inspect assumption checks (**Assumptions** tab) and copy or export methods text (**Methods** tab):

- **Tab persistence:** Your active **Interpret Result** tab (**Assumptions** or **Methods**) stays selected across recalculations and result updates rather than resetting.
- **Quieter result headers:** Non-rejecting ANOVA assumption checks remain cleanly inside **Interpret Result** instead of crowding the top of the results sheet, while warnings stay prominent.

### Split Data + Graph Workspace {#split-workspace}

Choose **Window › Split Comparison** (`Cmd/Ctrl+\`) to view a data table or result sheet side by side with a linked graph. Edits and cell exclusions (`Cmd/Ctrl+E`) recompute curves, error bars, and bands live. Clicking a plotted point highlights its source cell in the grid, and selecting a cell highlights the matching point on the graph.

![CurveBook light theme split workspace showing Project Navigator, XY data table, live 4PL nonlinear dose-response curve fit with confidence bands, inline graph-type gallery, and collapsed Inspector rail](../images/workspace-split-fit.png)

---

## Navigator, sheets, and project lifecycle {#navigator-and-sheets}

<!-- Verified human-path tests: human_wf_01_06::wf04_human_import_reshape_and_convert_archetype, human_wf_01_06::wf06_human_prune_descriptive_survival_imputation_reactive, human_wf_51_58::wf55_human_grouped_transpose_batch_graphs_and_gallery_apply_style, human_wf_import_export::s10_6_human_file_merge_project_oracle_badges_and_live_edit, human_wf_import_export::desktop_workflow_view_gallery_open_thumbnail_and_bulk_style -->

Every project organizes sheets into five folders in the **Project Navigator**: **Data**, **Info**, **Results**, **Graphs**, and **Layouts**. See [Concepts and recalculation](concepts.md) for how each sheet kind works and how reactive recalculation links them.

### Managing sheets and linked sheets {#sheet-lifecycle}

- **Create sheets:** Use **Insert › New Data Table…**, **Insert › New Graph…** (including one graph per dataset with a shared Y-axis title), or **Insert › New Page Layout**. Toggle row labels on a data table with **View › Row Titles**.
- **Duplicate, clone, or repeat pipelines:** Choose **Insert › Duplicate Sheet** for a single sheet, **Insert › Duplicate with Linked Sheets** to copy a sheet with its linked dependents, **Insert › Clone Analysis Pipeline…** to clone a pipeline into a new table for upcoming data, or **Analyze › Apply Pipeline From…** to apply an existing table's live analyses and styled graphs onto one or more populated tables.
- **Extract results as data:** Choose **Insert › Extract Result Tab** to turn the active result tab into a standalone data table for further analysis.
- **Freeze, unfreeze, or delete:** Use **Edit › Freeze Sheet** (which switches to **Unfreeze Sheet** when frozen) and **Edit › Delete Sheet** (undoable with `Cmd/Ctrl+Z`).
- **Floating notes:** Add callout notes to a sheet with **Insert › Insert Object › Floating Note**.
- **Sheet Gallery and batch actions:** Open **View › Gallery** to inspect thumbnails across folders. Click a thumbnail to open it, or `Shift`-click / `Cmd/Ctrl`-click several sheets to run **Apply Style From…** across graphs or **Apply Pipeline…** across data tables.
- **Merge projects:** Choose **File › Merge Project…** to combine another `.curvebook` project into the active file. CurveBook renumbers conflicting sheet IDs automatically and marks merged sheets with origin badges in the Navigator.
- **Templates and checkpoints:** Save reusable workflows as `.cbtemplate` files with **File › Save Template…** and instantiate them with **File › New Project from Template…** (or from **Welcome › Reuse an Analysis**). Record named snapshots with **File › Checkpoints › Create Checkpoint…** and inspect them under **File › Checkpoints › List Checkpoints…**.

---

## Menus, dialogs, and Command Palette {#menus-and-dialogs}

<!-- Verified human-path tests: human_wf_01_06::wf01_human_xy_dose_response_format_exclude_with_reason, human_wf_13_18::wf15_human_full_four_stage_power_wizard_and_hover, human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes, human_wf_import_export::r10_30_human_pzfx_and_archive_import_warnings_and_live_edit, human_wf_import_export::r10_30_human_anova_exports_and_all_tables_csv -->

### Top-level menus {#top-level-menus}

| Menu | Role |
|---|---|
| **File** | Projects, templates, checkpoints, printing, and all import/export dialogs. |
| **Edit** | Undo/redo, clipboard and **Paste Special**, find (`Cmd/Ctrl+F`), row sorting, cell exclusions, and sheet freeze/delete. |
| **View** | Command Palette (`Cmd/Ctrl+K`), panes, **Gallery**, rulers, grid, row titles, zoom, theme, **Color Vision Preview**, and language. |
| **Insert** | New sheets, sheet/linked-sheet duplication, pipeline cloning, calculated variables, simulations, graph/layout objects, and pairwise comparisons. |
| **Analyze** | Analyses (`Cmd/Ctrl+Shift+A`), parameter edits (`Cmd/Ctrl+Shift+R`), data retargeting, recalculation, power planning, diagnostics, and methods reports. |
| **Change** | Table conversion, randomization, row sampling, graph type (`Cmd/Ctrl+Shift+C`), formatting, point styling, style copying, and canvas presets. |
| **Arrange** | **Page Layout Composer**, **Equalize Scaling**, **Align Plot Origins**, and distributing layout panels evenly. |
| **Linked Sheets** | **Show Linked Sheets** (`Cmd/Ctrl+Shift+L`), select linked sheets in Navigator, and jump to source or downstream sheets. |
| **Window** | **Split Comparison** (`Cmd/Ctrl+\`), **Workspace Presets**, **Reset Workspace**, and **Cycle Pane** (`F6`). |
| **Help** | **Cite CurveBook** and **Send Feedback**. |

On macOS, **About CurveBook**, **Settings** (`Cmd+,`), and **Quit** (`Cmd+Q`) appear in the system **CurveBook** application menu. On Windows and Linux (or when in-window menus are enabled), they appear under **Help › About CurveBook**, **Edit › Settings…**, and **File › Quit**.

### Command Palette and keyboard shortcuts {#command-palette-and-shortcuts}

Press `Cmd/Ctrl+K` at any time to open the **Command Palette**. Type part of a menu label or shortcut to filter and run available desktop actions without leaving the keyboard. Commands that require structured arguments (such as individual cell edits or sheet renames) are available through the [CLI and MCP command registry](registry/commands.html).

For the complete list of default keyboard shortcuts and desktop commands, see the [Keyboard shortcuts and UI commands registry](registry/shortcuts.html). To customize bindings or inspect conflicts, see [Keyboard shortcut customization](settings.md#keyboard-shortcuts).

---

## Accessibility and visual checks {#accessibility}

<!-- Verified human-path tests: human_wf_25_31::wf28_human_canvas_preset_cvd_print_export_and_themes, human_wf_01_06::wf03_human_column_brushing_format_and_undo_redo -->

CurveBook supports keyboard-first operation, screen-reader navigation, high-contrast themes, and color-vision checks:

- **Screen-reader support:** Every workspace pane, dialog, and control exposes a native platform accessibility tree with semantic roles (buttons, tabs, radio buttons, checkboxes, tree items, spin buttons, disclosure triangles, menu items, and tooltips), expanded and selected states, and full accessible labels—even when long localized text is ellipsized visually. Screen readers and assistive tools can focus and activate controls directly.
- **Full keyboard navigation:**
  - Move from the Welcome screen to data entry and analysis using only the keyboard: Welcome auto-focuses the active table archetype on launch (`Cmd/Ctrl+N` or `F6` returns focus to it), pressing `Enter` creates the table and focuses the first editable cell for immediate TSV/CSV pasting, **Analyze Data** (`Cmd/Ctrl+Shift+A`) auto-focuses search on every open (auto-selecting the first matching compatible analysis and supporting `Up`/`Down` arrows), and non-destructive dialogs confirm on `Enter` even when radio buttons, checkboxes, or tabs hold focus.
  - Press `F6` (or `Shift+F6` in reverse) to cycle focus between the **Project Navigator**, **Linked sheets**, main viewport, and **Format Inspector**.
  - Use `Cmd/Ctrl+K` to run any menu or toolbar action by name (entries announce sheet kinds and subtitles), and `Cmd/Ctrl+F` to search inside the active sheet (`Enter` / `Shift+Enter` jumps between matches).
  - Navigate data grids with arrow keys, `Tab` / `Shift+Tab`, `Enter` to commit edits, and `Escape` to cancel.
  - Hold `Shift` while resizing an embedded image to unlock its aspect ratio, or while rotating it to snap to 15° increments.
- **Light, Dark, and High Contrast themes:** Switch themes from **View › Theme** or **Settings** (`Cmd/Ctrl+,`). The **High Contrast** theme applies WCAG AAA contrast across toolbars, tables, dialogs, and focus rings.
- **Color-vision deficiency and grayscale preview:** Before exporting a figure, open **View › Color Vision Preview** and test your graph under **Deuteranopia**, **Protanopia**, **Tritanopia**, or **Grayscale**. This filter previews on screen only and never alters exported figure colors. See [Color palettes and CVD checks](graphs.md#palettes-and-cvd) for CVD-safe palettes.

![CurveBook High Contrast AAA theme specimen showing accessible buttons, fields, tabs, toggles, tabular preview, and dialog card](../images/specimen-high-contrast.png)

---

## Reaching every scientific capability in the desktop GUI {#capability-map}

<!-- Verified human-path tests: human_wf_01_06::wf02_human_normalize_to_result_sheet_chaining_and_log_x, human_wf_07_12::wf10_human_one_way_anova_welch_dunnett_tukey_and_brackets, human_wf_13_18::wf17_human_dose_response_4pl_5pl_interp_and_heatmap_r7, human_wf_19_24::wf21_human_kaplan_meier_survival_logistic_and_r4, human_wf_25_31::wf27_human_multi_panel_layout_drag_snap_and_style, human_wf_38_43::wf38_human_kmeans_clustering_silhouette_elbow_and_scatter, human_wf_38_43::wf40_human_multiple_linear_regression_type_iii_and_vif, human_wf_44_50::wf49_human_live_tex_model_equation_annotations, human_wf_44_50::wf50_human_compact_letter_display_piepho_svg_pdf_rgba, human_wf_51_58::wf51_human_nonlinear_rout_replicate_interp_compare_and_relative_ic50, human_wf_59_65::wf59_human_layout_equalize_scaling_transparent_overlay_and_inset, human_wf_import_export::desktop_workflow_xlsx_import_live_4pl_fit_and_export_figure -->

Use this map to jump from a scientific task to its menu path and reference page:

| Capability area | Where to reach it | Reference guide |
|---|---|---|
| **Data tables & subcolumns** | **Insert › New Data Table…** or **Change › Convert Table Type…** | [Data tables, formulas and transforms](tables.md#table-archetypes) |
| **Calculated Variables (`=` formulas)** | **Insert › Calculated Variable** (on Multiple Variables tables) | [Calculated Variables](tables.md#calculated-variables) |
| **Data transforms & normalization** | **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`) → transform categories | [Data transforms & simulations](analyses/transforms.md) |
| **Sorting, randomizing & sampling** | **Edit › Sort Rows**, **Change › Randomize Groups…**, **Change › Sample Rows…**, **Insert › Simulate Distributions…** | [Table transforms](tables.md#transforms-and-reshaping) |
| **Statistical hypothesis tests** | **Analyze › Analyze…** (`Cmd/Ctrl+Shift+A`); edit with **Analyze › Change Analysis Parameters…** (`Cmd/Ctrl+Shift+R`) | [Statistical analyses reference](analyses.md) |
| **Diagnostics & methods text** | **Analyze › Inspect Diagnostics**, **Analyze › Copy Methods Report**, **File › Export › Methods Report…** | [Interpreting results](interpreting-results.md) |
| **Pre-flight project audit** | Headless via `curvebook-cli audit <file>`, engine command `project.audit`, or MCP `audit_project` (read-only check before sharing or submitting) | [CLI pre-flight audit](automation/cli.md#preflight-audit) |
| **Power & sample size planning** | **Analyze › Power and Sample Size…** | [Power test families](registry/tables.html#power-families) |
| **Nonlinear & linear curve fitting** | **Analyze › Analyze…** → **Nonlinear Regression (Curve Fit)** or **Linear Regression**; place equations via **Insert › Insert Object › Insert Fitted Model Equation…** | [Curve fitting reference](fitting.md) |
| **Graphs, styling & overlays** | **Insert › New Graph…**, **Change › Change Graph Type…** (`Cmd/Ctrl+Shift+C`), **Change › Format Graph** (`Cmd/Ctrl+Shift+I`), **Insert › Pairwise Comparisons…** | [Graphs and page layouts](graphs.md) |
| **Multi-panel page layouts** | **Insert › New Page Layout**, **Arrange › Page Layout Composer**, **Change › Canvas Preset**, **File › Export › Check Before Export** | [Page layouts](graphs.md#page-layouts) |
| **Importing files & plate maps** | **File › Import › Import Data…** (`Cmd/Ctrl+Shift+D`), **File › Import › Import .pzfx files…**, **File › Import › Import .prism files…**, **File › Import › Plate Map Editor…** | [Files, import and export](files.md) |
| **Exporting figures, data & results** | **File › Export › Figure…**, **Edit › Copy** (`Cmd/Ctrl+C`), **File › Print…** (`Cmd/Ctrl+P`), and CSV/JSON/project export items under **File › Export** | [Files, import and export](files.md) |
| **Audit & exclusions** | **Edit › Exclusions › Exclude with Reason…** (`Cmd/Ctrl+Shift+E`), **Edit › Exclusions › Exclusion Audit Report** | [Cell exclusions](concepts.md#cell-exclusions) |
