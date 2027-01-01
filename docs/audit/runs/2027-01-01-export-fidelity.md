# 2027-01-01 · export-fidelity

**Now:** step 5 of 6, checking the fixes independently · updated 18:36:48 CET · deadline 22:08:12 CET\
**So far:** guard proven on 12 of 19 known bugs · 3 found, 3 fixed\
**Decisions for you:** none

## Log

- 18:08:12 Started. Deadline 22:08:12 CET on 2027-01-01. Local main at 00356144e has untracked files. `git diff --stat v0.5.0..HEAD` reports 749 files changed, 89,556 insertions and 10,202 deletions.
- 18:08:42 Fetch confirmed 00356144e. No earlier run PRs are open. [Main CI failed](https://github.com/HauserGroup/curvebook/actions/runs/53167924060); Windows path coverage passed. Created an isolated export-fidelity worktree.

- 18:09:43 Step 1 complete. Initial report committed and pushed. Prioritizing publication sizing and crop, SVG/PDF marker reuse, raster metadata, delimited policies, OOXML companions, and changed desktop routing. Started the private engine build.
- 18:12:09 Building generated fixtures around physical dimensions, delimited exclusions, and semantic grouping and IDs. Historical controls will use only commands available at the corresponding baseline.

- 18:14:02 Started private historical builds on a24226ba8, 2b4a344b1, and ce0a6c415.
- 18:20:12 Initial engine compile completed in 8m 38s. Extended the guard with raster hairline, PDF miter, EMF transparency, and SVG/PDF/PNG/TIFF/JPEG publication checks. The isolated test and historical builds are still compiling.

- 18:24:46 The isolated test build reached the guard and failed with E0433, undeclared LineDashStyle. No tests ran. Corrected the import and started a rebuild.
- 18:25:19 Added strict provenance, pending-result warnings, and result header-toggle checks. The print and clipboard changes have existing platform-mock suites; native hardware checks remain outside this run’s automated guard.

- 18:26:23 `cargo test --offline --locked -p curvebook-engine --test core_suite export_fidelity_ -- --nocapture` ran 15 tests: 12 passed, 3 failed in 0.64s. F1 actual PNG pHYs: (360, 11811, 11811, 1); expected (360, 3543, 3543, 1).

- 18:26:23 F2 confirmed in the same 15-test run. The first field remains result_id with include_column_titles false. The third failure was a fixture error (DPI is inapplicable to Office EMF); corrected the test input.

- 18:28:04 All three proof builds reached the guard and failed with E0603 before tests could run. Exposed the existing TIFF test helper in the historical checkouts and restarted each proof.
- 18:28:18 Step 2 complete. The engine guard covers generated dimensions, exclusions, headers, IDs, footnotes, values, warning codes and stroke behavior. The desktop crop preflight check is building.

- 18:29:00 Historical command for all three worktrees: `cargo test --offline --locked -p curvebook-engine --test core_suite export_fidelity_ -- --skip publication_crop --skip delimited_lossy --nocapture`. On a24226ba8: `0 passed; 12 failed; finished in 0.31s`. CB-1470 caught: `strict export refused ... imported_result_provenance` for current imported data. Other overlapping failures count only at their designated revisions.
- 18:29:11 On 2b4a344b1: `1 passed; 11 failed; finished in 7.19s`. CB-1688 dropped Qualification 0. CB-1694 returned no pending warning. CB-1770 reopened excluded control as active control*. CB-1771 lost digits of 12345.625. CB-1779 recorded 11811 instead of 3543 pixels/metre. CB-1781 reported no EMF stroke alpha warning. CB-1783 omitted the PDF miter limit.
- 18:29:17 On ce0a6c415: `7 passed; 5 failed; finished in 6.70s`. CB-2023 created four groups for two series. CB-2024 split a 1 pt stroke across two pixels at 128/255. CB-2026 erased an entire hairline column. CB-2027 repeated the background ID. The extra portrait-DPI failure is fixture orientation; the old layout defaults to landscape.
- 18:29:23 Step 3 complete, 12/19 caught. CB-1471 and CB-1780 lack a historical font-layout probe. CB-1473, CB-1757, CB-1758, CB-1761 and CB-1762 are deliberately outside the scoped legacy interchange sweep. Class will be partial. Draft PR deferred until the local quick gate under AGENTS.md. Started step 4.

- 18:31:48 Baseline `export_comprehensive_interop_suite_and_verify_structure --exact` ran 1 test and passed in 2.55s. VectorCraft MCP denied the sample path outside its configured read roots.
- 18:32:08 VectorCraft CLI `--safe-mode run --in <exported SVG> --cmd document.inspect` reopened the multipanel SVG without warnings, artboard 493.228 × 340.157 pt. Removed the scratch export directory after inspection.
- 18:32:11 F3 verified. `cargo test --offline --locked -p curvebook-ui-egui --lib export_fidelity_cropped_raster_preflight -- --nocapture` reported `0 passed; 1 failed; finished in 0.03s`. Dialog reports min_font_size at 2.26 pt and actual PNG has no min_font_size warning.

- 18:32:50 F1 and F2 fixed. `cargo test --offline --locked -p curvebook-engine --test core_suite figure_and_data_export -- --nocapture` reported `32 passed; 0 failed; finished in 2.97s`. Verified original print dimensions with implied DPI, including an independently rounded pixel axis, and result export with headers toggled.

- 18:34:01 First F3 fix compile stopped with E0616 because EngineError.message is private. Switched to the public accessor and queued the UI rerun.

- 18:35:41 `cargo test --offline --locked -p curvebook-format --test format_suite interop_and_export -- --nocapture` reported `8 passed; 0 failed; finished in 0.00s`. Re-ran the ce0a6c415 proof after setting the portrait fixture's orientation, yielding `8 passed; 4 failed; finished in 0.11s`, the four intended failures. `cargo fmt --all -- --check` and `git diff --check` exited 0.
- 18:36:22 The built engine integration binary filtered to `export_fidelity_` reported `16 passed; 0 failed; finished in 0.16s`.
- 18:36:48 F3 fixed. `cargo test --offline --locked -p curvebook-ui-egui --lib app_modals::export_figure::tests -- --nocapture` reported `8 passed; 0 failed; finished in 0.07s`. The two widths exercise an absent and a present small-text warning. Step 4 complete. Step 5 begins with a diff review and a blind search of production source.

## Findings

### F1: Width-only raster export opens at the wrong print size

P2. The public raster commands synthesize a physical width at the default 300 DPI before the shared resolution calculation. Export a 288 pt-wide layout with `export.png`, `width_px: 360` and no DPI. The PNG opens at 1.2 in wide in place of its 4 in source width. Fixed. A single requested pixel axis determines inferred DPI before the other axis is rounded, and an explicit DPI still sets the requested physical width.


### F2: Result CSV still starts with a header after disabling column titles

P2. Run `table.exportCsv` on a result sheet with `include_column_titles: false`. The response echoes false, but the file starts with `result_id,analysis_title,record_type,…`. The same formatter serves CLI result exports. Fixed. Both tidy and single-tab result serializers honor the header option.

### F3: Cropped raster preflight warns about text size that will not appear in the export

P2. Place two 14 pt callouts vertically apart on a wide layout and choose PNG with Crop to content at 140 px wide and 144 DPI. Preflight uses the original aspect ratio's short height even though the command omits height and derives it from the tall crop. The dialog reports 2.26 pt text while the actual file clears the 5 pt threshold. Fixed. Desktop preflight now derives height from the same cropped aspect ratio as export.

## Final report
