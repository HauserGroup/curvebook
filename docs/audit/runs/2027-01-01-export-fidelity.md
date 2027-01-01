# 2027-01-01 · export-fidelity

**Now:** step 3 of 6, proving the guard on old code · updated 18:28:18 CET · deadline 22:08:12 CET  
**So far:** baseline 00356144e · 2 found, 0 fixed  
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

## Findings

### F1: Width-only raster export opens at the wrong print size

P2. The public raster commands synthesize a physical width at the default 300 DPI before the shared resolution calculation. Export a 288 pt-wide layout with `export.png`, `width_px: 360` and no DPI. The PNG opens at 1.2 in wide in place of its 4 in source width. Open.


### F2: Result CSV still starts with a header after disabling column titles

P2. Run `table.exportCsv` on a result sheet with `include_column_titles: false`. The response echoes false, but the file starts with `result_id,analysis_title,record_type,…`. The same formatter serves CLI result exports. Open.

## Final report
