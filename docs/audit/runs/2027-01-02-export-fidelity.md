# 2027-01-02 · export-fidelity · full scope

**Now:** ended at the deadline · handoff recorded 14:38:30 CET · deadline 13:40:07 CET\
**So far:** 18 of 19 historical regressions evidenced · 0 new production findings verified\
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

- 14:38:30 Resumed after the hard deadline. The maintainer directed a checkpoint push and stop. Collected the prior test output. No further audit runs were started.
- 14:38:30 Historical `cargo test --locked -p curvebook-cli --bin curvebook-cli strict_refuses_interchange_files_that_would_lose_content` on `a24226ba8`: `0 passed; 1 failed; finished in 0.34s`. CB-1473 wrote a 641-byte lossy .pzfx under strict mode. Historical `cargo test --locked -p curvebook-pdf --test pdf_suite pdf_inline_named_font_resolves_requested_face_and_warns_when_missing` on `2b4a344b1`: `0 passed; 1 failed; finished in 0.83s`. CB-1780 returned no font fallback warning.
- 14:38:30 Current `cargo test --locked -p curvebook-engine --test core_suite export_fidelity_`: `17 passed; 1 failed; 817 filtered out; finished in 0.23s`. The SVG embedded-font guard passed. The new family matrix stopped at its first XY title assertion. There was no follow-up to establish a product defect. The parent checkout for CB-1757 was created, and no test ran there.
- 14:38:30 `cargo build --locked -p curvebook-ui-state --example native_export_smoke` completed in 7m 06s. The print and clipboard smoke harness was saved locally without running the live OS calls. Saved the unverified matrix and pending .pzfx test changes locally. Class stays partial on the draft. Full CI and independent review were pending at the cutoff.

## Findings

No new production defect was verified. The family matrix failure remains open for diagnosis.

## Final report

```text
IMPROVEMENT RUN 2027-01-02 · class export-fidelity
Started / deadline / ended: 09:40:07 / 13:40:07 / 13:40:07 CET. Handoff recorded at 14:38:30 CET.
Result: The continuation proved six more historical regressions and verified new interchange and SVG font guards. Coverage remains partial.
Guard: export_fidelity_ · 17 current engine tests passed and the draft graph-family test failed in 0.23s total. The eight-archetype, two-format round-trip test passed in 0.01s.
Proof on old code: 18 of 19 known bugs caught · missed: CB-1757. The listed commit already raised the DOM limit. Its pre-fix parent was identified and was untested at the deadline.
Found today: 0 new production findings verified · fixed 0 · left 0 verified findings. The family matrix assertion remains undiagnosed.
Blind search: No independent result.
Checks: cargo test --locked -p curvebook-format --test format_suite export_fidelity_interchange reported 1 passed and 0 failed. cargo test --locked -p curvebook-engine --test core_suite export_fidelity_ reported 17 passed and 1 failed. The native harness built and its live checks did not run. cargo xtask ci quick did not run.
Pull request: https://github.com/HauserGroup/curvebook/pull/877 (draft).
Decisions for you: none.
Not done: Confirm CB-1757 at ba7c061d6, finish the 24-family backend matrix, run native print and clipboard verification, and run independent review and full CI. Unverified guard work was saved locally.
Next class: export-fidelity remains partial. fresh-recalc is the next open class in the work list.
```
