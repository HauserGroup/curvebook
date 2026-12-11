# Sweep: Direct-Manipulation `Ctrl+Z` Undo (`direct_manipulation_undo_audit`)

Command:
```bash
cargo test -p curvebook-ui-egui --test ui_shell_suite gui_sanity_sweeps::direct_manipulation_undo_audit
```

## Summary
- **PASSED (0 failures)** across the 3 direct-manipulation scenarios tested:
  1. Toggling `inspector.graph.legend_visible` in the Graph Inspector → `Ctrl+Z` reverted cleanly.
  2. Typing `"999.5"` + `Enter` in a Data Grid cell → `Ctrl+Z` reverted cleanly.
  3. Dragging a Layout panel on the Layout canvas → `Ctrl+Z` reverted cleanly.

## Follow-up Ideas
- Extend to mid-edit `Ctrl+Z` *before* pressing `Enter` (while a `TextEdit` has focus), Inspector numeric stepper/slider drags, and Graph annotation drags.
