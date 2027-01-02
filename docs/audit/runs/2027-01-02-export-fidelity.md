# 2027-01-02 · export-fidelity · full scope

**Now:** steps 2 and 3 of 6, verifying the expanded guard · updated 09:46:01 CET · deadline 13:40:07 CET\
**So far:** 16 of 19 historical regressions evidenced · 0 new findings\
**Decisions for you:** none

## Log

- 09:40:07 Started a fresh four-hour continuation at the maintainer's request on [draft #877](https://github.com/HauserGroup/curvebook/pull/877). The hard deadline is 13:40:07 CET. Scope is the entire export-fidelity class. The version diff has 793 changed files at the starting branch tip. Resuming the local guard edits and historical proof patches from the [prior checkpoint](2027-01-01-export-fidelity-full.md).
- Fetched main at e3d8eb90c. [Required main CI passed](https://github.com/HauserGroup/curvebook/actions/runs/53186255090). [Cross-OS nightly failed](https://github.com/HauserGroup/curvebook/actions/runs/53242556922). Three earlier run PRs are open alongside this draft. This continuation uses the existing draft and worktree as requested.

- 09:40:42 Pushed the start checkpoint to #877 and prepared isolated checkouts of `a24226ba8` and `2b4a344b1`. Reused the canonical gallery with 24 graph families across 25 fixtures. The matrix checks SVG, PDF, PNG, TIFF, JPEG, EMF and Office packaging.
- 09:45:44 Current `cargo test --locked -p curvebook-format --test format_suite export_fidelity_interchange`: `1 passed; 0 failed; finished in 0.01s`, covering 16 table/backend combinations.
- 09:45:44 Historical `cargo test --locked -p curvebook-svg --lib export_fidelity_svg_embedded_font_keeps_shaping_tables` on `a24226ba8`: `0 passed; 1 failed`. CB-1471 dropped the GPOS shaping table from the embedded font.
- 09:45:44 Historical `cargo test --locked -p curvebook-format-pzfx --test format_suite export_fidelity_` on `2b4a344b1`: `1 passed; 1 failed`. CB-1758 returned an empty omission list. The 200,000-cell CB-1757 fixture reopened.
- 09:45:44 Historical `cargo test --locked -p curvebook-format-archive --test format_suite prism_xy_x_subcolumns_elapsed_units_limits_and_mv_export_fidelity` on `2b4a344b1`: `0 passed; 1 failed`. CB-1761 reported truncating `RawReplicates(3)` to 2 subcolumns. The separate `export_fidelity_prism_unknown_elapsed_units_are_named` test also ran as `0 passed; 1 failed`. CB-1762 reopened an unknown elapsed unit as `Hours`.
- 09:46:01 Confirmed `2b4a344b1` raises the .pzfx parsed DOM budget from 64 MiB to 512 MiB. Prepared the same CB-1757 case for its parent `ba7c061d6`, where the original limit applies.

## Findings

## Final report
