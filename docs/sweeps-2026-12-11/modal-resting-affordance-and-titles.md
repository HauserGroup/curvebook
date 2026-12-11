# Sweep: Modal Resting Affordance & Title Consistency (`modal_resting_affordance_and_title_consistency`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::modal_resting_affordance_and_title_consistency
```

## Summary
- Audited 15 modals in **0.30s**.
- **Invisible resting controls (borderless `V3.6` antipattern):** caught all unselected choices in **`csv_export_all`** (`Export All Data Tables`), **`exclude_with_reason`**, **`convert_archetype`** *(new)*, and **`export_figure`** *(new)* (`export.fmt.tiff`, `export.unit.in`, `export.preset.{85,114,174}mm`). *(Note: `spinbutton` rows like `print.copies` and `fmt_pts.size` appear in the raw list because their `FrameInspectMeta` rect spans the full `[label + input]` row rather than just the inner text box.)*
- **Modal title chrome:** 11 / 15 modals use `15.0 pt curvebook_bold`; **4 diverge**: `analyze_dialog`, `edit_parameters`, `power_wizard` (11.5 pt eyebrow above title) and `simulate_distributions` (missing standard 15 pt header).

## Invisible Resting Controls (29 raw hits)
```text
# Real borderless floating-text controls:
[csv_export_all] invisible resting tab `csv_export.delim.semicolon` (`Semicolon (;)`)
[csv_export_all] invisible resting tab `csv_export.delim.tab` (`Tab (	)`)
[csv_export_all] invisible resting tab `csv_export.decimal.comma` (`Comma (,)`)
[exclude_with_reason] invisible resting radio `exclude.preset.1` (`Contamination`)
[exclude_with_reason] invisible resting radio `exclude.preset.2` (`Instrument Fault`)
[exclude_with_reason] invisible resting radio `exclude.preset.3` (`Bubble`)
[exclude_with_reason] invisible resting radio `exclude.preset.4` (`Missing Replicate`)
[convert_archetype] invisible resting radio `convert.target.column` (`Column`)
[convert_archetype] invisible resting radio `convert.target.grouped` (`Grouped`)
[convert_archetype] invisible resting radio `convert.target.survival` (`Survival`)
[convert_archetype] invisible resting radio `convert.target.parts_of_whole` (`Parts of Whole`)
[convert_archetype] invisible resting radio `convert.target.nested` (`Nested`)
[export_figure] invisible resting button `export.fmt.tiff` (`TIFF (Raster)`)
[export_figure] invisible resting radio `export.unit.in` (`in`)
[export_figure] invisible resting button `export.preset.85mm` (`85 mm`)
[export_figure] invisible resting button `export.preset.114mm` (`114 mm`)
[export_figure] invisible resting button `export.preset.174mm` (`174 mm`)
[export_figure] invisible resting button `export.more_options_toggle` (`More options`)
[edit_parameters] invisible resting tab `edit.tab.options` (`Options`)
[edit_parameters] invisible resting tab `edit.tab.diagnostics` (`Diagnostics / Residuals`)

# Row-wide rect hits (label + inner input box combined in FrameInspectMeta):
[cite] invisible resting textbox `dialog.cite.reference_text` (`Reference`)
[cite] invisible resting textbox `dialog.cite.bibtex_text` (`BibTeX`)
[print] invisible resting spinbutton `print.copies` (`Copies`)
[print] invisible resting spinbutton `print.scale_percent` (`Physical Scale`)
[export_figure] invisible resting spinbutton `export.dpi` (`Resolution (DPI)`)
[export_figure] invisible resting spinbutton `export.width` (`Width`)
[export_figure] invisible resting spinbutton `export.height` (`Height`)
[format_selected_points] invisible resting spinbutton `fmt_pts.size` (`Point Size`)
[format_selected_points] invisible resting spinbutton `fmt_pts.border` (`Border Width`)
```

## Modal Title Style Mismatches (4 of 15)
```text
[analyze_dialog] title `Analyze` uses 11.5pt Proportional (expected 15.0pt curvebook_bold)
[edit_parameters] title `Analyze` uses 11.5pt Proportional (expected 15.0pt curvebook_bold)
[power_wizard] title `Analyze` uses 11.5pt Proportional (expected 15.0pt curvebook_bold)
[simulate_distributions] title `Variable A` uses 13.0pt Proportional (expected 15.0pt curvebook_bold)
```
