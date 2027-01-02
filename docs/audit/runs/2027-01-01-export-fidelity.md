# 2027-01-01 · export-fidelity

**Now:** complete · updated 19:31:55 CET · deadline 22:08:12 CET\
**So far:** guard proven on 12 of 19 known bugs · 4 found, 4 fixed\
**Decisions for you:** 1. Authorize sending the production-source snapshot to a named Codex model service for independent review?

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

- 18:39:00 Both fresh-agent launch attempts exited 1 before returning results.
- 18:39:36 Diagnosed the launch as a model catalog rejection for the CLI's configured model. Relaunched both roles with an explicit current model. `cargo test --offline --locked -p curvebook-cli --bin curvebook-cli cmd_convert::tests::export_ -- --nocapture` reported `3 passed; 1 failed; finished in 0.28s`. The new test's tidy CSV case passed before it hit unsupported --tab-index. Changed the fixture to use the CLI's --no-tidy and queued the rerun.

- 18:40:09 The account rejected the second requested model for both independent roles. No reviewer or blind search ran.
- 18:40:34 Automatic approval review rejected the default-model blind launch because the production snapshot would be sent to a model service without specific authorization for that payload and destination. Stopped the external review attempts. Continuing with local inspection and `cargo xtask ci quick`.

- 18:41:35 The local review found a separate defaulting path to probe: CLI, batch, MCP and live control substitute 300 DPI before the renderer sees a width-only request. Added a public-entry-point probe for those surfaces.
- 18:42:05 The CLI `cmd_convert::tests::export_` rerun reported `4 passed; 0 failed; finished in 0.22s`. `cargo test --offline --locked -p curvebook-engine --lib publication -- --nocapture` reported `2 passed; 0 failed; finished in 0.15s`. `cargo test --offline --locked -p curvebook-ui-os --lib os_integration::tests -- --nocapture` reported `18 passed; 0 failed; finished in 0.40s`. The quick gate reached policy.

- 18:42:51 First cross-entry-point test build stopped with E0277 before execution. Corrected the test suite's error conversions.
- 18:43:18 F4 verified. `cargo test --offline --locked --no-fail-fast -p curvebook-cli -p curvebook-ui-egui --test cli_suite --lib width_only_raster_export_ -- --nocapture` ran two tests, both failed. CLI suite: 1.19s, Engine 3543 pixels/metre, CLI/batch/MCP 11811. Live control: 0.04s, actual (360, 180, 300) vs expected (360, 180, 90). Returning to the fix step for this gap before final verification.

- 18:47:30 Fixed F4. `cargo test --offline --locked --no-fail-fast -p curvebook-cli -p curvebook-ui-egui -p curvebook-mcp --test cli_suite --lib width_only_raster_export_ -- --nocapture` reported `1 passed` each for CLI integration (1.72s), MCP live request forwarding (0.00s) and live control (0.05s). The PNG artifacts from Engine, CLI, batch and MCP report 3543 pixels/metre. Live control reports 90 DPI. The policy localization check also reported `1 passed; 0 failed; finished in 0.09s`.

- 18:48:26 The existing live MCP contract expects an explicit 300 DPI in the forwarded request when no pixel dimensions or DPI are supplied. Preserved that case and kept DPI absent for width-only requests.
- 18:50:01 `cargo test --offline --locked --no-fail-fast -p curvebook-mcp --lib --test mcp_suite export -- --nocapture` reported `9 passed; 0 failed; finished in 0.40s` for MCP unit tests and `42 passed; 0 failed; finished in 6.74s` for MCP integration tests. The quick gate confirmed the generated command reference (155 commands). Local review complete.

- 18:52:39 First `cargo xtask ci quick` exited 1 in Clippy after the policy phase verified 155 commands, six schemas, 45 crate layers, assets, licenses and localization. Clippy rejected inconsistent digit grouping in `45_678.9375`. Changed it to the equivalent `45_678.937_5` and restarted the quick gate from the full current diff.

- 18:56:33 The second `cargo xtask ci quick` passed policy and Clippy with `-D warnings`. Its nextest stage is building the test targets in the six changed packages, including MCP.

- 18:59:14 Nextest started 3,671 tests across 20 binaries with 11 tests and two binaries filtered by the quick profile. More than 1,180 have passed so far, including CLI print-size and result-header regressions.

- 19:00:47 Nextest reported unrelated-looking failures, including two MCP loopback bind errors and desktop clipboard or tab-layout assertions. Started a detached baseline checkout at 00356144e to verify the failures before classifying them.
- 19:01:51 A targeted `cargo nextest run --profile ci --locked --no-fail-fast -p curvebook-mcp --test mcp_suite -E <CB-1663 or CB-1664>` rerun with loopback access reported `2 passed, 147 skipped` in 0.345s. The nextest run has reported nine failures so far. The sandboxed baseline rerun selects those exact nine tests.

