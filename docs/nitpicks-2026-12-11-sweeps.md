# GUI Sanity-Sweep Raw Logs (2026-12-11)

Generated from `cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps` and the `Next`/`Previous` audit on `chore/nitpicks-2026-12-11`.

## 1. Cutoff / Ellipsized Hover Tooltips (123 occurrences, 55 unique widgets)

```text
[start_screen] `toolbar.save` hover popup text ellipsized: `Save the active project atomically to `.curvebook`, unpacked directory, or bytes.`
[start_screen] `toolbar.open` hover popup text ellipsized: `Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.`
[start_screen] `toolbar.open_example` hover popup text ellipsized: `Open a complete, editable example project on its finished figure.`
[start_screen] `toolbar.pane_navigator` hover popup text ellipsized: `Show or hide the left Project Navigator sheet tree.`
[start_screen] `toolbar.pane_inspector` hover popup text ellipsized: `Show or hide the right-hand Format Inspector drawer.`
[start_screen] `toolbar.pane_family` hover popup text ellipsized: `Show or hide the bottom linked-sheet Family Strip.`
[start_screen] `toolbar.command_palette` hover popup text ellipsized: `Open the fuzzy-searchable Cmd+K Command Palette.`
[start_screen] `toolbar.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
[start_screen] `nav.rail.expand` hover popup text ellipsized: `Expand or collapse the Project Navigator pane`
[data_xy] `toolbar.save` hover popup text ellipsized: `Save the active project atomically to `.curvebook`, unpacked directory, or bytes.`
[data_xy] `toolbar.open` hover popup text ellipsized: `Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.`
[data_xy] `toolbar.open_example` hover popup text ellipsized: `Open a complete, editable example project on its finished figure.`
[data_xy] `toolbar.add_floating_note` hover popup text ellipsized: `Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.`
[data_xy] `toolbar.sheet_delete` hover popup text ellipsized: `Delete a sheet and optionally cascade to its dependent family.`
[data_xy] `toolbar.sheet_freeze` hover popup text ellipsized: `Lock a DataSheet against accidental cell, link, or structural edits.`
[data_xy] `toolbar.sheet_reorder` hover popup text ellipsized: `Open the dialog to reorder sheets within a navigator section.`
[data_xy] `toolbar.undo` hover popup text ellipsized: `Undo the most recent document-mutating command.`
[data_xy] `toolbar.analyze` hover popup text ellipsized: `Open the scientific analysis wizard for the selected data sheet.`
[data_xy] `toolbar.quick_analyze.linear_reg` hover popup text ellipsized: `Run an archetype-matched preset statistical or curve-fitting analysis on the active data table.`
[data_xy] `toolbar.quick_analyze.nonlinear` hover popup text ellipsized: `Run an archetype-matched preset statistical or curve-fitting analysis on the active data table.`
[data_xy] `toolbar.transform_run` hover popup text ellipsized: `Create and execute a mathematical, normalization, baseline, transpose, prune, select, or simulation transformation sheet.`
[data_xy] `toolbar.clone_pipeline` hover popup text ellipsized: `Open the wizard to clone a sheet and its downstream pipeline.`
[data_xy] `toolbar.power_wizard` hover popup text ellipsized: `Open the interactive 4-stage Power and Sample Size Wizard.`
[data_xy] `toolbar.insert_col_or_rows` hover popup text ellipsized: `Open the dialog to insert blank rows or a new column into the active data table.`
[data_xy] `toolbar.table_clear` hover popup text ellipsized: `Clear active values in the selected grid cells of the active data table.`
[data_xy] `toolbar.table_simulate` hover popup text ellipsized: `Open the Simulate Distributions dialog to generate Uniform, Gaussian, LogNormal, Binomial, Poisson, or Exponential data.`
[data_xy] `toolbar.convert_archetype` hover popup text ellipsized: `Open the non-destructive table format conversion preview dialog.`
[data_xy] `toolbar.decimal_format` hover popup text ellipsized: `Open the Decimal Format dialog for display decimals, significant digits, or P-value formatting.`
[data_xy] `toolbar.format_points` hover popup text ellipsized: `Open the Format Selected Points dialog to override symbol shape, color, size, or row labels.`
[data_xy] `toolbar.pane_navigator` hover popup text ellipsized: `Show or hide the left Project Navigator sheet tree.`
[data_xy] `toolbar.pane_inspector` hover popup text ellipsized: `Show or hide the right-hand Format Inspector drawer.`
[data_xy] `toolbar.split` hover popup text ellipsized: `Show or resize a side-by-side split view of two sheets.`
[data_xy] `toolbar.pane_family` hover popup text ellipsized: `Show or hide the bottom linked-sheet Family Strip.`
[data_xy] `toolbar.command_palette` hover popup text ellipsized: `Open the fuzzy-searchable Cmd+K Command Palette.`
[data_xy] `toolbar.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
[data_xy] `nav.new.graphs` hover popup text ellipsized: `Create a new graph sheet bound to an input data sheet with optional kind, title, and initialization state.`
[result_anova] `toolbar.save` hover popup text ellipsized: `Save the active project atomically to `.curvebook`, unpacked directory, or bytes.`
[result_anova] `toolbar.open` hover popup text ellipsized: `Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.`
[result_anova] `toolbar.open_example` hover popup text ellipsized: `Open a complete, editable example project on its finished figure.`
[result_anova] `toolbar.add_floating_note` hover popup text ellipsized: `Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.`
[result_anova] `toolbar.sheet_delete` hover popup text ellipsized: `Delete a sheet and optionally cascade to its dependent family.`
[result_anova] `toolbar.sheet_reorder` hover popup text ellipsized: `Open the dialog to reorder sheets within a navigator section.`
[result_anova] `toolbar.undo` hover popup text ellipsized: `Undo the most recent document-mutating command.`
[result_anova] `toolbar.analyze` hover popup text ellipsized: `Open the scientific analysis wizard for the selected data sheet.`
[result_anova] `toolbar.edit_params` hover popup text ellipsized: `Open the Change Analysis Parameters dialog for the active or specified result sheet.`
[result_anova] `toolbar.change_data` hover popup text ellipsized: `Rebind an existing analysis result sheet to a different compatible data sheet or subset of datasets.`
[result_anova] `toolbar.recalculate` hover popup text ellipsized: `Create and run a new analysis sheet, recalculate an existing result sheet by ID, or recalculate the project when empty.`
[result_anova] `toolbar.clone_pipeline` hover popup text ellipsized: `Open the wizard to clone a sheet and its downstream pipeline.`
[result_anova] `toolbar.power_wizard` hover popup text ellipsized: `Open the interactive 4-stage Power and Sample Size Wizard.`
[result_anova] `toolbar.interpret` hover popup text ellipsized: `Switch to the Diagnostics, Normal Q-Q, Residuals, Covariance, or Log-Minus-Log tab on the same ResultSheet.`
[result_anova] `toolbar.copy_methods_report` hover popup text ellipsized: `Copy reproducible statistical methods text for a result sheet.`
[result_anova] `toolbar.table_from_tab` hover popup text ellipsized: `Create a reactive linked DataSheet from a ResultSheet sub-tab (such as PC scores, residuals, or cleaned data).`
[result_anova] `toolbar.decimal_format` hover popup text ellipsized: `Open the Decimal Format dialog for display decimals, significant digits, or P-value formatting.`
[result_anova] `toolbar.print` hover popup text ellipsized: `Open the publication-scale Print Setup dialog for graphs and layouts.`
[result_anova] `toolbar.pane_navigator` hover popup text ellipsized: `Show or hide the left Project Navigator sheet tree.`
[result_anova] `toolbar.pane_inspector` hover popup text ellipsized: `Show or hide the right-hand Format Inspector drawer.`
[result_anova] `toolbar.split` hover popup text ellipsized: `Show or resize a side-by-side split view of two sheets.`
[result_anova] `toolbar.pane_family` hover popup text ellipsized: `Show or hide the bottom linked-sheet Family Strip.`
[result_anova] `toolbar.command_palette` hover popup text ellipsized: `Open the fuzzy-searchable Cmd+K Command Palette.`
[result_anova] `toolbar.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
[result_anova] `nav.new.graphs` hover popup text ellipsized: `Create a new graph sheet bound to an input data sheet with optional kind, title, and initialization state.`
[result_anova] `nav.new.layouts` hover popup text ellipsized: `Create a new publication layout sheet with a journal width preset, page orientation, and grid template.`
[result_anova] `result.add_brackets_to_graph` hover popup text ellipsized: `Add significant pairwise comparison brackets to the graph; re-running refreshes all significant pairs while keeping current style`
[result_anova] `result.header.col.4` hover popup text ellipsized: `Probability of an effect at least this extreme if the null hypothesis is true`
[result_anova] `result.cell.0.4` hover popup text ellipsized: `P value — Treatment (between columns)`
[result_anova] `result.cell.0.4` hover popup text ellipsized: `Full precision: 1.1413033188e-13 • S = 43.0 bits`
[graph_xy] `toolbar.save` hover popup text ellipsized: `Save the active project atomically to `.curvebook`, unpacked directory, or bytes.`
[graph_xy] `toolbar.open` hover popup text ellipsized: `Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.`
[graph_xy] `toolbar.open_example` hover popup text ellipsized: `Open a complete, editable example project on its finished figure.`
[graph_xy] `toolbar.add_floating_note` hover popup text ellipsized: `Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.`
[graph_xy] `toolbar.sheet_delete` hover popup text ellipsized: `Delete a sheet and optionally cascade to its dependent family.`
[graph_xy] `toolbar.sheet_reorder` hover popup text ellipsized: `Open the dialog to reorder sheets within a navigator section.`
[graph_xy] `toolbar.undo` hover popup text ellipsized: `Undo the most recent document-mutating command.`
[graph_xy] `toolbar.analyze` hover popup text ellipsized: `Open the scientific analysis wizard for the selected data sheet.`
[graph_xy] `toolbar.clone_pipeline` hover popup text ellipsized: `Open the wizard to clone a sheet and its downstream pipeline.`
[graph_xy] `toolbar.graph_type` hover popup text ellipsized: `Open the dialog to switch chart style or summary error bars.`
[graph_xy] `toolbar.format_axes` hover popup text ellipsized: `Open the Format Inspector on the Axes tab for the active graph.`
[graph_xy] `toolbar.format` hover popup text ellipsized: `Open and focus the Graph Format Inspector drawer on the requested tab, axis, or series.`
[graph_xy] `toolbar.format_points` hover popup text ellipsized: `Open the Format Selected Points dialog to override symbol shape, color, size, or row labels.`
[graph_xy] `toolbar.graph_palette` hover popup text ellipsized: `Choose series color from palette or neutral inks`
[graph_xy] `toolbar.pairwise` hover popup text ellipsized: `Open Pairwise Comparisons to auto-add and style significance brackets from an upstream result sheet.`
[graph_xy] `toolbar.write_text_box` hover popup text ellipsized: `Add a text box, line/arrow, shape, live embedded result table, or live fitted model equation annotation to a graph.`
[graph_xy] `toolbar.write_image` hover popup text ellipsized: `Embed a PNG, JPEG, or TIFF raster image annotation onto a graph sheet.`
[graph_xy] `toolbar.write_equation` hover popup text ellipsized: `Open the Insert Model Equation dialog to add or toggle a symbolic or substituted regression equation on a graph.`
[graph_xy] `toolbar.link_constant` hover popup text ellipsized: `Open the constant picker to embed or link an Info or Result constant on the active figure or layout.`
[graph_xy] `toolbar.export_figure` hover popup text ellipsized: `Open Export Figure options for SVG, PDF, PNG, TIFF, or EMF output format, resolution, and DPI.`
[graph_xy] `toolbar.preflight` hover popup text ellipsized: `Audit figure typography, contrast, clipping, and print dimensions.`
[graph_xy] `toolbar.print` hover popup text ellipsized: `Open the publication-scale Print Setup dialog for graphs and layouts.`
[graph_xy] `toolbar.pane_navigator` hover popup text ellipsized: `Show or hide the left Project Navigator sheet tree.`
[graph_xy] `toolbar.pane_inspector` hover popup text ellipsized: `Show or hide the right-hand Format Inspector drawer.`
[graph_xy] `toolbar.split` hover popup text ellipsized: `Show or resize a side-by-side split view of two sheets.`
[graph_xy] `toolbar.pane_family` hover popup text ellipsized: `Show or hide the bottom linked-sheet Family Strip.`
[graph_xy] `toolbar.command_palette` hover popup text ellipsized: `Open the fuzzy-searchable Cmd+K Command Palette.`
[graph_xy] `toolbar.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
[graph_xy] `nav.new.graphs` hover popup text ellipsized: `Create a new graph sheet bound to an input data sheet with optional kind, title, and initialization state.`
[graph_xy] `nav.new.layouts` hover popup text ellipsized: `Create a new publication layout sheet with a journal width preset, page orientation, and grid template.`
[graph_xy] `nav.sheet.ls-fig` hover popup text ellipsized: `Page Layout (2 panels) • Sources (2): Dose Curve, Group Bars`
[layout_fig] `toolbar.save` hover popup text ellipsized: `Save the active project atomically to `.curvebook`, unpacked directory, or bytes.`
[layout_fig] `toolbar.open` hover popup text ellipsized: `Load a `.curvebook` archive or unpacked `.curvebook.d/` directory.`
[layout_fig] `toolbar.open_example` hover popup text ellipsized: `Open a complete, editable example project on its finished figure.`
[layout_fig] `toolbar.add_floating_note` hover popup text ellipsized: `Attach a collapsible Markdown floating note callout to any Data, Info, Analysis, Graph, or Layout sheet.`
[layout_fig] `toolbar.sheet_delete` hover popup text ellipsized: `Delete a sheet and optionally cascade to its dependent family.`
[layout_fig] `toolbar.sheet_reorder` hover popup text ellipsized: `Open the dialog to reorder sheets within a navigator section.`
[layout_fig] `toolbar.undo` hover popup text ellipsized: `Undo the most recent document-mutating command.`
[layout_fig] `toolbar.layout_composer` hover popup text ellipsized: `Open Page Layout Composer for journal width presets, grid slots, origin alignment, and panel badges.`
[layout_fig] `toolbar.layout_equalize` hover popup text ellipsized: `Open the Equalize Scaling dialog to match inner plot scaling across graph panels on a layout.`
[layout_fig] `toolbar.layout_align` hover popup text ellipsized: `Enable or disable plot-area origin alignment across layout panels and optionally normalize live graph bounds.`
[layout_fig] `toolbar.write_text_box` hover popup text ellipsized: `Place a live graph panel, live table panel, or markdown text callout onto a layout sheet.`
[layout_fig] `toolbar.write_image` hover popup text ellipsized: `Embed a PNG, JPEG, or TIFF raster image item onto a publication layout sheet.`
[layout_fig] `toolbar.link_constant` hover popup text ellipsized: `Open the constant picker to embed or link an Info or Result constant on the active figure or layout.`
[layout_fig] `toolbar.export_figure` hover popup text ellipsized: `Open Export Figure options for SVG, PDF, PNG, TIFF, or EMF output format, resolution, and DPI.`
[layout_fig] `toolbar.preflight` hover popup text ellipsized: `Audit figure typography, contrast, clipping, and print dimensions.`
[layout_fig] `toolbar.print` hover popup text ellipsized: `Open the publication-scale Print Setup dialog for graphs and layouts.`
[layout_fig] `toolbar.pane_navigator` hover popup text ellipsized: `Show or hide the left Project Navigator sheet tree.`
[layout_fig] `toolbar.pane_inspector` hover popup text ellipsized: `Show or hide the right-hand Format Inspector drawer.`
[layout_fig] `toolbar.split` hover popup text ellipsized: `Show or resize a side-by-side split view of two sheets.`
[layout_fig] `toolbar.pane_family` hover popup text ellipsized: `Show or hide the bottom linked-sheet Family Strip.`
[layout_fig] `toolbar.command_palette` hover popup text ellipsized: `Open the fuzzy-searchable Cmd+K Command Palette.`
[layout_fig] `toolbar.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
[layout_fig] `nav.new.graphs` hover popup text ellipsized: `Create a new graph sheet bound to an input data sheet with optional kind, title, and initialization state.`
[layout_fig] `nav.new.layouts` hover popup text ellipsized: `Create a new publication layout sheet with a journal width preset, page orientation, and grid template.`
[layout_fig] `nav.sheet.ls-fig` hover popup text ellipsized: `Page Layout (2 panels) • Sources (2): Dose Curve, Group Bars`
[modal_about] `dialog.about.cite` hover popup text ellipsized: `Copy BibTeX, RIS, CSL-JSON, or plain-text citation`
```

## 2. Silent Dead-Click Sweep (2)

```text
[modal_print] `print.queue.default` produced zero state or visual delta on click
[modal_print] `print.cs.Srgb` produced zero state or visual delta on click
```

## 3. Next-Only Controls Without Previous / Back (11)

```text
[modal_find] find.btn.next — crates/ui-egui/src/egui_shell/app_modals/unsaved_find.rs:400 (Find Next with no Find Previous)
[modal_bubble] bubble.x_next — crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs:139
[modal_bubble] bubble.y_next — crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs:158
[modal_bubble] bubble.color_col_next — crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs:269
[modal_bubble] bubble.size_col_next — crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs:330
[modal_bubble] bubble.label_col_next — crates/ui-egui/src/egui_shell/graph_modals/bubble_plot.rs:410
[inspector_mv] inspector.graph.mv.x_next — crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs:600
[inspector_mv] inspector.graph.mv.y_next — crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs:608
[inspector_mv] inspector.graph.mv.level_cycle (label: Next) — crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs:658
[inspector_mv] inspector.graph.mv.color_col_next — crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs:920
[inspector_mv] inspector.graph.mv.size_col_next — crates/ui-egui/src/egui_shell/trailing_studio/graph_inspector/advanced_mv_heatmap.rs:1043
```

## 4. Buttons With Zero Hover Visual Feedback (10)

```text
[start_screen] `toolbar.pane_navigator` (rect [[265.0 58.0] - [301.0 94.0]]) had zero visual delta on hover
[data_xy] `toolbar.pane_navigator` (rect [[932.0 58.0] - [968.0 94.0]]) had zero visual delta on hover
[result_anova] `toolbar.pane_navigator` (rect [[914.0 58.0] - [950.0 94.0]]) had zero visual delta on hover
[result_anova] `status.kind.results` (rect [[212.2 776.0] - [281.8 800.0]]) had zero visual delta on hover
[graph_xy] `toolbar.pane_navigator` (rect [[1100.0 58.0] - [1136.0 94.0]]) had zero visual delta on hover
[graph_xy] `status.kind.graphs` (rect [[285.8 776.0] - [355.0 800.0]]) had zero visual delta on hover
[layout_fig] `toolbar.pane_navigator` (rect [[963.0 58.0] - [999.0 94.0]]) had zero visual delta on hover
[layout_fig] `status.kind.layouts` (rect [[359.0 776.0] - [432.1 800.0]]) had zero visual delta on hover
[modal_print] `print.queue.default` (rect [[360.0 286.0] - [526.2 310.0]]) had zero visual delta on hover
[modal_print] `print.cs.Srgb` (rect [[445.7 440.0] - [498.5 464.0]]) had zero visual delta on hover
```

## 5. Ctrl+Z Undo Sweep (18 flagged)

```text
# 25 / 25 real document-mutating buttons reverted cleanly on Ctrl+Z.
# The 18 flagged items below were:
#   - 1 expected project-replace (toolbar.open_example clears undo stack)
#   - 17 navigation clicks that updated ProjectDocument.family_anchor_sheet_id (not content)
[start_screen] `toolbar.open_example` mutated document, but Ctrl+Z did NOTHING
[data_xy] `status.kind.info` mutated document, but Ctrl+Z did not restore prior state
[data_xy] `status.kind.results` mutated document, but Ctrl+Z did not restore prior state
[data_xy] `status.kind.graphs` mutated document, but Ctrl+Z did not restore prior state
[data_xy] `status.kind.layouts` mutated document, but Ctrl+Z did not restore prior state
[result_anova] `status.kind.data` mutated document, but Ctrl+Z did not restore prior state
[result_anova] `status.kind.info` mutated document, but Ctrl+Z did not restore prior state
[result_anova] `status.kind.graphs` mutated document, but Ctrl+Z did not restore prior state
[result_anova] `status.kind.layouts` mutated document, but Ctrl+Z did not restore prior state
[result_anova] `result.view_source_data` mutated document, but Ctrl+Z did not restore prior state
[graph_xy] `status.kind.data` mutated document, but Ctrl+Z did not restore prior state
[graph_xy] `status.kind.info` mutated document, but Ctrl+Z did not restore prior state
[graph_xy] `status.kind.results` mutated document, but Ctrl+Z did not restore prior state
[graph_xy] `status.kind.layouts` mutated document, but Ctrl+Z did not restore prior state
[layout_fig] `status.kind.data` mutated document, but Ctrl+Z did not restore prior state
[layout_fig] `status.kind.info` mutated document, but Ctrl+Z did not restore prior state
[layout_fig] `status.kind.results` mutated document, but Ctrl+Z did not restore prior state
[layout_fig] `status.kind.graphs` mutated document, but Ctrl+Z did not restore prior state
```

## 6. Leaked Machine Text & Rust Debug Enums in User-Facing UI (11)

```text
# Runtime sweep (gui_sanity_sweeps::no_machine_text_leaked_in_rendered_ui):
[all workspace surfaces] leaked machine token `(log_agonist_vs_response_4pl)` in `Nonlinear regression (log_agonist_vs_response_4pl)`

