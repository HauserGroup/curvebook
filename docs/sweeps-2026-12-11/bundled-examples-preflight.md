# Sweep: Bundled Examples Rendered Scene Preflight (`bundled_examples_rendered_scene_preflight`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::bundled_examples_rendered_scene_preflight
```

## Summary
- Compiled and ran `preflight_check_scene` across every `GraphSheet` and `LayoutSheet` in all 10 `EXAMPLE_PROJECTS` (`CompleteProject` mode).
- **8 / 10 examples passed** with zero warnings.
- **2 / 10 examples failed** — the exact two (`Kaplan-Meier Survival` and `Linear Regression`) spotted manually.

## Findings (3)
```text
[kaplan-meier-survival / graph:Kaplan-Meier Survival] preflight [warn] text_outside_canvas: 1 label(s) clip or extend outside canvas/clip bounds (252.0x180.0 pt)
[linear-regression-equation / graph:BSA Calibration Curve] scene warning legend_text_shrunk: legend text scaled to 7.0 pt to fit right gutter
[linear-regression-equation / graph:BSA Calibration Curve] preflight [warn] legend_text_shrunk: legend text scaled to 7.0 pt to fit right gutter
```