- 19:23:43 Step 5 complete. The second `cargo xtask ci quick` completed policy and Clippy and nextest reported `3671 tests run: 3662 passed, 9 failed, 11 skipped` in 235.850s. All new export regressions passed. In the untouched 00356144e checkout, `cargo nextest run --profile ci --locked --no-fail-fast -p curvebook-mcp -p curvebook-ui-egui --features curvebook-ui-egui/bundled-fonts,curvebook-ui-egui/test-support --test mcp_suite --test ui_shell_suite -E <the same nine exact test names>` reported `9 tests run: 0 passed, 9 failed, 1080 skipped` in 0.625s. The two sandboxed loopback failures passed with loopback access. The seven desktop clipboard/tab failures reproduced unchanged in the baseline. [Baseline hosted CI was already red](https://github.com/HauserGroup/curvebook/actions/runs/53167924060). Step 6 starts with marking the class partial and opening the draft.

- 19:24:39 Marked export-fidelity partial in classes.md. The row lists coverage for the v0.5.0-to-HEAD priorities and gaps in legacy interchange, font layout, graph-family breadth, and native OS delivery.

- 19:25:06 Opened [draft PR #873](https://github.com/HauserGroup/curvebook/pull/873). Confirmed all nine audit-branch and baseline failures matched their assertion output.
- 19:25:53 Removed the three historical proof checkouts, the detached baseline checkout, the associated build folders, and the review scratch files. The audit worktree remains.
- 19:26:10 The maintainer requested a local rebase. Main had advanced independently from 00356144e to 6c4b61ec2.
- 19:26:55 `git rebase origin/main` completed without conflict. `git range-diff 00356144e..45dcea43e 6c4b61ec2..HEAD` reported all 14 commits equal and `git diff --check 6c4b61ec2` exited 0. Started focused rebase verification. PR #873 keeps its published history under the run's force-push restriction.

- 19:31:43 The focused `cargo nextest run --profile ci --locked --no-fail-fast -p curvebook-engine -p curvebook-format -p curvebook-cli -p curvebook-mcp -p curvebook-ui-egui --lib --test core_suite --test format_suite --test cli_suite --test mcp_suite -E 'test(/export_fidelity_|width_only_raster_export_|interop_and_export::|export_result_delimited_cli_omits_titles|app_modals::export_figure::tests::|publication_89mm|mcp_export_file_defaults_match/)'` reported `37 tests run: 37 passed, 2377 skipped` in 1.894s. Formatting and whitespace checks passed.
- 19:31:55 Removed the rebase verification build folder. Closed the scoped run and prepared the final report for the rebased branch and a fast-forward update of draft PR #873. The maintainer requested a separate full-scope export-fidelity run next.

## Findings

### F1: Width-only raster export opens at the wrong print size

P2. The public raster commands synthesize a physical width at the default 300 DPI before the shared resolution calculation. Export a 288 pt-wide layout with `export.png`, `width_px: 360` and no DPI. The PNG opens at 1.2 in wide in place of its 4 in source width. Fixed. A single requested pixel axis determines inferred DPI before the other axis is rounded, and an explicit DPI still sets the requested physical width.


### F2: Result CSV still starts with a header after disabling column titles

P2. Run `table.exportCsv` on a result sheet with `include_column_titles: false`. The response echoes false, but the file starts with `result_id,analysis_title,record_type,…`. The same formatter serves CLI result exports. Fixed. Both tidy and single-tab result serializers honor the header option.

### F3: Cropped raster preflight warns about text size that will not appear in the export

P2. Place two 14 pt callouts vertically apart on a wide layout and choose PNG with Crop to content at 140 px wide and 144 DPI. Preflight uses the original aspect ratio's short height even though the command omits height and derives it from the tall crop. The dialog reports 2.26 pt text while the actual file clears the 5 pt threshold. Fixed. Desktop preflight now derives height from the same cropped aspect ratio as export.

### F4: Export entry points disagree on the print size of the same width-only PNG

P2. Export a four-inch canvas at 360 px wide without specifying DPI. CLI, batch, MCP and live control substitute 300 DPI before the renderer can infer 90 DPI, while the Engine returns the correct print density after F1. Fixed. Each adapter now carries an omitted DPI through to the shared sizing service, and live MCP leaves DPI absent when pixel dimensions are given without a DPI. Requests with no size override keep the existing 300 DPI default.

## Final report

```text
IMPROVEMENT RUN 2027-01-01 · class export-fidelity
Started / deadline / ended: 18:08:12 / 22:08:12 / 19:31:55 CET
Result: Fixed print dimensions across export entry points, the result CSV/TSV header toggle, and desktop crop preflight.
Guard: export_fidelity_ · 129 generated engine cases across 16 tests · 0.16s, plus format, CLI, MCP, and desktop checks
Proof on old code: 12 of 19 known bugs caught · missed: CB-1471 and CB-1780 (font-layout proof). CB-1473, CB-1757, CB-1758, CB-1761, CB-1762 (legacy interchange outside the scoped sweep)
Found today: 4 P2 · fixed 4 · left 0
Blind search: Blocked before results by model access and automatic approval review of source transfer. Local review found F4.
Checks: cargo xtask ci quick passed policy and Clippy. nextest 3,662 passed, 9 failed, 11 skipped. All nine failures reproduced on untouched 00356144e. both MCP tests passed with loopback access. The focused post-rebase nextest run passed 37 of 37.
Pull request: https://github.com/HauserGroup/curvebook/pull/873 (draft). Local audit branch rebased onto main at 6c4b61ec2. The draft keeps its published history.
Decisions for you: 1. Authorize sending the production-source snapshot to a named Codex model service for independent review? (Yes/No)
Not done: Full legacy interchange, font-layout, graph-family and native OS coverage. Independent reviewer and blind search.
Next class: fresh-recalc (next open class). The maintainer requested a separate full-scope export-fidelity run first.
```