# Static scan of user-facing {:?} and .code leaks in crates/ui-egui/src/:
crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:116: details.push(format!("{}: {}", w.code, w.message));
crates/ui-egui/src/egui_shell/center_stage/bottom_banner.rs:120: details.push(format!("{}: {}", pf.code, pf.message));
crates/ui-egui/src/dialogs_canvas/workspace_dialogs.rs:59: format!("Diagnostic status for {} ({:?}); inspect the Diagnostics tab on this ResultSheet.", item.assumption, item.status)
crates/ui-egui/src/egui_shell/fit_modal/mod.rs:271: format!("{eq_label}  |  {:?}  |  {} CI", nl.method, ...)
crates/ui-egui/src/egui_shell/graph_modals/change_graph_type.rs:293: format!("{} ({:?} -> {})", tr(locale, "cgt.hint.cross_table"), kind, o.label)
crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:146: format!("Cox PH ({} covariates, {:?} ties)", predictor_columns.len(), tie_method)
crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:174: format!("{:?} / {:?}{}", distance, linkage, ...)
crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:365: format!("{:?} | Normality & lognormality battery{qq}", d.aggregation)
crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:367: format!("{:?} + Normality battery{qq}{boot}", d.aggregation)
crates/ui-egui/src/egui_shell/stats_modals/stat_params.rs:369: format!("{:?}{qq}{boot}", d.aggregation)
crates/ui-egui/src/egui_shell/trailing_studio/page_layout.rs:78: format!("{:.1} × {:.1} {:?}", spec.width, spec.height, spec.unit)
```

## 7. Preset & Toggle `A -> B -> A` Round-Trip Ghost State (6 of 44 round-trips)

```text
# Tested 44 Inspector preset/toggle round-trips across Data, Layout, and all 5 Graph Inspector tabs (1.96s):
# 38 passed cleanly; 6 failed (2 distinct bugs):

[graph_insp_axes] inspector.graph.frame: OpenL -> DualYSecondaryRight -> OpenL
  ghost: spec.y2_axis: null -> {"title":"Right Y", ...}

[layout_fig_insp] inspector.layout.grid: 1x2 -> {1x1, 2x1, 2x2, 2x3, reflow} -> 1x2 (5 transitions)
  ghost: items[0].LiveGraph.bounds_pt: 200x160 at (18,22) -> 217.94x294.80 at (22.68,22.68)
```
