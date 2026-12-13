# Sweep: Modal Chrome & Footer Alignment (`modal_chrome_and_footer_audit`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::modal_chrome_and_footer_audit
```

## Summary
- **14 modals audited** (`about`, `cite`, `print`, `export_figure`, `format_selected_points`, `exclude_with_reason`, `convert_archetype`, `analyze_dialog`, `edit_parameters`, `power_wizard`, `pairwise_comparisons`, `page_layout_composer`, `apply_style_from`, `simulate_distributions`).
- **`Esc` dismissal:** 14 / 14 passed.
- **`I5.1` trailing-right footer alignment:** **6 failures** (`Cancel` stranded on the left side of the modal).

## Findings (6)
```text
[format_selected_points] I5.1: `Cancel` (modal.cancel) is left-aligned (right=430.0 < modal mid_x=640.0)
[exclude_with_reason] I5.1: `Cancel` (modal.cancel) is left-aligned (right=498.0 < modal mid_x=640.0)
[convert_archetype] I5.1: `Cancel` (modal.cancel) is left-aligned (right=388.0 < modal mid_x=640.0)
[pairwise_comparisons] I5.1: `Cancel` (modal.cancel) is left-aligned (right=400.0 < modal mid_x=640.0)
[page_layout_composer] I5.1: `Cancel` (modal.cancel) is left-aligned (right=390.0 < modal mid_x=640.0)
[apply_style_from] I5.1: `Cancel` (modal.cancel) is left-aligned (right=440.0 < modal mid_x=640.0)
```
