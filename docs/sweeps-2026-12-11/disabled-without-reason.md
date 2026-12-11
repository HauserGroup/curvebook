# Sweep: Disabled Controls Missing `disabled_reason` (`disabled_controls_have_human_reason`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::disabled_controls_have_human_reason
```

## Summary
- Checked all visible disabled interactive controls (`button`, `checkbox`, `switch`, `radio`, `tab`) across canonical surfaces.
- **0 violations** on non-modal workspace surfaces.
- **22 violations** when a modal (`modal_print`, `modal_about`) is open: background status-footer controls are disabled without populating `disabled_reason` (e.g. `"Close the open dialog first"`).

## Findings (22)
```text
[modal_print] disabled button `status.gallery` (`Sheet Gallery`) has no disabled_reason
[modal_print] disabled button `status.kind.data` (`Data`) has no disabled_reason
[modal_print] disabled button `status.kind.info` (`Info`) has no disabled_reason
[modal_print] disabled button `status.kind.results` (`Results`) has no disabled_reason
[modal_print] disabled button `status.kind.graphs` (`Graphs`) has no disabled_reason
[modal_print] disabled button `status.kind.layouts` (`Layouts`) has no disabled_reason
[modal_print] disabled button `status.sheet_switcher` (`Dose Curve ▾`) has no disabled_reason
[modal_print] disabled button `status.link_indicator` (`Dose Response`) has no disabled_reason
[modal_print] disabled button `status.zoom.fit` (`Fit`) has no disabled_reason
[modal_print] disabled button `status.zoom.in` (`Zoom in`) has no disabled_reason
[modal_print] disabled button `status.zoom.reset` (`392%`) has no disabled_reason
[modal_print] disabled button `status.zoom.out` (`Zoom out`) has no disabled_reason
[modal_print] disabled button `status.rulers` (`Rulers`) has no disabled_reason
[modal_print] disabled button `status.preview_filter` (`Preview`) has no disabled_reason
[modal_about] disabled button `status.gallery` (`Sheet Gallery`) has no disabled_reason
[modal_about] disabled button `status.kind.data` (`Data`) has no disabled_reason
[modal_about] disabled button `status.kind.info` (`Info`) has no disabled_reason
[modal_about] disabled button `status.kind.results` (`Results`) has no disabled_reason
[modal_about] disabled button `status.kind.graphs` (`Graphs`) has no disabled_reason
[modal_about] disabled button `status.kind.layouts` (`Layouts`) has no disabled_reason
[modal_about] disabled button `status.sheet_switcher` (`Cohort MV ▾`) has no disabled_reason
[modal_about] disabled button `status.preview_filter` (`Preview`) has no disabled_reason
```
